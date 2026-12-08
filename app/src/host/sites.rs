use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{json, Value};
use url::{Host, Url};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, CallDevToolsProtocolMethodCompletedHandler, GetCookiesCompletedHandler,
    GetNonDefaultPermissionSettingsCompletedHandler, SetPermissionStateCompletedHandler,
};
use windows::core::{Interface, HSTRING, PWSTR};

use super::{defer, view, Host as BrowserHost};

pub type PermissionEntries = Vec<(String, String, bool)>;

const PROFILE_CONTROLLER_LEASE_TIMEOUT_MS: u32 = 30_000;
const PROFILE_CONTROLLER_LEASE_LINGER_MS: u32 = 15_000;

pub struct ProfileCoreLease {
    controller: Rc<RefCell<Option<ICoreWebView2Controller>>>,
}

impl ProfileCoreLease {
    fn live() -> Self {
        Self {
            controller: Rc::new(RefCell::new(None)),
        }
    }

    fn temporary(controller: ICoreWebView2Controller) -> Self {
        Self {
            controller: Rc::new(RefCell::new(Some(controller))),
        }
    }
}

impl Drop for ProfileCoreLease {
    fn drop(&mut self) {
        if self.controller.borrow().is_none() {
            return;
        }
        let controller = self.controller.clone();
        defer(move |host| {
            host.after(PROFILE_CONTROLLER_LEASE_LINGER_MS, move |_| {
                close_profile_controller(&controller);
            });
        });
    }
}

fn close_profile_controller(controller: &Rc<RefCell<Option<ICoreWebView2Controller>>>) -> bool {
    let Some(controller) = controller.borrow_mut().take() else {
        return false;
    };
    unsafe {
        let _ = controller.Close();
    }
    true
}

fn normalize_site(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let parsed = Url::parse(input);
    let url = match parsed {
        Ok(url) if matches!(url.scheme(), "http" | "https") => url,
        Ok(url)
            if url.host_str().is_none()
                && !input.contains("://")
                && input
                    .split_once(':')
                    .is_some_and(|(_, rest)| {
                        let port = rest.split(['/', '?', '#']).next().unwrap_or_default();
                        !port.is_empty() && port.chars().all(|c| c.is_ascii_digit())
                    }) =>
        {
            Url::parse(&format!("https://{input}")).ok()?
        }
        Ok(_) => return None,
        Err(_) if !input.contains("://") => Url::parse(&format!("https://{input}")).ok()?,
        Err(_) => return None,
    };
    if !matches!(url.scheme(), "http" | "https") || matches!(url.host(), Some(Host::Ipv4(_) | Host::Ipv6(_))) {
        return None;
    }
    url.host_str().map(str::to_ascii_lowercase)
}

fn cookie_matches(domain: &str, host: &str) -> bool {
    let domain = domain.trim_start_matches('.').to_ascii_lowercase();
    let host = host.to_ascii_lowercase();
    if !(domain.contains('.') || domain == "localhost") {
        return false;
    }
    domain == host || host.ends_with(&format!(".{domain}")) || domain.ends_with(&format!(".{host}"))
}

fn permission_host(origin: &str) -> Option<String> {
    Url::parse(origin)
        .ok()?
        .host_str()
        .map(str::to_ascii_lowercase)
}

fn storage_origins_for_host(host: &str, additional_origins: &[String]) -> Vec<String> {
    let mut origins = BTreeSet::from([format!("https://{host}"), format!("http://{host}")]);
    for origin in additional_origins {
        if permission_host(origin).as_deref() != Some(host) {
            continue;
        }
        if let Some(origin) = super::site_permissions::origin_key(origin) {
            origins.insert(origin);
        }
    }
    origins.into_iter().collect()
}

fn profile4_from_core(core: &ICoreWebView2) -> Result<ICoreWebView2Profile4, String> {
    let core = core
        .cast::<ICoreWebView2_13>()
        .map_err(|error| format!("ICoreWebView2_13 is unavailable: {error}"))?;
    let profile = unsafe { core.Profile() }
        .map_err(|error| format!("WebView2 profile is unavailable: {error}"))?;
    profile
        .cast::<ICoreWebView2Profile4>()
        .map_err(|error| format!("ICoreWebView2Profile4 is unavailable: {error}"))
}

fn read_permission_entries(
    settings: ICoreWebView2PermissionSettingCollectionView,
) -> Result<PermissionEntries, String> {
    unsafe {
        let mut count = 0;
        settings.Count(&mut count).map_err(|error| error.to_string())?;
        let mut entries = BTreeMap::new();
        for index in 0..count {
            let setting = settings
                .GetValueAtIndex(index)
                .map_err(|error| error.to_string())?;
            let mut permission = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
            setting
                .PermissionKind(&mut permission)
                .map_err(|error| error.to_string())?;
            let Some(kind) = super::prompts::permission_name_if_known(permission) else {
                continue;
            };
            let mut origin = PWSTR::null();
            setting
                .PermissionOrigin(&mut origin)
                .map_err(|error| error.to_string())?;
            let origin = take_pwstr(origin);
            let Ok(url) = Url::parse(&origin) else {
                continue;
            };
            if !matches!(url.scheme(), "http" | "https") {
                continue;
            }
            let Some(origin) = super::site_permissions::origin_key(&origin) else {
                continue;
            };
            let mut state = COREWEBVIEW2_PERMISSION_STATE_DEFAULT;
            setting
                .PermissionState(&mut state)
                .map_err(|error| error.to_string())?;
            let allow = if state == COREWEBVIEW2_PERMISSION_STATE_ALLOW {
                true
            } else if state == COREWEBVIEW2_PERMISSION_STATE_DENY {
                false
            } else {
                continue;
            };
            entries.insert((origin, kind.to_owned()), allow);
        }
        Ok(entries
            .into_iter()
            .map(|((origin, kind), allow)| (origin, kind, allow))
            .collect())
    }
}

fn get_permission_entries(
    profile: ICoreWebView2Profile4,
    done: impl FnOnce(Result<PermissionEntries, String>) + 'static,
) {
    let done = Rc::new(RefCell::new(Some(
        Box::new(done) as Box<dyn FnOnce(Result<PermissionEntries, String>)>,
    )));
    let callback_done = done.clone();
    let handler = GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(
        move |result, settings| {
            let result = result
                .map_err(|error| error.to_string())
                .and_then(|()| {
                    settings.ok_or_else(|| "WebView2 returned no permission settings".to_owned())
                })
                .and_then(read_permission_entries);
            if let Some(done) = callback_done.borrow_mut().take() {
                done(result);
            }
            Ok(())
        },
    ));
    if let Err(error) = unsafe { profile.GetNonDefaultPermissionSettings(&handler) } {
        if let Some(done) = done.borrow_mut().take() {
            done(Err(error.to_string()));
        }
    }
}

struct StorageClearQueue {
    core: ICoreWebView2,
    pending: RefCell<VecDeque<String>>,
    done: RefCell<Option<Box<dyn FnOnce(Result<(), String>)>>>,
}

impl StorageClearQueue {
    fn start(
        core: ICoreWebView2,
        origins: Vec<String>,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        Self::next(Rc::new(Self {
            core,
            pending: RefCell::new(origins.into()),
            done: RefCell::new(Some(Box::new(done))),
        }));
    }

    fn next(queue: Rc<Self>) {
        let Some(origin) = queue.pending.borrow_mut().pop_front() else {
            queue.finish(Ok(()));
            return;
        };
        let callback_queue = queue.clone();
        clear_origin(queue.core.clone(), origin, move |result| match result {
            Ok(()) => Self::next(callback_queue),
            Err(error) => callback_queue.finish(Err(error)),
        });
    }

    fn finish(&self, result: Result<(), String>) {
        if let Some(done) = self.done.borrow_mut().take() {
            done(result);
        }
    }
}

struct PermissionResetQueue {
    profile: ICoreWebView2Profile4,
    pending: RefCell<VecDeque<(COREWEBVIEW2_PERMISSION_KIND, String)>>,
    done: RefCell<Option<Box<dyn FnOnce(Result<(), String>)>>>,
}

impl PermissionResetQueue {
    fn start(
        profile: ICoreWebView2Profile4,
        permissions: Vec<(COREWEBVIEW2_PERMISSION_KIND, String)>,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        Self::next(Rc::new(Self {
            profile,
            pending: RefCell::new(permissions.into()),
            done: RefCell::new(Some(Box::new(done))),
        }));
    }

    fn next(queue: Rc<Self>) {
        let Some((kind, origin)) = queue.pending.borrow_mut().pop_front() else {
            queue.finish(Ok(()));
            return;
        };
        let callback_queue = queue.clone();
        let completion_origin = origin.clone();
        let handler = SetPermissionStateCompletedHandler::create(Box::new(move |result| {
            if let Err(error) = &result {
                eprintln!(
                    "[sites] SetPermissionState completion error for {kind:?} {completion_origin}: {error}"
                );
            }
            defer(move |_| match result {
                Ok(()) => Self::next(callback_queue),
                Err(error) => callback_queue.finish(Err(error.to_string())),
            });
            Ok(())
        }));
        let origin_string = HSTRING::from(origin.as_str());
        eprintln!("[sites] reset {kind:?} {origin}");
        if let Err(error) = unsafe {
            queue.profile.SetPermissionState(
                kind,
                &origin_string,
                COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
                &handler,
            )
        } {
            queue.finish(Err(error.to_string()));
        }
    }

    fn finish(&self, result: Result<(), String>) {
        if let Some(done) = self.done.borrow_mut().take() {
            done(result);
        }
    }
}

fn permissions_to_reset(
    host: &str,
    stored: &[(String, String)],
    native_entries: &PermissionEntries,
) -> Vec<(COREWEBVIEW2_PERMISSION_KIND, String)> {
    let mut permissions = BTreeMap::new();
    let stored = stored
        .iter()
        .map(|(origin, name)| (origin.as_str(), name.as_str()));
    let native = native_entries
        .iter()
        .map(|(origin, name, _)| (origin.as_str(), name.as_str()));
    for (origin, name) in stored.chain(native) {
        if permission_host(origin).as_deref() != Some(host) {
            continue;
        }
        let Some(kind) = super::prompts::permission_kind(name) else {
            continue;
        };
        if kind == COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION {
            continue;
        }
        permissions.insert(
            (
                super::prompts::permission_name(kind).to_owned(),
                origin.to_owned(),
            ),
            kind,
        );
    }
    permissions
        .into_iter()
        .map(|((_, origin), kind)| (kind, origin))
        .collect()
}

fn clear_site_permissions(
    profile: ICoreWebView2Profile4,
    permissions: Vec<(COREWEBVIEW2_PERMISSION_KIND, String)>,
    done: impl FnOnce(Result<(), String>) + 'static,
) {
    PermissionResetQueue::start(profile, permissions, done);
}

fn clear_site_data_after_permission_query(
    core: ICoreWebView2,
    reset_profile: ICoreWebView2Profile4,
    lease: ProfileCoreLease,
    profile: String,
    host: String,
    stored_permissions: Vec<(String, String)>,
    live_origins: Vec<String>,
    native_entries: PermissionEntries,
) {
    let mut additional_origins = stored_permissions
        .iter()
        .map(|(origin, _)| origin.clone())
        .collect::<Vec<_>>();
    additional_origins.extend(live_origins);
    additional_origins.extend(native_entries.iter().map(|(origin, _, _)| origin.clone()));
    let origins = storage_origins_for_host(&host, &additional_origins);
    let permissions = permissions_to_reset(&host, &stored_permissions, &native_entries);
    let cookie_core = core.clone();
    let cookie_host = host;
    let cookie_profile = profile;
    clear_storage_origins(core, origins, move |result| match result {
        Err(error) => defer(move |host| {
            host.emit_toast_for_profile(
                &cookie_profile,
                &format!("Could not clear data for {cookie_host}: {error}"),
            );
            drop(lease);
        }),
        Ok(()) => {
            eprintln!("[sites] storage clear finished for {cookie_host}");
            clear_cookies(cookie_core, cookie_host.clone(), move |result| match result {
                Err(error) => defer(move |host| {
                    host.emit_toast_for_profile(
                        &cookie_profile,
                        &format!("Could not clear data for {cookie_host}: {error}"),
                    );
                    drop(lease);
                }),
                Ok(()) => {
                    eprintln!("[sites] cookies clear finished for {cookie_host}");
                    clear_site_permissions(
                        reset_profile,
                        permissions,
                        move |result| match result {
                            Err(error) => defer(move |host| {
                                host.emit_toast_for_profile(
                                    &cookie_profile,
                                    &format!("Could not clear data for {cookie_host}: {error}"),
                                );
                                drop(lease);
                            }),
                            Ok(()) => {
                                eprintln!(
                                    "[sites] permissions clear finished for {cookie_host}"
                                );
                                defer(move |host| {
                                    drop(lease);
                                    host.finish_clear_site_data(&cookie_profile, &cookie_host);
                                });
                            }
                        },
                    );
                }
            });
        }
    });
}

fn clear_origin(
    core: ICoreWebView2,
    origin: String,
    done: impl FnOnce(Result<(), String>) + 'static,
) {
    let done = Rc::new(RefCell::new(Some(
        Box::new(done) as Box<dyn FnOnce(Result<(), String>)>,
    )));
    let callback = done.clone();
    let params = json!({ "origin": origin, "storageTypes": "all" }).to_string();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, result| {
        let outcome = hr
            .map_err(|error| error.to_string())
            .and_then(|()| {
                let value: Value = serde_json::from_str(&result).map_err(|error| error.to_string())?;
                value
                    .get("error")
                    .map_or(Ok(()), |error| Err(error.to_string()))
            });
        if let Some(done) = callback.borrow_mut().take() {
            done(outcome);
        }
        Ok(())
    }));
    let call = unsafe {
        core.CallDevToolsProtocolMethod(
            &HSTRING::from("Storage.clearDataForOrigin"),
            &HSTRING::from(params),
            &handler,
        )
    };
    if let Err(error) = call {
        if let Some(done) = done.borrow_mut().take() {
            done(Err(error.to_string()));
        }
    }
}

fn clear_storage_origins(
    core: ICoreWebView2,
    origins: Vec<String>,
    done: impl FnOnce(Result<(), String>) + 'static,
) {
    StorageClearQueue::start(core, origins, done);
}

fn clear_cookies(
    core: ICoreWebView2,
    host: String,
    done: impl FnOnce(Result<(), String>) + 'static,
) {
    let manager = unsafe { core.cast::<ICoreWebView2_2>().and_then(|core| core.CookieManager()) };
    let manager = match manager {
        Ok(manager) => manager,
        Err(error) => {
            done(Err(error.to_string()));
            return;
        }
    };
    let callback_manager = manager.clone();
    let done = Rc::new(RefCell::new(Some(
        Box::new(done) as Box<dyn FnOnce(Result<(), String>)>,
    )));
    let callback_done = done.clone();
    let handler = GetCookiesCompletedHandler::create(Box::new(move |hr, cookies| {
        let result = hr
            .map_err(|error| error.to_string())
            .and_then(|()| cookies.ok_or_else(|| "WebView2 returned no cookie list".to_owned()))
            .and_then(|cookies| unsafe {
                let mut count = 0;
                cookies.Count(&mut count).map_err(|error| error.to_string())?;
                for index in 0..count {
                    let cookie = cookies
                        .GetValueAtIndex(index)
                        .map_err(|error| error.to_string())?;
                    let mut domain = PWSTR::null();
                    cookie
                        .Domain(&mut domain)
                        .map_err(|error| error.to_string())?;
                    if cookie_matches(&take_pwstr(domain), &host) {
                        callback_manager
                            .DeleteCookie(&cookie)
                            .map_err(|error| error.to_string())?;
                    }
                }
                Ok(())
            });
        if let Some(done) = callback_done.borrow_mut().take() {
            done(result);
        }
        Ok(())
    }));
    if let Err(error) = unsafe { manager.GetCookies(&HSTRING::from(""), &handler) } {
        if let Some(done) = done.borrow_mut().take() {
            done(Err(error.to_string()));
        }
    }
}

impl BrowserHost {
    pub fn profile_key_for_window(&self, window: crate::state::WindowId) -> String {
        self.state
            .space(self.state.space_of(window))
            .map(|space| space.profile.clone().unwrap_or_default())
            .unwrap_or_default()
    }

    fn send_sites_snapshot(
        &self,
        window: crate::state::WindowId,
        profile: &str,
    ) {
        if !self.wins.contains_key(&window) || self.profile_key_for_window(window) != profile {
            return;
        }
        if self.is_private_window(window) {
            self.send_to(window, json!({ "kind": "sites", "zoom": [], "permissions": [] }));
            return;
        }
        let profile = self.profile_key_for_window(window);
        let zoom: Vec<_> = self
            .site_zoom
            .list(&profile)
            .into_iter()
            .map(|(host, factor)| json!({ "host": host, "percent": (factor * 100.0).round() as i32 }))
            .collect();
        let mut permissions = BTreeMap::new();
        if let Some(native_permissions) = self.sites_native.get(&profile) {
            for (origin, kind, allow) in native_permissions {
                permissions.insert((origin.clone(), kind.clone()), *allow);
            }
        }
        for (origin, kind, allow) in self.site_permissions.list(&profile) {
            permissions.insert((origin, kind), allow);
        }
        let permissions: Vec<_> = permissions
            .into_iter()
            .map(|((origin, kind), allow)| json!({ "origin": origin, "kind": kind, "allow": allow }))
            .collect();
        self.send_to(window, json!({ "kind": "sites", "zoom": zoom, "permissions": permissions }));
    }

    pub fn emit_sites_for_window(&mut self, window: crate::state::WindowId) {
        if self.is_private_window(window) {
            self.send_to(window, json!({ "kind": "sites", "zoom": [], "permissions": [] }));
            return;
        }
        let profile = self.profile_key_for_window(window);
        self.refresh_sites_for_profile(profile);
    }

    pub fn emit_sites_cached(&self, profile: &str) {
        let windows: Vec<_> = self.wins.keys().copied().collect();
        for window in windows {
            if self.profile_key_for_window(window) == profile {
                self.send_sites_snapshot(window, profile);
            }
        }
    }

    pub fn emit_sites_for_profile(&mut self, profile: &str) {
        self.refresh_sites_for_profile(profile.to_owned());
    }

    fn refresh_sites_for_profile(&mut self, profile: String) {
        if !self
            .wins
            .keys()
            .any(|window| self.profile_key_for_window(*window) == profile)
        {
            return;
        }
        let callback_profile = profile.clone();
        let failure_profile = profile.clone();
        let scheduled = self.with_profile_core(&profile, move |core, lease| {
            let profile4 = match profile4_from_core(&core) {
                Ok(profile) => profile,
                Err(error) => {
                    eprintln!("[sites] {error}");
                    defer(move |host| {
                        host.emit_sites_cached(&callback_profile);
                        host.emit_toast_for_profile(
                            &callback_profile,
                            &format!("Could not read saved site permissions: {error}"),
                        );
                        drop(lease);
                    });
                    return;
                }
            };
            get_permission_entries(profile4, move |result| match result {
                Ok(permissions) => defer(move |host| {
                    host.sites_native.insert(callback_profile.clone(), permissions);
                    host.emit_sites_cached(&callback_profile);
                    drop(lease);
                }),
                Err(error) => {
                    eprintln!("[sites] could not read saved site permissions: {error}");
                    defer(move |host| {
                        host.emit_sites_cached(&callback_profile);
                        host.emit_toast_for_profile(
                            &callback_profile,
                            &format!("Could not read saved site permissions: {error}"),
                        );
                        drop(lease);
                    });
                }
            });
        });
        if !scheduled {
            eprintln!("[sites] no WebView2 profile core for saved permission list");
            self.emit_sites_cached(&failure_profile);
        }
    }

    fn remove_site_permission(&mut self, profile: &str, origin: &str, kind_name: &str) {
        let Some(permission) = super::prompts::permission_kind(kind_name) else {
            self.emit_toast_for_profile(profile, "Unsupported site permission");
            return;
        };
        let profile = profile.to_owned();
        let origin = origin.to_owned();
        let kind_name = kind_name.to_owned();
        let callback_profile = profile.clone();
        let failure_profile = profile.clone();
        let failure_origin = origin.clone();
        let scheduled = self.with_profile_core(&profile, move |core, lease| {
            let profile = callback_profile;
            let profile4 = match profile4_from_core(&core) {
                Ok(profile) => profile,
                Err(error) => {
                    eprintln!("[sites] {error}");
                    defer(move |host| {
                        host.emit_toast_for_profile(
                            &profile,
                            &format!("Could not remove permission for {origin}: {error}"),
                        );
                        drop(lease);
                    });
                    return;
                }
            };
            PermissionResetQueue::start(profile4, vec![(permission, origin.clone())], move |result| {
                defer(move |host| match result {
                    Ok(()) => {
                        host.site_permissions.remove(&profile, &origin, &kind_name);
                        host.site_permissions.save();
                        drop(lease);
                        host.emit_sites_for_profile(&profile);
                    }
                    Err(error) => {
                        drop(lease);
                        eprintln!("[sites] could not remove permission for {origin}: {error}");
                        host.emit_toast_for_profile(
                            &profile,
                            &format!("Could not remove permission for {origin}: {error}"),
                        );
                    }
                });
            });
        });
        if !scheduled {
            self.emit_toast_for_profile(
                &failure_profile,
                &format!("Could not access profile to remove permission for {failure_origin}"),
            );
        }
    }

    pub fn clear_profile_site_zooms(&mut self, profile: &str) {
        let hosts: Vec<_> = self
            .site_zoom
            .list(profile)
            .into_iter()
            .map(|(host, _)| host)
            .collect();
        self.site_zoom.clear_profile(profile);
        self.site_zoom.save();
        for host in hosts {
            self.apply_site_zoom_to_host(profile, &host, 1.0);
        }
        self.emit_sites_cached(profile);
    }

    fn emit_toast_for_profile(&self, profile: &str, text: &str) {
        let message = json!({ "kind": "toast", "text": text });
        let windows: Vec<_> = self.wins.keys().copied().collect();
        for window in windows {
            if self.profile_key_for_window(window) == profile {
                self.send_to(window, message.clone());
            }
        }
    }

    pub fn on_sites_message(&mut self, window: crate::state::WindowId, message: &Value) {
        if self.is_private_window(window) {
            self.send_to(window, json!({ "kind": "sites", "zoom": [], "permissions": [] }));
            return;
        }
        let profile = self.profile_key_for_window(window);
        match message["op"].as_str() {
            Some("list") => self.emit_sites_for_window(window),
            Some("resetZoom") => {
                let host = message["host"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
                if host.is_empty() {
                    return;
                }
                self.site_zoom.clear_host(&profile, &host);
                self.site_zoom.save();
                self.apply_site_zoom_to_host(&profile, &host, 1.0);
                self.emit_sites_cached(&profile);
            }
            Some("removePermission") => {
                if let (Some(origin), Some(kind)) =
                    (message["origin"].as_str(), message["permissionKind"].as_str())
                {
                    self.remove_site_permission(&profile, origin, kind);
                }
            }
            Some("clearSite") => {
                let site = message["site"].as_str().unwrap_or_default();
                self.clear_site_data(profile, site);
            }
            _ => {}
        }
    }

    pub fn with_profile_core(
        &mut self,
        profile: &str,
        run: impl FnOnce(ICoreWebView2, ProfileCoreLease) + 'static,
    ) -> bool {
        let live_core = self.views.iter().find_map(|(tab, view)| {
            let tab_state = self.state.tab(*tab)?;
            let key = self.state.tab_profile(tab_state).unwrap_or_default();
            (key == profile).then(|| view.core.clone())
        });
        if let Some(core) = live_core {
            run(core, ProfileCoreLease::live());
            return true;
        }
        let Some(environment) = self.env.clone() else {
            return false;
        };
        let hwnd = self.focused().hwnd;
        let name = profile.to_owned();
        let named = (!name.is_empty()).then_some(name.as_str());
        let created = view::create(&environment, hwnd, named, false, move |result| {
            defer(move |host| {
                let Ok(composition) = result else { return };
                unsafe {
                    let Ok(controller) = composition.cast::<ICoreWebView2Controller>() else {
                        return;
                    };
                    let Ok(core) = controller.CoreWebView2() else {
                        let _ = controller.Close();
                        return;
                    };
                    let lease = ProfileCoreLease::temporary(controller);
                    let timeout_controller = lease.controller.clone();
                    host.after(PROFILE_CONTROLLER_LEASE_TIMEOUT_MS, move |_| {
                        if close_profile_controller(&timeout_controller) {
                            eprintln!("[sites] temporary profile controller lease timed out");
                        }
                    });
                    run(core, lease);
                }
            });
        });
        if let Err(error) = created {
            eprintln!("[sites] temporary profile controller failed: {error}");
            return false;
        }
        true
    }

    pub fn apply_stored_site_zoom(&mut self, tab: crate::state::TabId, url: &str) {
        if self.is_private_tab(tab) || self.is_agent_profile_tab(tab) {
            return;
        }
        let Some(host) = super::site_zoom::host_for_url(url) else {
            return;
        };
        let profile = self.pw_key_tab(tab);
        let factor = self.site_zoom.get(&profile, &host).unwrap_or(1.0);
        self.set_view_zoom_if_changed(tab, factor);
    }

    pub fn remember_user_site_zoom(&mut self, tab: crate::state::TabId, factor: f64) {
        if self.is_private_tab(tab) || self.is_agent_profile_tab(tab) {
            return;
        }
        let Some(url) = self.state.tab(tab).map(|tab| tab.url.clone()) else {
            return;
        };
        let Some(host) = super::site_zoom::host_for_url(&url) else {
            return;
        };
        let profile = self.pw_key_tab(tab);
        self.site_zoom.set(&profile, &host, factor);
        self.site_zoom.save();
        self.apply_site_zoom_to_host(&profile, &host, factor);
        self.emit_sites_cached(&profile);
    }

    fn set_view_zoom_if_changed(&self, tab: crate::state::TabId, factor: f64) {
        let Some(view) = self.views.get(&tab) else { return };
        unsafe {
            let mut current = 1.0;
            if view.ctl.ZoomFactor(&mut current).is_ok() && (current - factor).abs() > 0.001 {
                let _ = view.ctl.SetZoomFactor(factor);
            }
        }
    }

    pub fn apply_site_zoom_to_host(&mut self, profile: &str, host: &str, factor: f64) {
        let tabs: Vec<_> = self.views.keys().copied().collect();
        for tab in tabs {
            if self.is_private_tab(tab) || self.is_agent_profile_tab(tab) || self.pw_key_tab(tab) != profile {
                continue;
            }
            let tab_host = self
                .state
                .tab(tab)
                .and_then(|tab| super::site_zoom::host_for_url(&tab.url));
            if tab_host.as_deref() == Some(host) {
                self.set_view_zoom_if_changed(tab, factor);
            }
        }
    }

    pub fn clear_site_data(&mut self, profile_key: String, site_input: &str) {
        let Some(host) = normalize_site(site_input) else {
            self.emit_toast_for_profile(
                &profile_key,
                "Enter a valid hostname; IP addresses aren't supported",
            );
            return;
        };
        let stored_permissions = self
            .site_permissions
            .list(&profile_key)
            .into_iter()
            .map(|(origin, kind, _)| (origin, kind))
            .collect::<Vec<_>>();
        let live_origins = self
            .views
            .keys()
            .copied()
            .filter(|tab| self.pw_key_tab(*tab) == profile_key)
            .filter_map(|tab| self.state.tab(tab).map(|tab| tab.url.clone()))
            .filter_map(|url| {
                (super::site_zoom::host_for_url(&url).as_deref() == Some(host.as_str()))
                    .then(|| super::site_permissions::origin_key(&url))
                    .flatten()
            })
            .collect::<Vec<_>>();
        let profile = profile_key.clone();
        let failure_profile = profile_key.clone();
        let failure_host = host.clone();
        let scheduled = self.with_profile_core(&profile_key, move |core, lease| {
            let error_profile = profile.clone();
            let error_host = host.clone();
            let permission_profile = match profile4_from_core(&core) {
                Ok(profile) => profile,
                Err(error) => {
                    eprintln!("[sites] {error}");
                    defer(move |host| {
                        host.emit_toast_for_profile(
                            &error_profile,
                            &format!("Could not clear data for {error_host}: {error}"),
                        );
                        drop(lease);
                    });
                    return;
                }
            };
            let reset_profile = permission_profile.clone();
            let cache_profile = profile.clone();
            let clear_profile = profile;
            let clear_host = host.clone();
            get_permission_entries(permission_profile, move |result| match result {
                Err(error) => defer(move |host| {
                    host.emit_toast_for_profile(
                        &error_profile,
                        &format!("Could not read saved site permissions: {error}"),
                    );
                    drop(lease);
                }),
                Ok(native_entries) => defer(move |host| {
                    host.sites_native
                        .insert(cache_profile, native_entries.clone());
                    clear_site_data_after_permission_query(
                        core,
                        reset_profile,
                        lease,
                        clear_profile,
                        clear_host,
                        stored_permissions,
                        live_origins,
                        native_entries,
                    );
                }),
            });
        });
        if !scheduled {
            self.emit_toast_for_profile(
                &failure_profile,
                &format!("Could not access data for {failure_host}"),
            );
        }
    }

    fn finish_clear_site_data(&mut self, profile: &str, host: &str) {
        self.site_zoom.clear_host(profile, host);
        self.site_zoom.save();
        let permissions: Vec<_> = self
            .site_permissions
            .list(profile)
            .into_iter()
            .filter(|(origin, _, _)| permission_host(origin).as_deref() == Some(host))
            .map(|(origin, kind, _)| (origin, kind))
            .collect();
        for (origin, kind) in permissions {
            self.site_permissions.remove(profile, &origin, &kind);
        }
        self.site_permissions.save();
        self.apply_site_zoom_to_host(profile, host, 1.0);
        let tabs: Vec<_> = self.views.keys().copied().collect();
        for tab in tabs {
            if self.pw_key_tab(tab) != profile {
                continue;
            }
            let tab_host = self
                .state
                .tab(tab)
                .and_then(|tab| super::site_zoom::host_for_url(&tab.url));
            if tab_host.as_deref() == Some(host) {
                if let Some(view) = self.views.get(&tab) {
                    if let Err(error) = unsafe { view.core.Reload() } {
                        eprintln!("[sites] reload after data clear failed: {error}");
                    }
                }
            }
        }
        self.emit_sites_for_profile(profile);
        self.emit_toast_for_profile(profile, &format!("Cleared data for {host}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_site_accepts_hosts_and_urls_but_rejects_ips_and_empty_input() {
        assert_eq!(normalize_site("example.test:8443/path").as_deref(), Some("example.test"));
        assert_eq!(normalize_site("http://localhost:80/path").as_deref(), Some("localhost"));
        assert_eq!(normalize_site("127.0.0.1"), None);
        assert_eq!(normalize_site("[::1]"), None);
        assert_eq!(normalize_site(""), None);
        assert_eq!(normalize_site("ftp://example.test"), None);
    }

    #[test]
    fn storage_origins_include_matching_ports_and_deduplicate() {
        let additional_origins = vec![
            "http://localhost:18473/path".to_owned(),
            "https://localhost:8443".to_owned(),
            "http://other.test:18473".to_owned(),
            "http://localhost:18473/other".to_owned(),
        ];
        assert_eq!(
            storage_origins_for_host("localhost", &additional_origins),
            vec![
                "http://localhost".to_owned(),
                "http://localhost:18473".to_owned(),
                "https://localhost".to_owned(),
                "https://localhost:8443".to_owned(),
            ]
        );
    }

    #[test]
    fn cookie_matching_covers_related_domains_but_not_unqualified_names() {
        assert!(cookie_matches(".example.test", "example.test"));
        assert!(cookie_matches("example.test", "sub.example.test"));
        assert!(cookie_matches("sub.example.test", "example.test"));
        assert!(cookie_matches("localhost", "localhost"));
        assert!(!cookie_matches("test", "example.test"));
        assert!(!cookie_matches("example.test", "notexample.test"));
    }

    #[test]
    fn permissions_to_reset_matches_host_ports_and_deduplicates_known_kinds() {
        let stored = vec![
            (
                "http://localhost:18473".to_owned(),
                "notifications".to_owned(),
            ),
            (
                "http://localhost:18473".to_owned(),
                "notifications".to_owned(),
            ),
            ("https://localhost:8443".to_owned(), "camera".to_owned()),
            (
                "http://127.0.0.1:18473".to_owned(),
                "geolocation".to_owned(),
            ),
            ("http://localhost:80".to_owned(), "unknown".to_owned()),
        ];
        let native_entries = vec![
            (
                "http://localhost:18473".to_owned(),
                "notifications".to_owned(),
                true,
            ),
            (
                "https://localhost:8443".to_owned(),
                "notifications".to_owned(),
                false,
            ),
            (
                "http://127.0.0.1:18473".to_owned(),
                "notifications".to_owned(),
                true,
            ),
            ("http://localhost:80".to_owned(), "unknown".to_owned(), true),
        ];
        assert_eq!(
            permissions_to_reset("localhost", &stored, &native_entries),
            vec![
                (
                    COREWEBVIEW2_PERMISSION_KIND_CAMERA,
                    "https://localhost:8443".to_owned()
                ),
                (
                    COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
                    "http://localhost:18473".to_owned()
                ),
                (
                    COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
                    "https://localhost:8443".to_owned()
                ),
            ]
        );
    }
}
