//! Chrome extensions: install from the Chrome Web Store, manage, and host action popups.
//!
//! WebView2 can load unpacked MV3/MV2 extensions into a profile but has no store integration
//! and no toolbar. Mirage adds both: an "Add to Mirage" button on Web Store pages downloads the
//! signed CRX from Google, verifies it, unpacks it with its store key (keeping the real id), and
//! loads it; the sidebar's extensions menu opens action popups as composited views.

pub mod crx;
pub mod popup;
pub(crate) mod update;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler, ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler};
use windows::core::{Interface, HSTRING, PWSTR};

use crate::host::{defer, post, Host};
use crate::state::{Action, TabId, WindowId};
use crx::Source;

/// Chromium version advertised to the update service (any recent version works).
const PROD_VERSION: &str = "157.0.0.0";

pub const STORE_SCRIPT: &str = include_str!("store.js");

pub fn store_origin(source: &str) -> bool {
    url::Url::parse(source).is_ok_and(|u| u.scheme() == "https" && u.host_str() == Some("chromewebstore.google.com") && u.port().is_none())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Toolbar {
    pub panel: Option<String>,
    pub action: bool,
}

impl Toolbar {
    fn parse(m: &Value) -> Self {
        let panel = m["side_panel"]["default_path"].as_str()
            .filter(|path| !path.trim().is_empty() && !path.contains([':', '\\']) && !path.starts_with("//"))
            .map(str::to_owned);
        Self { panel, action: ["action", "browser_action", "page_action"].iter().any(|key| m[*key].is_object()) }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
    pub icon: Option<String>,
    pub popup: Option<String>,
    pub options: Option<String>,
    #[serde(default)]
    toolbar: Option<Toolbar>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Profile keys this extension is installed into ("" = Personal).
    #[serde(default = "personal_only")]
    pub profiles: Vec<String>,
    /// Profile keys where this extension is currently disabled.
    #[serde(default)]
    pub disabled_profiles: Vec<String>,
    #[serde(default)]
    pub pending_update: Option<PendingUpdate>,
    #[serde(default)]
    pub stale_profiles: Vec<String>,
    #[serde(default)]
    pub stale_profile_dirs: std::collections::HashMap<String, PathBuf>,
    #[serde(skip)]
    pub updated_version: Option<String>,
    #[serde(skip)]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingUpdate {
    pub version: String,
    pub dir: PathBuf,
    pub new_permissions: Vec<String>,
}

impl ExtInfo {
    pub fn has_profile(&self, profile: &str) -> bool {
        self.profiles.iter().any(|p| p == profile)
    }

    pub fn is_enabled_in(&self, profile: &str) -> bool {
        self.enabled && !self.disabled_profiles.iter().any(|p| p == profile)
    }

    pub fn set_enabled_in(&mut self, profile: &str, on: bool) {
        if on {
            self.enabled = true;
            self.disabled_profiles.retain(|p| p != profile);
        } else if !self.disabled_profiles.iter().any(|p| p == profile) {
            self.disabled_profiles.push(profile.to_string());
        }
    }
}

fn yes() -> bool {
    true
}

fn personal_only() -> Vec<String> {
    vec![String::new()]
}

struct Pending {
    id: String,
    tab: TabId,
    crx: crx::Crx,
    info: ExtInfo,
}

#[derive(Default)]
pub struct Extensions {
    pub list: Vec<ExtInfo>,
    pending: Option<Pending>,
    busy: bool,
    pub(crate) update_running: bool,
    update_status: update::UpdateStatus,
    pub(crate) update_count: usize,
    pub(crate) update_error: Option<String>,
    pub(crate) last_update_check: Option<u64>,
    auto_update_timer_armed: bool,
    /// Profile keys whose registered extensions were verified this session.
    pub checked: std::collections::HashSet<String>,
}

fn registry_path() -> PathBuf {
    crate::session::data_dir().join("extensions.json")
}

fn metadata_path() -> PathBuf {
    crate::session::data_dir().join("extensions-meta.json")
}

fn root_dir() -> PathBuf {
    crate::session::data_dir().join("Extensions")
}

impl Extensions {
    pub fn load() -> Self {
        let mut list: Vec<ExtInfo> = std::fs::read(registry_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for e in &mut list {
            if e.toolbar.is_none() {
                e.toolbar = crx::manifest_from_dir(&e.dir).ok().map(|m| Toolbar::parse(&m));
            }
        }
        let last_update_check = std::fs::read(metadata_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|meta| meta["lastUpdateCheck"].as_u64());
        Self { list, last_update_check, ..Default::default() }
    }

    pub fn save(&self) {
        let path = registry_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&self.list).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }

    /// Metadata for the extensions installed into one profile ("" = Personal).
    pub fn list_for(&self, profile: &str) -> Value {
        json!(self
            .list
            .iter()
            .filter(|e| e.has_profile(profile))
            .map(|e| json!({
                "id": e.id,
                "name": e.name,
                "version": e.version,
                "icon": e.icon,
                "enabled": e.is_enabled_in(profile),
                "popup": e.popup.is_some(),
                "panel": e.toolbar.as_ref().is_some_and(|t| t.panel.is_some()),
                "action": e.toolbar.as_ref().is_some_and(|t| t.action),
                "options": e.options.is_some(),
                "pendingUpdate": e.pending_update.as_ref().map(|pending| json!({
                    "version": pending.version,
                    "newPermissions": pending.new_permissions,
                })),
                "updatedVersion": e.updated_version,
                "lastError": e.last_error,
            }))
            .collect::<Vec<_>>())
    }

    pub fn save_meta(&self) {
        let path = metadata_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        let data = json!({ "lastUpdateCheck": self.last_update_check });
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&data).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }

    pub(crate) fn update_status_name(&self) -> &'static str {
        self.update_status.as_str()
    }

    /// Extension ids installed into one profile ("" = Personal).
    pub fn installed_ids_for(&self, profile: &str) -> Vec<&str> {
        self.list.iter().filter(|e| e.has_profile(profile)).map(|e| e.id.as_str()).collect()
    }

    pub fn is_installed_in(&self, id: &str, profile: &str) -> bool {
        self.get(id).is_some_and(|e| e.has_profile(profile))
    }

    pub fn get(&self, id: &str) -> Option<&ExtInfo> {
        self.list.iter().find(|e| e.id == id)
    }
}

fn crx_url(id: &str) -> String {
    format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion={PROD_VERSION}&acceptformat=crx3&x=id%3D{id}%26installsource%3Dondemand%26uc"
    )
}

/// Downloads and inspects a store package (worker thread).
fn prepare(id: &str) -> Result<(crx::Crx, ExtInfo), String> {
    let bytes = crate::net::get(&crx_url(id), 64 * 1024 * 1024, 60_000)?;
    let crx = crx::parse(&bytes)?;
    if crx.id != id {
        return Err("package id mismatch".into());
    }
    let m = crx::manifest(&crx.zip)?;
    let name = crx::localize(Source::Zip(&crx.zip), &m, m["name"].as_str().unwrap_or(id));
    let version = m["version"].as_str().unwrap_or("0").to_string();
    let icon = crx::icon_path(&m).and_then(|p| crx::icon_data_url(Source::Zip(&crx.zip), &p));
    let action = if m["action"].is_null() { &m["browser_action"] } else { &m["action"] };
    let popup = action["default_popup"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let options = m["options_ui"]["page"].as_str().or(m["options_page"].as_str()).map(str::to_owned);
    let dir = root_dir().join(id).join(&version);
    Ok((
        crx,
        ExtInfo {
            id: id.to_string(),
            name,
            version,
            dir,
            icon,
            popup,
            options,
            toolbar: Some(Toolbar::parse(&m)),
            enabled: true,
            profiles: vec![String::new()],
            disabled_profiles: Vec::new(),
            pending_update: None,
            stale_profiles: Vec::new(),
            stale_profile_dirs: std::collections::HashMap::new(),
            updated_version: None,
            last_error: None,
        },
    ))
}

fn permissions(manifest: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in ["permissions", "host_permissions"] {
        for p in manifest[key].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if let Some(label) = permission_label(p) {
                if !out.iter().any(|item| item == &label) {
                    out.push(label);
                }
            }
        }
    }
    out
}

fn permission_label(permission: &str) -> Option<String> {
    let label = match permission {
        "<all_urls>" | "*://*/*" | "http://*/*" | "https://*/*" => return Some("Read and change all your data on all websites".into()),
        host if host.contains("://") => {
            let authority = host.split_once("://").map(|(_, rest)| rest.split('/').next().unwrap_or(rest)).unwrap_or(host);
            return Some(format!("Read and change your data on {authority}"));
        }
        "tabs" => "Read your browsing history",
        "history" => "Read and change your browsing history",
        "cookies" => "Read and change cookies",
        "clipboardRead" => "Read data you copy and paste",
        "clipboardWrite" => "Modify data you copy and paste",
        "downloads" => "Manage your downloads",
        "nativeMessaging" => "Communicate with cooperating native applications",
        "privacy" => "Change your privacy-related settings",
        "management" => "Manage your apps, extensions, and themes",
        "webRequest" | "declarativeNetRequest" | "declarativeNetRequestWithHostAccess" => "Block content on any page",
        "proxy" => "Control proxy settings",
        "debugger" => "Access the page debugger backend",
        _ => return None,
    };
    Some(label.into())
}

pub(super) fn unreferenced_stale_dirs(info: &ExtInfo, candidates: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let retained: std::collections::HashSet<PathBuf> = info.stale_profile_dirs.values().cloned().collect();
    let mut remove = Vec::new();
    for dir in candidates {
        if dir != info.dir && !retained.contains(&dir) && !remove.contains(&dir) {
            remove.push(dir);
        }
    }
    remove
}

/// "Turn off" when the extension isn't loaded right now: just record the choice.
fn toggle_locally(id: String, key: String) -> impl FnOnce(&mut Host) + 'static {
    move |h| {
        h.close_extension_popups(&id);
        if let Some(e) = h.ext.list.iter_mut().find(|e| e.id == id) {
            let on = !e.is_enabled_in(&key);
            e.set_enabled_in(&key, on);
        }
        h.ext.save();
        h.emit_extensions();
    }
}

fn profile_of(core: &ICoreWebView2) -> Option<ICoreWebView2Profile7> {
    unsafe { core.cast::<ICoreWebView2_13>().ok()?.Profile().ok()?.cast().ok() }
}

type FindResult = Result<Option<(String, ICoreWebView2BrowserExtension)>, String>;
type FindCallback = Box<dyn FnOnce(&mut Host, FindResult) + 'static>;
type AddCallback = Box<dyn FnOnce(&mut Host, Result<String, String>) + 'static>;
type SwapCallback = Box<dyn FnOnce(&mut Host, Result<String, SwapError>) + 'static>;

pub(super) struct SwapError {
    pub(super) message: String,
    pub(super) kept_dir: Option<PathBuf>,
    pub(super) uncertain: bool,
}

fn finish_find(callback: std::rc::Rc<std::cell::RefCell<Option<FindCallback>>>, result: FindResult) {
    if let Some(done) = callback.borrow_mut().take() {
        defer(move |h| done(h, result));
    }
}

fn finish_add(callback: std::rc::Rc<std::cell::RefCell<Option<AddCallback>>>, result: Result<String, String>) {
    if let Some(done) = callback.borrow_mut().take() {
        defer(move |h| done(h, result));
    }
}

fn finish_swap(callback: std::rc::Rc<std::cell::RefCell<Option<SwapCallback>>>, h: &mut Host, result: Result<String, SwapError>) {
    if let Some(done) = callback.borrow_mut().take() {
        done(h, result);
    }
}

impl Host {
    /// The WebView2 profile object for a profile key, resolved through a live
    /// webview that belongs to it. None when no webview of that profile exists.
    fn profile_for_key(&self, key: &str) -> Option<ICoreWebView2Profile7> {
        self.views
            .iter()
            .find_map(|(tab, v)| {
                let t = self.state.tab(*tab)?;
                (self.state.tab_profile(t).unwrap_or_default() == key).then(|| &v.core)
            })
            .and_then(profile_of)
    }

    pub fn on_store_message(&mut self, tab: TabId, json: &str) {
        if !self.live_store(tab) { return; }
        let Ok(msg) = serde_json::from_str::<Value>(json) else { return };
        match msg["mirage"].as_str() {
            Some("hello") => self.notify_store(tab),
            Some("install") => {
                let Some(id) = msg["id"].as_str().filter(|id| crx::valid_id(id)).map(str::to_owned) else { return };
                self.start_install(tab, id);
            }
            _ => {}
        }
    }

    fn live_store(&self, tab: TabId) -> bool {
        let Some(t) = self.state.tab(tab) else { return false };
        if self.state.space(t.space).is_some_and(|s| s.is_private()) { return false; }
        self.views.get(&tab).is_some_and(|v| unsafe {
            let mut p = PWSTR::null();
            v.core.Source(&mut p).is_ok() && store_origin(&webview2_com::take_pwstr(p))
        })
    }

    fn notify_store(&self, tab: TabId) {
        if !self.live_store(tab) { return; }
        if let Some(v) = self.views.get(&tab) {
            let key = self.pw_key_tab(tab);
            let ids = self.ext.installed_ids_for(&key);
            let msg = json!({ "installed": ids, "busy": self.ext.busy || self.ext.update_running }).to_string();
            unsafe {
                let _ = v.core.PostWebMessageAsJson(&HSTRING::from(msg));
            }
        }
    }

    fn notify_stores_for_profile(&self, key: &str) {
        let tabs: Vec<TabId> = self
            .views
            .keys()
            .copied()
            .filter(|&id| {
                self.pw_key_tab(id) == key
                    && self
                        .state
                        .tab(id)
                        .and_then(|t| url::Url::parse(&t.url).ok())
                        .is_some_and(|u| u.host_str() == Some("chromewebstore.google.com"))
            })
            .collect();
        for tab in tabs {
            self.notify_store(tab);
        }
    }

    fn start_install(&mut self, tab: TabId, id: String) {
        if self.ext.busy || self.ext.update_running {
            self.notify_store(tab);
            return;
        }
        self.ext.busy = true;
        self.notify_extension_stores();
        self.send_for_tab(tab, json!({ "kind": "install", "phase": "loading", "id": id }));
        std::thread::spawn(move || {
            let result = prepare(&id);
            post(move |h| h.install_prepared(tab, id, result));
        });
    }

    fn install_prepared(&mut self, tab: TabId, id: String, result: Result<(crx::Crx, ExtInfo), String>) {
        match result {
            Ok((crx, info)) => {
                let perms = crx::manifest(&crx.zip).map(|manifest| permissions(&manifest)).unwrap_or_default();
                let key = self.pw_key_tab(tab);
                self.send_for_tab(tab, json!({ "kind": "install", "phase": "confirm", "id": id, "name": info.name, "icon": info.icon, "permissions": perms,
                    "update": self.ext.is_installed_in(&id, &key) }));
                self.ext.pending = Some(Pending { id, tab, crx, info });
            }
            Err(e) => self.install_failed(tab, &e),
        }
    }

    fn install_failed(&mut self, tab: TabId, error: &str) {
        eprintln!("[mirage] extension install failed: {error}");
        self.ext.busy = false;
        self.ext.pending = None;
        self.send_for_tab(tab, json!({ "kind": "install", "phase": "error", "error": error }));
        self.notify_extension_stores();
    }

    fn can_launch(&self, w: WindowId, id: &str) -> bool {
        let Some(space) = self.state.space(self.state.space_of(w)) else { return false };
        let key = space.profile.as_deref().unwrap_or_default();
        !space.is_private() && crx::valid_id(id) && self.ext.get(id).is_some_and(|e| {
            e.has_profile(key) && e.is_enabled_in(key) && !e.stale_profiles.iter().any(|p| p == key)
        })
    }

    fn trigger_action(&mut self, w: WindowId, id: String) {
        use crate::agent::cdp::{fetch_target_id, wv2_send};
        let Some(tab) = self.visible_tab(w) else {
            self.send_to(w, json!({"kind":"toast","text":"Open a web page to use this extension."}));
            return;
        };
        let Some(url) = self.state.tab(tab).map(|t| t.url.clone()) else { return };
        let action = id.clone();
        let failed = move |h: &Host| {
            if h.visible_tab(w) == Some(tab) && h.can_launch(w, &action) {
                h.send_to(w, json!({"kind":"actionUnavailable", "tab":tab, "id":action}));
            }
        };
        fetch_target_id(self, tab, move |h, target| {
            if h.visible_tab(w) != Some(tab) || !h.state.tab(tab).is_some_and(|t| t.url == url)
                || !h.can_launch(w, &id) || h.ext.update_running {
                return;
            }
            let Some(target) = target else { return failed(h) };
            let params = json!({"id":id,"targetId":target}).to_string();
            wv2_send(h, tab, None, "Extensions.triggerAction", &params, move |result| {
                if !result.ok().and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .is_some_and(|v| v.is_object() && v.get("error").is_none()) {
                    defer(move |h| failed(h));
                }
            });
        });
    }

    pub fn on_extension_message(&mut self, w: WindowId, msg: &Value) {
        if self.ext.update_running && msg["op"] != "close" {
            self.send_to(w, json!({"kind":"toast","text":"Extensions are updating. Try again shortly."}));
            return;
        }
        let id = msg["id"].as_str().unwrap_or_default().to_string();
        if matches!(msg["op"].as_str(), Some("open" | "options")) && !self.can_launch(w, &id) {
            self.send_to(w, json!({"kind":"toast","text":"This extension is unavailable in this profile."}));
            return;
        }
        match msg["op"].as_str() {
            Some("checkUpdates") => self.check_extension_updates(),
            Some("approveUpdate") => self.approve_extension_update(&id),
            Some("dismissUpdate") => self.dismiss_extension_update(&id),
            Some("confirm") => {
                let Some(p) = self.ext.pending.take() else { return };
                if !msg["ok"].as_bool().unwrap_or(false) || p.id != id {
                    self.ext.busy = false;
                    self.send_for_tab(p.tab, json!({ "kind": "install", "phase": "cancelled" }));
                    self.notify_extension_stores();
                    return;
                }
                self.send_for_tab(p.tab, json!({ "kind": "install", "phase": "installing", "id": id }));
                std::thread::spawn(move || {
                    // Already on disk for another profile at the same version: reuse the files.
                    let reuse = p.info.dir.join("manifest.json").is_file();
                    let res = if reuse {
                        Ok(())
                    } else {
                        let _ = std::fs::remove_dir_all(&p.info.dir);
                        crx::unpack(&p.crx, &p.info.dir)
                    };
                    post(move |h| match res {
                        Ok(()) => h.load_extension(p.tab, p.info),
                        Err(e) => h.install_failed(p.tab, &e),
                    });
                });
            }
            Some("open") => {
                let Some(e) = self.ext.get(&id) else { return };
                if e.popup.is_none() && e.toolbar.as_ref().is_some_and(|t| t.action && t.panel.is_none()) {
                    return self.trigger_action(w, id);
                }
                let (x, y) = (msg["x"].as_f64().unwrap_or(0.0), msg["y"].as_f64().unwrap_or(0.0));
                self.open_popup(w, &id, x, y);
            }
            Some("close") => self.close_popup(w),
            Some("options") => {
                if let Some(page) = self.ext.get(&id).and_then(|e| e.options.clone()) {
                    self.dispatch(Action::NewTab { url: Some(format!("chrome-extension://{id}/{}", page.trim_start_matches('/'))) });
                }
            }
            Some("toggle") => {
                let key = self.pw_key_current();
                let key_cb = key.clone();
                self.with_extension(&id, toggle_locally(id.clone(), key), move |h, ext| {
                    let on = !h.ext.get(&ext.0).is_some_and(|e| e.is_enabled_in(&key_cb));
                    let ext_id = ext.0.clone();
                    let key_done = key_cb.clone();
                    unsafe {
                        let _ = ext.1.Enable(
                            on,
                            &BrowserExtensionEnableCompletedHandler::create(Box::new(move |hr| {
                                if hr.is_ok() {
                                    defer(move |h| {
                                        if !on {
                                            h.close_extension_popups(&ext_id);
                                        }
                                        if let Some(e) = h.ext.list.iter_mut().find(|e| e.id == ext_id) {
                                            e.set_enabled_in(&key_done, on);
                                        }
                                        h.ext.save();
                                        h.emit_extensions();
                                    });
                                }
                                Ok(())
                            })),
                        );
                    }
                });
            }
            Some("remove") => self.with_extension(&id, {
                let id = id.clone();
                move |h| h.forget_extension(&id)
            }, |_, ext| {
                let ext_id = ext.0.clone();
                unsafe {
                    let _ = ext.1.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(move |_| {
                        defer(move |h| h.forget_extension(&ext_id));
                        Ok(())
                    })));
                }
            }),
            _ => {}
        }
    }

    pub(super) fn close_extension_popups(&mut self, id: &str) {
        let popups: Vec<_> = self
            .wins
            .iter()
            .filter_map(|(w, win)| (win.popup.as_ref().is_some_and(|p| p.ext == id)
                || win.popup_pending.as_ref().is_some_and(|p| p.1 == id)).then_some(*w))
            .collect();
        for w in popups {
            self.close_popup(w);
        }
    }

    fn forget_extension(&mut self, id: &str) {
        self.close_extension_popups(id);
        let key = self.pw_key_current();
        let stale_dirs = self.ext.get(id).map(|info| info.stale_profile_dirs.values().cloned().collect::<Vec<_>>()).unwrap_or_default();
        if let Some(e) = self.ext.list.iter_mut().find(|e| e.id == id) {
            e.profiles.retain(|p| *p != key);
            e.disabled_profiles.retain(|p| *p != key);
            e.stale_profiles.retain(|p| *p != key);
            e.stale_profile_dirs.remove(&key);
        }
        let orphaned = self.ext.get(id).is_some_and(|e| e.profiles.is_empty());
        if orphaned {
            if let Some(i) = self.ext.list.iter().position(|e| e.id == id) {
                let e = self.ext.list.remove(i);
                let _ = std::fs::remove_dir_all(e.dir.parent().unwrap_or(&e.dir));
            }
        } else if let Some(info) = self.ext.get(id) {
            for dir in unreferenced_stale_dirs(info, stale_dirs) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        self.ext.save();
        self.emit_extensions();
        self.notify_stores_for_profile(&key);
    }

    /// Finds a loaded extension in the current Space's profile and runs `f` with it, or `missing`
    /// when it isn't loaded (or no webview of that profile exists yet).
    fn with_extension(
        &mut self,
        id: &str,
        missing: impl FnOnce(&mut Host) + 'static,
        f: impl FnOnce(&mut Host, (String, ICoreWebView2BrowserExtension)) + 'static,
    ) {
        let key = self.pw_key_current();
        let Some(profile) = self.profile_for_key(&key) else {
            missing(self);
            return;
        };
        self.with_extension_in_profile(profile, id, missing, f);
    }

    fn with_extension_in_profile(
        &mut self,
        profile: ICoreWebView2Profile7,
        id: &str,
        missing: impl FnOnce(&mut Host) + 'static,
        f: impl FnOnce(&mut Host, (String, ICoreWebView2BrowserExtension)) + 'static,
    ) {
        let id = id.to_string();
        let mut f = Some(f);
        let mut missing = Some(missing);
        unsafe {
            let _ = profile.GetBrowserExtensions(&ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
                hr?;
                let Some(list) = list else { return Ok(()) };
                let mut count = 0u32;
                list.Count(&mut count)?;
                for i in 0..count {
                    let ext = list.GetValueAtIndex(i)?;
                    let mut p = PWSTR::null();
                    ext.Id(&mut p)?;
                    if webview2_com::take_pwstr(p) == id {
                        if let Some(f) = f.take() {
                            let id = id.clone();
                            defer(move |h| f(h, (id, ext)));
                        }
                        return Ok(());
                    }
                }
                if let Some(missing) = missing.take() {
                    defer(missing);
                }
                Ok(())
            })));
        }
    }

    fn find_extension_in_profile(&mut self, profile: ICoreWebView2Profile7, id: &str, done: impl FnOnce(&mut Host, FindResult) + 'static) {
        let callback = std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(done) as FindCallback)));
        let callback_async = callback.clone();
        let id = id.to_string();
        let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
            let result: FindResult = (|| unsafe {
                hr.map_err(|e| e.to_string())?;
                let Some(list) = list else { return Ok(None) };
                let mut count = 0;
                list.Count(&mut count).map_err(|e| e.to_string())?;
                for i in 0..count {
                    let ext = list.GetValueAtIndex(i).map_err(|e| e.to_string())?;
                    let mut p = PWSTR::null();
                    ext.Id(&mut p).map_err(|e| e.to_string())?;
                    let loaded_id = webview2_com::take_pwstr(p);
                    if loaded_id == id {
                        return Ok(Some((loaded_id, ext)));
                    }
                }
                Ok(None)
            })();
            if let Some(done) = callback_async.borrow_mut().take() {
                defer(move |h| done(h, result));
            }
            Ok(())
        }));
        if let Err(e) = unsafe { profile.GetBrowserExtensions(&handler) } {
            finish_find(callback, Err(e.to_string()));
        }
    }

    fn add_extension_to_profile(
        &mut self,
        profile: ICoreWebView2Profile7,
        id: String,
        dir: PathBuf,
        disabled: bool,
        done: impl FnOnce(&mut Host, Result<String, String>) + 'static,
    ) {
        let callback = std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(done) as AddCallback)));
        let callback_async = callback.clone();
        let expected_id = id;
        let path = HSTRING::from(dir.as_os_str());
        let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, extension| {
            let result = match hr {
                Ok(()) => extension.ok_or_else(|| "WebView2 did not return the extension".to_string()),
                Err(e) => Err(format!("WebView2 refused the extension: {e}")),
            };
            let extension = match result {
                Ok(extension) => extension,
                Err(error) => {
                    finish_add(callback_async, Err(error));
                    return Ok(());
                }
            };
            let mut p = PWSTR::null();
            if let Err(e) = unsafe { extension.Id(&mut p) } {
                finish_add(callback_async, Err(format!("could not read extension id: {e}")));
                return Ok(());
            }
            let loaded_id = webview2_com::take_pwstr(p);
            if loaded_id != expected_id {
                finish_add(callback_async, Err(format!("WebView2 loaded {loaded_id}, expected {expected_id}")));
                return Ok(());
            }
            if !disabled {
                finish_add(callback_async, Ok(loaded_id));
                return Ok(());
            }
            let callback_enable = callback_async.clone();
            let enable = BrowserExtensionEnableCompletedHandler::create(Box::new(move |hr| {
                finish_add(callback_enable, hr.map(|_| loaded_id).map_err(|e| format!("could not keep extension disabled: {e}")));
                Ok(())
            }));
            if let Err(e) = unsafe { extension.Enable(false, &enable) } {
                finish_add(callback_async, Err(format!("could not keep extension disabled: {e}")));
            }
            Ok(())
        }));
        if let Err(e) = unsafe { profile.AddBrowserExtension(&path, &handler) } {
            finish_add(callback, Err(format!("WebView2 refused the extension: {e}")));
        }
    }

    fn add_swap_target(
        &mut self,
        profile: ICoreWebView2Profile7,
        id: String,
        current_dir: Option<PathBuf>,
        target_dir: PathBuf,
        current_disabled: bool,
        target_disabled: bool,
        done: std::rc::Rc<std::cell::RefCell<Option<SwapCallback>>>,
    ) {
        let profile_restore = profile.clone();
        let id_restore = id.clone();
        let target_restore = target_dir.clone();
        self.add_extension_to_profile(profile, id, target_dir, target_disabled, move |h, result| match result {
            Ok(id) => finish_swap(done, h, Ok(id)),
            Err(error) => {
                let Some(current_dir) = current_dir else {
                    finish_swap(
                        done,
                        h,
                        Err(SwapError { message: error, kept_dir: None, uncertain: false }),
                    );
                    return;
                };
                let done_restore = done.clone();
                let id_find = id_restore.clone();
                h.find_extension_in_profile(profile_restore.clone(), &id_find, move |h, found| match found {
                    Err(find_error) => finish_swap(
                        done_restore,
                        h,
                        Err(SwapError {
                            message: format!("{error}; could not inspect the profile during rollback: {find_error}"),
                            kept_dir: None,
                            uncertain: true,
                        }),
                    ),
                    Ok(Some((_, ext))) => {
                        let profile_after_remove = profile_restore.clone();
                        let id_after_remove = id_restore.clone();
                        let current_after_remove = current_dir.clone();
                        let target_after_remove = target_restore.clone();
                        let done_after_remove = done_restore.clone();
                        let remove_error_prefix = error.clone();
                        let remove = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |hr| {
                            let result = hr.map_err(|e| e.to_string());
                            defer(move |h| match result {
                                Err(remove_error) => finish_swap(
                                    done_after_remove,
                                    h,
                                    Err(SwapError {
                                        message: format!("{error}; could not remove the failed copy during rollback: {remove_error}"),
                                        kept_dir: Some(target_after_remove),
                                        uncertain: true,
                                    }),
                                ),
                                Ok(()) => h.add_extension_to_profile(
                                    profile_after_remove.clone(),
                                    id_after_remove.clone(),
                                    current_after_remove.clone(),
                                    current_disabled,
                                    move |h, restored| match restored {
                                        Ok(_) => finish_swap(
                                            done_after_remove,
                                            h,
                                            Err(SwapError { message: error, kept_dir: Some(current_after_remove), uncertain: false }),
                                        ),
                                        Err(restore_error) => {
                                            let done_retry = done_after_remove.clone();
                                            h.add_extension_to_profile(
                                                profile_after_remove,
                                                id_after_remove,
                                                target_after_remove.clone(),
                                                target_disabled,
                                                move |h, retried| {
                                                    let (kept_dir, uncertain) = if retried.is_ok() {
                                                        (Some(target_after_remove), false)
                                                    } else {
                                                        (None, true)
                                                    };
                                                    finish_swap(
                                                        done_retry,
                                                        h,
                                                        Err(SwapError {
                                                            message: format!("{error}; could not restore the previous copy: {restore_error}"),
                                                            kept_dir,
                                                            uncertain,
                                                        }),
                                                    );
                                                },
                                            );
                                        }
                                    },
                                ),
                            });
                            Ok(())
                        }));
                        if let Err(e) = unsafe { ext.Remove(&remove) } {
                            finish_swap(
                                done_restore,
                                h,
                                Err(SwapError {
                                    message: format!("{remove_error_prefix}; could not remove the failed copy during rollback: {e}"),
                                    kept_dir: Some(target_restore),
                                    uncertain: true,
                                }),
                            );
                        }
                    }
                    Ok(None) => {
                        let done_restore = done_restore.clone();
                        let profile_after_find = profile_restore.clone();
                        let id_after_find = id_restore.clone();
                        h.add_extension_to_profile(
                            profile_after_find,
                            id_after_find,
                            current_dir.clone(),
                            current_disabled,
                            move |h, restored| match restored {
                                Ok(_) => finish_swap(
                                    done_restore,
                                    h,
                                    Err(SwapError { message: error, kept_dir: Some(current_dir), uncertain: false }),
                                ),
                                Err(restore_error) => {
                                    let done_retry = done_restore.clone();
                                    h.add_extension_to_profile(
                                        profile_restore,
                                        id_restore,
                                        target_restore.clone(),
                                        target_disabled,
                                        move |h, retried| {
                                            let (kept_dir, uncertain) = if retried.is_ok() {
                                                (Some(target_restore), false)
                                            } else {
                                                (None, true)
                                            };
                                            finish_swap(
                                                done_retry,
                                                h,
                                                Err(SwapError {
                                                    message: format!("{error}; could not restore the previous copy: {restore_error}"),
                                                    kept_dir,
                                                    uncertain,
                                                }),
                                            );
                                        },
                                    );
                                }
                            },
                        );
                    }
                });
            }
        });
    }

    pub(super) fn swap_profile_extension(
        &mut self,
        profile: ICoreWebView2Profile7,
        id: String,
        current_dir: Option<PathBuf>,
        target_dir: PathBuf,
        current_disabled: bool,
        target_disabled: bool,
        done: impl FnOnce(&mut Host, Result<String, SwapError>) + 'static,
    ) {
        let done = std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(done) as SwapCallback)));
        let done_find = done.clone();
        let profile_add = profile.clone();
        let id_add = id.clone();
        let current_dir_add = current_dir.clone();
        let target_dir_add = target_dir.clone();
        self.find_extension_in_profile(profile, &id, move |h, found| match found {
            Err(error) => finish_swap(
                done_find,
                h,
                Err(SwapError { message: error, kept_dir: current_dir.clone(), uncertain: true }),
            ),
            Ok(Some((_, extension))) => {
                let done_remove = done_find.clone();
                let profile_after = profile_add.clone();
                let id_after = id_add.clone();
                let current_after = current_dir_add.clone();
                let target_after = target_dir_add.clone();
                let remove = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |hr| {
                    let result = hr.map_err(|e| e.to_string());
                    defer(move |h| match result {
                        Err(error) => finish_swap(
                            done_remove,
                            h,
                            Err(SwapError { message: error, kept_dir: current_after, uncertain: false }),
                        ),
                        Ok(()) => h.add_swap_target(
                            profile_after,
                            id_after,
                            current_after,
                            target_after,
                            current_disabled,
                            target_disabled,
                            done_remove,
                        ),
                    });
                    Ok(())
                }));
                if let Err(e) = unsafe { extension.Remove(&remove) } {
                    finish_swap(
                        done_find,
                        h,
                        Err(SwapError { message: e.to_string(), kept_dir: current_dir_add, uncertain: false }),
                    );
                }
            }
            Ok(None) => h.add_swap_target(
                profile_add,
                id_add,
                current_dir_add,
                target_dir_add,
                current_disabled,
                target_disabled,
                done_find,
            ),
        });
    }

    fn load_extension(&mut self, tab: TabId, info: ExtInfo) {
        let key = self.pw_key_tab(tab);
        let Some(profile) = self
            .views
            .get(&tab)
            .map(|v| &v.core)
            .and_then(profile_of)
            .or_else(|| self.profile_for_key(&key))
        else {
            return self.install_failed(tab, "no browser profile available");
        };
        let old = self.ext.get(&info.id).cloned();
        let old_dir = old
            .as_ref()
            .map(|old| old.stale_profile_dirs.get(&key).cloned().unwrap_or_else(|| old.dir.clone()));
        let id = info.id.clone();
        let current_disabled = old.as_ref().is_some_and(|e| !e.is_enabled_in(&key));
        let target_dir = info.dir.clone();
        self.close_extension_popups(&id);
        self.swap_profile_extension(
            profile,
            id,
            old_dir.clone(),
            target_dir.clone(),
            current_disabled,
            false,
            move |h, result| match result {
                Ok(loaded_id) => h.install_done(tab, info, Some(loaded_id)),
                Err(error) => h.install_failed(tab, &error.message),
            },
        );
    }

    fn install_done(&mut self, tab: TabId, mut info: ExtInfo, loaded_id: Option<String>) {
        if loaded_id.as_deref().is_some_and(|l| l != info.id) {
            eprintln!("[mirage] extension loaded with id {loaded_id:?}, expected {}", info.id);
        }
        let key = self.pw_key_tab(tab);
        let old = self.ext.get(&info.id).cloned();
        self.ext.list.retain(|e| e.id != info.id);
        let name = info.name.clone();
        let id = info.id.clone();
        let cleanup_dirs = old
            .as_ref()
            .map(|old| old.stale_profile_dirs.values().cloned().chain([old.dir.clone()]).collect::<Vec<_>>())
            .unwrap_or_default();
        info.profiles = old.as_ref().map(|e| e.profiles.clone()).unwrap_or_default();
        info.disabled_profiles = old.as_ref().map(|e| e.disabled_profiles.clone()).unwrap_or_default();
        info.disabled_profiles.retain(|p| p != &key);
        info.stale_profiles = old.as_ref().map(|e| e.stale_profiles.clone()).unwrap_or_default();
        info.stale_profiles.retain(|profile| profile != &key);
        info.stale_profile_dirs = old.as_ref().map(|e| e.stale_profile_dirs.clone()).unwrap_or_default();
        info.stale_profile_dirs.remove(&key);
        if let Some(old) = &old {
            if old.dir != info.dir {
                for profile in old.profiles.iter().filter(|profile| *profile != &key) {
                    if !info.stale_profiles.iter().any(|stale| stale == profile) {
                        info.stale_profiles.push(profile.clone());
                    }
                    info.stale_profile_dirs.entry(profile.clone()).or_insert_with(|| old.dir.clone());
                }
            }
            if let Some(pending) = &old.pending_update {
                if pending.dir != info.dir {
                    let _ = std::fs::remove_dir_all(&pending.dir);
                }
            }
            if old.version != info.version {
                info.updated_version = Some(info.version.clone());
            }
        }
        if !info.profiles.iter().any(|p| *p == key) {
            info.profiles.push(key.clone());
        }
        if info.profiles.is_empty() {
            info.profiles.push(String::new());
        }
        self.ext.list.push(info);
        self.ext.save();
        if let Some(updated) = self.ext.get(&id) {
            for dir in unreferenced_stale_dirs(updated, cleanup_dirs) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        self.ext.busy = false;
        self.send_for_tab(tab, json!({ "kind": "install", "phase": "done", "name": name }));
        self.emit_extensions();
        self.notify_extension_stores();
    }

    /// WebView2 persists extensions per profile; when a profile's first webview appears,
    /// verify the registered ones are actually loaded and add any that are missing.
    pub fn ensure_profile_extensions(&mut self, tab: TabId) {
        let key = self.pw_key_tab(tab);
        if key.starts_with("agent-") {
            return;
        }
        let has_stale = self.ext.list.iter().any(|e| e.stale_profiles.iter().any(|profile| profile == &key));
        if self.ext.checked.contains(&key) && !has_stale {
            return;
        }
        let registered: Vec<(String, PathBuf, bool, bool, Option<PathBuf>, Vec<PathBuf>)> = self
            .ext
            .list
            .iter()
            .filter(|e| e.has_profile(&key) && e.dir.join("manifest.json").is_file())
            .map(|e| {
                (
                    e.id.clone(),
                    e.dir.clone(),
                    !e.is_enabled_in(&key),
                    e.stale_profiles.iter().any(|profile| profile == &key),
                    e.stale_profile_dirs.get(&key).cloned(),
                    e.stale_profile_dirs.values().cloned().collect(),
                )
            })
            .collect();
        self.ext.checked.insert(key.clone());
        if registered.is_empty() {
            return;
        }
        let Some(profile) = self.views.get(&tab).map(|v| &v.core).and_then(profile_of) else { return };
        for (id, dir, disabled, stale, old_dir, cleanup_dirs) in registered {
            if stale {
                let id_done = id.clone();
                let key_done = key.clone();
                self.close_extension_popups(&id);
                self.swap_profile_extension(profile.clone(), id, old_dir, dir, disabled, disabled, move |h, result| match result {
                    Ok(_) => {
                        let mut candidates = cleanup_dirs;
                        if let Some(old_dir) = h
                            .ext
                            .get(&id_done)
                            .and_then(|info| info.stale_profile_dirs.get(&key_done))
                            .cloned()
                        {
                            candidates.push(old_dir);
                        }
                        if let Some(info) = h.ext.list.iter_mut().find(|info| info.id == id_done) {
                            info.stale_profiles.retain(|profile| profile != &key_done);
                            info.stale_profile_dirs.remove(&key_done);
                            info.last_error = None;
                        }
                        let remove = h.ext.get(&id_done).map(|info| unreferenced_stale_dirs(info, candidates)).unwrap_or_default();
                        h.ext.save();
                        for dir in remove {
                            let _ = std::fs::remove_dir_all(dir);
                        }
                        h.emit_extensions();
                    }
                    Err(error) => {
                        eprintln!("[mirage] updating extension {} in profile {} failed: {}", id_done, key_done, error.message);
                        if let Some(info) = h.ext.list.iter_mut().find(|info| info.id == id_done) {
                            info.last_error = Some(error.message);
                        }
                        h.ext.save();
                        h.emit_extensions();
                    }
                });
            } else {
                let profile_add = profile.clone();
                let id_add = id.clone();
                let dir_add = dir.clone();
                self.find_extension_in_profile(profile.clone(), &id, move |h, found| match found {
                    Ok(Some((_, extension))) if disabled => {
                        let id = id_add.clone();
                        let enabled = BrowserExtensionEnableCompletedHandler::create(Box::new(move |hr| {
                            if let Err(e) = hr {
                                defer(move |h| {
                                    if let Some(info) = h.ext.list.iter_mut().find(|info| info.id == id) {
                                        info.last_error = Some(format!("could not keep extension disabled: {e}"));
                                    }
                                    h.ext.save();
                                    h.emit_extensions();
                                });
                            }
                            Ok(())
                        }));
                        if let Err(e) = unsafe { extension.Enable(false, &enabled) } {
                            eprintln!("[mirage] could not disable extension {}: {e}", id_add);
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => h.add_extension_to_profile(profile_add, id_add, dir_add, disabled, move |_, result| {
                        if let Err(e) = result {
                            eprintln!("[mirage] re-adding extension to profile failed: {e}");
                        }
                    }),
                    Err(e) => eprintln!("[mirage] could not inspect profile extensions: {e}"),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ext(id: &str, profiles: &[&str]) -> ExtInfo {
        ExtInfo {
            id: id.into(),
            name: id.into(),
            version: "1.0".into(),
            dir: PathBuf::from(id),
            icon: None,
            popup: None,
            options: None,
            toolbar: None,
            enabled: true,
            profiles: profiles.iter().map(|s| s.to_string()).collect(),
            disabled_profiles: Vec::new(),
            pending_update: None,
            stale_profiles: Vec::new(),
            stale_profile_dirs: std::collections::HashMap::new(),
            updated_version: None,
            last_error: None,
        }
    }

    #[test]
    fn store_messages_require_exact_https_origin() {
        assert!(store_origin("https://chromewebstore.google.com/detail/abc"));
        for url in ["http://chromewebstore.google.com", "https://chromewebstore.google.com:123", "https://chromewebstore.google.com.example.com"] {
            assert!(!store_origin(url));
        }
    }

    #[test]
    fn toolbar_surfaces_are_distinct_from_options() {
        let marker = Toolbar::parse(&json!({"action":{}, "options_page":"options.html"}));
        assert!(marker.action && marker.panel.is_none());
        let bot = Toolbar::parse(&json!({"action":{}, "side_panel":{"default_path":"sidepanel.html"}}));
        assert_eq!(bot.panel.as_deref(), Some("sidepanel.html"));
        for path in ["", "https://other.test", "//other.test", "\\other"] {
            assert!(Toolbar::parse(&json!({"side_panel":{"default_path":path}})).panel.is_none());
        }
    }

    #[test]
    fn store_installed_ids_are_filtered_per_profile() {
        let mut exts = Extensions::default();
        exts.list.push(ext("ext-personal", &[""]));
        exts.list.push(ext("ext-work", &["user-work-1"]));
        exts.list.push(ext("ext-both", &["", "user-work-1"]));

        assert_eq!(exts.installed_ids_for(""), vec!["ext-personal", "ext-both"]);
        assert_eq!(exts.installed_ids_for("user-work-1"), vec!["ext-work", "ext-both"]);
        assert!(exts.installed_ids_for("user-other-2").is_empty());

        assert!(exts.is_installed_in("ext-personal", ""));
        assert!(!exts.is_installed_in("ext-personal", "user-work-1"));
        assert!(!exts.is_installed_in("ext-work", ""));
        assert!(exts.is_installed_in("ext-both", "user-work-1"));
    }

    #[test]
    fn enable_toggle_is_isolated_per_profile() {
        let mut e = ext("ext-both", &["", "user-work-1"]);
        assert!(e.is_enabled_in(""));
        assert!(e.is_enabled_in("user-work-1"));
        e.set_enabled_in("user-work-1", false);
        assert!(e.is_enabled_in(""));
        assert!(!e.is_enabled_in("user-work-1"));
        e.set_enabled_in("user-work-1", true);
        assert!(e.is_enabled_in("user-work-1"));
    }

    #[test]
    fn old_extension_registry_entries_default_new_update_fields() {
        let e: ExtInfo = serde_json::from_str(
            r#"{"id":"extension","name":"Old","version":"1.0","dir":"Extensions/extension/1.0","icon":null,"popup":null,"options":null}"#,
        )
        .unwrap();
        assert!(e.pending_update.is_none());
        assert!(e.stale_profiles.is_empty());
        assert!(e.stale_profile_dirs.is_empty());
        assert!(e.updated_version.is_none());
        assert!(e.last_error.is_none());
    }
}
