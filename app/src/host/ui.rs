//! The chrome UI (SolidJS) webview and its message bridge, plus environment creation.
//!
//! The UI runs in its own WebView2 profile ("mirage-ui"): browser extensions are per-profile,
//! so content scripts from installed extensions can never touch the browser's own UI.

use serde::Deserialize;
use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::UI::Shell::SHCreateMemStream;

use super::view::{self, View};
use super::{defer, Host, Regions, Target};
use crate::state::Action;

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

fn take(p: PWSTR) -> String {
    webview2_com::take_pwstr(p)
}

pub fn browser_args() -> String {
    let mut args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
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
        let res = view::create(&env, self.hwnd, Some("mirage-ui"), |res| {
            defer(move |h| match res {
                Ok(comp) => h.ui_created(comp),
                Err(e) => crate::fatal(&format!("Failed to create the browser UI: {e}")),
            })
        });
        if let Err(e) = res {
            crate::fatal(&format!("Failed to create the browser UI: {e}"));
        }
    }

    fn ui_created(&mut self, comp: ICoreWebView2CompositionController) {
        trace("ui controller created");
        let mut v = match View::new(comp, &self.dcomp, &self.ui_layer, true) {
            Ok(v) => v,
            Err(e) => return crate::fatal(&format!("Failed to create the browser UI: {e}")),
        };
        if let Err(e) = configure_ui(&v) {
            eprintln!("[mirage] ui configure failed: {e}");
        }
        let (w, h) = self.client;
        v.set_rect(windows::Win32::Foundation::RECT { left: 0, top: 0, right: w, bottom: h }, 0.0);
        let url = if use_dev_server() { DEV_URL.to_string() } else { format!("{UI_ORIGIN}/index.html") };
        unsafe {
            let _ = v.core.Navigate(&HSTRING::from(url));
        }
        self.ui = Some(v);
        self.focus(Target::Ui);
        self.commit();
    }

    pub fn on_ui_message(&mut self, json: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(json) else { return };
        match msg["kind"].as_str() {
            Some("ready") => {
                trace("ui ready");
                self.ui_ready = true;
                self.apply_theme();
                self.emit_state();
                self.emit_window();
                self.emit_extensions();
                self.emit_passwords();
                self.emit_screenshot_info();
                // Restore the visible tab only after the chrome has painted.
                if let Some(id) = self.state.active() {
                    if !self.views.contains_key(&id) && !self.creating.contains_key(&id) {
                        self.dispatch(Action::Activate { id });
                    }
                }
            }
            Some("action") => match Action::deserialize(&msg["action"]) {
                Ok(action) => self.dispatch(action),
                Err(e) => eprintln!("[mirage] bad action from UI: {e}"),
            },
            Some("regions") => {
                let rects = |v: &Value| -> Vec<[f64; 4]> { serde_json::from_value(v.clone()).unwrap_or_default() };
                let modal = msg["modal"].as_bool().unwrap_or(false);
                let was_modal = self.regions.modal;
                self.regions = Regions {
                    drag: rects(&msg["drag"]),
                    max: serde_json::from_value(msg["max"].clone()).ok(),
                    overlays: rects(&msg["overlays"]),
                    modal,
                    keep_peek: msg["keepPeek"].as_bool().unwrap_or(false),
                };
                if modal && !was_modal {
                    self.focus(Target::Ui);
                }
            }
            Some("window") => {
                if let Some(op) = msg["op"].as_str() {
                    self.window_op(op);
                }
            }
            Some("extension") => self.on_extension_message(&msg),
            Some("agentPromptResult") => {
                if let (Some(id), Some(allow)) = (msg["id"].as_u64(), msg["allow"].as_bool()) {
                    crate::agent::approval_result(self, id, allow);
                }
            }
            Some("password") => self.on_password_ui_message(&msg),
            Some("screenshot") => match msg["op"].as_str() {
                Some("pickDir") => self.pick_screenshot_dir(),
                Some("openDir") => self.open_screenshot_dir(),
                _ => {
                    let rect: Option<[f64; 4]> = serde_json::from_value(msg["rect"].clone()).ok();
                    if let (Some(rect), Some(id)) = (rect, self.visible_tab()) {
                        self.screenshot(id, "region", Some(rect));
                    }
                }
            },
            Some("reveal") => {
                if let Some(path) = msg["path"].as_str() {
                    self.reveal_file(path);
                }
            }
            Some("openPdf") => self.open_pdf_dialog(),
            Some("setPeek") => self.set_peek(msg["on"].as_bool().unwrap_or(false)),
            _ => {}
        }
    }

    /// Command-line / second-instance arguments: open http(s) URLs as tabs.
    pub fn open_args(&mut self, args: &str) {
        for arg in args.split('\u{1f}').filter(|a| !a.is_empty()) {
            if arg.starts_with("http://") || arg.starts_with("https://") || arg.starts_with("file:") {
                self.dispatch(Action::NewTab { url: Some(arg.to_string()) });
            } else if std::path::Path::new(arg).is_file() {
                // Files opened with Mirage from Explorer (.html, .pdf, .svg).
                if let Some(url) = std::path::absolute(arg).ok().and_then(|p| url::Url::from_file_path(p).ok()) {
                    self.dispatch(Action::NewTab { url: Some(url.to_string()) });
                }
            }
        }
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn emit_extensions(&self) {
        self.send(json!({ "kind": "extensions", "list": self.ext.list() }));
    }
}

fn configure_ui(v: &View) -> windows::core::Result<()> {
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
            &WebMessageReceivedEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Source(&mut p)?;
                if !is_app_url(&take(p)) {
                    return Ok(());
                }
                let mut p = PWSTR::null();
                args.WebMessageAsJson(&mut p)?;
                let json = take(p);
                defer(move |h| h.on_ui_message(&json));
                Ok(())
            })),
            &mut token,
        )?;
        v.comp.add_CursorChanged(
            &CursorChangedEventHandler::create(Box::new(|_, _| {
                defer(|h| h.cursor_changed(Target::Ui));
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
