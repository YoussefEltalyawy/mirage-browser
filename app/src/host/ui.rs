//! The chrome UI (SolidJS) webview and its message bridge, plus environment creation.
//!
//! The UI runs in its own WebView2 profile ("mirage-ui"): browser extensions are per-profile,
//! so content scripts from installed extensions can never touch the browser's own UI.

use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::thread;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::UI::Shell::SHCreateMemStream;

use super::screenshot::thumbnail_any;
use super::tabs::read_stream;
use super::view::{self, View};
use super::{defer, Host, Regions, Target};
use crate::state::Action;
use base64::Engine;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

const UI_ORIGIN: &str = "https://mirage.ui";
const DEV_URL: &str = "http://localhost:1430/";

fn use_dev_server() -> bool {
    cfg!(debug_assertions) && std::env::var("MIRAGE_UI").map_or(true, |v| v != "embedded")
}

/// The chrome UI's own origin (exact scheme + host + port). Tabs must never load it.
pub fn is_app_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    let host = u.host_str();
    (u.scheme() == "https" && host == Some("mirage.ui") && u.port().is_none())
        || (cfg!(debug_assertions) && u.scheme() == "http" && host == Some("localhost") && u.port() == Some(1430))
}

fn split_open_args(args: &str) -> (bool, Vec<&str>) {
    let mut parts: Vec<_> = args.split('\u{1f}').filter(|arg| !arg.is_empty()).collect();
    let new_window = parts.first().copied() == Some(super::window::OPEN_NEW_WINDOW_TOKEN);
    if new_window {
        parts.remove(0);
    }
    (new_window, parts)
}

fn take(p: PWSTR) -> String {
    webview2_com::take_pwstr(p)
}

pub fn browser_args() -> String {
    let mut args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,msEdgeMiniMenu,msEdgeSidebarV2,msUndersideButton");
    if cfg!(debug_assertions) {
        if let Some(port) = std::env::var("MIRAGE_CDP_PORT").ok().filter(|p| p.parse::<u16>().is_ok()) {
            args.push_str(&format!(" --remote-debugging-port={port}"));
        }
    }
    args
}

impl Host {
    pub fn start(&mut self) {
        trace("creating environment");
        let options = CoreWebView2EnvironmentOptions::default();
        unsafe {
            options.set_additional_browser_arguments(browser_args());
            options.set_are_browser_extensions_enabled(true);
        }
        let dir = HSTRING::from(crate::session::data_dir().join("WebView2").as_os_str());
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
            match res.and_then(|()| env.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))) {
                Ok(env) => defer(move |h| h.env_ready(env)),
                Err(e) => {
                    let msg = format!("Mirage needs the Microsoft Edge WebView2 Runtime.\n\n{e}");
                    crate::fatal(&msg);
                }
            }
            Ok(())
        }));
        unsafe {
            if let Err(e) = CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &dir, &ICoreWebView2EnvironmentOptions::from(options), &handler) {
                crate::fatal(&format!("Mirage needs the Microsoft Edge WebView2 Runtime.\n\n{e}"));
            }
        }
    }

    fn env_ready(&mut self, env: ICoreWebView2Environment) {
        trace("environment ready");
        self.env = Some(env.clone());
        for w in self.wins.keys().copied().collect::<Vec<_>>() {
            self.create_ui(w);
        }
    }

    pub fn create_ui(&mut self, w: crate::state::WindowId) {
        if self.win(w).is_none_or(|win| win.ui.is_some()) {
            return;
        }
        let Some(env) = self.env.clone() else { return };
        let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
        let res = view::create(&env, hwnd, Some("mirage-ui"), move |res| {
            defer(move |h| match res {
                Ok(comp) => h.ui_created(w, comp),
                Err(e) => crate::fatal(&format!("Failed to create the browser UI: {e}")),
            })
        });
        if let Err(e) = res {
            crate::fatal(&format!("Failed to create the browser UI: {e}"));
        }
    }

    fn ui_created(&mut self, w: crate::state::WindowId, comp: ICoreWebView2CompositionController) {
        trace("ui controller created");
        let Some(ui_layer) = self.win(w).map(|win| win.ui_layer.clone()) else { return };
        let mut v = match View::new(comp, w, &self.dcomp, &ui_layer, true) {
            Ok(v) => v,
            Err(e) => return crate::fatal(&format!("Failed to create the browser UI: {e}")),
        };
        if let Err(e) = configure_ui(w, &v) {
            eprintln!("[mirage] ui configure failed: {e}");
        }
        let (width, height) = self.win(w).map(|win| win.client).unwrap_or_default();
        v.set_rect(windows::Win32::Foundation::RECT { left: 0, top: 0, right: width, bottom: height }, 0.0);
        let url = if use_dev_server() { DEV_URL.to_string() } else { format!("{UI_ORIGIN}/index.html") };
        unsafe {
            let _ = v.core.Navigate(&HSTRING::from(url));
        }
        self.win_mut(w).expect("window exists").ui = Some(v);
        self.focus(w, Target::Ui);
        self.commit();
    }

    pub fn on_ui_message(&mut self, w: crate::state::WindowId, json: &str) {
        self.focus_from_window(w);
        let Ok(msg) = serde_json::from_str::<Value>(json) else { return };
        match msg["kind"].as_str() {
            Some("ready") => {
                trace("ui ready");
                if let Some(win) = self.win_mut(w) {
                    win.ui_ready = true;
                }
                self.apply_theme();
                self.emit_state();
                self.emit_window(w);
                self.emit_extensions();
                self.emit_app_update_to(w);
                self.emit_passwords();
                self.emit_screenshot_info();
                self.emit_agents();
                self.emit_downloads();
                self.schedule_update_cleanup();
                self.replay_page_prompts(w);
                // Restore the visible tab(s) only after the chrome has painted; activating
                // the active tab recreates a split's partner through the reducer diff.
                if let Some(id) = self.state.active_in(self.state.space_of(w)) {
                    if !self.views.contains_key(&id) && !self.creating.contains_key(&id) {
                        self.dispatch(Action::Activate { id });
                    }
                }
            }
            Some("action") => match Action::deserialize(&msg["action"]) {
                Ok(action) => {
                    let typed = msg["typed"].as_bool().unwrap_or(false) && match &action {
                        Action::Navigate { input } => !input.trim().is_empty(),
                        Action::NewTab { url: Some(url) } => !url.trim().is_empty(),
                        _ => false,
                    };
                    if typed {
                        self.dispatch_typed(action);
                    } else {
                        self.dispatch(action);
                    }
                }
                Err(e) => eprintln!("[mirage] bad action from UI: {e}"),
            },
            Some("find") => {
                self.focus_from_window(w);
                self.on_find_message(w, &msg);
            }
            Some("regions") => {
                let rects = |v: &Value| -> Vec<[f64; 4]> { serde_json::from_value(v.clone()).unwrap_or_default() };
                let modal = msg["modal"].as_bool().unwrap_or(false);
                let was_modal = self.win(w).is_some_and(|win| win.regions.modal);
                if let Some(win) = self.win_mut(w) {
                    win.regions = Regions {
                    drag: rects(&msg["drag"]),
                    max: serde_json::from_value(msg["max"].clone()).ok(),
                    overlays: rects(&msg["overlays"]),
                    modal,
                    keep_peek: msg["keepPeek"].as_bool().unwrap_or(false),
                    toast: msg["toast"].as_bool().unwrap_or(false),
                    };
                }
                // Fullscreen hides the chrome layer only while nothing in it needs input.
                self.sync_ui_layer_opacity(w);
                if modal && !was_modal {
                    self.focus(w, Target::Ui);
                    self.refresh_hover(w);
                } else if !modal && was_modal {
                    self.refresh_hover(w);
                }
            }
            Some("window") => {
                if let Some(op) = msg["op"].as_str() {
                    self.window_op(w, op);
                }
            }
            Some("extension") => self.on_extension_message(w, &msg),
            Some("appUpdate") => self.on_app_update_message(&msg),
            Some("agentPromptResult") => {
                if let (Some(id), Some(allow)) = (msg["id"].as_u64(), msg["allow"].as_bool()) {
                    crate::agent::approval_result(self, id, allow);
                }
            }
            Some("pageDialogResult") => {
                if let Some(id) = msg["id"].as_u64() {
                    self.page_dialog_result(
                        id,
                        msg["accept"].as_bool().unwrap_or(false),
                        msg["text"].as_str().unwrap_or_default(),
                    );
                }
            }
            Some("authPromptResult") => {
                if let Some(id) = msg["id"].as_u64() {
                    self.auth_prompt_result(
                        id,
                        msg["cancel"].as_bool().unwrap_or(true),
                        msg["username"].as_str().unwrap_or_default(),
                        msg["password"].as_str().unwrap_or_default(),
                    );
                }
            }
            Some("externalPromptResult") => {
                if let Some(id) = msg["id"].as_u64() {
                    self.external_prompt_result(id, msg["open"].as_bool().unwrap_or(false));
                }
            }
            Some("permissionPromptResult") => {
                if let Some(id) = msg["id"].as_u64() {
                    self.permission_prompt_result(id, msg["allow"].as_bool().unwrap_or(false));
                }
            }
            Some("agentSettings") => self.on_agent_settings(&msg),
            Some("profile") => {
                if msg["op"].as_str() == Some("clearData") {
                    let id = msg["id"].as_str().unwrap_or_default();
                    self.profile_data(id.to_owned(), false);
                }
            }
            Some("download") => self.on_download_message(w, &msg),
            Some("history") => self.on_history_message(w, &msg),
            Some("import") => self.on_import_message(w, &msg),
            Some("thumbnails") => self.on_thumbnails(w, &msg),
            Some("password") => self.on_password_ui_message(w, &msg),
            Some("screenshot") => match msg["op"].as_str() {
                Some("pickDir") => self.pick_screenshot_dir(w),
                Some("openDir") => self.open_screenshot_dir(),
                _ => {
                    let rect: Option<[f64; 4]> = serde_json::from_value(msg["rect"].clone()).ok();
                    if let (Some(rect), Some(id)) = (rect, self.visible_tab(w)) {
                        self.screenshot(w, id, "region", Some(rect));
                    }
                }
            },
            Some("reveal") => {
                if let Some(path) = msg["path"].as_str() {
                    self.reveal_file(path);
                }
            }
            Some("tearOff") => {
                if let Some(id) = msg["id"].as_u64() {
                    let at_cursor = msg["atCursor"].as_bool().unwrap_or(false);
                    self.focus_from_window(w);
                    self.tear_off_tab(id, at_cursor);
                }
            }
            Some("splitRatio") => {
                if let Some(r) = msg["ratio"].as_f64() {
                    // Live divider drag: adjust the in-memory ratio and layout directly,
                    // skipping the reducer (and its session write) for 60fps dragging.
                    let ratio = r.clamp(0.20, 0.80);
                    if let Some(sp) = self.state.active_split_in(self.state.space_of(w)).cloned() {
                        if let Some(existing) = self.state.splits.iter_mut().find(|s| s.left == sp.left && s.right == sp.right) {
                            existing.ratio = ratio;
                        }
                        self.layout(w, false);
                    }
                }
            }
            Some("openPdf") => self.open_pdf_dialog(w),
            Some("setPeek") => self.set_peek(w, msg["on"].as_bool().unwrap_or(false)),
            _ => {}
        }
    }

    fn on_history_message(&mut self, w: crate::state::WindowId, msg: &Value) {
        let space_id = self.state.space_of(w);
        let Some(space) = self.state.space(space_id) else { return };
        let profile = space.profile.clone().unwrap_or_default();
        let agent_space = space.is_agent();
        match msg["op"].as_str() {
            Some("suggest") => {
                let Some(req_id) = msg["reqId"].as_u64() else { return };
                let q = msg["q"].as_str().unwrap_or_default().to_string();
                let engine = self.state.settings.search.clone();
                let send_search = crate::history::should_send_search_suggestions(
                    &q,
                    self.state.settings.search_suggestions,
                    agent_space,
                    &engine,
                );
                self.history.suggest(profile, q.clone(), 8, move |host, hits| {
                    let inline = hits.iter().find_map(|hit| hit.inline.clone());
                    let history = hits
                        .into_iter()
                        .map(|hit| json!({ "url": hit.url, "title": hit.title }))
                        .collect::<Vec<_>>();
                    host.send_to(w, json!({ "kind": "suggest", "reqId": req_id, "history": history, "inline": inline }));
                });
                if send_search {
                    thread::spawn(move || {
                        let search = crate::history::search_suggestion_url(&engine, &q)
                            .and_then(|url| crate::net::get(&url, 64 * 1024, 2_000).ok())
                            .map(|body| crate::history::parse_search_suggestions(&body))
                            .unwrap_or_default();
                        crate::host::post(move |host| {
                            host.send_to(w, json!({ "kind": "suggest", "reqId": req_id, "search": search }));
                        });
                    });
                }
            }
            Some("list") => {
                let Some(req_id) = msg["reqId"].as_u64() else { return };
                let q = msg["q"].as_str().unwrap_or_default().to_string();
                let before = msg["before"].as_i64();
                self.history.list(profile, q, before, 50, move |host, page| {
                    let items = page
                        .items
                        .into_iter()
                        .map(|item| json!({ "url": item.url, "title": item.title, "time": item.time }))
                        .collect::<Vec<_>>();
                    host.send_to(w, json!({ "kind": "historyList", "reqId": req_id, "items": items, "more": page.more }));
                });
            }
            Some("delete") => {
                if let Some(url) = msg["url"].as_str() {
                    let url = url.to_string();
                    self.history_last_visit.retain(|_, (key, last_url, _)| key != &profile || last_url != &url);
                    self.history.delete(profile, url);
                }
            }
            Some("clear") => {
                let now = crate::state::now_ms() as i64;
                let since = match msg["range"].as_str() {
                    Some("hour") => Some(now - 60 * 60 * 1000),
                    Some("day") => Some(now - 24 * 60 * 60 * 1000),
                    Some("week") => Some(now - 7 * 24 * 60 * 60 * 1000),
                    Some("all") => None,
                    _ => return,
                };
                self.history_last_visit.retain(|_, (key, _, _)| key != &profile);
                self.history.clear(profile, since);
            }
            Some("open") => {
                let Some(url) = msg["url"].as_str().filter(|url| !url.trim().is_empty()) else { return };
                if let Some(tab) = self.visible_tab(w) {
                    self.history_typed.remove(&tab);
                }
                if msg["newTab"].as_bool().unwrap_or(false) {
                    self.dispatch(Action::NewTab { url: Some(url.to_string()) });
                } else {
                    self.dispatch(Action::Navigate { input: url.to_string() });
                }
            }
            _ => {}
        }
    }

    /// Command-line / second-instance arguments: open http(s) URLs as tabs.
    pub fn open_args(&mut self, args: &str) {
        let (new_window, args) = split_open_args(args);
        if new_window {
            self.dispatch(Action::OpenWindow { placement: None });
        }
        let w = self.state.focused_window;
        // External links never land inside a fullscreen window.
        if self.win(w).is_some_and(|win| win.fullscreen.is_some()) {
            self.exit_fullscreen(w);
        }
        for arg in args {
            if arg.starts_with("mirage://") && arg != "mirage://split" {
                self.focus_from_window(w);
                self.dispatch(Action::OpenInternal { url: arg.to_string() });
            } else if arg.starts_with("http://") || arg.starts_with("https://") || arg.starts_with("file:") {
                self.focus_from_window(w);
                self.dispatch(Action::OpenExternal { url: arg.to_string() });
            } else if std::path::Path::new(arg).is_file() {
                // Files opened with Mirage from Explorer (.html, .pdf, .svg).
                if let Some(url) = std::path::absolute(arg).ok().and_then(|p| url::Url::from_file_path(p).ok()) {
                    self.focus_from_window(w);
                    self.dispatch(Action::OpenExternal { url: url.to_string() });
                }
            }
        }
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let hwnd = self.focused().hwnd;
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }

    pub fn emit_extensions(&self) {
        for w in self.wins.keys().copied().collect::<Vec<_>>() {
            let key = self
                .state
                .space(self.state.space_of(w))
                .and_then(|space| space.profile.clone())
                .unwrap_or_default();
            self.send_to(
                w,
                json!({
                    "kind": "extensions",
                    "list": self.ext.list_for(&key),
                    "updateRunning": self.ext.update_running,
                    "updateStatus": self.ext.update_status_name(),
                    "updateCount": self.ext.update_count,
                    "updateError": self.ext.update_error,
                    "lastUpdateCheck": self.ext.last_update_check,
                }),
            );
        }
    }

    /// Settings -> Agents snapshot: registry, live agent Spaces, setup state.
    pub fn emit_agents(&self) {
        let profiles: Vec<Value> = crate::agents::list()
            .iter()
            .map(|e| {
                let spaces = self
                    .state
                    .spaces
                    .iter()
                    .filter(|s| s.profile.as_deref() == Some(e.id.as_str()))
                    .count();
                json!({
                    "id": e.id,
                    "name": e.name,
                    "createdBy": e.created_by,
                    "createdAt": e.created_at,
                    "spaces": spaces,
                })
            })
            .collect();
        let spaces: Vec<Value> = self
            .state
            .spaces
            .iter()
            .filter_map(|s| {
                let a = s.agent.as_ref()?;
                Some(json!({
                    "id": s.id,
                    "name": s.name,
                    "agent": a.agent,
                    "status": a.status,
                    "ownership": a.ownership,
                }))
            })
            .collect();
        let mut finished_spaces: Vec<_> = self
            .state
            .spaces
            .iter()
            .filter(|space| crate::state::is_agent_profile(&space.profile) && space.agent.is_none() && space.finished_at.is_some())
            .collect();
        finished_spaces.sort_by(|a, b| b.finished_at.cmp(&a.finished_at));
        let past: Vec<Value> = finished_spaces
            .into_iter()
            .map(|space| {
                let profile = space.profile.as_deref().unwrap_or_default();
                let profile_name = crate::agents::find(profile).map(|entry| entry.name).unwrap_or_else(|| profile.to_owned());
                let tabs = self.state.tabs.iter().filter(|tab| !tab.essential && tab.space == space.id).count();
                json!({
                    "id": space.id,
                    "name": space.name,
                    "profile": profile,
                    "profileName": profile_name,
                    "tabs": tabs,
                    "finishedAt": space.finished_at,
                })
            })
            .collect();
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let cli_installed = exe_dir
            .as_ref()
            .map(|d| d.join("agent").join("mirage-browser.exe").exists() || d.join("agent").join("mirage-browser.cmd").exists())
            .unwrap_or(false);
        let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from);
        let skill_installed = home
            .as_ref()
            .map(|h| h.join(".agents").join("skills").join("mirage-browser").join("SKILL.md").exists())
            .unwrap_or(false);
        self.broadcast(json!({
            "kind": "agents",
            "enabled": self.state.settings.agents_enabled,
            "profiles": profiles,
            "spaces": spaces,
            "past": past,
            "cliInstalled": cli_installed,
            "skillInstalled": skill_installed,
        }));
    }

    fn on_agent_settings(&mut self, msg: &Value) {
        match msg["op"].as_str() {
            Some("create") => {
                if let Some(name) = msg["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    crate::agents::create(name, "user");
                }
            }
            Some("rename") => {
                if let (Some(id), Some(name)) = (msg["id"].as_str(), msg["name"].as_str().map(str::trim).filter(|s| !s.is_empty())) {
                    crate::agents::rename(id, name);
                }
            }
            Some("clearData") => {
                if let Some(id) = msg["id"].as_str() {
                    self.profile_data(id.to_owned(), false);
                }
            }
            Some("clearPast") => {
                self.dispatch(Action::PruneAgentSpaces { before: u64::MAX });
            }
            Some("delete") => {
                if let Some(id) = msg["id"].as_str().map(str::to_owned) {
                    self.dispatch(Action::DeleteSpacesOfProfile { profile: id.clone() });
                    self.profile_data(id.clone(), true);
                    crate::agents::delete(&id);
                }
            }
            Some("installSkill") => self.install_agent_skill(),
            _ => {}
        }
        self.emit_agents();
    }

    /// Clear or delete a WebView2 profile's data. Uses a live tab's webview
    /// when one exists, else a temporary hidden controller for that profile.
    pub fn profile_data(&mut self, profile: String, delete: bool) {
        self.history_last_visit.retain(|_, (key, _, _)| key != &profile);
        if delete {
            self.history.delete_profile(profile.clone());
        } else {
            self.history.clear(profile.clone(), None);
        }
        let core = self.views.iter().find_map(|(tab, v)| {
            let t = self.state.tab(*tab)?;
            let key = self.state.tab_profile(t).unwrap_or_default();
            (key == profile).then(|| v.core.clone())
        });
        let run = move |core: ICoreWebView2| {
            unsafe {
                let Ok(c13) = core.cast::<ICoreWebView2_13>() else { return };
                let Ok(p) = c13.Profile() else { return };
                if delete {
                    if let Ok(p8) = p.cast::<ICoreWebView2Profile8>() {
                        let _ = p8.Delete();
                    } else if let Ok(p2) = p.cast::<ICoreWebView2Profile2>() {
                        let _ = p2.ClearBrowsingDataAll(
                            &ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(()))),
                        );
                    }
                } else if let Ok(p2) = p.cast::<ICoreWebView2Profile2>() {
                    let _ = p2.ClearBrowsingDataAll(
                        &ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(()))),
                    );
                }
            }
        };
        if let Some(core) = core {
            run(core);
            return;
        }
        let Some(env) = self.env.clone() else { return };
        let hwnd = self.focused().hwnd;
        let name = profile.clone();
        let named = (!name.is_empty()).then_some(name.as_str());
        let _ = view::create(&env, hwnd, named, move |res| {
            defer(move |_h| {
                let Ok(comp) = res else { return };
                unsafe {
                    let Ok(ctl) = comp.cast::<ICoreWebView2Controller>() else { return };
                    if let Ok(core) = ctl.CoreWebView2() {
                        if let Ok(c13) = core.cast::<ICoreWebView2_13>() {
                            if let Ok(p) = c13.Profile() {
                                if delete {
                                    if let Ok(p8) = p.cast::<ICoreWebView2Profile8>() {
                                        let _ = p8.Delete();
                                    }
                                } else if let Ok(p2) = p.cast::<ICoreWebView2Profile2>() {
                                    let _ = p2.ClearBrowsingDataAll(
                                        &ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(()))),
                                    );
                                }
                            }
                        }
                    }
                    let _ = ctl.Close();
                }
            });
        });
    }

    fn thumbs_dir() -> std::path::PathBuf {
        crate::session::data_dir().join("thumbs")
    }

    fn thumbs_index() -> std::path::PathBuf {
        crate::session::data_dir().join("thumbs.json")
    }

    /// Lazily loads the persisted thumbnail index, dropping entries for tabs
    /// that no longer exist (and their files).
    fn load_thumb_disk(&mut self) {
        if self.thumb_disk_loaded {
            return;
        }
        self.thumb_disk_loaded = true;
        let Ok(bytes) = std::fs::read(Self::thumbs_index()) else { return };
        let Ok(map) = serde_json::from_slice::<HashMap<crate::state::TabId, String>>(&bytes) else {
            return;
        };
        let dir = Self::thumbs_dir();
        for (tab, url) in map {
            if self.state.tab(tab).is_some() {
                self.thumb_disk.insert(tab, url);
            } else {
                let _ = std::fs::remove_file(dir.join(format!("{tab}.jpg")));
            }
        }
    }

    fn save_thumb_disk(&self) {
        let dir = Self::thumbs_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(bytes) = serde_json::to_vec(&self.thumb_disk) {
            let _ = std::fs::write(Self::thumbs_index(), bytes);
        }
    }

    /// Last persisted preview for `tab`, only if it was captured on the same URL.
    fn thumb_from_disk(&self, tab: crate::state::TabId) -> Option<String> {
        let url = self.state.tab(tab).map(|t| t.url.clone())?;
        if self.thumb_disk.get(&tab) != Some(&url) {
            return None;
        }
        let bytes = std::fs::read(Self::thumbs_dir().join(format!("{tab}.jpg"))).ok()?;
        if bytes.is_empty() {
            return None;
        }
        Some(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        ))
    }

    /// Spaces-overview thumbnails: serve cached data URLs immediately and
    /// CapturePreview the rest (one in flight per tab).
    fn on_thumbnails(&mut self, w: crate::state::WindowId, msg: &Value) {
        self.load_thumb_disk();
        let mut cached = serde_json::Map::new();
        for sid in msg["spaces"].as_array().into_iter().flatten().filter_map(|v| v.as_u64()) {
            let space = sid as crate::state::SpaceId;
            let Some(s) = self.state.space(space) else { continue };
            let Some(tab) = s.active else { continue };
            if let Some(url) = self.thumb_cache.get(&tab) {
                cached.insert(sid.to_string(), json!(url));
            } else if let Some(url) = self.thumb_from_disk(tab) {
                self.thumb_cache.insert(tab, url.clone());
                cached.insert(sid.to_string(), json!(url));
            } else {
                self.capture_thumb(tab);
            }
        }
        if !cached.is_empty() {
            self.send_to(w, json!({ "kind": "thumbs", "thumbs": Value::Object(cached) }));
        }
    }

    /// JPEG CapturePreview of a tab's current surface, downscaled to ~480px and
    /// cached as a PNG data URL. Hidden tabs are briefly made visible for the
    /// capture (only requested while the overview covers the window, so the
    /// unhide is never seen) and hidden again once the preview lands.
    pub fn capture_thumb(&mut self, tab: crate::state::TabId) {
        if self.thumb_pending.contains_key(&tab) {
            return;
        }
        let Some(space) = self.state.tab(tab).map(|t| t.space) else { return };
        // Unhide a hidden controller so CapturePreview has a surface to read.
        let rehide = match self.views.get_mut(&tab) {
            Some(v) if !v.visible => {
                v.set_visible(true);
                true
            }
            Some(_) => false,
            None => return,
        };
        let core = self.views.get(&tab).map(|v| v.core.clone());
        let Some(core) = core else { return };
        self.thumb_seq += 1;
        let seq = self.thumb_seq;
        self.thumb_pending.insert(tab, seq);
        // Let the unhidden surface paint a frame, then capture. CapturePreview
        // can fail to call back (e.g. webview not yet painting); don't let one
        // lost callback block this tab forever — and always restore visibility.
        self.after(160, move |h| {
            if h.thumb_pending.get(&tab) != Some(&seq) {
                return;
            }
            unsafe {
                let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else {
                    h.thumb_pending.remove(&tab);
                    if rehide {
                        if let Some(v) = h.views.get_mut(&tab) {
                            v.set_visible(false);
                        }
                    }
                    return;
                };
                let s = stream.clone();
                let _ = core.CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
                    &stream,
                    &CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                        let jpeg = hr
                            .map_err(|e| e.to_string())
                            .map(|()| read_stream(&s, 16 * 1024 * 1024))
                            .ok()
                            .filter(|b| !b.is_empty());
                        defer(move |h| {
                            h.thumb_pending.remove(&tab);
                            if rehide {
                                if let Some(v) = h.views.get_mut(&tab) {
                                    v.set_visible(false);
                                }
                            }
                            if let Some(jpeg) = jpeg {
                                // Persist the raw JPEG so restored sessions can show
                                // a last-known preview before the tab renders again.
                                let dir = Self::thumbs_dir();
                                let _ = std::fs::create_dir_all(&dir);
                                let _ = std::fs::write(dir.join(format!("{tab}.jpg")), &jpeg);
                                let page_url = h.state.tab(tab).map(|t| t.url.clone());
                                if let Some(u) = page_url {
                                    h.thumb_disk.insert(tab, u);
                                    h.save_thumb_disk();
                                }
                                if let Ok(png) = thumbnail_any(&jpeg, 480) {
                                    let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&png));
                                    h.thumb_cache.insert(tab, url.clone());
                                    h.send_for_tab(tab, json!({ "kind": "thumb", "space": space, "tab": tab, "url": url }));
                                }
                            }
                        });
                        Ok(())
                    })),
                );
            }
        });
        // Lost callback: expire the pending entry and restore visibility.
        self.after(3200, move |h| {
            if h.thumb_pending.get(&tab) == Some(&seq) {
                h.thumb_pending.remove(&tab);
                if rehide {
                    if let Some(v) = h.views.get_mut(&tab) {
                        v.set_visible(false);
                    }
                }
            }
        });
    }

    /// Install the bundled entry skill into ~/.agents/skills (and ~/.claude
    /// when present), only over missing or Mirage-managed copies.
    fn install_agent_skill(&self) {
        let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) else { return };
        let src = exe_dir.join("agent").join("skill").join("mirage-browser").join("SKILL.md");
        let Ok(text) = std::fs::read_to_string(&src) else { return };
        let Some(home) = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from) else { return };
        let mut roots = vec![home.join(".agents").join("skills")];
        if home.join(".claude").exists() {
            roots.push(home.join(".claude").join("skills"));
        }
        for root in roots {
            let dst = root.join("mirage-browser");
            let existing = dst.join("SKILL.md");
            let managed = dst.join(".mirage-managed");
            if existing.exists() && !managed.exists() {
                continue; // user-modified copy: leave it alone
            }
            let _ = std::fs::create_dir_all(&dst);
            let _ = std::fs::write(&existing, &text);
            let _ = std::fs::write(&managed, "installed by Mirage");
        }
    }
}

fn configure_ui(w: crate::state::WindowId, v: &View) -> windows::core::Result<()> {
    unsafe {
        let core = &v.core;
        let settings = core.Settings()?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsZoomControlEnabled(false)?;
        settings.SetAreDevToolsEnabled(cfg!(debug_assertions))?;
        settings.SetAreHostObjectsAllowed(false)?;
        if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
            s3.SetAreBrowserAcceleratorKeysEnabled(false)?;
        }
        if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
            s5.SetIsPinchZoomEnabled(false)?;
        }
        if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
            s6.SetIsSwipeNavigationEnabled(false)?;
        }

        let mut token = 0i64;
        if !use_dev_server() {
            core.AddWebResourceRequestedFilter(&HSTRING::from(format!("{UI_ORIGIN}/*")), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
            core.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(|wv, args| {
                    let (Some(wv), Some(args)) = (wv, args) else { return Ok(()) };
                    let mut p = PWSTR::null();
                    args.Request()?.Uri(&mut p)?;
                    let uri = take(p);
                    let path = uri.strip_prefix(UI_ORIGIN).unwrap_or("/").split(['?', '#']).next().unwrap_or("/");
                    let path = if path == "/" { "/index.html" } else { path };
                    let env = wv.cast::<ICoreWebView2_2>()?.Environment()?;
                    let response = match ASSETS.iter().find(|(p, _)| *p == path) {
                        Some((p, bytes)) => {
                            let stream = SHCreateMemStream(Some(bytes));
                            let headers = format!("Content-Type: {}\r\nCache-Control: no-cache", mime(p));
                            env.CreateWebResourceResponse(stream.as_ref(), 200, &HSTRING::from("OK"), &HSTRING::from(headers))?
                        }
                        None => env.CreateWebResourceResponse(None, 404, &HSTRING::from("Not Found"), &HSTRING::new())?,
                    };
                    args.SetResponse(&response)?;
                    Ok(())
                })),
                &mut token,
            )?;
        }

        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Uri(&mut p)?;
                if !is_app_url(&take(p)) {
                    args.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Source(&mut p)?;
                if !is_app_url(&take(p)) {
                    return Ok(());
                }
                let mut p = PWSTR::null();
                args.WebMessageAsJson(&mut p)?;
                let json = take(p);
                defer(move |h| h.on_ui_message(w, &json));
                Ok(())
            })),
            &mut token,
        )?;
        v.comp.add_CursorChanged(
            &CursorChangedEventHandler::create(Box::new(move |_, _| {
                defer(move |h| h.cursor_changed(w, Target::Ui));
                Ok(())
            })),
            &mut token,
        )?;
        core.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(|_, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args {
                    let _ = args.ProcessFailedKind(&mut kind);
                }
                defer(move |_| {
                    super::recover::restart(&format!("ui webview process failed (kind {})", kind.0));
                });
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

pub fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

pub fn trace(msg: &str) {
    if cfg!(debug_assertions) {
        eprintln!("[mirage {:>6}ms] {msg}", crate::state::now_ms() % 1_000_000);
    }
}

#[cfg(test)]
mod tests {
    use super::split_open_args;

    #[test]
    fn open_args_new_window_token_precedes_urls() {
        let payload = format!("{}\u{1f}https://example.test/path", super::super::window::OPEN_NEW_WINDOW_TOKEN);
        assert_eq!(split_open_args(&payload), (true, vec!["https://example.test/path"]));
        assert_eq!(split_open_args("https://example.test/path"), (false, vec!["https://example.test/path"]));
    }
}
