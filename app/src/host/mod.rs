//! Native browser host: per-window DirectComposition visual trees and WebView2 controllers in
//! visual-hosting mode, with shared browser services in `Host`.
//!
//! Threading: everything lives on the UI thread. WebView2 callbacks and window messages can be
//! re-entrant (a COM call may synchronously raise an event), so callbacks never touch `Host`
//! directly: they `defer` a job that runs from the message loop with exclusive access.

pub mod downloads_host;
pub mod app_update;
pub mod bookmarks_host;
mod close_guard;
pub mod recover;
pub mod import_host;
pub mod errorpage;
pub mod input;
pub mod passwords_host;
pub mod pdf;
pub mod prompts;
pub mod site_permissions;
pub mod site_zoom;
pub mod sites;
pub mod screenshot;
pub mod tabs;
pub mod ui;
pub mod view;
pub mod window;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicIsize, Ordering};

use serde_json::{json, Value};
use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::Interface;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::ext::Extensions;
use crate::session::Writer;
use crate::state::{Action, Effect, Nav, Placement, SpaceId, State, TabId, WindowId, ZoomStep, INSET, RADIUS, SPLIT_GAP, TOPBAR};
use view::View;

pub const WM_APP_DRAIN: u32 = WM_APP + 1;
pub const WM_APP_RUN: u32 = WM_APP + 2;
const TIMER_SWEEP: usize = 1;
const FIRST_ONESHOT_TIMER: usize = 100;
const AGENT_IDLE_CHECK_MS: u32 = 60_000;
/// Tab switch cross-fade.
pub const FADE_MS: f64 = 140.0;
/// Sidebar collapse/expand; keep in sync with `--motion-sidebar` in styles.css.
pub const SIDEBAR_MS: f64 = 220.0;

const ZOOM_LEVELS: [f64; 17] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

pub fn next_zoom(current: f64, step: ZoomStep) -> f64 {
    match step {
        ZoomStep::In => ZOOM_LEVELS.iter().copied().find(|level| *level > current + 0.001).unwrap_or(5.0),
        ZoomStep::Out => ZOOM_LEVELS.iter().rev().copied().find(|level| *level < current - 0.001).unwrap_or(0.25),
        ZoomStep::Reset => 1.0,
    }
}

type Job = Box<dyn FnOnce(&mut Host)>;

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Job>> = RefCell::new(VecDeque::new());
    /// Work that must run with `HOST` completely unborrowed (modal file dialogs:
    /// their message pump must be able to run deferred jobs and wndproc re-entrantly).
    static UNBORROWED: RefCell<VecDeque<Box<dyn FnOnce()>>> = RefCell::new(VecDeque::new());
    /// True while an unborrowed (modal) job runs: a nested drain must not start a second one.
    static MODAL_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static DRAIN_POSTED: Cell<bool> = const { Cell::new(false) };
}
static HWND_PUMP: AtomicIsize = AtomicIsize::new(0);

pub fn pump_hwnd() -> HWND {
    HWND(HWND_PUMP.load(Ordering::Relaxed) as _)
}

/// Runs `f` with the host after the current callback returns (UI thread only).
pub fn defer(f: impl FnOnce(&mut Host) + 'static) {
    QUEUE.with(|q| q.borrow_mut().push_back(Box::new(f)));
    // Before the window exists, just queue; `install` kicks the first drain.
    if pump_hwnd().0.is_null() {
        return;
    }
    if !DRAIN_POSTED.with(|p| p.replace(true)) {
        unsafe {
            let _ = PostMessageW(Some(pump_hwnd()), WM_APP_DRAIN, WPARAM(0), LPARAM(0));
        }
    }
}

/// Queues work that runs with `HOST` entirely unborrowed — required for native
/// modal dialogs (IFileOpenDialog/IFileSaveDialog): their nested message loop must
/// be free to pump deferred host jobs, WM_PAINT and WebView2 callbacks re-entrantly.
pub fn run_unborrowed(f: impl FnOnce() + 'static) {
    UNBORROWED.with(|u| u.borrow_mut().push_back(Box::new(f)));
    kick_drain_if_pending();
}

/// Posts a single WM_APP_DRAIN when there is work the message loop can consume.
/// Never re-posts while a modal unborrowed job is active — posted messages preempt
/// WM_PAINT, and a re-post flood is what starved native file dialogs of painting.
fn kick_drain_if_pending() {
    if pump_hwnd().0.is_null() {
        return;
    }
    let pending = QUEUE.with(|q| !q.borrow().is_empty())
        || (!MODAL_ACTIVE.with(|m| m.get()) && UNBORROWED.with(|u| !u.borrow().is_empty()));
    if pending && !DRAIN_POSTED.with(|p| p.replace(true)) {
        unsafe {
            let _ = PostMessageW(Some(pump_hwnd()), WM_APP_DRAIN, WPARAM(0), LPARAM(0));
        }
    }
}

/// Runs `f` with the host on the UI thread, from any thread.
pub fn post(f: impl FnOnce(&mut Host) + Send + 'static) {
    let job: Box<Box<dyn FnOnce(&mut Host) + Send>> = Box::new(Box::new(f));
    let ptr = Box::into_raw(job) as isize;
    unsafe {
        if PostMessageW(Some(pump_hwnd()), WM_APP_RUN, WPARAM(0), LPARAM(ptr)).is_err() {
            drop(Box::from_raw(ptr as *mut Box<dyn FnOnce(&mut Host) + Send>));
        }
    }
}

pub(crate) fn run_posted(lparam: LPARAM) {
    let job = unsafe { Box::from_raw(lparam.0 as *mut Box<dyn FnOnce(&mut Host) + Send>) };
    defer(move |h| job(h));
    drain();
}

/// Executes queued jobs. Jobs may queue more jobs; those run in the same drain.
pub(crate) fn drain() {
    DRAIN_POSTED.with(|p| p.set(false));
    'outer: loop {
        loop {
            let Some(job) = QUEUE.with(|q| q.borrow_mut().pop_front()) else { break };
            let ran = HOST.with(|h| match h.try_borrow_mut() {
                Ok(mut guard) => {
                    if let Some(host) = guard.as_mut() {
                        job(host);
                    }
                    None
                }
                Err(_) => Some(job),
            });
            if let Some(job) = ran {
                // Re-entered while the host is borrowed: push back and STOP. The outer
                // drain()/with_host() frame picks the job up the instant the borrow
                // drops — re-posting here flooded the message loop with WM_APP_DRAIN
                // (posted messages preempt WM_PAINT), which is what left native file
                // dialogs half-painted and froze the browser.
                QUEUE.with(|q| q.borrow_mut().push_front(job));
                return;
            }
        }
        // Host-borrowed work is done; modal-capable unborrowed work runs one at a
        // time, never nested, with HOST completely unborrowed.
        if MODAL_ACTIVE.with(|m| m.get()) {
            break 'outer;
        }
        let host_busy = HOST.with(|h| h.try_borrow_mut().is_err());
        if host_busy {
            break 'outer;
        }
        let job = UNBORROWED.with(|u| u.borrow_mut().pop_front());
        let Some(job) = job else { break 'outer };
        MODAL_ACTIVE.with(|m| m.set(true));
        job();
        MODAL_ACTIVE.with(|m| m.set(false));
        // The modal job usually defers follow-up host work: loop back and drain it.
    }
    kick_drain_if_pending();
}

/// Borrow the host from window-procedure code; `None` when re-entered.
pub(crate) fn with_host<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    let r = HOST.with(|h| h.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)));
    // The borrow is dropped: anything deferred by re-entrant messages inside the
    // wndproc can drain now — exactly once, without the busy-spin.
    kick_drain_if_pending();
    r
}

pub(crate) fn set_pump_hwnd(hwnd: HWND) {
    HWND_PUMP.store(hwnd.0 as isize, Ordering::Relaxed);
}

pub(crate) fn install(host: Host) {
    HOST.with(|h| *h.borrow_mut() = Some(host));
    DRAIN_POSTED.with(|p| p.set(false));
    defer(|_| {});
}

/// Takes the host out (shutdown). `None` when re-entered while the host is borrowed.
pub(crate) fn uninstall() -> Option<Option<Host>> {
    HOST.with(|h| h.try_borrow_mut().ok().map(|mut g| g.take()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Ui,
    Tab(TabId),
    Popup,
}

/// Interactive regions reported by the chrome UI, in logical pixels.
#[derive(Default, Debug, Clone)]
pub struct Regions {
    /// Window-drag areas (become HTCAPTION: native drag, snap, double-click maximize).
    pub drag: Vec<[f64; 4]>,
    /// The maximize button (HTMAXBUTTON: enables the Windows 11 snap layouts flyout).
    pub max: Option<[f64; 4]>,
    /// UI drawn over the page (menus, peeking sidebar, dialogs) that must receive input.
    pub overlays: Vec<[f64; 4]>,
    /// A modal overlay (command bar, settings, page prompts) covers the page: all input goes to the UI.
    pub modal: bool,
    /// True when an input/menu inside the peeking sidebar wants peek to stay open.
    pub keep_peek: bool,
    /// A toast is on screen (its button must stay clickable in fullscreen).
    pub toast: bool,
}

impl Regions {
    /// Anything in the chrome UI that must stay visible/clickable over a fullscreen page.
    pub fn needs_fullscreen_ui(&self) -> bool {
        self.modal || !self.overlays.is_empty() || self.toast
    }
}

pub struct Fullscreen {
    /// The tab whose page requested DOM fullscreen, when known. Any action that
    /// leaves or removes it exits window fullscreen — otherwise the user would be
    /// trapped with no chrome UI and no working Escape.
    pub tab: Option<TabId>,
    pub placement: WINDOWPLACEMENT,
    pub style: i32,
}

pub struct Win {
    pub id: crate::state::WindowId,
    pub hwnd: HWND,
    pub _target: IDCompositionTarget,
    pub tabs_layer: IDCompositionVisual2,
    pub ui_layer: IDCompositionVisual2,
    pub popup_layer: IDCompositionVisual2,
    pub ui: Option<View>,
    pub ui_ready: bool,
    pending_close: Option<close_guard::Pending>,
    pub scale: f64,
    pub client: (i32, i32),
    pub regions: Regions,
    pub input: input::InputState,
    pub fullscreen: Option<Fullscreen>,
    pub popup: Option<crate::ext::popup::Popup>,
    pub popup_pending: Option<(u64, String)>,
}

impl Win {
    fn new(id: crate::state::WindowId, hwnd: HWND, dcomp: &IDCompositionDesktopDevice) -> windows::core::Result<Self> {
        unsafe {
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let root = dcomp.CreateVisual()?;
            target.SetRoot(&root)?;
            let tabs_layer = dcomp.CreateVisual()?;
            let ui_layer = dcomp.CreateVisual()?;
            let popup_layer = dcomp.CreateVisual()?;
            for layer in [&tabs_layer, &ui_layer, &popup_layer] {
                root.AddVisual(layer, false, None)?;
            }
            Ok(Self {
                id,
                hwnd,
                _target: target,
                tabs_layer,
                ui_layer,
                popup_layer,
                ui: None,
                ui_ready: false,
                pending_close: None,
                scale: 1.0,
                client: (0, 0),
                regions: Regions::default(),
                input: input::InputState::default(),
                fullscreen: None,
                popup: None,
                popup_pending: None,
            })
        }
    }
}

pub struct Host {
    pub dcomp: IDCompositionDesktopDevice,
    pub wins: HashMap<crate::state::WindowId, Win>,
    pub env: Option<ICoreWebView2Environment>,
    pub views: HashMap<TabId, View>,
    pub parked_views: HashMap<TabId, View>,
    /// Tab -> (page scheme, normalized host, username, ms timestamp) for two-step sign-in pages.
    pub pw_identifiers: HashMap<TabId, (String, String, String, u64)>,
    pub finds: HashMap<TabId, ICoreWebView2Find>,
    /// True while the download safety-net poll is scheduled.
    pub download_poll_armed: bool,
    /// Tab -> failed URL and status while the Mirage error page is showing.
    pub tab_errors: HashMap<TabId, (String, COREWEBVIEW2_WEB_ERROR_STATUS)>,
    pub page_prompts: HashMap<u64, prompts::PendingPagePrompt>,
    pub next_page_prompt_id: u64,
    pub site_permissions: site_permissions::SitePermissions,
    pub site_zoom: site_zoom::SiteZoom,
    pub sites_native: HashMap<String, sites::PermissionEntries>,
    /// Certificate exceptions granted by the user, scoped to this process.
    pub cert_allow: HashSet<String>,
    /// Tab -> ms timestamp of the last DownloadStarting: a navigation that
    /// becomes a download also fails NavigationCompleted, which must not
    /// error-page the tab.
    pub download_nav: HashMap<TabId, u64>,
    /// Tab -> ms timestamp of a deliberately cancelled PDF navigation
    /// (redirected into the viewer); its failure must not error-page.
    pub pdf_nav: HashMap<TabId, u64>,
    dirty_pdfs: HashSet<TabId>,
    close_seq: u64,
    /// Tabs whose controller is being created (Create effect issued, not finished).
    pub creating: HashMap<TabId, (String, WindowId)>,
    /// New-window requests waiting for their tab's controller (window.open / tabs.create).
    pub adopt: HashMap<TabId, (ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral)>,
    /// Deferred remote PDF fetches waiting on a background download.
    pub pdf_fetches: HashMap<u64, (ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2Deferral)>,
    pub pdf_fetch_seq: u64,
    pub state: State,
    pub writer: Writer,
    pub app_update: crate::update::RuntimeState,
    import_running: bool,
    bookmarks: crate::bookmarks::Bookmarks,
    history: crate::history::History,
    history_last_visit: HashMap<TabId, (String, String, u64)>,
    history_typed: HashSet<TabId>,
    pub ext: Extensions,
    pub vaults: std::collections::HashMap<String, crate::passwords::PasswordVault>,
    pub popup_seq: u64,
    /// Agent bridge state (named-pipe connections, CDP sessions, approvals).
    pub agent: crate::agent::AgentState,
    pub agent_setup: Option<crate::agent::setup::SetupStatus>,
    pub agent_setup_generation: u64,
    pub agent_setup_auto_refresh_started: bool,
    pub activity: crate::agent::activity::Activity,
    pub(crate) activity_typing: HashMap<TabId, crate::agent::activity::TypingBuffer>,
    pub(crate) activity_titles: HashMap<TabId, (String, String)>,
    pub(crate) activity_seq: u64,
    activity_save_generation: u64,
    activity_broadcast_at: HashMap<SpaceId, u64>,
    activity_broadcast_pending: HashSet<SpaceId>,
    activity_idle_release: HashSet<SpaceId>,
    /// Download manager: persisted entries + live WebView2 operations.
    pub downloads: Vec<crate::downloads::Download>,
    pub download_ops: HashMap<u64, ICoreWebView2DownloadOperation>,
    pub next_download_id: u64,
    /// Last UI emit time per download id (progress throttling).
    pub download_emit_at: HashMap<u64, u64>,
    /// Spaces-overview thumbnails: tab -> cached JPEG data URL, and in-flight
    /// captures (tab -> capture seq, so a timed-out capture can't block retries).
    pub thumb_cache: HashMap<TabId, String>,
    pub thumb_pending: HashMap<TabId, u64>,
    thumb_seq: u64,
    /// Persisted thumbnails: tab -> page URL the capture belongs to
    /// (`<data>/thumbs/<tab>.jpg` + `thumbs.json`), so restored sessions keep
    /// last-known previews for tabs that haven't rendered yet.
    pub thumb_disk: HashMap<TabId, String>,
    thumb_disk_loaded: bool,
    timers: HashMap<usize, Job>,
    next_timer: usize,
    pub sweep: (u64, u64),
}

impl Host {
    pub fn is_private_tab(&self, tab: TabId) -> bool {
        self.state
            .tab(tab)
            .and_then(|tab| self.state.space(tab.space))
            .is_some_and(crate::state::Space::is_private)
    }

    pub fn is_private_window(&self, window: WindowId) -> bool {
        self.state.space(self.state.space_of(window)).is_some_and(crate::state::Space::is_private)
    }

    pub fn win(&self, id: WindowId) -> Option<&Win> {
        self.wins.get(&id)
    }

    pub fn win_mut(&mut self, id: WindowId) -> Option<&mut Win> {
        self.wins.get_mut(&id)
    }

    pub fn focused(&self) -> &Win {
        self.win(self.state.focused_window).expect("focused window exists")
    }

    pub fn win_of_hwnd(&self, hwnd: HWND) -> Option<WindowId> {
        self.wins.values().find(|win| win.hwnd == hwnd).map(|win| win.id)
    }

    pub fn win_of_tab(&self, tab: TabId) -> WindowId {
        self.state.window_of_tab(tab).unwrap_or(self.state.focused_window)
    }

    pub fn focus_from_window(&mut self, id: WindowId) -> bool {
        if !self.wins.contains_key(&id) {
            return false;
        }
        let changed = self.state.focused_window != id;
        if !self.state.focus_window(id) {
            return false;
        }
        if changed {
            self.emit_state();
            self.layout_all(true);
        }
        true
    }

    pub fn new(hwnd: HWND, state: State, writer: Writer) -> windows::core::Result<Self> {
        unsafe {
            let restarted_agent_spaces = state.restarted_agent_spaces.clone();
            let dcomp: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
            let win = Win::new(state.focused_window, hwnd, &dcomp)?;
            dcomp.Commit()?;
            let env = |k: &str, d: u64| {
                cfg!(debug_assertions).then(|| std::env::var(k).ok().and_then(|v| v.parse().ok())).flatten().unwrap_or(d)
            };
            let sweep = (env("MIRAGE_SUSPEND_MS", 2 * 60_000), env("MIRAGE_DISCARD_MS", 15 * 60_000));
            SetTimer(Some(pump_hwnd()), TIMER_SWEEP, env("MIRAGE_SWEEP_MS", 30_000) as u32, None);
            let mut host = Self {
                dcomp,
                wins: HashMap::from([(win.id, win)]),
                env: None,
                views: HashMap::new(),
                parked_views: HashMap::new(),
                pw_identifiers: HashMap::new(),
                finds: HashMap::new(),
                tab_errors: HashMap::new(),
                page_prompts: HashMap::new(),
                next_page_prompt_id: 0,
                site_permissions: site_permissions::SitePermissions::load(),
                site_zoom: site_zoom::SiteZoom::load(),
                sites_native: HashMap::new(),
                cert_allow: HashSet::new(),
                download_nav: HashMap::new(),
                pdf_nav: HashMap::new(),
                dirty_pdfs: HashSet::new(),
                close_seq: 0,
                download_poll_armed: false,
                creating: HashMap::new(),
                adopt: HashMap::new(),
                pdf_fetches: HashMap::new(),
                pdf_fetch_seq: 0,
                state,
                writer,
                app_update: crate::update::RuntimeState::load(),
                import_running: false,
                bookmarks: crate::bookmarks::Bookmarks::load(),
                history: crate::history::History::start(crate::session::data_dir().join("history.sqlite")),
                history_last_visit: HashMap::new(),
                history_typed: HashSet::new(),
                ext: Extensions::load(),
                vaults: std::collections::HashMap::new(),
                popup_seq: 0,
                agent: crate::agent::AgentState::default(),
                agent_setup: None,
                agent_setup_generation: 0,
                agent_setup_auto_refresh_started: false,
                activity: crate::agent::activity::Activity::load(
                    &crate::session::data_dir().join("agent-activity.json"),
                ),
                activity_typing: HashMap::new(),
                activity_titles: HashMap::new(),
                activity_seq: 0,
                activity_save_generation: 0,
                activity_broadcast_at: HashMap::new(),
                activity_broadcast_pending: HashSet::new(),
                activity_idle_release: HashSet::new(),
                downloads: crate::downloads::load(),
                download_ops: HashMap::new(),
                next_download_id: 0,
                download_emit_at: HashMap::new(),
                thumb_cache: HashMap::new(),
                thumb_pending: HashMap::new(),
                thumb_seq: 0,
                thumb_disk: HashMap::new(),
                thumb_disk_loaded: false,
                timers: HashMap::new(),
                next_timer: FIRST_ONESHOT_TIMER,
                sweep,
            };
            host.schedule_extension_updates();
            host.schedule_app_update_check(2 * 60 * 1000);
            host.schedule_agent_idle_check();
            host.apply_theme();
            host.prune_agent_activity();
            if host.activity.is_dirty() {
                host.schedule_activity_save();
            }
            for id in restarted_agent_spaces {
                crate::agent::activity::record_task(&mut host, id, "Released when Mirage restarted");
            }
            host.dispatch(Action::PruneAgentSpaces {
                before: crate::state::now_ms().saturating_sub(7 * 24 * 60 * 60 * 1000),
            });
            Ok(host)
        }
    }

    pub fn commit(&self) {
        unsafe {
            let _ = self.dcomp.Commit();
        }
    }

    /// Runs `f` once after `ms`.
    pub fn after(&mut self, ms: u32, f: impl FnOnce(&mut Host) + 'static) {
        let id = self.next_timer;
        self.next_timer += 1;
        self.timers.insert(id, Box::new(f));
        unsafe {
            SetTimer(Some(pump_hwnd()), id, ms, None);
        }
    }

    pub fn on_timer(&mut self, id: usize) {
        if id == TIMER_SWEEP {
            let (suspend_after, discard_after) = self.sweep;
            let fx = self.state.reduce(Action::Sweep { now: crate::state::now_ms(), suspend_after, discard_after });
            if !fx.is_empty() {
                self.apply_all(fx);
                self.emit_state();
            }
            return;
        }
        unsafe {
            let _ = KillTimer(Some(pump_hwnd()), id);
        }
        if let Some(job) = self.timers.remove(&id) {
            job(self);
        }
    }

    fn retain_activity_spaces(&mut self) -> Vec<SpaceId> {
        let valid: HashSet<_> = self.state.spaces.iter().filter(|space| !space.is_private()).map(|space| space.id).collect();
        self.activity_typing.retain(|_, buffer| valid.contains(&buffer.space));
        self.activity.retain(|space| valid.contains(&space))
    }

    fn broadcast_removed_activity(&mut self, removed: &[SpaceId]) {
        for space in removed {
            self.activity_broadcast_at.remove(space);
            self.activity_broadcast_pending.remove(space);
            self.broadcast(json!({"kind": "agentActivity", "space": space, "entries": []}));
        }
        if !removed.is_empty() {
            self.emit_agents();
        }
    }

    pub(crate) fn prune_agent_activity(&mut self) {
        let removed = self.retain_activity_spaces();
        if !removed.is_empty() {
            self.schedule_activity_save();
            self.broadcast_removed_activity(&removed);
        }
    }

    fn schedule_activity_save(&mut self) {
        self.activity_save_generation = self.activity_save_generation.wrapping_add(1);
        let generation = self.activity_save_generation;
        self.after(2_000, move |h| {
            if h.activity_save_generation == generation {
                h.save_agent_activity();
            }
        });
    }

    fn save_agent_activity(&mut self) {
        let removed = self.retain_activity_spaces();
        self.broadcast_removed_activity(&removed);
        let path = crate::session::data_dir().join("agent-activity.json");
        if let Err(error) = self.activity.save(&path) {
            eprintln!("[mirage] could not save agent activity: {error}");
        }
    }

    pub(crate) fn activity_changed(&mut self, space: SpaceId) {
        self.schedule_activity_save();
        let now = crate::state::now_ms();
        let elapsed = self.activity_broadcast_at.get(&space).map_or(500, |last| now.saturating_sub(*last));
        if elapsed >= 500 {
            self.broadcast_activity(space);
        } else if self.activity_broadcast_pending.insert(space) {
            let wait = (500 - elapsed) as u32;
            self.after(wait, move |h| {
                if h.activity_broadcast_pending.remove(&space) {
                    h.broadcast_activity(space);
                }
            });
        }
    }

    fn broadcast_activity(&mut self, space: SpaceId) {
        self.activity_broadcast_pending.remove(&space);
        self.activity_broadcast_at.insert(space, crate::state::now_ms());
        let entries = self.activity.entries(space);
        self.broadcast(json!({"kind": "agentActivity", "space": space, "entries": entries}));
        self.emit_agents();
    }

    pub(crate) fn request_agent_activity(&self, space: SpaceId) {
        let entries = if self.state.space(space).is_some_and(|space| !space.is_private()) {
            self.activity.entries(space)
        } else {
            Vec::new()
        };
        self.broadcast(json!({"kind": "agentActivity", "space": space, "entries": entries}));
    }

    pub(crate) fn flush_agent_activity(&mut self) {
        let pending = std::mem::take(&mut self.activity_typing);
        for (_, buffer) in pending {
            if crate::agent::activity::recording_space(self, buffer.space) && buffer.has_text() {
                let space = buffer.space;
                self.activity.push(space, buffer.entry(crate::state::now_ms()));
                self.activity_changed(space);
            }
        }
        self.save_agent_activity();
    }

    fn schedule_agent_idle_check(&mut self) {
        self.after(AGENT_IDLE_CHECK_MS, |h| {
            h.release_idle_agent_spaces();
            h.schedule_agent_idle_check();
        });
    }

    fn release_idle_agent_spaces(&mut self) {
        let idle_ms = cfg!(debug_assertions)
            .then(|| std::env::var("MIRAGE_AGENT_IDLE_MS").ok().and_then(|value| value.parse::<u64>().ok()))
            .flatten()
            .unwrap_or(10 * 60 * 1000);
        let live_tasks: HashSet<crate::state::SpaceId> = self.agent.conns.values().filter_map(|conn| conn.task).collect();
        let expired = self.agent.idle_release_candidates(&self.state, &live_tasks, crate::state::now_ms(), idle_ms);
        for id in &expired {
            self.activity_idle_release.insert(*id);
            self.dispatch(Action::AgentCompleteSpace { id: *id });
            self.activity_idle_release.remove(id);
            self.agent.last_activity.remove(id);
        }
        if !expired.is_empty() {
            self.emit_agents();
        }
    }

    // ---------- layout ----------

    pub fn px(&self, w: WindowId, logical: f64) -> i32 {
        (logical * self.win(w).expect("window exists").scale).round() as i32
    }

    /// The page area in physical client pixels.
    pub fn content_rect(&self, w: WindowId) -> RECT {
        let win = self.win(w).expect("window exists");
        let (width, height) = win.client;
        if win.fullscreen.is_some() {
            return RECT { left: 0, top: 0, right: width, bottom: height };
        }
        let left = self.px(w, self.state.content_left_for(w));
        if self.state.is_adaptive() {
            return RECT { left, top: self.px(w, TOPBAR), right: width, bottom: height };
        }
        let inset = self.px(w, INSET);
        RECT { left, top: self.px(w, TOPBAR), right: width - inset, bottom: height - inset }
    }

    pub fn radius(&self, w: WindowId) -> f32 {
        if self.win(w).expect("window exists").fullscreen.is_some() || self.state.is_adaptive() {
            0.0
        } else {
            (RADIUS * self.win(w).expect("window exists").scale) as f32
        }
    }

    /// The on-screen rect of a tab: half of the content area when its split is active.
    pub fn tab_rect(&self, w: WindowId, id: TabId) -> RECT {
        let win = self.win(w).expect("window exists");
        if win.fullscreen.is_some() {
            return RECT { left: 0, top: 0, right: win.client.0, bottom: win.client.1 };
        }
        if let Some(sp) = self.state.active_split_in(self.state.space_of(w)) {
            if id == sp.left || id == sp.right {
                let c = self.content_rect(w);
                let gap = self.px(w, SPLIT_GAP);
                let usable = (c.right - c.left - gap).max(2);
                let lw = ((usable as f64) * sp.ratio).round() as i32;
                if id == sp.left {
                    return RECT { left: c.left, top: c.top, right: c.left + lw, bottom: c.bottom };
                }
                return RECT { left: c.left + lw + gap, top: c.top, right: c.right, bottom: c.bottom };
            }
        }
        self.content_rect(w)
    }

    pub fn tab_view_rect(&self, w: WindowId, id: TabId) -> RECT {
        let mut rect = self.tab_rect(w, id);
        if self.bg_render(id) {
            let size = agent_offscreen_size(
                (rect.right - rect.left, rect.bottom - rect.top),
                self.agent.metrics_override.get(&id).copied(),
            );
            rect.right = rect.left.saturating_add(size.0);
            rect.bottom = rect.top.saturating_add(size.1);
        }
        rect
    }

    pub fn set_agent_metrics_override(&mut self, id: TabId, size: Option<(u32, u32)>) {
        if self.state.tab(id).is_none() {
            return;
        }
        if let Some(size) = size {
            self.agent.metrics_override.insert(id, size);
        } else {
            self.agent.metrics_override.remove(&id);
        }
        if !self.bg_render(id) {
            return;
        }
        let Some(w) = self.views.get(&id).map(|view| view.win) else { return };
        let rect = self.tab_view_rect(w, id);
        let radius = self.radius(w);
        if let Some(view) = self.views.get_mut(&id) {
            view.set_rect(rect, radius);
        }
        self.commit();
    }

    /// Repositions the views owned by one window.
    pub fn layout(&mut self, w: WindowId, animate: bool) {
        let visible = self.state.visible_tabs_in(self.state.space_of(w));
        for id in &visible {
            if self.views.get(id).is_some_and(|view| view.win != w) {
                self.move_view(*id, w);
            }
        }
        let radius = self.radius(w);
        let client = self.win(w).expect("window exists").client;
        if let Some(ui) = self.win_mut(w).and_then(|win| win.ui.as_mut()) {
            ui.set_rect(RECT { left: 0, top: 0, right: client.0, bottom: client.1 }, 0.0);
        }
        let ids: Vec<_> = self.views.iter().filter_map(|(id, view)| (view.win == w).then_some(*id)).collect();
        let rects: std::collections::HashMap<TabId, RECT> = ids.iter().map(|id| (*id, self.tab_view_rect(w, *id))).collect();
        let mut settle = Vec::new();
        for id in ids {
            let Some(v) = self.views.get_mut(&id) else { continue };
            let rect = rects[&id];
            let old = v.rect;
            let origin_x = v.current_x();
            let sliding = animate && visible.contains(&id) && (origin_x - rect.left as f32).abs() > 1.0;
            if !sliding {
                v.set_rect(rect, radius);
                continue;
            }
            let (old_w, old_h) = (old.right - old.left, old.bottom - old.top);
            if rect.right - rect.left < old_w {
                v.set_rect(RECT { left: rect.left, top: rect.top, right: rect.left + old_w, bottom: rect.top + old_h }, radius);
                settle.push(id);
            } else {
                v.set_rect(rect, radius);
            }
            v.slide_from(origin_x, SIDEBAR_MS);
        }
        if !settle.is_empty() {
            self.after(SIDEBAR_MS as u32 + 10, move |h| {
                let radius = h.radius(w);
                for id in &settle {
                    let rect = h.tab_view_rect(w, *id);
                    if let Some(v) = h.views.get_mut(id) {
                        v.set_rect(rect, radius);
                    }
                }
                h.commit();
            });
        }
        if let Some(win) = self.win_mut(w) {
            if let Some(popup) = win.popup.as_mut() {
                if let Some(rect) = popup.clamp(win.scale, win.client) {
                    self.send_to(w, json!({"kind":"popup","rect":rect}));
                }
            }
        }
        self.commit();
    }

    fn move_view(&mut self, tab: TabId, to: WindowId) {
        let Some(from) = self.views.get(&tab).map(|view| view.win) else { return };
        if from == to {
            return;
        }
        let Some(from_layer) = self.win(from).map(|win| win.tabs_layer.clone()) else { return };
        let Some((to_hwnd, to_layer)) = self.win(to).map(|win| (win.hwnd, win.tabs_layer.clone())) else { return };
        let rect = self.tab_view_rect(to, tab);
        let radius = self.radius(to);
        if let Some(view) = self.views.get_mut(&tab) {
            unsafe {
                let _ = view.ctl.SetParentWindow(to_hwnd);
                let _ = from_layer.RemoveVisual(&view.visual);
                if !view.is_gpu_hidden() {
                    let _ = to_layer.AddVisual(&view.visual, false, None);
                }
            }
            view.win = to;
            view.set_rect(rect, radius);
        }
        self.commit();
    }

    pub fn layout_all(&mut self, animate: bool) {
        let windows: Vec<_> = self.wins.keys().copied().collect();
        for window in windows {
            self.layout(window, animate);
        }
    }

    // ---------- UI bridge ----------

    pub fn send_to(&self, w: WindowId, msg: Value) {
        if let Some(ui) = self.win(w).and_then(|win| win.ui.as_ref().filter(|_| win.ui_ready)) {
            let json = msg.to_string();
            unsafe {
                let _ = ui.core.PostWebMessageAsJson(&windows::core::HSTRING::from(json));
            }
        }
    }

    pub fn broadcast(&self, msg: Value) {
        for w in self.wins.keys().copied().collect::<Vec<_>>() {
            self.send_to(w, msg.clone());
        }
    }

    pub fn send_for_tab(&self, tab: TabId, msg: Value) {
        self.send_to(self.win_of_tab(tab), msg);
    }

    pub fn emit_state(&self) {
        let s = &self.state;
        let closed: Vec<_> = s
            .closed
            .iter()
            .rev()
            .take(10)
            .map(|c| json!({ "url": c.url, "title": c.title, "space": c.space }))
            .collect();
        for w in self.wins.keys().copied().collect::<Vec<_>>() {
            self.send_to(w, json!({ "kind": "state", "state": {
                "spaces": s.spaces,
                "currentSpace": s.space_of(w),
                "tabs": s.tabs,
                "sidebarCollapsed": s.sidebar_collapsed_of(w),
                "closed": closed,
                "tabUndo": s.tab_undo_notice(w),
                "homeTask": s.home_task(s.space_of(w)).map(|c| json!({ "url": c.url, "title": c.title, "space": c.space })),
                "settings": s.settings,
                "profiles": s.profiles,
                "splits": s.splits,
                "otherWindowSpaces": s.spaces_shown_elsewhere(w),
                "windowId": w,
                "focused": w == s.focused_window,
            }}));
        }
    }

    pub fn emit_tab(&self, id: TabId) {
        if let Some(t) = self.state.tab(id) {
            self.send_for_tab(id, json!({ "kind": "tab", "tab": t }));
        }
    }

    pub fn emit_window(&self, w: WindowId) {
        let Some(win) = self.win(w) else { return };
        let maximized = unsafe { IsZoomed(win.hwnd).as_bool() };
        self.send_to(w, json!({ "kind": "window", "maximized": maximized, "fullscreen": win.fullscreen.is_some() }));
    }

    /// In fullscreen the chrome UI layer is transparent to the eye AND mostly to input —
    /// except when a modal (region picker, command bar), an overlay (toast button) or a
    /// toast is up: then the UI must composite over the page.
    pub fn sync_ui_layer_opacity(&self, w: WindowId) {
        let Some(win) = self.win(w) else { return };
        let hidden = win.fullscreen.is_some() && !win.regions.needs_fullscreen_ui();
        unsafe {
            if let Ok(v3) = win.ui_layer.cast::<IDCompositionVisual3>() {
                let _ = v3.SetOpacity2(if hidden { 0.0 } else { 1.0 });
            }
        }
        self.commit();
    }

    // ---------- actions & effects ----------

    /// Profile key ("" = Personal) of the current Space.
    pub fn pw_key_current(&self) -> String {
        self.state.current_profile().unwrap_or_default()
    }

    /// Profile key of a tab (essentials carry their own).
    pub fn pw_key_tab(&self, tab: TabId) -> String {
        self.state.tab(tab).and_then(|t| self.state.tab_profile(t)).unwrap_or_default()
    }

    pub fn record_history_visit(&mut self, tab: TabId, source: &str) {
        if self.is_private_tab(tab) {
            self.history_typed.remove(&tab);
            self.history_last_visit.remove(&tab);
            return;
        }
        let is_error_page = self.tab_errors.contains_key(&tab);
        let agent_space = self
            .state
            .tab(tab)
            .and_then(|t| self.state.space(t.space))
            .is_some_and(|space| space.is_agent());
        let profile = self.pw_key_tab(tab);
        let Some(url) = crate::history::recordable(source, is_error_page, &profile, agent_space) else {
            return;
        };
        let now = crate::state::now_ms();
        let last = self.history_last_visit.get(&tab).and_then(|(last_profile, last_url, last_time)| {
            (last_profile == &profile).then_some((last_url.as_str(), *last_time))
        });
        if crate::history::duplicate_visit(last, &url, now) {
            return;
        }
        let typed = self.history_typed.remove(&tab);
        let title = self.state.tab(tab).map(|t| t.title.clone()).unwrap_or_default();
        self.history.visit(profile.clone(), url.clone(), title, now as i64, typed);
        self.history_last_visit.insert(tab, (profile, url, now));
    }

    pub fn record_history_title(&self, tab: TabId, source: &str, title: &str) {
        if self.is_private_tab(tab) {
            return;
        }
        let is_error_page = self.tab_errors.contains_key(&tab);
        let agent_space = self
            .state
            .tab(tab)
            .and_then(|t| self.state.space(t.space))
            .is_some_and(|space| space.is_agent());
        let profile = self.pw_key_tab(tab);
        if let Some(url) = crate::history::recordable(source, is_error_page, &profile, agent_space) {
            self.history.title(profile, url, title.to_string());
        }
    }

    /// The vault of a profile, loaded lazily.
    pub fn vault(&mut self, key: &str) -> &mut crate::passwords::PasswordVault {
        self.vaults.entry(key.to_string()).or_insert_with(|| crate::passwords::PasswordVault::load_key(key))
    }

    pub fn vault_current(&mut self) -> &mut crate::passwords::PasswordVault {
        let key = self.pw_key_current();
        self.vault(&key)
    }

    /// Vault holding the pending Save/Update prompt: the profile of the tab that
    /// submitted the login, which may differ from the current Space's profile.
    pub fn pw_key_pending(&self) -> String {
        let cur = self.pw_key_current();
        if self.vaults.get(&cur).is_some_and(|v| v.pending.is_some()) {
            return cur;
        }
        self.vaults.iter().find(|(_, v)| v.pending.is_some()).map(|(k, _)| k.clone()).unwrap_or(cur)
    }

    /// Autofill popover rect of the current profile's vault (no lazy load).
    pub fn pw_autofill_rect(&self, w: WindowId) -> Option<[f64; 4]> {
        let key = self.visible_tab(w).map(|tab| self.pw_key_tab(tab)).unwrap_or_else(|| self.pw_key_current());
        self.vaults.get(&key).and_then(|v| v.autofill_rect)
    }

    pub fn dispatch(&mut self, action: Action) {
        self.dispatch_inner(action, false);
    }

    pub fn dispatch_typed(&mut self, action: Action) {
        self.dispatch_inner(action, true);
    }

    fn dispatch_inner(&mut self, action: Action, typed: bool) {
        if matches!(action, Action::DismissTabUndo { .. }) {
            self.state.reduce(action);
            self.emit_state();
            return;
        }
        if self.win(self.state.focused_window).is_some_and(|win| win.pending_close.is_some())
            && matches!(action, Action::FocusContent | Action::CommandBar | Action::FocusOmnibox) {
            return;
        }
        if (matches!(action, Action::Quit) || (!self.dirty_pdfs.is_empty() && matches!(action,
            Action::CloseTab { .. } | Action::ForceCloseTab { .. } | Action::ClearToday | Action::ResetPinned { .. }
            | Action::Navigate { .. } | Action::Reload | Action::Back | Action::Forward | Action::DeleteSpace { .. }
            | Action::DeleteProfile { .. } | Action::SetSpaceProfile { .. } | Action::MoveToSpace { .. })))
            && self.warn_before_close(self.state.focused_window, close_guard::Request::Dispatch(action.clone(), typed)) {
            return;
        }
        self.dispatch_confirmed(action, typed);
    }

    fn dispatch_confirmed(&mut self, action: Action, typed: bool) {
        let profile_before = self.state.current_profile();
        let focused_before = self.state.focused_window;
        let visible_before = self.visible_tab(focused_before);
        let agent_spaces_changed = matches!(
            &action,
            Action::AgentNewSpace { .. }
                | Action::AgentClaimSpace { .. }
                | Action::AgentCompleteSpace { .. }
                | Action::AgentCloseSpace { .. }
                | Action::AgentHandOff { .. }
                | Action::AgentTakeOver { .. }
                | Action::AgentSetStatus { .. }
                | Action::PruneAgentSpaces { .. }
                | Action::DeleteSpacesOfProfile { .. }
        ) || matches!(
            &action,
            Action::DeleteSpace { id }
                if self
                    .state
                    .space(*id)
                    .is_some_and(|space| crate::state::is_agent_profile(&space.profile))
        );
        let clear_activity = match &action {
            Action::AgentCompleteSpace { id } | Action::AgentCloseSpace { id } => Some(*id),
            _ => None,
        };
        let task_activity = match &action {
            Action::AgentCompleteSpace { id } if self.state.space(*id).is_some_and(|space| space.agent.is_some()) => {
                let text = if self.activity_idle_release.contains(id) {
                    "Released after inactivity".to_owned()
                } else {
                    "Finished".to_owned()
                };
                Some((*id, text))
            }
            Action::AgentHandOff { id, reason } if self.state.space(*id).is_some_and(|space| space.agent.is_some()) => {
                Some((*id, if reason.is_empty() { "Handed control to you".into() } else { format!("Handed control to you ({reason})") }))
            }
            Action::AgentTakeOver { id } => self.state.space(*id).and_then(|space| {
                let agent = space.agent.as_ref()?.agent.clone();
                Some((*id, format!("Control returned to {agent}")))
            }),
            Action::AgentSetStatus { id, status } if self.state.space(*id).is_some_and(|space| space.agent.is_some()) => {
                Some((*id, format!("Status: {}", status.trim().chars().take(200).collect::<String>())))
            }
            _ => None,
        };
        let flush_activity_space = match &action {
            Action::AgentCompleteSpace { id }
            | Action::AgentCloseSpace { id }
            | Action::AgentHandOff { id, .. }
            | Action::AgentTakeOver { id }
            | Action::AgentSetStatus { id, .. }
                if self.state.space(*id).is_some_and(|space| space.agent.is_some()) =>
            {
                Some(*id)
            }
            _ => None,
        };
        let persist = !matches!(
            action,
            Action::FocusOmnibox
                | Action::FocusContent
                | Action::Find
                | Action::FindNext
                | Action::FindPrev
                | Action::Print
                | Action::ToggleFullscreen
                | Action::ZoomIn
                | Action::ZoomOut
                | Action::ZoomReset
                | Action::CommandBar
                | Action::NewTab { url: None }
                | Action::Back
                | Action::Forward
                | Action::Reload
                | Action::Stop
                | Action::Sweep { .. }
        );
        if let Some(space) = flush_activity_space {
            crate::agent::activity::flush_space(self, space);
        }
        self.dismiss_autofill(focused_before);
        let fx = self.state.reduce(action);
        if let Some(id) = clear_activity {
            self.agent.last_activity.remove(&id);
        }
        if typed {
            for effect in &fx {
                match effect {
                    Effect::Create(id, _) | Effect::Navigate(id, _) => {
                        if !self.is_private_tab(*id) {
                            self.history_typed.insert(*id);
                        }
                    }
                    _ => {}
                }
            }
        }
        if self.visible_tab(focused_before) != visible_before || self.state.current_profile() != profile_before {
            self.close_popup(focused_before);
        }
        if let Some(id) = visible_before.filter(|id| self.visible_tab(self.state.focused_window) != Some(*id)) {
            self.stop_find(id);
        }
        // Fullscreen trap guard: switching/closing/opening tabs while in fullscreen
        // must leave fullscreen first (the incoming page has no fullscreenElement,
        // so Escape would do nothing and the chrome UI would stay hidden).
        for (w, fs_tab) in self
            .wins
            .iter()
            .filter_map(|(w, win)| win.fullscreen.as_ref().and_then(|fs| fs.tab.map(|tab| (*w, tab))))
            .collect::<Vec<_>>()
        {
            if self.state.active_in(self.state.space_of(w)) != Some(fs_tab) || self.state.tab(fs_tab).is_none() {
                self.exit_fullscreen(w);
            }
        }
        let (ui, rest): (Vec<_>, Vec<_>) = fx.into_iter().partition(|e| matches!(e, Effect::Ui(..)));
        self.apply_all(rest);
        if let Some((space, text)) = task_activity {
            crate::agent::activity::record_task(self, space, &text);
        }
        self.prune_agent_activity();
        self.emit_state();
        if persist {
            self.writer.save(&self.state.persistable());
        }
        self.apply_all(ui);
        if agent_spaces_changed {
            self.agent.last_activity.retain(|id, _| self.state.space(*id).is_some());
            self.emit_agents();
        }
        // Passwords and extensions are per profile: re-emit when a space switch crossed profiles.
        if self.state.current_profile() != profile_before {
            self.emit_passwords();
            self.emit_extensions();
            self.emit_bookmarks();
        }
    }

    /// Deletes a user profile's WebView2 data, password vault file and extension memberships.
    fn delete_profile_data(&mut self, id: &str) {
        self.profile_data(id.to_string(), true);
        let path = crate::passwords::vault_path_for(id);
        let _ = std::fs::remove_file(path);
        self.vaults.remove(id);
        self.site_permissions.clear_profile(id);
        self.site_permissions.save();
        self.clear_profile_site_zooms(id);
        let _ = self.bookmarks.delete_profile(id);
        self.emit_bookmarks();
        // Extensions: drop the profile's membership; delete files when unused.
        let mut removed_files = false;
        for e in self.ext.list.iter_mut() {
            e.profiles.retain(|p| p != id);
        }
        let orphans: Vec<String> = self.ext.list.iter().filter(|e| e.profiles.is_empty()).map(|e| e.id.clone()).collect();
        for oid in orphans {
            if let Some(i) = self.ext.list.iter().position(|e| e.id == oid) {
                let e = self.ext.list.remove(i);
                let _ = std::fs::remove_dir_all(e.dir.parent().unwrap_or(&e.dir));
                removed_files = true;
            }
        }
        self.ext.save();
        if removed_files || true {
            self.emit_extensions();
        }
    }

    /// Agent task-space tabs that aren't on screen keep the WebView2 "visible"
    /// (timers, rAF, CDP screenshots keep working); only the DComp visual is detached.
    pub fn bg_render(&self, id: TabId) -> bool {
        self.state.tab(id).is_some_and(|t| {
            self.state.space(t.space).is_some_and(|s| {
                (s.agent.is_some() || crate::state::is_agent_profile(&s.profile))
                    && !self.state.is_visible_anywhere(id)
            })
        })
    }

    pub fn apply_all(&mut self, effects: Vec<Effect>) {
        let showing = effects.iter().any(|e| matches!(e, Effect::Show(_) | Effect::Create(..)));
        for e in effects {
            self.apply(e, showing);
        }
        self.commit();
    }

    fn apply(&mut self, effect: Effect, crossfade: bool) {
        match effect {
            Effect::Create(id, url) => {
                if !crate::state::is_internal_url(url.as_str()) {
                    self.create_tab(id, url.to_string());
                }
            }
            Effect::Show(id) => {
                let w = self.win_of_tab(id);
                self.move_view(id, w);
                let rect = self.tab_view_rect(w, id);
                let radius = self.radius(w);
                let tabs_layer = self.win(w).expect("tab window exists").tabs_layer.clone();
                if let Some(v) = self.views.get_mut(&id) {
                    v.set_rect(rect, radius);
                    v.raise(&tabs_layer);
                    v.set_visible(true);
                    v.set_gpu_hidden(&tabs_layer, false);
                    tabs::set_background(v, false);
                    v.fade_in(&self.dcomp, FADE_MS);
                    if self.state.active_in(self.state.space_of(w)) == Some(id) {
                        self.focus(w, Target::Tab(id));
                    }
                }
                self.sample_theme_color(id);
            }
            Effect::Hide(id) => {
                let bg = self.bg_render(id);
                if let Some(v) = self.views.get(&id) {
                    if !bg {
                        tabs::set_background(v, true);
                    }
                }
                // Let the incoming page fade in over this one before hiding it.
                let hide = move |h: &mut Host| {
                    let owner = h.views.get(&id).map(|view| view.win);
                    let fullscreen_hidden = owner.and_then(|w| h.win(w)).is_some_and(|win| {
                        win.fullscreen.is_some() && h.state.active_in(h.state.space_of(win.id)) != Some(id)
                    });
                    if !h.state.is_visible_anywhere(id) || fullscreen_hidden
                    {
                        // Cache a thumbnail while the surface is still renderable:
                        // once set_visible(false) lands, CapturePreview goes blank.
                        h.capture_thumb(id);
                        let bg = h.bg_render(id);
                        let layer = owner.and_then(|w| h.win(w).map(|win| win.tabs_layer.clone()));
                        let rect = owner.map(|w| h.tab_view_rect(w, id));
                        let radius = owner.map(|w| h.radius(w)).unwrap_or_default();
                        if let (Some(v), Some(layer)) = (h.views.get_mut(&id), layer) {
                            if bg {
                                if let Some(rect) = rect {
                                    v.set_rect(rect, radius);
                                }
                                v.set_gpu_hidden(&layer, true);
                            } else {
                                v.set_visible(false);
                            }
                        }
                        h.commit();
                    }
                };
                if crossfade {
                    self.after(FADE_MS as u32 + 30, hide);
                } else {
                    hide(self);
                }
            }
            Effect::Close(id) => {
                self.dirty_pdfs.remove(&id);
                crate::agent::activity::flush_tab(self, id);
                self.activity_titles.remove(&id);
                self.agent.metrics_override.remove(&id);
                self.agent.child_targets.retain(|(tab, _), _| *tab != id);
                self.dismiss_page_prompts_for_tab(id);
                self.tab_errors.remove(&id);
                self.history_last_visit.remove(&id);
                self.history_typed.remove(&id);
                self.creating.remove(&id);
                self.pw_identifiers.remove(&id);
                self.stop_find(id);
                self.finds.remove(&id);
                if let Some((_, deferral)) = self.adopt.remove(&id) {
                    unsafe {
                        let _ = deferral.Complete();
                    }
                }
                let keep_for_download = self.tab_has_active_download(id);
                let tabs_layer = self.views.get(&id).and_then(|view| self.win(view.win).map(|win| win.tabs_layer.clone()));
                if let Some(v) = self.views.remove(&id) {
                    if keep_for_download {
                        if let Some(layer) = tabs_layer {
                            let mut v = v;
                            v.set_visible(false);
                            v.set_gpu_hidden(&layer, true);
                            self.parked_views.insert(id, v);
                            eprintln!("[downloads] parked source tab {id}");
                        } else {
                            v.close_detached();
                        }
                    } else if let Some(layer) = tabs_layer {
                        v.close(&layer);
                    }
                }
                for win in self.wins.values_mut() {
                    if win.input.focus == Target::Tab(id) {
                        win.input.focus = Target::Ui;
                    }
                    if win.input.hover == Some(Target::Tab(id)) {
                        win.input.hover = None;
                    }
                }
            }
            Effect::Navigate(id, url) => {
                if crate::state::is_internal_url(url.as_str()) {
                    // Internal pages never live in a webview; nothing to do.
                } else if let Some(v) = self.views.get(&id) {
                    unsafe {
                        let _ = v.core.Navigate(&windows::core::HSTRING::from(url.as_str()));
                    }
                    self.focus(self.win_of_tab(id), Target::Tab(id));
                } else if self.creating.contains_key(&id) {
                    if let Some((_, w)) = self.creating.get(&id).cloned() {
                        self.creating.insert(id, (url.to_string(), w));
                    }
                }
            }
            Effect::Nav(id, nav) => {
                if nav == Nav::Back {
                    if let Some((failed, _)) = self.tab_errors.get(&id).cloned() {
                        if let Some(v) = self.views.get(&id) {
                            let core = v.core.clone();
                            unsafe {
                                let _ = core.CallDevToolsProtocolMethod(
                                    &windows::core::HSTRING::from("Page.getNavigationHistory"),
                                    &windows::core::HSTRING::from("{}"),
                                    &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, result| {
                                        if hr.is_err() {
                                            return Ok(());
                                        }
                                        let Ok(history) = serde_json::from_str::<Value>(&result) else {
                                            return Ok(());
                                        };
                                        let Some(current_index) = history["currentIndex"]
                                            .as_u64()
                                            .and_then(|index| usize::try_from(index).ok())
                                        else {
                                            return Ok(());
                                        };
                                        let Some(entries) = history["entries"].as_array() else {
                                            return Ok(());
                                        };
                                        let entry_id = entries
                                            .iter()
                                            .take(current_index)
                                            .rev()
                                            .find_map(|entry| {
                                                let url = entry["url"].as_str()?;
                                                if url == failed || url == "about:blank" || url.starts_with("data:") {
                                                    return None;
                                                }
                                                entry["id"].as_i64()
                                            });
                                        let Some(entry_id) = entry_id else {
                                            return Ok(());
                                        };
                                        defer(move |h| {
                                            let Some(v) = h.views.get(&id) else {
                                                return;
                                            };
                                            let params = json!({ "entryId": entry_id }).to_string();
                                            let _ = v.core.CallDevToolsProtocolMethod(
                                                &windows::core::HSTRING::from("Page.navigateToHistoryEntry"),
                                                &windows::core::HSTRING::from(params),
                                                &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(()))),
                                            );
                                        });
                                        Ok(())
                                    })),
                                );
                            }
                        }
                        return;
                    }
                }
                // On an error page Reload must retry the failed URL: the
                // webview itself sits on about:blank.
                if nav == Nav::Reload {
                    if let Some((failed, _)) = self.tab_errors.get(&id).cloned() {
                        if let Some(v) = self.views.get(&id) {
                            unsafe {
                                let _ = v.core.Navigate(&windows::core::HSTRING::from(failed));
                            }
                        }
                        return;
                    }
                }
                if let Some(v) = self.views.get(&id) {
                    unsafe {
                        let _ = match nav {
                            Nav::Back => v.core.GoBack(),
                            Nav::Forward => v.core.GoForward(),
                            Nav::Reload => v.core.Reload(),
                            Nav::Stop => v.core.Stop(),
                        };
                    }
                }
            }
            Effect::Focus(id) => {
                let w = self.win_of_tab(id);
                self.move_view(id, w);
                self.focus(w, Target::Tab(id));
            }
            Effect::FocusUi => self.focus(self.state.focused_window, Target::Ui),
            Effect::Suspend(id) => {
                if let Some(v) = self.views.get(&id) {
                    tabs::try_suspend(v);
                }
            }
            Effect::Relayout => {
                let windows: Vec<_> = self.wins.keys().copied().collect();
                for w in &windows {
                    self.sync_peek_on_collapse(*w);
                }
                self.layout_all(true);
                for w in windows {
                    if let Some(id) = self.visible_tab(w) {
                        self.sample_theme_color(id);
                    }
                }
            }
            Effect::Mute(id, muted) => {
                if let Some(v) = self.views.get(&id) {
                    tabs::set_muted(v, muted);
                }
            }
            Effect::Zoom(id, step) => {
                let applied = self.views.get(&id).and_then(|v| unsafe {
                    let mut current = 1.0;
                    v.ctl.ZoomFactor(&mut current).ok()?;
                    let zoom = next_zoom(current, step);
                    v.ctl.SetZoomFactor(zoom).ok()?;
                    Some(zoom)
                });
                if let Some(zoom) = applied {
                    self.remember_user_site_zoom(id, zoom);
                    self.send_for_tab(id, json!({ "kind": "zoom", "tab": id, "percent": (zoom * 100.0).round() as i32 }));
                }
            }
            Effect::Theme => {
                self.apply_theme();
                self.after(200, |h| {
                    let windows: Vec<_> = h.wins.keys().copied().collect();
                    for w in windows {
                        if let Some(id) = h.visible_tab(w) {
                            h.sample_theme_color(id);
                        }
                    }
                });
            }
            Effect::DeleteProfileData(id) => {
                self.delete_profile_data(&id);
            }
            Effect::OpenPdf => self.open_pdf_dialog(self.state.focused_window),
            Effect::ToggleFullscreen => {
                let w = self.state.focused_window;
                if self.win(w).is_some_and(|win| win.fullscreen.is_some()) {
                    self.exit_fullscreen(w);
                } else {
                    self.enter_fullscreen(w, self.visible_tab(w));
                }
            }
            Effect::Print => {
                let w = self.state.focused_window;
                let Some(id) = self.visible_tab(w) else {
                    eprintln!("[print] Effect::Print window={w} has no visible tab");
                    return;
                };
                let Some(v) = self.views.get(&id) else {
                    eprintln!("[print] Effect::Print window={w} tab={id} has no view");
                    return;
                };
                let host_hwnd = self.win(w).map(|win| win.hwnd).unwrap_or_default();
                let (parent_result, parent_hwnd, focus_hwnd) = unsafe {
                    let mut parent = HWND::default();
                    let result = v.ctl.ParentWindow(&mut parent);
                    (result, parent, GetFocus())
                };
                eprintln!(
                    "[print] Effect::Print window={w} tab={id} view_window={} host_hwnd={host_hwnd:?} parent_hwnd={parent_hwnd:?} parent_result={parent_result:?} focus_hwnd={focus_hwnd:?}",
                    v.win
                );
                match v.core.cast::<ICoreWebView2_16>() {
                    Ok(core16) => match unsafe { core16.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM) } {
                        Ok(()) => eprintln!("[print] ShowPrintUI succeeded"),
                        Err(error) => eprintln!("[print] ShowPrintUI failed HRESULT=0x{:08X}: {error}", error.code().0 as u32),
                    },
                    Err(error) => eprintln!("[print] ICoreWebView2_16 cast failed HRESULT=0x{:08X}: {error}", error.code().0 as u32),
                }
            }
            Effect::Screenshot(id, mode) => {
                let w = self.views.get(&id).map(|view| view.win).unwrap_or_else(|| self.win_of_tab(id));
                self.screenshot(w, id, &mode, None);
            }
            Effect::OpenWindow(w) => self.open_window(w),
            Effect::FocusWindow(w) => {
                if let Some(hwnd) = self.win(w).map(|win| win.hwnd) {
                    unsafe {
                        if IsIconic(hwnd).as_bool() {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
            }
            Effect::Quit => self.quit(),
            Effect::Ui(name) => {
                let w = self.state.focused_window;
                if name == "focus-omnibox" && self.state.sidebar_collapsed_of(w) && !self.state.settings.nav_in_page {
                    self.set_peek(w, true);
                }
                self.focus(w, Target::Ui);
                self.send_to(w, json!({ "kind": "ui-action", "name": name }));
            }
        }
    }

    /// Applies the theme setting to the window frame and to pages (prefers-color-scheme).
    pub fn apply_theme(&self) {
        let mode = match self.state.settings.theme.as_str() {
            "light" => 1,
            "dark" => 2,
            _ => 0,
        };
        window::set_theme_override(mode);
        let scheme = match mode {
            1 => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            2 => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
            _ => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
        };
        let apply_scheme = |core: &ICoreWebView2| unsafe {
            if let Ok(profile) = core.cast::<ICoreWebView2_13>().and_then(|c| c.Profile()) {
                let _ = profile.SetPreferredColorScheme(scheme);
            }
        };
        for win in self.wins.values() {
            window::apply_theme(win.hwnd);
            window::apply_backdrop(win.hwnd, &self.state.settings.material);
            if let Some(ui) = win.ui.as_ref() {
                apply_scheme(&ui.core);
            }
        }
        for view in self.views.values() {
            apply_scheme(&view.core);
        }
    }

    pub fn focus(&mut self, w: WindowId, target: Target) {
        if let Some(win) = self.win_mut(w) {
            win.input.focus = target;
        }
        match target {
            Target::Ui => {
                if let Some(ui) = self.win(w).and_then(|win| win.ui.as_ref()) {
                    ui.focus();
                }
            }
            Target::Tab(id) => {
                if let Some(v) = self.views.get(&id) {
                    v.focus();
                }
            }
            Target::Popup => {
                if let Some(p) = self.win(w).and_then(|win| win.popup.as_ref()) {
                    p.view.focus();
                }
            }
        }
    }

    pub fn view_of(&self, w: WindowId, target: Target) -> Option<&View> {
        match target {
            Target::Ui => self.win(w)?.ui.as_ref(),
            Target::Tab(id) => self.views.get(&id),
            Target::Popup => self.win(w)?.popup.as_ref().map(|p| &p.view),
        }
    }

    /// The tab whose page is currently on screen in one window.
    pub fn visible_tab(&self, w: WindowId) -> Option<TabId> {
        self.state.active_in(self.state.space_of(w)).filter(|id| self.views.get(id).is_some_and(|v| v.visible))
    }

    /// Moves a tab into a new window, preserving its live WebView.
    pub fn tear_off_tab(&mut self, id: TabId, at_cursor: bool) {
        let Some(t) = self.state.tab(id) else { return };
        if t.url == "mirage://split" {
            return;
        }
        let source = self.win(self.win_of_tab(id)).map(|win| win.hwnd);
        let Some(source) = source else { return };
        let mut placement = None;
        unsafe {
            let mut rc = RECT::default();
            if GetWindowRect(source, &mut rc).is_err() {
                return;
            }
            if at_cursor {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let width = rc.right - rc.left;
                let height = rc.bottom - rc.top;
                let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                if GetMonitorInfoW(monitor, &mut info).as_bool() {
                    let work = info.rcWork;
                    let mut x = pt.x - width / 2;
                    let mut y = pt.y - 20;
                    x = x.max(work.left).min((work.right - width).max(work.left));
                    y = y.max(work.top).min((work.bottom - height).max(work.top));
                    placement = Some(Placement { x, y, w: width, h: height, maximized: false });
                }
            }
        }
        self.dispatch(Action::MoveTabToNewWindow { id, placement });
    }

    pub fn shutdown(&mut self) {
        self.flush_agent_activity();
        self.writer.flush(&self.state.persistable());
        let views = std::mem::take(&mut self.views);
        for (_, v) in views {
            if let Some(win) = self.win(v.win) {
                v.close(&win.tabs_layer);
            }
        }
        for win in self.wins.values_mut() {
            if let Some(p) = win.popup.take() {
                p.view.close(&win.popup_layer);
            }
            if let Some(ui) = win.ui.take() {
                ui.close(&win.ui_layer);
            }
        }
    }
}

fn agent_offscreen_size(rect: (i32, i32), override_size: Option<(u32, u32)>) -> (i32, i32) {
    let Some((width, height)) = override_size else { return rect };
    (
        rect.0.max(i32::try_from(width).unwrap_or(i32::MAX)),
        rect.1.max(i32::try_from(height).unwrap_or(i32::MAX)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_offscreen_size_expands_to_metrics_override() {
        assert_eq!(agent_offscreen_size((640, 480), Some((1280, 800))), (1280, 800));
        assert_eq!(agent_offscreen_size((1280, 900), Some((640, 480))), (1280, 900));
        assert_eq!(agent_offscreen_size((640, 480), None), (640, 480));
    }

    #[test]
    fn zoom_steps_use_browser_levels_and_clamp() {
        assert_eq!(next_zoom(1.0, ZoomStep::In), 1.1);
        assert_eq!(next_zoom(1.1, ZoomStep::In), 1.25);
        assert_eq!(next_zoom(1.0, ZoomStep::Out), 0.9);
        assert_eq!(next_zoom(0.9, ZoomStep::Out), 0.8);
        assert_eq!(next_zoom(1.1005, ZoomStep::In), 1.25);
        assert_eq!(next_zoom(1.1005, ZoomStep::Out), 1.0);
        assert_eq!(next_zoom(5.0, ZoomStep::In), 5.0);
        assert_eq!(next_zoom(0.25, ZoomStep::Out), 0.25);
        assert_eq!(next_zoom(2.0, ZoomStep::Reset), 1.0);
    }

    thread_local! {
        static LOG: RefCell<Vec<&'static str>> = RefCell::new(Vec::new());
    }

    /// Re-entrant drain while HOST is borrowed must NOT re-post WM_APP_DRAIN:
    /// the re-post flood is what starved modal file dialogs of WM_PAINT.
    #[test]
    fn drain_does_not_repost_when_host_borrowed() {
        HOST.with(|h| {
            let _guard = h.borrow_mut();
            defer(|_| {});
            drain();
            assert!(
                !DRAIN_POSTED.with(|p| p.get()),
                "no WM_APP_DRAIN re-post while the host is borrowed (no spin)"
            );
            assert_eq!(QUEUE.with(|q| q.borrow().len()), 1, "job preserved for the outer frame");
        });
        // Once the borrow drops, the next drain consumes the job normally.
        drain();
        assert_eq!(QUEUE.with(|q| q.borrow().len()), 0);
    }

    /// Unborrowed (modal) work runs with HOST free, and a nested drain never
    /// starts a second modal job while one is active.
    #[test]
    fn unborrowed_runs_without_host_and_never_nested() {
        run_unborrowed(|| {
            assert!(
                HOST.with(|h| h.try_borrow_mut().is_ok()),
                "modal job runs with HOST completely unborrowed"
            );
            LOG.with(|l| l.borrow_mut().push("first-start"));
            run_unborrowed(|| {
                LOG.with(|l| l.borrow_mut().push("second"));
            });
            // A re-entrant drain (the modal dialog's message pump) must not start it.
            drain();
            assert!(
                !LOG.with(|l| l.borrow().contains(&"second")),
                "nested drain must not pop a second modal job while MODAL_ACTIVE"
            );
            LOG.with(|l| l.borrow_mut().push("first-end"));
        });
        drain();
        assert_eq!(
            LOG.with(|l| l.borrow().clone()),
            vec!["first-start", "first-end", "second"],
            "the queued modal job runs after the active one finishes"
        );
    }
}
