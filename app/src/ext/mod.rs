//! Chrome extensions: install from the Chrome Web Store, manage, and host action popups.
//!
//! WebView2 can load unpacked MV3/MV2 extensions into a profile but has no store integration
//! and no toolbar. Mirage adds both: an "Add to Mirage" button on Web Store pages downloads the
//! signed CRX from Google, verifies it, unpacks it with its store key (keeping the real id), and
//! loads it; the sidebar's extensions menu opens action popups as composited views.

pub mod crx;
pub mod popup;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler, ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler};
use windows::core::{Interface, HSTRING, PWSTR};

use crate::host::{defer, post, Host};
use crate::state::{Action, TabId};
use crx::Source;

/// Chromium version advertised to the update service (any recent version works).
const PROD_VERSION: &str = "157.0.0.0";

pub const STORE_SCRIPT: &str = include_str!("store.js");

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
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Profile keys this extension is installed into ("" = Personal).
    #[serde(default = "personal_only")]
    pub profiles: Vec<String>,
    /// Profile keys where this extension is currently disabled.
    #[serde(default)]
    pub disabled_profiles: Vec<String>,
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
    /// Profile keys whose registered extensions were verified this session.
    pub checked: std::collections::HashSet<String>,
}

fn registry_path() -> PathBuf {
    crate::session::data_dir().join("extensions.json")
}

fn root_dir() -> PathBuf {
    crate::session::data_dir().join("Extensions")
}

impl Extensions {
    pub fn load() -> Self {
        let list = std::fs::read(registry_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { list, ..Default::default() }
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
            .map(|e| json!({ "id": e.id, "name": e.name, "icon": e.icon, "enabled": e.is_enabled_in(profile), "popup": e.popup.is_some(), "options": e.options.is_some() }))
            .collect::<Vec<_>>())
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

fn download(url: &str, dest: &std::path::Path) -> Result<Vec<u8>, String> {
    use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
    unsafe {
        URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(dest.as_os_str()), 0, None).map_err(|e| format!("download failed: {e}"))?;
    }
    let bytes = std::fs::read(dest).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(dest);
    Ok(bytes)
}

fn crx_url(id: &str) -> String {
    format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion={PROD_VERSION}&acceptformat=crx3&x=id%3D{id}%26installsource%3Dondemand%26uc"
    )
}

/// Downloads and inspects a store package (worker thread).
fn prepare(id: &str) -> Result<(crx::Crx, ExtInfo), String> {
    let tmp = std::env::temp_dir().join(format!("mirage-{id}.crx"));
    let bytes = download(&crx_url(id), &tmp)?;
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
    Ok((crx, ExtInfo { id: id.to_string(), name, version, dir, icon, popup, options, enabled: true, profiles: vec![String::new()], disabled_profiles: Vec::new() }))
}

fn permissions(zip: &[u8]) -> Vec<String> {
    let Ok(m) = crx::manifest(zip) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for key in ["permissions", "host_permissions"] {
        for p in m[key].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let label = match p {
                "<all_urls>" | "*://*/*" | "http://*/*" | "https://*/*" => "Read and change all your data on all websites",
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
                _ => continue,
            };
            if !out.iter().any(|o| o == label) {
                out.push(label.to_string());
            }
        }
    }
    out
}

/// "Turn off" when the extension isn't loaded right now: just record the choice.
fn toggle_locally(id: String, key: String) -> impl FnOnce(&mut Host) + 'static {
    move |h| {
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

    fn notify_store(&self, tab: TabId) {
        if let Some(v) = self.views.get(&tab) {
            let key = self.pw_key_tab(tab);
            let ids = self.ext.installed_ids_for(&key);
            let msg = json!({ "installed": ids, "busy": self.ext.busy }).to_string();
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
        if self.ext.busy {
            return;
        }
        self.ext.busy = true;
        self.notify_store(tab);
        self.send_for_tab(tab, json!({ "kind": "install", "phase": "loading", "id": id }));
        std::thread::spawn(move || {
            let result = prepare(&id);
            post(move |h| h.install_prepared(tab, id, result));
        });
    }

    fn install_prepared(&mut self, tab: TabId, id: String, result: Result<(crx::Crx, ExtInfo), String>) {
        match result {
            Ok((crx, info)) => {
                let perms = permissions(&crx.zip);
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
        self.notify_store(tab);
    }

    pub fn on_extension_message(&mut self, w: crate::state::WindowId, msg: &Value) {
        let id = msg["id"].as_str().unwrap_or_default().to_string();
        match msg["op"].as_str() {
            Some("confirm") => {
                let Some(p) = self.ext.pending.take() else { return };
                if !msg["ok"].as_bool().unwrap_or(false) || p.id != id {
                    self.ext.busy = false;
                    self.send_for_tab(p.tab, json!({ "kind": "install", "phase": "cancelled" }));
                    self.notify_store(p.tab);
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

    fn forget_extension(&mut self, id: &str) {
        let key = self.pw_key_current();
        if let Some(e) = self.ext.list.iter_mut().find(|e| e.id == id) {
            e.profiles.retain(|p| *p != key);
            e.disabled_profiles.retain(|p| *p != key);
        }
        let orphaned = self.ext.get(id).is_some_and(|e| e.profiles.is_empty());
        if orphaned {
            if let Some(i) = self.ext.list.iter().position(|e| e.id == id) {
                let e = self.ext.list.remove(i);
                let _ = std::fs::remove_dir_all(e.dir.parent().unwrap_or(&e.dir));
            }
        }
        let popups: Vec<_> = self
            .wins
            .iter()
            .filter_map(|(w, win)| win.popup.as_ref().is_some_and(|p| p.ext == id).then_some(*w))
            .collect();
        for w in popups {
            self.close_popup(w);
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
        // Updating: unload any existing copy in THIS profile first (WebView2 refuses duplicate ids).
        let old = self.ext.get(&info.id).cloned();
        let can_delete_old_dir = old.as_ref().is_some_and(|o| o.profiles.iter().all(|p| p == &key));
        let old_dir = old.as_ref().map(|o| o.dir.clone());
        let path = HSTRING::from(info.dir.as_os_str());
        let add = move |profile: ICoreWebView2Profile7, info: ExtInfo| unsafe {
            let res = profile.AddBrowserExtension(
                &path,
                &ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, ext| {
                    let loaded_id = ext.and_then(|e| {
                        let mut p = PWSTR::null();
                        e.Id(&mut p).ok()?;
                        Some(webview2_com::take_pwstr(p))
                    });
                    defer(move |h| match hr {
                        Ok(()) => h.install_done(tab, info, loaded_id),
                        Err(e) => h.install_failed(tab, &format!("WebView2 refused the extension: {e}")),
                    });
                    Ok(())
                })),
            );
            if let Err(e) = res {
                eprintln!("[mirage] AddBrowserExtension: {e}");
            }
        };
        let id = info.id.clone();
        // Check the target tab's own WebView2 profile: if already loaded there, remove first.
        let pending = std::rc::Rc::new(std::cell::RefCell::new(Some((add, profile.clone(), info))));
        let fallback = pending.clone();
        self.with_extension_in_profile(
            profile,
            &id,
            move |_| {
                if let Some((add, profile, info)) = fallback.borrow_mut().take() {
                    add(profile, info);
                }
            },
            move |_, (_, ext)| unsafe {
                let _ = ext.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(move |_| {
                    if let Some((add, profile, info)) = pending.borrow_mut().take() {
                        if can_delete_old_dir {
                            if let Some(ref od) = old_dir {
                                if od != &info.dir {
                                    let _ = std::fs::remove_dir_all(od);
                                }
                            }
                        }
                        add(profile, info);
                    }
                    Ok(())
                })));
            },
        );
    }

    fn install_done(&mut self, tab: TabId, mut info: ExtInfo, loaded_id: Option<String>) {
        if loaded_id.as_deref().is_some_and(|l| l != info.id) {
            eprintln!("[mirage] extension loaded with id {loaded_id:?}, expected {}", info.id);
        }
        let key = self.pw_key_tab(tab);
        // Merge with an existing entry (same files, more profiles).
        let (existing_profiles, existing_disabled) = self
            .ext
            .get(&info.id)
            .map(|e| (e.profiles.clone(), e.disabled_profiles.clone()))
            .unwrap_or_default();
        self.ext.list.retain(|e| e.id != info.id);
        let name = info.name.clone();
        info.profiles = existing_profiles;
        info.disabled_profiles = existing_disabled;
        info.disabled_profiles.retain(|p| p != &key);
        if !info.profiles.iter().any(|p| *p == key) {
            info.profiles.push(key.clone());
        }
        if info.profiles.is_empty() {
            info.profiles.push(String::new());
        }
        self.ext.list.push(info);
        self.ext.save();
        self.ext.busy = false;
        self.send_for_tab(tab, json!({ "kind": "install", "phase": "done", "name": name }));
        self.emit_extensions();
        self.notify_store(tab);
        self.notify_stores_for_profile(&key);
    }

    /// WebView2 persists extensions per profile; when a profile's first webview appears,
    /// verify the registered ones are actually loaded and add any that are missing.
    pub fn ensure_profile_extensions(&mut self, tab: TabId) {
        let key = self.pw_key_tab(tab);
        if key.starts_with("agent-") || self.ext.checked.contains(&key) {
            return;
        }
        let registered: Vec<(String, std::path::PathBuf)> = self
            .ext
            .list
            .iter()
            .filter(|e| e.profiles.iter().any(|p| *p == key) && e.dir.join("manifest.json").is_file())
            .map(|e| (e.id.clone(), e.dir.clone()))
            .collect();
        self.ext.checked.insert(key.clone());
        if registered.is_empty() {
            return;
        }
        let Some(profile) = self.views.get(&tab).map(|v| &v.core).and_then(profile_of) else { return };
        let profile_inner = profile.clone();
        unsafe {
            let _ = profile.GetBrowserExtensions(&ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
                hr?;
                let mut loaded: Vec<String> = Vec::new();
                if let Some(list) = list {
                    let mut count = 0u32;
                    list.Count(&mut count)?;
                    for i in 0..count {
                        let ext = list.GetValueAtIndex(i)?;
                        let mut p = PWSTR::null();
                        ext.Id(&mut p)?;
                        loaded.push(webview2_com::take_pwstr(p));
                    }
                }
                for (id, dir) in &registered {
                    if loaded.iter().any(|l| l == id) {
                        continue;
                    }
                    let path = HSTRING::from(dir.as_os_str());
                    let _ = profile_inner.AddBrowserExtension(
                        &path,
                        &ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, _| {
                            if let Err(e) = hr {
                                eprintln!("[mirage] re-adding extension to profile failed: {e}");
                            }
                            Ok(())
                        })),
                    );
                }
                Ok(())
            })));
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
            enabled: true,
            profiles: profiles.iter().map(|s| s.to_string()).collect(),
            disabled_profiles: Vec::new(),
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
}
