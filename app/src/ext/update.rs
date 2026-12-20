use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::host::{post, Host};
use serde_json::Value;
use super::{crx, root_dir, unreferenced_stale_dirs, ExtInfo, PendingUpdate, SwapError};
use webview2_com::Microsoft::Web::WebView2::Win32::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Updated,
    Error,
}

impl UpdateStatus {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::UpToDate => "upToDate",
            Self::Updated => "updated",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct UpdateApp {
    pub id: String,
    pub status: String,
    pub update_status: Option<String>,
    pub version: Option<String>,
    pub codebase: Option<String>,
}

pub(crate) fn version_newer(new: &str, old: &str) -> bool {
    version_parts(new).zip(version_parts(old)).is_some_and(|(new, old)| new > old)
}

fn version_parts(version: &str) -> Option<[u32; 4]> {
    let components: Vec<u32> = version.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
    if components.is_empty() || components.len() > 4 {
        return None;
    }
    let mut out = [0; 4];
    out[..components.len()].copy_from_slice(&components);
    Some(out)
}

pub(super) fn permission_growth(old: &Value, new: &Value) -> Vec<String> {
    let old = raw_permissions(old);
    raw_permissions(new)
        .difference(&old)
        .map(|permission| {
            super::permission_label(permission).unwrap_or_else(|| {
                permission
                    .chars()
                    .enumerate()
                    .flat_map(|(i, c)| {
                        if i > 0 && c.is_ascii_uppercase() {
                            vec![' ', c.to_ascii_lowercase()]
                        } else {
                            vec![c]
                        }
                    })
                    .collect::<String>()
            })
        })
        .collect()
}

fn raw_permissions(manifest: &Value) -> BTreeSet<String> {
    ["permissions", "host_permissions"]
        .into_iter()
        .flat_map(|key| manifest[key].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

pub(super) fn parse_gupdate(xml: &str) -> Result<Vec<UpdateApp>, String> {
    let mut apps = Vec::new();
    let mut current: Option<UpdateApp> = None;
    let mut cursor = 0;
    while let Some(offset) = xml[cursor..].find('<') {
        let start = cursor + offset;
        if xml[start..].starts_with("<!--") {
            let Some(end) = xml[start + 4..].find("-->") else {
                return Err("unterminated XML comment".into());
            };
            cursor = start + 4 + end + 3;
            continue;
        }
        let Some(end) = tag_end(xml, start + 1) else {
            return Err("unterminated XML tag".into());
        };
        let body = xml[start + 1..end].trim();
        cursor = end + 1;
        if body.is_empty() || body.starts_with('!') || body.starts_with('?') {
            continue;
        }
        let (name, closing, self_closing, attrs) = parse_tag(body)?;
        if name == "app" {
            if closing {
                if let Some(app) = current.take() {
                    apps.push(app);
                }
            } else {
                if let Some(app) = current.take() {
                    apps.push(app);
                }
                let attrs = attrs.into_iter().collect::<std::collections::HashMap<_, _>>();
                current = Some(UpdateApp {
                    id: attrs.get("appid").cloned().unwrap_or_default(),
                    status: attrs.get("status").cloned().unwrap_or_default(),
                    update_status: None,
                    version: None,
                    codebase: None,
                });
                if self_closing {
                    apps.push(current.take().unwrap());
                }
            }
        } else if name == "updatecheck" && !closing {
            if let Some(app) = current.as_mut() {
                let attrs = attrs.into_iter().collect::<std::collections::HashMap<_, _>>();
                app.update_status = attrs.get("status").cloned();
                app.version = attrs.get("version").cloned();
                app.codebase = attrs.get("codebase").cloned();
            }
        }
    }
    if let Some(app) = current {
        apps.push(app);
    }
    if apps.is_empty() {
        return Err("update response contained no app entries".into());
    }
    Ok(apps)
}

fn tag_end(xml: &str, mut cursor: usize) -> Option<usize> {
    let bytes = xml.as_bytes();
    let mut quote = None;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if let Some(delimiter) = quote {
            if byte == delimiter {
                quote = None;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        } else if byte == b'>' {
            return Some(cursor);
        }
        cursor += 1;
    }
    None
}

fn parse_tag(body: &str) -> Result<(String, bool, bool, Vec<(String, String)>), String> {
    let mut text = body.trim();
    let closing = text.starts_with('/');
    if closing {
        text = text[1..].trim_start();
    }
    let self_closing = !closing && text.ends_with('/');
    if self_closing {
        text = text[..text.len() - 1].trim_end();
    }
    let name_end = text.find(char::is_whitespace).unwrap_or(text.len());
    let name = text[..name_end].to_string();
    if name.is_empty() {
        return Err("XML tag has no name".into());
    }
    let mut attrs = Vec::new();
    let mut cursor = name_end;
    while cursor < text.len() {
        while text[cursor..].chars().next().is_some_and(char::is_whitespace) {
            cursor += text[cursor..].chars().next().unwrap().len_utf8();
        }
        if cursor >= text.len() {
            break;
        }
        let start = cursor;
        while text[cursor..].chars().next().is_some_and(|c| !c.is_whitespace() && c != '=') {
            cursor += text[cursor..].chars().next().unwrap().len_utf8();
        }
        let key = text[start..cursor].to_string();
        while text[cursor..].chars().next().is_some_and(char::is_whitespace) {
            cursor += text[cursor..].chars().next().unwrap().len_utf8();
        }
        if key.is_empty() || !text[cursor..].starts_with('=') {
            return Err("malformed XML attribute".into());
        }
        cursor += 1;
        while text[cursor..].chars().next().is_some_and(char::is_whitespace) {
            cursor += text[cursor..].chars().next().unwrap().len_utf8();
        }
        let Some(quote) = text[cursor..].chars().next().filter(|c| *c == '\'' || *c == '"') else {
            return Err("XML attribute is not quoted".into());
        };
        cursor += quote.len_utf8();
        let value_start = cursor;
        let Some(value_end) = text[cursor..].find(quote) else {
            return Err("unterminated XML attribute".into());
        };
        cursor += value_end + quote.len_utf8();
        attrs.push((key, decode_entities(&text[value_start..value_start + value_end])));
    }
    Ok((name, closing, self_closing, attrs))
}

fn decode_entities(value: &str) -> String {
    let mut decoded = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(amp) = rest.find('&') {
        decoded.push_str(&rest[..amp]);
        let entity_start = amp + 1;
        let Some(end) = rest[entity_start..].find(';') else {
            decoded.push_str(&rest[amp..]);
            return decoded;
        };
        let entity = &rest[entity_start..entity_start + end];
        let replacement = match entity {
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            _ => entity
                .strip_prefix("#x")
                .and_then(|n| u32::from_str_radix(n, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|n| n.parse().ok()))
                .and_then(char::from_u32),
        };
        if let Some(character) = replacement {
            decoded.push(character);
        } else {
            decoded.push_str(&rest[amp..entity_start + end + 1]);
        }
        rest = &rest[entity_start + end + 1..];
    }
    decoded.push_str(rest);
    decoded
}

const UPDATE_XML_MAX_BYTES: usize = 2 * 1024 * 1024;
const UPDATE_CRX_MAX_BYTES: usize = 64 * 1024 * 1024;
const UPDATE_TIMEOUT_MS: u32 = 60_000;

#[derive(Clone)]
struct RegisteredExtension {
    id: String,
    version: String,
    pending: bool,
    dir: PathBuf,
}

#[derive(Clone)]
struct UpdatePackage {
    id: String,
    version: String,
    dir: PathBuf,
    name: String,
    icon: Option<String>,
    popup: Option<String>,
    toolbar: super::Toolbar,
    options: Option<String>,
    new_permissions: Vec<String>,
}

enum UpdateOutcome {
    NoUpdate(String),
    Candidate(UpdatePackage),
    Error(String, String),
}

fn encode_query_value(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn update_check_url(base: &str, extensions: &[RegisteredExtension]) -> Result<String, String> {
    let parsed = url::Url::parse(base).map_err(|e| format!("invalid update URL: {e}"))?;
    if !matches!(parsed.scheme(), "https" | "http") || parsed.host_str().is_none() || parsed.fragment().is_some() {
        return Err("update URL must be an HTTP(S) URL without a fragment".into());
    }
    let mut url = base.to_string();
    let separator = if base.contains('?') {
        if base.ends_with('?') || base.ends_with('&') { "" } else { "&" }
    } else {
        "?"
    };
    url.push_str(separator);
    url.push_str(&format!("response=updatecheck&prodversion={}&acceptformat=crx3", super::PROD_VERSION));
    for extension in extensions {
        url.push_str(&format!(
            "&x=id%3D{}%26v%3D{}%26uc",
            encode_query_value(&extension.id),
            encode_query_value(&extension.version)
        ));
    }
    Ok(url)
}

fn update_url_override() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("MIRAGE_EXT_UPDATE_URL").ok().filter(|value| !value.trim().is_empty())
    } else {
        None
    }
}

fn package_from_manifest(
    id: String,
    version: String,
    dir: PathBuf,
    manifest: &Value,
    source: crx::Source<'_>,
    new_permissions: Vec<String>,
) -> UpdatePackage {
    let name = crx::localize(source, manifest, manifest["name"].as_str().unwrap_or(&id));
    let icon = crx::icon_path(manifest).and_then(|path| crx::icon_data_url(source, &path));
    let action = if manifest["action"].is_null() { &manifest["browser_action"] } else { &manifest["action"] };
    let popup = action["default_popup"].as_str().filter(|value| !value.is_empty()).map(str::to_owned);
    let options = manifest["options_ui"]["page"].as_str().or(manifest["options_page"].as_str()).map(str::to_owned);
    UpdatePackage { id, version, dir, name, icon, popup, toolbar: super::Toolbar::parse(manifest), options, new_permissions }
}

fn package_from_pending(id: &str, pending: PendingUpdate) -> Result<UpdatePackage, String> {
    let PendingUpdate { version, dir, new_permissions } = pending;
    let expected_dir = root_dir().join(id).join(&version);
    if dir != expected_dir || version_parts(&version).is_none() {
        return Err("staged update path or version is invalid".into());
    }
    let manifest = crx::manifest_from_dir(&dir)?;
    if manifest["version"].as_str() != Some(version.as_str()) {
        return Err("staged update version does not match its manifest".into());
    }
    Ok(package_from_manifest(
        id.to_string(),
        version,
        dir.clone(),
        &manifest,
        crx::Source::Dir(&dir),
        new_permissions,
    ))
}

fn run_update_check(extensions: Vec<RegisteredExtension>, override_url: Option<String>) -> Result<Vec<UpdateOutcome>, String> {
    if extensions.is_empty() {
        return Ok(Vec::new());
    }
    let mut outcomes = Vec::new();
    let mut request_extensions = Vec::new();
    for extension in extensions {
        if crx::valid_id(&extension.id) {
            request_extensions.push(extension);
        } else {
            outcomes.push(UpdateOutcome::Error(extension.id, "invalid extension id in registry".into()));
        }
    }
    if request_extensions.is_empty() {
        return Ok(outcomes);
    }
    let base = override_url.as_deref().unwrap_or("https://clients2.google.com/service/update2/crx");
    let url = update_check_url(base, &request_extensions)?;
    let xml = crate::net::get(&url, UPDATE_XML_MAX_BYTES, UPDATE_TIMEOUT_MS)?;
    let xml = String::from_utf8(xml).map_err(|e| format!("update service returned invalid UTF-8: {e}"))?;
    let apps = parse_gupdate(&xml)?;
    let apps: HashMap<String, UpdateApp> = apps.into_iter().map(|app| (app.id.clone(), app)).collect();

    for extension in request_extensions {
        if extension.pending {
            outcomes.push(UpdateOutcome::NoUpdate(extension.id));
            continue;
        }
        let result = (|| {
            if version_parts(&extension.version).is_none() {
                return Err("installed extension has an invalid version".into());
            }
            let app = apps.get(&extension.id).ok_or("update service omitted this extension")?;
            if app.status != "ok" {
                return Err(format!("update service status: {}", app.status));
            }
            match app.update_status.as_deref() {
                Some("noupdate") => return Ok(None),
                Some("ok") => {}
                Some(status) => return Err(format!("update check status: {status}")),
                None => return Err("update response omitted status".into()),
            }
            let version = app.version.as_deref().ok_or("update response omitted version")?;
            if version_parts(version).is_none() {
                return Err("update response contained an invalid version".into());
            }
            if !version_newer(version, &extension.version) {
                return Ok(None);
            }
            let codebase = app.codebase.as_deref().ok_or("update response omitted codebase")?;
            let codebase_url = url::Url::parse(codebase).map_err(|e| format!("invalid update codebase: {e}"))?;
            if codebase_url.scheme() != "https" && !(override_url.is_some() && codebase_url.scheme() == "http") {
                return Err("update codebase must use HTTPS".into());
            }
            let bytes = crate::net::get(codebase, UPDATE_CRX_MAX_BYTES, UPDATE_TIMEOUT_MS)?;
            let crx = crx::parse(&bytes)?;
            if crx.id != extension.id {
                return Err("update package id mismatch".into());
            }
            let manifest = crx::manifest(&crx.zip)?;
            if manifest["version"].as_str() != Some(version) {
                return Err("update package version does not match the update response".into());
            }
            let target = root_dir().join(&extension.id).join(version);
            if target == extension.dir || target.exists() {
                return Err("update version directory already exists".into());
            }
            if let Err(error) = crx::unpack(&crx, &target) {
                let _ = std::fs::remove_dir_all(&target);
                return Err(error);
            }
            let old_manifest = match crx::manifest_from_dir(&extension.dir) {
                Ok(manifest) => manifest,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&target);
                    return Err(format!("could not read installed manifest: {error}"));
                }
            };
            let new_permissions = permission_growth(&old_manifest, &manifest);
            Ok(Some(package_from_manifest(
                extension.id.clone(),
                version.to_string(),
                target,
                &manifest,
                crx::Source::Zip(&crx.zip),
                new_permissions,
            )))
        })();
        match result {
            Ok(Some(package)) => outcomes.push(UpdateOutcome::Candidate(package)),
            Ok(None) => outcomes.push(UpdateOutcome::NoUpdate(extension.id)),
            Err(error) => outcomes.push(UpdateOutcome::Error(extension.id, error)),
        }
    }
    Ok(outcomes)
}

struct ApplyTarget {
    key: String,
    profile: ICoreWebView2Profile7,
    current_dir: PathBuf,
    disabled: bool,
}

struct ApplyFailure {
    message: String,
}

type ApplyDone = Box<dyn FnOnce(&mut Host, Result<(), ApplyFailure>) + 'static>;

struct ApplyState {
    package: UpdatePackage,
    old: ExtInfo,
    remaining: VecDeque<ApplyTarget>,
    completed: Vec<ApplyTarget>,
    stale_profiles: Vec<String>,
    stale_profile_dirs: HashMap<String, PathBuf>,
    failure: Option<String>,
    keep_new: bool,
    done: Option<ApplyDone>,
}

struct CycleState {
    packages: VecDeque<UpdatePackage>,
    updated: usize,
    errors: Vec<String>,
}

fn candidate_may_be_loaded(error: &SwapError, candidate: &PathBuf) -> bool {
    error.uncertain || error.kept_dir.as_ref() == Some(candidate)
}

fn apply_next(host: &mut Host, state: Rc<RefCell<ApplyState>>) {
    let target = state.borrow_mut().remaining.pop_front();
    if let Some(target) = target {
        let (id, package_dir) = {
            let state = state.borrow();
            (state.package.id.clone(), state.package.dir.clone())
        };
        host.swap_profile_extension(
            target.profile.clone(),
            id,
            Some(target.current_dir.clone()),
            package_dir.clone(),
            target.disabled,
            target.disabled,
            move |host, result| match result {
                Ok(_) => {
                    state.borrow_mut().completed.push(target);
                    apply_next(host, state);
                }
                Err(error) => {
                    let mut state_mut = state.borrow_mut();
                    state_mut.failure = Some(error.message.clone());
                    state_mut.keep_new |= candidate_may_be_loaded(&error, &package_dir);
                    drop(state_mut);
                    rollback_next(host, state);
                }
            },
        );
    } else {
        commit_update(host, state);
    }
}

fn commit_update(host: &mut Host, state: Rc<RefCell<ApplyState>>) {
    let (package, old, stale_profiles, stale_profile_dirs) = {
        let state = state.borrow();
        (
            state.package.clone(),
            state.old.clone(),
            state.stale_profiles.clone(),
            state.stale_profile_dirs.clone(),
        )
    };
    let Some(index) = host.ext.list.iter().position(|info| info.id == package.id) else {
        state.borrow_mut().failure = Some("extension was removed during update".into());
        rollback_next(host, state);
        return;
    };
    if host.ext.list[index].version != old.version || host.ext.list[index].dir != old.dir {
        state.borrow_mut().failure = Some("extension changed during update".into());
        rollback_next(host, state);
        return;
    }

    let mut updated = old.clone();
    updated.name = package.name;
    updated.version = package.version.clone();
    updated.dir = package.dir.clone();
    updated.icon = package.icon;
    updated.popup = package.popup;
    updated.toolbar = Some(package.toolbar);
    updated.options = package.options;
    updated.pending_update = None;
    updated.stale_profiles = stale_profiles;
    updated.stale_profile_dirs = stale_profile_dirs;
    updated.updated_version = Some(package.version);
    updated.last_error = None;
    let candidates = old.stale_profile_dirs.values().cloned().chain([old.dir]).collect::<Vec<_>>();
    let remove_dirs = unreferenced_stale_dirs(&updated, candidates);
    host.ext.list[index] = updated;
    host.ext.save();
    for dir in remove_dirs {
        let _ = std::fs::remove_dir_all(dir);
    }
    host.emit_extensions();
    let done = state.borrow_mut().done.take();
    if let Some(done) = done {
        done(host, Ok(()));
    }
}

fn rollback_next(host: &mut Host, state: Rc<RefCell<ApplyState>>) {
    let target = state.borrow_mut().completed.pop();
    let Some(target) = target else {
        finish_apply_error(host, state);
        return;
    };
    let (id, package_dir) = {
        let state = state.borrow();
        (state.package.id.clone(), state.package.dir.clone())
    };
    host.swap_profile_extension(
        target.profile.clone(),
        id,
        Some(package_dir.clone()),
        target.current_dir.clone(),
        target.disabled,
        target.disabled,
        move |host, result| {
            if let Err(error) = result {
                let mut state_mut = state.borrow_mut();
                state_mut.keep_new |= candidate_may_be_loaded(&error, &package_dir);
                let message = state_mut.failure.get_or_insert_with(String::new);
                if !message.is_empty() {
                    message.push_str("; ");
                }
                message.push_str(&format!("rollback failed for profile {}: {}", target.key, error.message));
            }
            rollback_next(host, state);
        },
    );
}

fn finish_apply_error(host: &mut Host, state: Rc<RefCell<ApplyState>>) {
    let (package, message, keep_new) = {
        let state = state.borrow();
        (
            state.package.clone(),
            state.failure.clone().unwrap_or_else(|| "extension update failed".into()),
            state.keep_new,
        )
    };
    if !keep_new {
        let _ = std::fs::remove_dir_all(&package.dir);
    }
    if let Some(info) = host.ext.list.iter_mut().find(|info| info.id == package.id) {
        info.last_error = Some(message.clone());
        if !keep_new && info.pending_update.as_ref().is_some_and(|pending| pending.dir == package.dir) {
            info.pending_update = None;
        }
    }
    host.ext.save();
    host.emit_extensions();
    let done = state.borrow_mut().done.take();
    if let Some(done) = done {
        done(host, Err(ApplyFailure { message }));
    }
}

fn finish_cycle(host: &mut Host, state: Rc<RefCell<CycleState>>) {
    let (updated, errors) = {
        let state = state.borrow();
        (state.updated, state.errors.clone())
    };
    host.ext.update_running = false;
    host.ext.update_count = updated;
    host.ext.update_error = if errors.is_empty() { None } else { Some(errors.join("; ")) };
    host.ext.update_status = if !errors.is_empty() {
        UpdateStatus::Error
    } else if updated > 0 {
        UpdateStatus::Updated
    } else {
        UpdateStatus::UpToDate
    };
    host.emit_extensions();
    host.notify_extension_stores();
    host.schedule_next_extension_update();
}

fn process_cycle(host: &mut Host, state: Rc<RefCell<CycleState>>) {
    let package = state.borrow_mut().packages.pop_front();
    if let Some(package) = package {
        let id = package.id.clone();
        host.apply_package(package, move |host, result| {
            match result {
                Ok(()) => state.borrow_mut().updated += 1,
                Err(error) => state.borrow_mut().errors.push(format!("{id}: {}", error.message)),
            }
            process_cycle(host, state);
        });
    } else {
        finish_cycle(host, state);
    }
}

fn unix_time_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn update_interval_ms() -> Option<u32> {
    cfg!(debug_assertions)
        .then(|| std::env::var("MIRAGE_EXT_UPDATE_MS").ok().and_then(|value| value.parse::<u32>().ok()))
        .flatten()
        .filter(|value| *value > 0)
}

impl Host {
    pub(super) fn notify_extension_stores(&self) {
        let profiles: std::collections::HashSet<String> = self.views.keys().map(|id| self.pw_key_tab(*id)).collect();
        for profile in profiles {
            self.notify_stores_for_profile(&profile);
        }
    }

    pub(crate) fn schedule_extension_updates(&mut self) {
        let delay = update_interval_ms().unwrap_or(60_000);
        self.arm_extension_update_timer(delay);
    }

    fn schedule_next_extension_update(&mut self) {
        let delay = update_interval_ms().unwrap_or(5 * 60 * 60 * 1000);
        self.arm_extension_update_timer(delay);
    }

    fn arm_extension_update_timer(&mut self, delay: u32) {
        if self.ext.auto_update_timer_armed {
            return;
        }
        self.ext.auto_update_timer_armed = true;
        self.after(delay, |host| {
            host.ext.auto_update_timer_armed = false;
            host.check_extension_updates();
        });
    }

    pub(super) fn check_extension_updates(&mut self) {
        if self.ext.update_running {
            return;
        }
        if self.ext.busy {
            self.ext.update_status = UpdateStatus::Error;
            self.ext.update_error = Some("An extension is being installed; the check will retry later".into());
            self.emit_extensions();
            self.schedule_next_extension_update();
            return;
        }
        let registered: Vec<_> = self
            .ext
            .list
            .iter()
            .map(|info| RegisteredExtension {
                id: info.id.clone(),
                version: info.version.clone(),
                pending: info.pending_update.is_some(),
                dir: info.dir.clone(),
            })
            .collect();
        self.ext.update_running = true;
        self.ext.update_status = UpdateStatus::Checking;
        self.ext.update_count = 0;
        self.ext.update_error = None;
        self.emit_extensions();
        self.notify_extension_stores();
        if registered.is_empty() {
            self.finish_update_check(Ok(Vec::new()));
            return;
        }
        let override_url = update_url_override();
        std::thread::spawn(move || {
            let result = run_update_check(registered, override_url);
            post(move |host| host.finish_update_check(result));
        });
    }

    fn finish_update_check(&mut self, result: Result<Vec<UpdateOutcome>, String>) {
        self.ext.last_update_check = Some(unix_time_ms());
        self.ext.save_meta();
        let outcomes = match result {
            Ok(outcomes) => outcomes,
            Err(error) => {
                self.ext.update_running = false;
                self.ext.update_status = UpdateStatus::Error;
                self.ext.update_error = Some(error);
                self.emit_extensions();
                self.notify_extension_stores();
                self.schedule_next_extension_update();
                return;
            }
        };
        let cycle = Rc::new(RefCell::new(CycleState { packages: VecDeque::new(), updated: 0, errors: Vec::new() }));
        for outcome in outcomes {
            match outcome {
                UpdateOutcome::NoUpdate(id) => {
                    let changed = self
                        .ext
                        .list
                        .iter_mut()
                        .find(|info| info.id == id)
                        .is_some_and(|info| info.last_error.take().is_some());
                    if changed {
                        self.ext.save();
                    }
                }
                UpdateOutcome::Error(id, error) => {
                    if let Some(info) = self.ext.list.iter_mut().find(|info| info.id == id) {
                        info.last_error = Some(error.clone());
                    }
                    self.ext.save();
                    cycle.borrow_mut().errors.push(format!("{id}: {error}"));
                }
                UpdateOutcome::Candidate(package) if !package.new_permissions.is_empty() => {
                    let mut changed = false;
                    if let Some(info) = self.ext.list.iter_mut().find(|info| info.id == package.id) {
                        if info.pending_update.is_some() {
                            let _ = std::fs::remove_dir_all(&package.dir);
                        } else {
                            info.pending_update = Some(PendingUpdate {
                                version: package.version,
                                dir: package.dir,
                                new_permissions: package.new_permissions,
                            });
                            info.last_error = None;
                            changed = true;
                        }
                    } else {
                        let _ = std::fs::remove_dir_all(package.dir);
                    }
                    if changed {
                        self.ext.save();
                    }
                }
                UpdateOutcome::Candidate(package) => cycle.borrow_mut().packages.push_back(package),
            }
        }
        self.emit_extensions();
        process_cycle(self, cycle);
    }

    pub(super) fn approve_extension_update(&mut self, id: &str) {
        if self.ext.busy || self.ext.update_running {
            return;
        }
        let Some(pending) = self.ext.get(id).and_then(|info| info.pending_update.clone()) else {
            return;
        };
        let package = match package_from_pending(id, pending) {
            Ok(package) => package,
            Err(error) => {
                if let Some(info) = self.ext.list.iter_mut().find(|info| info.id == id) {
                    info.last_error = Some(error.clone());
                }
                self.ext.update_status = UpdateStatus::Error;
                self.ext.update_error = Some(error);
                self.ext.save();
                self.emit_extensions();
                return;
            }
        };
        self.ext.update_running = true;
        self.ext.update_status = UpdateStatus::Checking;
        self.ext.update_count = 0;
        self.ext.update_error = None;
        self.emit_extensions();
        self.apply_package(package, move |host, result| {
            host.ext.update_running = false;
            match result {
                Ok(()) => {
                    host.ext.update_status = UpdateStatus::Updated;
                    host.ext.update_count = 1;
                    host.ext.update_error = None;
                }
                Err(error) => {
                    host.ext.update_status = UpdateStatus::Error;
                    host.ext.update_error = Some(error.message);
                }
            }
            host.emit_extensions();
            host.notify_extension_stores();
            host.schedule_next_extension_update();
        });
    }

    pub(super) fn dismiss_extension_update(&mut self, id: &str) {
        if self.ext.busy || self.ext.update_running {
            return;
        }
        let pending = self.ext.get(id).and_then(|info| info.pending_update.clone());
        if let Some(pending) = pending {
            if let Some(info) = self.ext.list.iter_mut().find(|info| info.id == id) {
                info.pending_update = None;
                info.last_error = None;
            }
            self.ext.save();
            self.emit_extensions();
            if pending.dir == root_dir().join(id).join(&pending.version) {
                let _ = std::fs::remove_dir_all(pending.dir);
            }
        }
    }

    fn apply_package(&mut self, package: UpdatePackage, done: impl FnOnce(&mut Host, Result<(), ApplyFailure>) + 'static) {
        let Some(old) = self.ext.get(&package.id).cloned() else {
            let _ = std::fs::remove_dir_all(&package.dir);
            done(self, Err(ApplyFailure { message: "extension was removed during update".into() }));
            return;
        };
        if !version_newer(&package.version, &old.version) {
            let _ = std::fs::remove_dir_all(&package.dir);
            let message = "update is no longer newer than the installed version".to_string();
            if let Some(info) = self.ext.list.iter_mut().find(|info| info.id == package.id) {
                info.last_error = Some(message.clone());
                if info.pending_update.as_ref().is_some_and(|pending| pending.dir == package.dir) {
                    info.pending_update = None;
                }
            }
            self.ext.save();
            self.emit_extensions();
            done(self, Err(ApplyFailure { message }));
            return;
        }

        let mut targets = VecDeque::new();
        let mut stale_profiles = Vec::new();
        let mut stale_profile_dirs = HashMap::new();
        let mut seen = std::collections::HashSet::new();
        for key in &old.profiles {
            if !seen.insert(key.clone()) {
                continue;
            }
            let current_dir = old.stale_profile_dirs.get(key).cloned().unwrap_or_else(|| old.dir.clone());
            if key.starts_with("agent-") {
                stale_profiles.push(key.clone());
                stale_profile_dirs.insert(key.clone(), current_dir);
                continue;
            }
            if let Some(profile) = self.profile_for_key(key) {
                targets.push_back(ApplyTarget {
                    key: key.clone(),
                    profile,
                    current_dir,
                    disabled: !old.is_enabled_in(key),
                });
            } else {
                stale_profiles.push(key.clone());
                stale_profile_dirs.insert(key.clone(), current_dir);
            }
        }
        self.close_extension_popups(&package.id);
        let state = Rc::new(RefCell::new(ApplyState {
            package,
            old,
            remaining: targets,
            completed: Vec::new(),
            stale_profiles,
            stale_profile_dirs,
            failure: None,
            keep_new: false,
            done: Some(Box::new(done)),
        }));
        apply_next(self, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_chrome_versions() {
        assert!(version_newer("1.10", "1.2"));
        assert!(!version_newer("1.2", "1.10"));
        assert!(!version_newer("1.0", "1.0.0"));
        assert!(version_newer("2", "1.9.9.9"));
        assert!(!version_newer("garbage", "1.0"));
        assert!(!version_newer("2.0", "1.garbage"));
        assert!(!version_newer("1.0.0.0.1", "1.0"));
    }

    #[test]
    fn batches_registered_extensions_into_one_update_request() {
        let extensions = [
            RegisteredExtension { id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(), version: "1.2".into(), pending: false, dir: PathBuf::from("a") },
            RegisteredExtension { id: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(), version: "2.0.1".into(), pending: false, dir: PathBuf::from("b") },
        ];
        assert_eq!(
            update_check_url("https://updates.test/service", &extensions).unwrap(),
            format!(
                "https://updates.test/service?response=updatecheck&prodversion={}&acceptformat=crx3&x=id%3Daaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa%26v%3D1.2%26uc&x=id%3Dbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb%26v%3D2.0.1%26uc",
                super::super::PROD_VERSION
            ),
        );
    }

    #[test]
    fn parses_gupdate_statuses_multiple_apps_and_escaped_codebase() {
        let xml = r#"<response>
          <app appid="a" status="ok"><updatecheck status="ok" version="1.2" codebase="https://updates.test/a.crx?x=1&amp;y=2"/></app>
          <app appid="b" status="ok"><updatecheck status="noupdate"/></app>
          <app appid="c" status="error"><updatecheck status="error"/></app>
          <app appid="d" status="ok"><updatecheck status="ok" version="2.0"/></app>
        </response>"#;
        let apps = parse_gupdate(xml).unwrap();
        assert_eq!(apps.len(), 4);
        assert_eq!(apps[0].id, "a");
        assert_eq!(apps[0].status, "ok");
        assert_eq!(apps[0].update_status.as_deref(), Some("ok"));
        assert_eq!(apps[0].codebase.as_deref(), Some("https://updates.test/a.crx?x=1&y=2"));
        assert_eq!(apps[1].update_status.as_deref(), Some("noupdate"));
        assert_eq!(apps[2].status, "error");
        assert_eq!(apps[3].version.as_deref(), Some("2.0"));
        assert_eq!(apps[3].codebase, None);
    }

    #[test]
    fn rejects_xml_without_app_entries() {
        assert!(parse_gupdate("<response/>").is_err());
    }

    #[test]
    fn detects_permission_growth_and_ignores_subsets() {
        let old = json!({ "permissions": ["storage"], "host_permissions": ["https://example.test/*"] });
        let subset = json!({ "permissions": ["storage"] });
        let added_host = json!({ "permissions": ["storage"], "host_permissions": ["https://example.test/*", "https://new.test/*"] });
        assert!(permission_growth(&old, &subset).is_empty());
        assert_eq!(permission_growth(&old, &added_host), vec!["Read and change your data on new.test"]);
    }
}
