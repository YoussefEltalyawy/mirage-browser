//! Browser state and tab lifecycle. Rust owns all state; the UI webview only renders snapshots.
//!
//! Locking rules (important for avoiding deadlocks with the WebView2 main thread):
//! - `data` is only ever held briefly and NEVER across a Tauri window/webview call.
//! - `op` serializes `dispatch` so effects (create/show/hide/close) apply in order.
//! - WebView2 event handlers run on the main thread and only touch `data`.

use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use tauri::{
    async_runtime, AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Rect, Url, Webview,
    WebviewUrl, Window,
};

use crate::omnibox;

pub const UI: &str = "ui";
pub const MAIN: &str = "main";
/// Keep in sync with `--inset`, `--sidebar-w` and `--radius` in src/styles.css.
pub const INSET: f64 = 8.0;
pub const SIDEBAR_WIDTH: f64 = 248.0;
pub const RADIUS: f64 = 8.0;

pub type TabId = u64;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Life {
    /// Has a webview (visible or hidden).
    Live,
    /// Webview exists but is frozen by WebView2.
    Suspended,
    /// No webview. Recreated from `url` on activation.
    Discarded,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub audible: bool,
    pub life: Life,
    #[serde(skip)]
    pub last_active: Instant,
}

#[derive(Default)]
struct Data {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    next_id: TabId,
    sidebar_collapsed: bool,
    peek: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    sidebar_collapsed: bool,
    peek: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    NewTab { url: Option<String> },
    Navigate { input: String },
    Activate { id: TabId },
    CloseTab { id: Option<TabId> },
    SelectIndex { index: usize },
    SelectLast,
    NextTab,
    PrevTab,
    Back,
    Forward,
    Reload,
    Stop,
    ToggleSidebar,
    Peek { on: bool },
    FocusOmnibox,
    FocusContent,
    CommandBar,
}

#[derive(Clone, Copy, Debug)]
pub enum Nav {
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(Debug)]
enum Effect {
    Create(TabId, Url),
    Show(TabId),
    Hide(TabId),
    Close(TabId),
    Navigate(TabId, Url),
    Nav(TabId, Nav),
    Focus(TabId),
    Relayout,
    /// UI-only action, forwarded to the chrome webview (focusing it first).
    Ui(&'static str),
}

pub struct Browser {
    data: Mutex<Data>,
    op: async_runtime::Mutex<()>,
    /// Tabs whose pending `window.open` was approved as a real popup (see webview2::attach).
    popups: Mutex<std::collections::HashSet<TabId>>,
}

pub fn label(id: TabId) -> String {
    format!("tab-{id}")
}

impl Browser {
    pub fn new() -> Self {
        Self {
            data: Mutex::new(Data { next_id: 1, ..Default::default() }),
            op: async_runtime::Mutex::new(()),
            popups: Mutex::default(),
        }
    }

    fn data(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn snapshot(&self) -> Snapshot {
        let d = self.data();
        Snapshot { tabs: d.tabs.clone(), active: d.active, sidebar_collapsed: d.sidebar_collapsed, peek: d.peek }
    }
}

impl Data {
    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn active_live(&self) -> Option<TabId> {
        let id = self.active?;
        self.tabs.iter().find(|t| t.id == id && t.life != Life::Discarded).map(|t| t.id)
    }

    fn open(&mut self, url: Url, fx: &mut Vec<Effect>) {
        let id = self.next_id;
        self.next_id += 1;
        let at = self.active.and_then(|a| self.index_of(a)).map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(
            at,
            Tab {
                id,
                url: url.to_string(),
                title: String::new(),
                favicon: None,
                loading: true,
                can_go_back: false,
                can_go_forward: false,
                audible: false,
                life: Life::Discarded,
                last_active: Instant::now(),
            },
        );
        self.activate(id, fx);
    }

    fn activate(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        if self.index_of(id).is_none() || (self.active == Some(id) && self.active_live().is_some()) {
            return;
        }
        let now = Instant::now();
        if let Some(prev) = self.active.filter(|p| *p != id) {
            if let Some(t) = self.tab_mut(prev) {
                t.last_active = now;
                if t.life != Life::Discarded {
                    fx.push(Effect::Hide(prev));
                }
            }
        }
        let Some(t) = self.tab_mut(id) else { return };
        t.last_active = now;
        if t.life == Life::Discarded {
            t.loading = true;
            let url = Url::parse(&t.url).unwrap_or_else(|_| omnibox::resolve(&t.url));
            fx.push(Effect::Create(id, url));
        } else {
            fx.push(Effect::Show(id));
        }
        t.life = Life::Live;
        self.active = Some(id);
    }

    fn close(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        let Some(i) = self.index_of(id) else { return };
        let tab = self.tabs.remove(i);
        if tab.life != Life::Discarded {
            fx.push(Effect::Close(id));
        }
        if self.active == Some(id) {
            self.active = None;
            let next = self.tabs.get(i).or_else(|| i.checked_sub(1).and_then(|j| self.tabs.get(j))).map(|t| t.id);
            if let Some(next) = next {
                self.activate(next, fx);
            }
        }
    }

    fn step(&mut self, delta: isize, fx: &mut Vec<Effect>) {
        let n = self.tabs.len() as isize;
        if n == 0 {
            return;
        }
        let cur = self.active.and_then(|a| self.index_of(a)).map_or(0, |i| i as isize);
        let id = self.tabs[(cur + delta).rem_euclid(n) as usize].id;
        self.activate(id, fx);
    }

    fn reduce(&mut self, action: Action) -> Vec<Effect> {
        let mut fx = Vec::new();
        match action {
            Action::NewTab { url: Some(input) } if !input.trim().is_empty() => {
                self.set_peek(false, &mut fx);
                self.open(omnibox::resolve(&input), &mut fx)
            }
            Action::NewTab { .. } | Action::CommandBar => {
                self.set_peek(true, &mut fx);
                fx.push(Effect::Ui("new-tab"))
            }
            Action::Navigate { input } if input.trim().is_empty() => {}
            Action::Navigate { input } => match self.active_live() {
                Some(id) => {
                    let url = omnibox::resolve(&input);
                    if let Some(t) = self.tab_mut(id) {
                        t.url = url.to_string();
                        t.loading = true;
                    }
                    self.set_peek(false, &mut fx);
                    fx.push(Effect::Navigate(id, url));
                }
                None => {
                    self.set_peek(false, &mut fx);
                    self.open(omnibox::resolve(&input), &mut fx)
                }
            },
            Action::Activate { id } => self.activate(id, &mut fx),
            Action::CloseTab { id } => {
                if let Some(id) = id.or(self.active) {
                    self.close(id, &mut fx)
                }
            }
            Action::SelectIndex { .. } | Action::SelectLast => {
                let id = match action {
                    Action::SelectIndex { index } => self.tabs.get(index),
                    _ => self.tabs.last(),
                }
                .map(|t| t.id);
                if let Some(id) = id {
                    self.activate(id, &mut fx)
                }
            }
            Action::NextTab => self.step(1, &mut fx),
            Action::PrevTab => self.step(-1, &mut fx),
            Action::Back | Action::Forward | Action::Reload | Action::Stop => {
                if let Some(id) = self.active_live() {
                    let nav = match action {
                        Action::Back => Nav::Back,
                        Action::Forward => Nav::Forward,
                        Action::Reload => Nav::Reload,
                        _ => Nav::Stop,
                    };
                    fx.push(Effect::Nav(id, nav));
                }
            }
            Action::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
                self.peek = false;
                fx.push(Effect::Relayout);
            }
            Action::Peek { on } => self.set_peek(on, &mut fx),
            Action::FocusOmnibox => {
                self.set_peek(true, &mut fx);
                fx.push(Effect::Ui("focus-omnibox"))
            }
            Action::FocusContent => {
                self.set_peek(false, &mut fx);
                if let Some(id) = self.active_live() {
                    fx.push(Effect::Focus(id));
                }
            }
        }
        fx
    }

    /// Temporarily reveals the collapsed sidebar (no-op when it is pinned open).
    fn set_peek(&mut self, on: bool, fx: &mut Vec<Effect>) {
        if self.sidebar_collapsed && self.peek != on {
            self.peek = on;
            fx.push(Effect::Relayout);
        }
    }

    fn content_left(&self) -> f64 {
        if self.sidebar_collapsed && !self.peek {
            INSET
        } else {
            SIDEBAR_WIDTH
        }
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

/// Repositions visible tab webviews. Safe to call from the main thread (window resize).
pub fn relayout(app: &AppHandle) {
    let Some(window) = app.get_window(MAIN) else { return };
    let Some((size, scale)) = window_size(&window) else { return };
    let (left, visible) = {
        let b = app.state::<Browser>();
        let d = b.data();
        (d.content_left(), d.active_live())
    };
    let Some((pos, sz)) = content_rect(size, left) else { return };
    if let Some(wv) = visible.and_then(|id| app.get_webview(&label(id))) {
        place(&wv, pos, sz, scale);
    }
}

/// Mutates tab metadata from WebView2 events and pushes the change to the UI.
/// `f` returns whether anything actually changed.
pub fn update_tab(app: &AppHandle, id: TabId, f: impl FnOnce(&mut Tab) -> bool) {
    let tab = {
        let b = app.state::<Browser>();
        let mut d = b.data();
        let Some(t) = d.tab_mut(id) else { return };
        if !f(t) {
            return;
        }
        t.clone()
    };
    let _ = app.emit_to(UI, "tab", tab);
}

pub fn emit_state(app: &AppHandle) {
    let _ = app.emit_to(UI, "state", app.state::<Browser>().snapshot());
}

pub fn spawn(app: &AppHandle, action: Action) {
    let app = app.clone();
    async_runtime::spawn(async move { dispatch(app, action).await });
}

pub async fn dispatch(app: AppHandle, action: Action) {
    let b = app.state::<Browser>();
    let _op = b.op.lock().await;
    let effects = b.data().reduce(action);
    let structural = effects.iter().any(|e| !matches!(e, Effect::Nav(..) | Effect::Ui(..) | Effect::Focus(..)));
    // UI actions go last so the chrome already has the new state (e.g. revealed sidebar) when it reacts.
    let (ui, rest): (Vec<_>, Vec<_>) = effects.into_iter().partition(|e| matches!(e, Effect::Ui(..)));
    for e in rest {
        apply(&app, e);
    }
    if structural {
        emit_state(&app);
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
    app.state::<Browser>().popups.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
}

fn create_tab(app: &AppHandle, id: TabId, url: Url) -> tauri::Result<()> {
    let window = app.get_window(MAIN).ok_or(tauri::Error::WindowNotFound)?;
    let (size, _) = window_size(&window).ok_or(tauri::Error::WindowNotFound)?;
    let left = app.state::<Browser>().data().content_left();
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
            let approved = opener.state::<Browser>().popups.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            if approved {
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
        (0x4B, false) => Action::CommandBar,
        (0x4C, false) => Action::FocusOmnibox,
        (0x57, false) => Action::CloseTab { id: None },
        (0x53, false) => Action::ToggleSidebar,
        (0x31..=0x38, false) => Action::SelectIndex { index: (vk - 0x31) as usize },
        (0x39, false) => Action::SelectLast,
        _ => return None,
    })
}

#[tauri::command]
pub fn get_state(browser: tauri::State<'_, Browser>) -> Snapshot {
    browser.snapshot()
}

#[tauri::command]
pub fn ui_ready(window: Window) {
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
pub async fn action(app: AppHandle, action: Action) {
    dispatch(app, action).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_with(n: usize) -> Data {
        let mut d = Data { next_id: 1, ..Default::default() };
        for i in 0..n {
            d.open(Url::parse(&format!("https://e{i}.com")).unwrap(), &mut Vec::new());
        }
        d
    }

    #[test]
    fn open_inserts_after_active_and_hides_previous() {
        let mut d = data_with(2);
        assert_eq!(d.active, Some(2));
        d.activate(1, &mut Vec::new());
        let fx = d.reduce(Action::NewTab { url: Some("x.com".into()) });
        assert_eq!(d.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 3, 2]);
        assert!(matches!(fx[..], [Effect::Hide(1), Effect::Create(3, _)]));
    }

    #[test]
    fn close_active_selects_neighbor() {
        let mut d = data_with(3);
        d.activate(2, &mut Vec::new());
        let fx = d.reduce(Action::CloseTab { id: None });
        assert_eq!(d.active, Some(3));
        assert!(matches!(fx[..], [Effect::Close(2), Effect::Show(3)]));
        d.reduce(Action::CloseTab { id: None });
        assert_eq!(d.active, Some(1));
        d.reduce(Action::CloseTab { id: None });
        assert_eq!(d.active, None);
        assert!(d.tabs.is_empty());
    }

    #[test]
    fn discarded_tab_is_recreated_on_activation() {
        let mut d = data_with(2);
        d.tab_mut(1).unwrap().life = Life::Discarded;
        let fx = d.reduce(Action::Activate { id: 1 });
        assert!(matches!(fx[..], [Effect::Hide(2), Effect::Create(1, _)]));
        assert_eq!(d.tab_mut(1).unwrap().life, Life::Live);
    }

    #[test]
    fn activating_unknown_tab_is_a_noop() {
        let mut d = data_with(2);
        assert!(d.reduce(Action::Activate { id: 999 }).is_empty());
        assert_eq!(d.active, Some(2));
    }

    #[test]
    fn keyboard_reveal_peeks_collapsed_sidebar() {
        let mut d = data_with(1);
        d.reduce(Action::ToggleSidebar);
        let fx = d.reduce(Action::NewTab { url: None });
        assert!(d.peek);
        assert!(matches!(fx[..], [Effect::Relayout, Effect::Ui("new-tab")]));
        d.reduce(Action::NewTab { url: Some("a.com".into()) });
        assert!(!d.peek);
    }

    #[test]
    fn cycling_wraps() {
        let mut d = data_with(3);
        d.reduce(Action::NextTab);
        assert_eq!(d.active, Some(1));
        d.reduce(Action::PrevTab);
        assert_eq!(d.active, Some(3));
        d.reduce(Action::SelectIndex { index: 0 });
        assert_eq!(d.active, Some(1));
        d.reduce(Action::SelectLast);
        assert_eq!(d.active, Some(3));
    }

    #[test]
    fn content_rect_respects_sidebar() {
        let (p, s) = content_rect(LogicalSize::new(1000.0, 700.0), SIDEBAR_WIDTH).unwrap();
        assert_eq!((p.x, p.y, s.width, s.height), (SIDEBAR_WIDTH, INSET, 1000.0 - SIDEBAR_WIDTH - INSET, 684.0));
        assert!(content_rect(LogicalSize::new(100.0, 10.0), SIDEBAR_WIDTH).is_none());
    }
}
