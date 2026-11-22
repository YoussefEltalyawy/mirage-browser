//! Browser runtime: applies `state.rs` effects to real webviews and syncs the chrome UI.
//!
//! Locking rules (important for avoiding deadlocks with the WebView2 main thread):
//! - `state` is only ever held briefly and NEVER across a Tauri window/webview call.
//! - `op` serializes `dispatch` so effects (create/show/hide/close) apply in order.
//! - WebView2 event handlers run on the main thread and only touch `state`.

use std::collections::HashSet;
use std::sync::{mpsc, Mutex, MutexGuard};
use tauri::{
    async_runtime, AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Rect, Url, Webview,
    WebviewUrl, Window,
};

pub use crate::state::{Action, Nav, State, Tab, TabId};
use crate::state::{Effect, INSET, RADIUS};

const CAPTURE_FALLBACK: std::time::Duration = std::time::Duration::from_millis(200);

pub const UI: &str = "ui";
pub const MAIN: &str = "main";

pub struct Browser {
    state: Mutex<State>,
    op: async_runtime::Mutex<()>,
    /// Tabs whose pending `window.open` was approved as a real popup (see webview2::attach).
    popups: Mutex<HashSet<TabId>>,
    /// Wakes the debounced session writer.
    save: mpsc::Sender<()>,
    /// JPEG backdrop for the open command bar, served to the UI only via `snap://`.
    snapshot: Mutex<Option<std::sync::Arc<Vec<u8>>>>,
}

pub fn label(id: TabId) -> String {
    format!("tab-{id}")
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Browser {
    pub fn new(state: State, save: mpsc::Sender<()>) -> Self {
        Self {
            state: Mutex::new(state),
            op: async_runtime::Mutex::new(()),
            popups: Mutex::default(),
            save,
            snapshot: Mutex::default(),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn dirty(&self) {
        let _ = self.save.send(());
    }
}

/// Content area rect in logical pixels for a window of `size`.
fn content_rect(size: LogicalSize<f64>, left: f64) -> Option<(LogicalPosition<f64>, LogicalSize<f64>)> {
    let w = size.width - left - INSET;
    let h = size.height - 2.0 * INSET;
    (w > 1.0 && h > 1.0).then(|| (LogicalPosition::new(left, INSET), LogicalSize::new(w, h)))
}

fn window_size(window: &Window) -> Option<(LogicalSize<f64>, f64)> {
    let scale = window.scale_factor().ok()?;
    Some((window.inner_size().ok()?.to_logical(scale), scale))
}

fn place(webview: &Webview, pos: LogicalPosition<f64>, size: LogicalSize<f64>, scale: f64) {
    let _ = webview.set_bounds(Rect { position: pos.into(), size: size.into() });
    #[cfg(windows)]
    crate::webview2::round_corners(webview, size.to_physical::<i32>(scale), (RADIUS * scale).round() as i32);
    #[cfg(not(windows))]
    let _ = scale;
}

/// Repositions the visible tab webview. Safe to call from the main thread (window resize).
pub fn relayout(app: &AppHandle) {
    let Some(window) = app.get_window(MAIN) else { return };
    let Some((size, scale)) = window_size(&window) else { return };
    let (left, visible) = {
        let b = app.state::<Browser>();
        let s = b.state();
        (s.content_left(), s.active_live())
    };
    let Some((pos, sz)) = content_rect(size, left) else { return };
    if let Some(wv) = visible.and_then(|id| app.get_webview(&label(id))) {
        place(&wv, pos, sz, scale);
    }
}

/// Mutates tab metadata from WebView2 events and pushes the change to the UI.
/// `f` returns whether anything actually changed.
pub fn update_tab(app: &AppHandle, id: TabId, f: impl FnOnce(&mut Tab) -> bool) {
    let b = app.state::<Browser>();
    let tab = {
        let mut s = b.state();
        let Some(t) = s.tab_mut(id) else { return };
        if !f(t) {
            return;
        }
        t.clone()
    };
    b.dirty();
    let _ = app.emit_to(UI, "tab", tab);
}

/// What the chrome needs: everything except bulky reopen data (favicons of closed tabs).
fn ui_snapshot(s: &State) -> serde_json::Value {
    let closed: Vec<_> = s
        .closed
        .iter()
        .rev()
        .take(10)
        .map(|c| serde_json::json!({ "url": c.url, "title": c.title, "space": c.space }))
        .collect();
    serde_json::json!({
        "spaces": s.spaces,
        "currentSpace": s.current_space,
        "tabs": s.tabs,
        "sidebarCollapsed": s.sidebar_collapsed,
        "peek": s.peek,
        "overlay": s.overlay,
        "closed": closed,
    })
}

pub fn emit_state(app: &AppHandle) {
    let snapshot = ui_snapshot(&app.state::<Browser>().state());
    let _ = app.emit_to(UI, "state", snapshot);
}

pub fn spawn(app: &AppHandle, action: Action) {
    let app = app.clone();
    async_runtime::spawn(async move { dispatch(app, action).await });
}

pub async fn dispatch(app: AppHandle, action: Action) {
    let b = app.state::<Browser>();
    let _op = b.op.lock().await;
    let persist = !matches!(
        action,
        Action::Peek { .. }
            | Action::FocusOmnibox
            | Action::FocusContent
            | Action::CommandBar
            | Action::NewTab { url: None }
            | Action::Back
            | Action::Forward
            | Action::Reload
            | Action::Stop
            | Action::CloseOverlay
            | Action::Sweep { .. }
    );
    let sweep = matches!(action, Action::Sweep { .. });
    let (effects, overlay) = {
        let mut s = b.state();
        (s.reduce(action), s.overlay)
    };
    if sweep && effects.is_empty() {
        return;
    }
    if !overlay {
        lock(&b.snapshot).take();
    }
    // UI actions go last so the chrome already has the new state (e.g. revealed sidebar) when it reacts.
    let (ui, rest): (Vec<_>, Vec<_>) = effects.into_iter().partition(|e| matches!(e, Effect::Ui(..)));
    for e in rest {
        apply(&app, e);
    }
    // Some actions (pin, reorder, rename) only change state; always sync and persist.
    emit_state(&app);
    if persist {
        b.dirty();
    }
    for e in ui {
        apply(&app, e);
    }
}

fn apply(app: &AppHandle, effect: Effect) {
    let webview = |id| app.get_webview(&label(id));
    match effect {
        Effect::Create(id, url) => {
            if let Err(e) = create_tab(app, id, url) {
                eprintln!("[mirage] failed to create tab {id}: {e}");
                if let Some(t) = app.state::<Browser>().state().tab_mut(id) {
                    t.life = crate::state::Life::Discarded;
                    t.loading = false;
                }
            }
        }
        Effect::Show(id) => {
            if let Some(wv) = webview(id) {
                #[cfg(windows)]
                crate::webview2::set_background(&wv, false);
                relayout(app);
                let _ = wv.show();
                let _ = wv.set_focus();
            }
        }
        Effect::Hide(id) => {
            if let Some(wv) = webview(id) {
                let _ = wv.hide();
                #[cfg(windows)]
                crate::webview2::set_background(&wv, true);
            }
        }
        Effect::Close(id) => {
            lock(&app.state::<Browser>().popups).remove(&id);
            if let Some(wv) = webview(id) {
                let _ = wv.close();
            }
        }
        Effect::Navigate(id, url) => {
            if let Some(wv) = webview(id) {
                let _ = wv.navigate(url);
                let _ = wv.set_focus();
            }
        }
        Effect::Nav(id, nav) => {
            #[cfg(windows)]
            if let Some(wv) = webview(id) {
                crate::webview2::nav(&wv, nav);
            }
            #[cfg(not(windows))]
            let _ = (id, nav);
        }
        Effect::Focus(id) => {
            if let Some(wv) = webview(id) {
                let _ = wv.set_focus();
            }
        }
        Effect::Suspend(id) => {
            #[cfg(windows)]
            if let Some(wv) = webview(id) {
                crate::webview2::try_suspend(&wv);
            }
        }
        Effect::Capture(id) => {
            if let Some(wv) = webview(id) {
                // A busy renderer can delay CapturePreview for seconds; never leave the bar covered
                // by the live page meanwhile. The real image replaces the plain backdrop if it comes.
                let fallback = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(CAPTURE_FALLBACK);
                    // On the main thread, so check-and-hide is ordered with any Show from a dismissal.
                    let app = fallback.clone();
                    let _ = fallback.run_on_main_thread(move || snapshot_ready(&app, id, Vec::new()));
                });
                let handle = app.clone();
                #[cfg(windows)]
                crate::webview2::capture(&wv, move |jpeg| snapshot_ready(&handle, id, jpeg));
                #[cfg(not(windows))]
                snapshot_ready(&handle, id, Vec::new());
            }
        }
        Effect::Relayout => relayout(app),
        Effect::Ui(name) => {
            if let Some(ui) = app.get_webview(UI) {
                let _ = ui.set_focus();
                let _ = app.emit_to(UI, "ui-action", name);
            }
        }
    }
}

/// Browser args must be identical for every webview sharing the WebView2 environment.
pub fn with_args<R: tauri::Runtime>(b: tauri::webview::WebviewBuilder<R>) -> tauri::webview::WebviewBuilder<R> {
    let mut args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
    // Remote debugging is a QA aid only; never honour it in release builds.
    if cfg!(debug_assertions) {
        if let Some(port) = std::env::var("MIRAGE_CDP_PORT").ok().filter(|p| p.parse::<u16>().is_ok()) {
            args.push_str(&format!(" --remote-debugging-port={port}"));
        }
    }
    b.additional_browser_args(&args)
}

/// The chrome UI's own origin. Tabs must never load it (it would expose the UI's IPC surface).
pub fn is_app_url(url: &Url) -> bool {
    url.scheme() == "tauri"
        || url.host_str() == Some("tauri.localhost")
        || (cfg!(debug_assertions) && url.host_str() == Some("localhost") && url.port() == Some(1430))
}

/// Records whether the next `window.open` from tab `id` may become a real popup window.
pub fn allow_popup(app: &AppHandle, id: TabId) {
    lock(&app.state::<Browser>().popups).insert(id);
}

fn create_tab(app: &AppHandle, id: TabId, url: Url) -> tauri::Result<()> {
    let window = app.get_window(MAIN).ok_or(tauri::Error::WindowNotFound)?;
    let (size, _) = window_size(&window).ok_or(tauri::Error::WindowNotFound)?;
    let left = app.state::<Browser>().state().content_left();
    let (pos, sz) =
        content_rect(size, left).unwrap_or((LogicalPosition::new(left, INSET), LogicalSize::new(1.0, 1.0)));
    let opener = app.clone();
    let builder = with_args(tauri::webview::WebviewBuilder::new(label(id), WebviewUrl::External(url)))
        .focused(true)
        .zoom_hotkeys_enabled(true)
        .on_navigation(|url| !is_app_url(url))
        // The policy decision (block / new tab / popup) is made synchronously in webview2::attach,
        // which runs before this deferred callback. Here we only honour approved popups.
        .on_new_window(move |_, _| {
            if lock(&opener.state::<Browser>().popups).remove(&id) {
                tauri::webview::NewWindowResponse::Allow
            } else {
                tauri::webview::NewWindowResponse::Deny
            }
        });
    let wv = window.add_child(builder, pos, sz)?;
    #[cfg(windows)]
    crate::webview2::attach(&wv, app.clone(), id);
    relayout(app);
    Ok(())
}

/// Maps a key chord (Windows virtual-key code) to a browser action.
/// Used by WebView2 accelerators so shortcuts work while a page has focus.
/// Mirrored in src/shortcuts.ts for when the chrome UI has focus.
pub fn shortcut(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<Action> {
    if !ctrl || alt {
        return None;
    }
    Some(match (vk, shift) {
        (0x09, false) => Action::NextTab,
        (0x09, true) => Action::PrevTab,
        (0x54, false) => Action::NewTab { url: None },
        (0x54, true) => Action::ReopenClosed,
        (0x4B, false) => Action::CommandBar,
        (0x4C, false) => Action::FocusOmnibox,
        (0x57, false) => Action::CloseTab { id: None },
        (0x53, false) => Action::ToggleSidebar,
        (0x44, false) => Action::TogglePin { id: None },
        (0x31..=0x38, false) => Action::SelectIndex { index: (vk - 0x31) as usize },
        (0x39, false) => Action::SelectLast,
        (0x31..=0x39, true) => Action::SwitchSpaceIndex { index: (vk - 0x31) as usize },
        _ => return None,
    })
}

#[tauri::command]
pub fn get_state(browser: tauri::State<'_, Browser>) -> serde_json::Value {
    ui_snapshot(&browser.state())
}

/// Called once the chrome has painted: show the window, then restore the visible tab.
#[tauri::command]
pub fn ui_ready(app: AppHandle, window: Window) {
    let _ = window.show();
    let _ = window.set_focus();
    let active = app.state::<Browser>().state().active();
    if let Some(id) = active {
        spawn(&app, Action::Activate { id });
    }
}

#[tauri::command]
pub async fn action(app: AppHandle, action: Action) {
    dispatch(app, action).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SIDEBAR_WIDTH;

    #[test]
    fn content_rect_respects_sidebar() {
        let (p, s) = content_rect(LogicalSize::new(1000.0, 700.0), SIDEBAR_WIDTH).unwrap();
        assert_eq!((p.x, p.y, s.width, s.height), (SIDEBAR_WIDTH, INSET, 1000.0 - SIDEBAR_WIDTH - INSET, 684.0));
        assert!(content_rect(LogicalSize::new(100.0, 10.0), SIDEBAR_WIDTH).is_none());
    }

    #[test]
    fn shortcuts_cover_spaces_and_reopen() {
        assert!(matches!(shortcut(0x54, true, true, false), Some(Action::ReopenClosed)));
        assert!(matches!(shortcut(0x32, true, true, false), Some(Action::SwitchSpaceIndex { index: 1 })));
        assert!(shortcut(0x54, true, false, true).is_none());
        assert!(shortcut(0x54, false, false, false).is_none());
    }
}

/// Capture finished: hide the live tab behind its snapshot, unless the bar was already dismissed.
fn snapshot_ready(app: &AppHandle, id: TabId, jpeg: Vec<u8>) {
    let b = app.state::<Browser>();
    let still_open = {
        let s = b.state();
        s.overlay && s.active() == Some(id)
    };
    if !still_open {
        return;
    }
    if let Some(wv) = app.get_webview(&label(id)) {
        let _ = wv.hide();
    }
    if jpeg.is_empty() {
        // Fallback or failure: only announce "no image" if none arrived for this opening.
        if lock(&b.snapshot).is_none() {
            let _ = app.emit_to(UI, "snapshot", None::<u64>);
        }
        return;
    }
    *lock(&b.snapshot) = Some(std::sync::Arc::new(jpeg));
    let _ = app.emit_to(UI, "snapshot", Some(crate::state::now_ms()));
}

/// `snap://` handler. Only the chrome UI may read snapshots (a tab must never see another tab).
pub fn serve_snapshot(app: &AppHandle, webview_label: &str) -> tauri::http::Response<Vec<u8>> {
    let body = (webview_label == UI).then(|| lock(&app.state::<Browser>().snapshot).clone()).flatten();
    match body {
        Some(jpeg) => tauri::http::Response::builder()
            .header("Content-Type", "image/jpeg")
            .header("Cache-Control", "no-store")
            .body(jpeg.to_vec())
            .unwrap_or_default(),
        None => tauri::http::Response::builder().status(404).body(Vec::new()).unwrap_or_default(),
    }
}

/// Runs the hibernation sweep every 30s. Thresholds can be shortened for QA in debug builds.
pub fn start_sweeper(app: AppHandle) {
    let env = |k: &str, default: u64| {
        cfg!(debug_assertions).then(|| std::env::var(k).ok().and_then(|v| v.parse().ok())).flatten().unwrap_or(default)
    };
    let suspend_after = env("MIRAGE_SUSPEND_MS", 2 * 60_000);
    let discard_after = env("MIRAGE_DISCARD_MS", 15 * 60_000);
    let every = std::time::Duration::from_millis(env("MIRAGE_SWEEP_MS", 30_000));
    std::thread::Builder::new()
        .name("mirage-sweeper".into())
        .spawn(move || loop {
            std::thread::sleep(every);
            let now = crate::state::now_ms();
            async_runtime::block_on(dispatch(app.clone(), Action::Sweep { now, suspend_after, discard_after }));
        })
        .expect("spawn sweeper");
}
