//! Pure browser state machine: `State::reduce(Action) -> Vec<Effect>`. No Tauri calls in here,
//! which keeps it unit-testable and lets `browser.rs` apply effects outside the state lock.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::omnibox;

mod tab_drop;

pub type TabId = u64;
pub type SpaceId = u64;
pub type WindowId = u64;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub id: WindowId,
    pub space: SpaceId,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub placement: Option<Placement>,
}

/// Keep in sync with `--inset`, `--sidebar-w` and `--radius` in src/styles.css.
pub const INSET: f64 = 8.0;
/// Height of the top bar above the page (window controls, optional navigation bar).
pub const TOPBAR: f64 = 40.0;
pub const SIDEBAR_WIDTH: f64 = 248.0;
pub const RADIUS: f64 = 8.0;
/// Gap between split-view panes. Keep in sync with `--split-gap` in src/styles.css.
pub const SPLIT_GAP: f64 = 8.0;
const MAX_CLOSED: usize = 25;
/// Background tabs with a webview beyond this count are discarded, least recently used first.
pub const MAX_LIVE: usize = 8;
const HUES: [u16; 6] = [262, 200, 152, 24, 340, 46];

/// Internal chrome pages (settings, downloads) render in the UI layer, not in a webview.
pub fn is_internal_url(url: &str) -> bool {
    url.starts_with("mirage://")
}

/// Only complete, navigable pairs can be saved or restored.
pub(crate) fn split_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    match url.scheme() {
        "http" | "https" | "file" => Some(url),
        "mirage" if matches!(url.host_str(), Some("settings" | "downloads" | "bookmarks" | "history")) => Some(url),
        _ => None,
    }
}

/// Sidebar/omnibox title for internal pages.
pub fn internal_title(url: &str) -> &'static str {
    if url.starts_with("mirage://settings") {
        "Settings"
    } else if url.starts_with("mirage://downloads") {
        "Downloads"
    } else if url.starts_with("mirage://bookmarks") {
        "Bookmarks"
    } else if url.starts_with("mirage://history") {
        "History"
    } else if url.starts_with("mirage://split") {
        "Split View"
    } else {
        "Mirage"
    }
}

/// The internal page root of a mirage:// URL ("mirage://settings" or "mirage://downloads").
pub fn internal_root(url: &str) -> &str {
    if url.starts_with("mirage://settings") {
        "mirage://settings"
    } else if url.starts_with("mirage://downloads") {
        "mirage://downloads"
    } else if url.starts_with("mirage://bookmarks") {
        "mirage://bookmarks"
    } else if url.starts_with("mirage://history") {
        "mirage://history"
    } else if url.starts_with("mirage://split") {
        "mirage://split"
    } else {
        url
    }
}

/// Documents that must never hibernate: losing the webview loses unsaved work.
/// Covers the PDF editor, .pdf files, local files, internal pages, and the
/// interactive document/editor hosts users edit in for hours.
pub fn is_protected_document(url: &str) -> bool {
    if is_internal_url(url) || url.starts_with("file://") || url.starts_with("https://mirage.pdf/") {
        return true;
    }
    let Ok(u) = Url::parse(url) else { return false };
    let path = u.path().to_ascii_lowercase();
    if path.ends_with(".pdf") {
        return true;
    }
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    matches!(
        host.as_str(),
        "docs.google.com"
            | "drive.google.com"
            | "sheets.google.com"
            | "slides.google.com"
            | "notion.so"
            | "www.notion.so"
            | "craft.do"
            | "docs.craft.do"
            | "figma.com"
            | "www.figma.com"
            | "excalidraw.com"
            | "overleaf.com"
            | "www.overleaf.com"
            | "miro.com"
            | "onedrive.live.com"
            | "word.office.com"
            | "excel.office.com"
            | "powerpoint.office.com"
    )
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Life {
    /// Has a webview (visible or hidden).
    Live,
    /// Webview exists but is frozen by WebView2.
    Suspended,
    /// No webview. Recreated from `url` on activation.
    #[default]
    Discarded,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub id: TabId,
    pub space: SpaceId,
    /// Global icon-tile tab at the very top of the sidebar (shared across all spaces).
    #[serde(default)]
    pub essential: bool,
    #[serde(default)]
    pub pinned: bool,
    /// Home URL of an essential or pinned tab; "closing" unloads it and resets to this.
    #[serde(default)]
    pub pinned_url: Option<String>,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub favicon: Option<String>,
    /// Sampled top-of-page / theme-color RGB for Aside-style seamless top bar.
    #[serde(default)]
    pub theme_color: Option<[u8; 3]>,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub can_go_back: bool,
    #[serde(default)]
    pub can_go_forward: bool,
    #[serde(default)]
    pub audible: bool,
    #[serde(skip)]
    pub downloading: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub life: Life,
    /// Unix ms of the last time this tab was shown or hidden.
    #[serde(default)]
    pub last_active: u64,
    /// User-chosen exemption from hibernation (never suspended or discarded).
    #[serde(default)]
    pub keep_awake: bool,
    /// Tab whose `window.open` created this one; closing returns there.
    #[serde(skip)]
    pub opener: Option<TabId>,
    /// User profile this essential belongs to (None = Personal). Only meaningful for essentials.
    #[serde(default)]
    pub essential_profile: Option<String>,
    /// Only user tabs with known provenance can surface on Space Home.
    /// Old sessions, agent tabs and tabs carried across profiles opt out.
    #[serde(default)]
    home_eligible: bool,
}

/// Agent ownership of a task space (the ego bindings contract).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentSpace {
    /// Agent display name from the connection hello.
    pub agent: String,
    /// "agent" | "agentDelegatedToUser"
    pub ownership: String,
    /// Reason key while delegated (e.g. "manual_takeover").
    pub reason: Option<String>,
    /// User-visible progress text (setAgentTaskState).
    pub status: String,
}

impl Default for AgentSpace {
    fn default() -> Self {
        Self { agent: String::new(), ownership: "agent".into(), reason: None, status: String::new() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    pub hue: u16,
    #[serde(default)]
    pub active: Option<TabId>,
    /// WebView2 profile name for this space's tabs; None = the personal profile.
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub private: bool,
    /// Set while an agent owns this space as a task space; None = user space.
    #[serde(default)]
    pub agent: Option<AgentSpace>,
    #[serde(default)]
    pub finished_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Closed {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub space: SpaceId,
    #[serde(default)]
    home_eligible: bool,
}

/// A user profile (Arc-style): own cookies/storage, Essentials, passwords and extensions.
/// Personal is implicit (profile key None / "") and never appears in this list.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    pub id: String,
    pub name: String,
}

/// Two tabs shown side by side in one window (split view).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Split {
    pub left: TabId,
    pub right: TabId,
    pub ratio: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub spaces: Vec<Space>,
    pub current_space: SpaceId,
    #[serde(default)]
    pub windows: Vec<WindowState>,
    #[serde(default)]
    pub focused_window: WindowId,
    /// Global order. The sidebar shows a space's pinned tabs first, then its Today tabs.
    pub tabs: Vec<Tab>,
    pub next_id: u64,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub closed: Vec<Closed>,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub profiles: Vec<UserProfile>,
    #[serde(default)]
    pub splits: Vec<Split>,
    #[serde(skip)]
    pub restarted_agent_spaces: Vec<SpaceId>,
    #[serde(skip)]
    tab_undo: Option<tab_drop::TabUndo>,
    #[serde(skip)]
    undo_generation: u64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum CommandPalette {
    Classic,
    Afterglow,
    /// Also catches the "current" id saved by 0.15.0.
    #[default]
    #[serde(other)]
    Drift,
}

/// User preferences (persisted with the session).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// "system" | "light" | "dark"
    pub theme: String,
    /// Window backdrop material: "solid" | "mica" | "acrylic"
    pub material: String,
    /// Navigation bar (back/forward/reload, address, extensions) in the top bar instead of the sidebar.
    pub nav_in_page: bool,
    /// Top bar look when `nav_in_page` is true: "framed" | "adaptive" (flush, matches site colour).
    pub nav_style: String,
    pub command_palette: CommandPalette,
    /// Strength of the space colour tint, 0..1.
    pub tint: f64,
    /// Browser chrome font family (empty = Mirage's default Segoe UI stack).
    #[serde(default)]
    pub ui_font: String,
    /// "google" | "bing" | "duckduckgo" | "brave"
    pub search: String,
    /// Fetch search-engine suggestions as the user types in the omnibox.
    #[serde(default = "default_true")]
    pub search_suggestions: bool,
    /// Prompt to save or update logins when submitting forms.
    #[serde(default = "default_true")]
    pub save_passwords: bool,
    /// Screenshot behavior: "both" | "copy" | "save"
    #[serde(default = "default_screenshot_action")]
    pub screenshot_action: String,
    /// Custom screenshot directory (empty = default `Pictures\Mirage`).
    #[serde(default)]
    pub screenshot_dir: String,
    /// Allow AI agents to connect over the agent pipe.
    #[serde(default = "default_true")]
    pub agents_enabled: bool,
    /// Custom download directory (empty = the user's Downloads folder).
    #[serde(default)]
    pub download_dir: String,
    /// Ask where to save each download (native save dialog).
    #[serde(default)]
    pub download_ask: bool,
    /// Open the downloads panel automatically when a download starts.
    #[serde(default = "default_true")]
    pub download_open_panel: bool,
    /// Reduce interface motion (transitions/animations become instant).
    #[serde(default)]
    pub reduce_motion: bool,
    /// Which profile external links from other apps open in:
    /// "current" (active non-agent Space's profile), "personal", or a user profile id.
    #[serde(default = "default_external_link_profile")]
    pub external_link_profile: String,
}

fn default_external_link_profile() -> String {
    "current".into()
}

fn default_true() -> bool {
    true
}

fn default_screenshot_action() -> String {
    "both".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            material: "mica".into(),
            nav_in_page: false,
            nav_style: "framed".into(),
            command_palette: CommandPalette::Drift,
            tint: 0.5,
            ui_font: String::new(),
            search: "google".into(),
            search_suggestions: true,
            save_passwords: true,
            screenshot_action: "both".into(),
            screenshot_dir: String::new(),
            agents_enabled: true,
            download_dir: String::new(),
            download_ask: false,
            download_open_panel: true,
            reduce_motion: false,
            external_link_profile: "current".into(),
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            spaces: vec![Space {
                id: 1,
                name: "Personal".into(),
                hue: HUES[0],
                active: None,
                profile: None,
                private: false,
                agent: None,
                finished_at: None,
            }],
            current_space: 1,
            windows: vec![WindowState { id: 1, space: 1, sidebar_collapsed: false, placement: None }],
            focused_window: 1,
            tabs: Vec::new(),
            next_id: 2,
            sidebar_collapsed: false,
            closed: Vec::new(),
            settings: Settings::default(),
            profiles: Vec::new(),
            splits: Vec::new(),
            restarted_agent_spaces: Vec::new(),
            tab_undo: None,
            undo_generation: 0,
        }
    }
}

/// True when a WebView2 profile id belongs to an agent (`agent-*`).
pub fn is_agent_profile(p: &Option<String>) -> bool {
    p.as_deref().is_some_and(|p| p.starts_with("agent-"))
}

impl Space {
    pub fn is_private(&self) -> bool {
        self.private
    }

    /// Agent-owned or agent-profiled space: hidden from the user's space bar, automation-driven.
    pub fn is_agent(&self) -> bool {
        self.agent.is_some() || is_agent_profile(&self.profile)
    }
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
    Find,
    FindNext,
    FindPrev,
    Print,
    ToggleFullscreen,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    TogglePin { id: Option<TabId> },
    ToggleEssential { id: Option<TabId> },
    ForceCloseTab { id: TabId },
    /// Drag & drop: place `id` before `before` (or at the end of the section) as essential/pinned/today.
    Move { id: TabId, before: Option<TabId>, pinned: bool, #[serde(default)] essential: bool },
    Duplicate { id: TabId },
    ResetPinned { id: TabId },
    MoveToSpace { id: TabId, space: SpaceId },
    ReopenClosed,
    ClearToday,
    DropOnSpace { id: TabId, space: SpaceId },
    SplitAtEdge { id: TabId, active: TabId, left: bool },
    UndoTabChange { token: u64 },
    DismissTabUndo { token: u64 },
    NewSpace {
        name: Option<String>,
        #[serde(default)]
        profile: Option<String>,
    },
    SwitchSpace { id: SpaceId },
    SwitchSpaceIndex { index: usize },
    UpdateSpace { id: SpaceId, name: Option<String>, hue: Option<u16> },
    DeleteSpace { id: SpaceId },
    ToggleSidebar,
    FocusOmnibox,
    FocusContent,
    CommandBar,
    UpdateSettings { patch: serde_json::Value },
    ToggleMute { id: Option<TabId> },
    CopyUrl,
    OpenPdf,
    OpenSettings,
    /// Spaces overview overlay (Ctrl+Shift+O).
    SpacesOverview,
    /// Downloads page (Ctrl+J).
    DownloadsPage,
    /// Toggle the hibernation exemption of a tab (default: active).
    ToggleKeepAwake { id: Option<TabId> },
    #[serde(skip)]
    SetTabDownloading { id: TabId, on: bool },
    /// Open an internal mirage:// page (settings/downloads) as a real tab.
    OpenInternal { url: String },
    /// A link or file opened from another app: routed to the profile chosen in Settings.
    OpenExternal { url: String },
    /// "visible" | "full" | "region"
    Screenshot { mode: String },
    /// Hibernation pass (sent by a timer): suspend, then discard, idle background tabs.
    Sweep { now: u64, suspend_after: u64, discard_after: u64 },
    // ---- agent task spaces (ego bindings) ----
    /// createTaskSpace: a new agent-owned Space. Never switches `current_space`.
    AgentNewSpace { agent: String, name: String, profile: Option<String> },
    /// claimTaskSpace: a user Space becomes agent-owned (id, tabs and profile kept).
    AgentClaimSpace { agent: String, id: SpaceId, name: Option<String> },
    /// completeTaskSpace: agent ownership ends; the Space stays, now user-owned.
    AgentCompleteSpace { id: SpaceId },
    /// closeTaskSpace: remove the Space and its tabs.
    AgentCloseSpace { id: SpaceId },
    /// Startup/settings cleanup of finished agent-profile Spaces.
    #[serde(skip)]
    PruneAgentSpaces { before: u64 },
    /// Delete every Space belonging to a profile.
    #[serde(skip)]
    DeleteSpacesOfProfile { profile: String },
    /// handOffTaskSpace / user takeover request: control goes to the user.
    AgentHandOff { id: SpaceId, reason: String },
    /// takeOverTaskSpace / give-back: control returns to the agent.
    AgentTakeOver { id: SpaceId },
    /// setAgentTaskState progress text.
    AgentSetStatus { id: SpaceId, status: String },
    /// Agent opens a tab in a space without touching `current_space`.
    AgentNewTab { space: SpaceId, url: String },
    /// Agent activates a tab inside its space (never switches `current_space`).
    AgentActivateTab { space: SpaceId, id: TabId },
    /// Agent closes a tab inside its space.
    AgentCloseTab { id: TabId },
    /// Ctrl+\: split the active tab with a picker pane, or dissolve the split.
    SplitView,
    /// Pair the active tab with existing tab `id`.
    SplitWith { id: TabId },
    /// Replace `replace` (e.g. a mirage://split picker) in its split with existing tab `with`.
    SplitReplace { replace: TabId, with: TabId },
    /// Dissolve the split containing `id` (default: active).
    Unsplit { id: Option<TabId> },
    /// Swap the two panes of the split containing `id` (default: active).
    SwapSplit { id: Option<TabId> },
    /// Restore two Today tabs together, without activating a lone pane first.
    OpenSplit { left: String, right: String, ratio: f64 },
    /// Set the active split's width ratio (clamped 0.20..=0.80).
    SetSplitRatio { ratio: f64 },
    /// Ctrl+N: open a new window.
    NewWindow,
    NewPrivateWindow,
    Quit,
    OpenWindow {
        #[serde(default)]
        placement: Option<Placement>,
    },
    MoveTabToNewWindow {
        id: TabId,
        #[serde(default)]
        placement: Option<Placement>,
    },
    CloseWindow { id: WindowId },
    SetWindowPlacement {
        id: WindowId,
        #[serde(default)]
        placement: Option<Placement>,
    },
    /// Move a tab into its own new window (no closed-list record).
    DetachTab { id: TabId },
    // ---- user profiles ----
    CreateProfile {
        name: String,
        #[serde(default, rename = "moveSpace")]
        move_space: Option<SpaceId>,
    },
    RenameProfile { id: String, name: String },
    DeleteProfile { id: String },
    SetSpaceProfile { space: SpaceId, profile: Option<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomStep {
    In,
    Out,
    Reset,
}

#[derive(Debug, PartialEq)]
pub enum Effect {
    Create(TabId, Url),
    Show(TabId),
    Hide(TabId),
    Close(TabId),
    Navigate(TabId, Url),
    Nav(TabId, Nav),
    Focus(TabId),
    /// Freeze a hidden tab's page (WebView2 TrySuspend).
    Suspend(TabId),
    Relayout,
    Mute(TabId, bool),
    Zoom(TabId, ZoomStep),
    /// Theme setting changed (window frame + page colour scheme).
    Theme,
    OpenPdf,
    Print,
    ToggleFullscreen,
    Screenshot(TabId, String),
    /// UI-only action, forwarded to the chrome webview (focusing it first).
    Ui(&'static str),
    /// Move keyboard focus to the chrome UI (internal pages have no webview).
    FocusUi,
    /// Delete a user profile's WebView2 data, vault and extension memberships.
    DeleteProfileData(String),
    OpenWindow(WindowId),
    FocusWindow(WindowId),
    Quit,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl State {
    /// Normalizes a state loaded from disk: nothing is live yet, ids are consistent.
    pub fn restored(mut self) -> Self {
        self.tab_undo = None;
        let private_spaces: std::collections::HashSet<SpaceId> =
            self.spaces.iter().filter(|space| space.is_private()).map(|space| space.id).collect();
        if !private_spaces.is_empty() {
            let private_tabs: std::collections::HashSet<TabId> = self
                .tabs
                .iter()
                .filter(|tab| private_spaces.contains(&tab.space))
                .map(|tab| tab.id)
                .collect();
            self.spaces.retain(|space| !private_spaces.contains(&space.id));
            self.tabs.retain(|tab| !private_spaces.contains(&tab.space));
            self.windows.retain(|window| !private_spaces.contains(&window.space));
            self.closed.retain(|closed| !private_spaces.contains(&closed.space));
            self.splits.retain(|split| !private_tabs.contains(&split.left) && !private_tabs.contains(&split.right));
        }
        if self.spaces.is_empty() {
            let id = self.next_id.max(1);
            self.next_id = id + 1;
            self.spaces.push(Space {
                id,
                name: "Personal".into(),
                hue: HUES[0],
                active: None,
                profile: None,
                private: false,
                agent: None,
                finished_at: None,
            });
            self.current_space = id;
        }
        let spaces: Vec<SpaceId> = self.spaces.iter().map(|s| s.id).collect();
        let now = now_ms();
        self.restarted_agent_spaces = self
            .spaces
            .iter()
            .filter(|space| space.agent.is_some())
            .map(|space| space.id)
            .collect();
        for space in &mut self.spaces {
            space.agent = None;
            if is_agent_profile(&space.profile) && space.finished_at.is_none() {
                space.finished_at = Some(now);
            }
        }
        let first = spaces[0];
        if !spaces.contains(&self.current_space) {
            self.current_space = first;
        }
        let mut window_spaces = Vec::new();
        self.windows.retain(|window| {
            if !spaces.contains(&window.space) || window_spaces.contains(&window.space) {
                false
            } else {
                window_spaces.push(window.space);
                true
            }
        });
        for t in &mut self.tabs {
            t.life = Life::Discarded;
            t.loading = false;
            t.audible = false;
            t.downloading = false;
            t.can_go_back = false;
            t.can_go_forward = false;
            if t.essential {
                t.pinned = false;
            }
            if !spaces.contains(&t.space) {
                t.home_eligible = false;
                t.space = first;
            }
        }
        let max_id = self
            .tabs
            .iter()
            .map(|t| t.id)
            .chain(spaces.iter().copied())
            .chain(self.windows.iter().map(|window| window.id))
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(max_id + 1);
        if self.windows.is_empty() {
            let id = self.next_id();
            self.windows.push(WindowState {
                id,
                space: self.current_space,
                sidebar_collapsed: self.sidebar_collapsed,
                placement: None,
            });
            self.focused_window = id;
        }
        if !self.windows.iter().any(|window| window.id == self.focused_window) {
            self.focused_window = self.windows[0].id;
        }
        let focused = self.windows.iter().find(|window| window.id == self.focused_window).expect("focused window exists");
        self.current_space = focused.space;
        self.sidebar_collapsed = focused.sidebar_collapsed;
        let excess = self.closed.len().saturating_sub(MAX_CLOSED);
        self.closed.drain(..excess);
        let tabs = &self.tabs;
        for s in &mut self.spaces {
            s.active = s.active.filter(|a| tabs.iter().any(|t| t.id == *a && (t.essential || t.space == s.id)));
        }
        if self.settings.nav_style == "aside" {
            self.settings.nav_style = "adaptive".into();
        } else if self.settings.nav_style != "adaptive" {
            self.settings.nav_style = "framed".into();
        }
        if !matches!(self.settings.material.as_str(), "solid" | "mica" | "acrylic") {
            self.settings.material = "mica".into();
        }
        // Prune broken splits: missing tabs, self-pairs, a tab in two splits, bad ratios.
        let mut seen: Vec<TabId> = Vec::new();
        let existing: std::collections::HashSet<TabId> = self.tabs.iter().map(|t| t.id).collect();
        self.splits.retain(|s| {
            let ok = s.left != s.right
                && existing.contains(&s.left)
                && existing.contains(&s.right)
                && !seen.contains(&s.left)
                && !seen.contains(&s.right);
            if ok {
                seen.push(s.left);
                seen.push(s.right);
            }
            ok
        });
        for s in &mut self.splits {
            s.ratio = s.ratio.clamp(0.20, 0.80);
        }
        // Leftover split-picker tabs without a valid split are dropped.
        let in_split: Vec<TabId> = self.splits.iter().flat_map(|s| [s.left, s.right]).collect();
        self.tabs.retain(|t| t.url != "mirage://split" || in_split.contains(&t.id));
        self
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn space_mut(&mut self, id: SpaceId) -> Option<&mut Space> {
        self.spaces.iter_mut().find(|s| s.id == id)
    }

    pub fn space(&self, id: SpaceId) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == id)
    }

    /// The WebView2 profile key a tab belongs to: essentials use their own
    /// profile, other tabs their Space's. None/"" = Personal.
    pub fn tab_profile(&self, tab: &Tab) -> Option<String> {
        if tab.essential {
            tab.essential_profile.clone()
        } else {
            self.space(tab.space).and_then(|s| s.profile.clone())
        }
    }

    pub fn persistable(&self) -> Self {
        let mut state = self.clone();
        state.tab_undo = None;
        let private_spaces: std::collections::HashSet<SpaceId> =
            state.spaces.iter().filter(|space| space.is_private()).map(|space| space.id).collect();
        let private_tabs: std::collections::HashSet<TabId> = state
            .tabs
            .iter()
            .filter(|tab| private_spaces.contains(&tab.space))
            .map(|tab| tab.id)
            .collect();
        state.spaces.retain(|space| !private_spaces.contains(&space.id));
        state.tabs.retain(|tab| !private_spaces.contains(&tab.space));
        state.windows.retain(|window| !private_spaces.contains(&window.space));
        state.closed.retain(|closed| !private_spaces.contains(&closed.space));
        state.splits.retain(|split| !private_tabs.contains(&split.left) && !private_tabs.contains(&split.right));
        if state.spaces.is_empty() {
            let max_id = state
                .tabs
                .iter()
                .map(|tab| tab.id)
                .chain(state.windows.iter().map(|window| window.id))
                .max()
                .unwrap_or(0);
            let id = state.next_id.max(max_id + 1).max(1);
            state.next_id = id + 1;
            state.spaces.push(Space {
                id,
                name: "Personal".into(),
                hue: HUES[0],
                active: None,
                profile: None,
                private: false,
                agent: None,
                finished_at: None,
            });
        }
        if state.windows.is_empty() {
            let max_id = state
                .tabs
                .iter()
                .map(|tab| tab.id)
                .chain(state.spaces.iter().map(|space| space.id))
                .max()
                .unwrap_or(0);
            state.next_id = state.next_id.max(max_id + 1);
            state.current_space = state.spaces[0].id;
            state.focused_window = state.next_id;
        } else {
            let focus = state
                .windows
                .iter()
                .find(|window| window.id == state.focused_window)
                .unwrap_or(&state.windows[0]);
            state.focused_window = focus.id;
            state.current_space = focus.space;
            state.sidebar_collapsed = focus.sidebar_collapsed;
        }
        state
    }

    /// The profile of the current Space (None = Personal).
    pub fn current_profile(&self) -> Option<String> {
        self.space(self.current_space).and_then(|s| s.profile.clone())
    }

    pub fn profile_name(&self, id: &Option<String>) -> String {
        match id {
            None => "Personal".into(),
            Some(id) => self.profiles.iter().find(|p| &p.id == id).map(|p| p.name.clone()).unwrap_or_else(|| "Personal".into()),
        }
    }

    /// Whether two spaces share a WebView2 profile (tabs may only move between them).
    fn same_profile(&self, a: SpaceId, b: SpaceId) -> bool {
        match (self.space(a), self.space(b)) {
            (Some(x), Some(y)) => x.profile == y.profile && x.private == y.private,
            _ => false,
        }
    }

    pub fn sync_focused(&mut self) {
        if let Some(window) = self.windows.iter_mut().find(|window| window.id == self.focused_window) {
            window.space = self.current_space;
            window.sidebar_collapsed = self.sidebar_collapsed;
        }
    }

    pub fn space_of(&self, id: WindowId) -> SpaceId {
        if id == self.focused_window {
            self.current_space
        } else {
            self.windows.iter().find(|window| window.id == id).map_or(self.current_space, |window| window.space)
        }
    }

    pub fn sidebar_collapsed_of(&self, id: WindowId) -> bool {
        if id == self.focused_window {
            self.sidebar_collapsed
        } else {
            self.windows.iter().find(|window| window.id == id).is_some_and(|window| window.sidebar_collapsed)
        }
    }

    pub fn spaces_shown_elsewhere(&self, id: WindowId) -> Vec<SpaceId> {
        if self
            .windows
            .iter()
            .find(|window| window.id == id)
            .is_some_and(|window| self.space(window.space).is_some_and(Space::is_private))
        {
            return Vec::new();
        }
        self.windows
            .iter()
            .filter(|window| window.id != id && !self.space(window.space).is_some_and(Space::is_private))
            .map(|window| window.space)
            .collect()
    }

    pub fn focus_window(&mut self, id: WindowId) -> bool {
        if !self.windows.iter().any(|window| window.id == id) {
            return false;
        }
        self.sync_focused();
        let Some((space, sidebar_collapsed)) = self
            .windows
            .iter()
            .find(|window| window.id == id)
            .map(|window| (window.space, window.sidebar_collapsed))
        else {
            return false;
        };
        self.focused_window = id;
        self.current_space = space;
        self.sidebar_collapsed = sidebar_collapsed;
        true
    }

    pub fn window_of_space(&self, space: SpaceId) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|window| {
                if window.id == self.focused_window {
                    self.current_space == space
                } else {
                    window.space == space
                }
            })
            .map(|window| window.id)
    }

    pub fn window_of_tab(&self, tab: TabId) -> Option<WindowId> {
        if self.visible_tabs_in(self.current_space).contains(&tab) {
            return Some(self.focused_window);
        }
        self.windows
            .iter()
            .find(|window| window.id != self.focused_window && self.visible_tabs_in(window.space).contains(&tab))
            .map(|window| window.id)
    }

    /// The active tab in `space`.
    pub fn active_in(&self, space: SpaceId) -> Option<TabId> {
        self.space(space)?.active
    }

    /// The active tab of the current space.
    pub fn active(&self) -> Option<TabId> {
        self.active_in(self.current_space)
    }

    fn set_active(&mut self, space: SpaceId, id: Option<TabId>) {
        if let Some(s) = self.space_mut(space) {
            s.active = id;
        }
    }

    /// The split a tab belongs to, if any.
    pub fn split_of(&self, id: TabId) -> Option<&Split> {
        self.splits.iter().find(|s| s.left == id || s.right == id)
    }

    /// The split containing the active tab in `space`, if any.
    pub fn active_split_in(&self, space: SpaceId) -> Option<&Split> {
        let split = self.active_in(space).and_then(|active| self.split_of(active))?;
        let belongs_to_space = |id| self.tab(id).is_some_and(|tab| tab.essential || tab.space == space);
        (belongs_to_space(split.left) && belongs_to_space(split.right)).then_some(split)
    }

    /// The split containing the active tab, if any.
    pub fn active_split(&self) -> Option<&Split> {
        self.active_split_in(self.current_space)
    }

    pub fn visible_tabs_in(&self, space: SpaceId) -> Vec<TabId> {
        match self.active_split_in(space) {
            Some(s) => vec![s.left, s.right],
            None => self.active_in(space).into_iter().collect(),
        }
    }

    /// Tabs visible right now: both panes of the active split, or just the active tab.
    pub fn visible_tabs(&self) -> Vec<TabId> {
        self.visible_tabs_in(self.current_space)
    }

    pub fn visible_tabs_all(&self) -> Vec<TabId> {
        let mut tabs = Vec::new();
        for window in &self.windows {
            let space = if window.id == self.focused_window { self.current_space } else { window.space };
            for id in self.visible_tabs_in(space) {
                if !tabs.contains(&id) {
                    tabs.push(id);
                }
            }
        }
        tabs
    }

    /// Whether the tab is on screen right now.
    pub fn is_visible(&self, id: TabId) -> bool {
        self.visible_tabs().contains(&id)
    }

    pub fn is_visible_anywhere(&self, id: TabId) -> bool {
        self.visible_tabs_all().contains(&id)
    }

    /// Removes every split referencing any of `ids`. Returns true if the active split dissolved.
    fn remove_splits_for(&mut self, ids: &[TabId]) -> bool {
        let had_active = self.active_split().is_some();
        let before = self.splits.len();
        self.splits.retain(|s| !ids.contains(&s.left) && !ids.contains(&s.right));
        before != self.splits.len() && had_active && self.active_split().is_none()
    }

    /// Creates/shows one tab's webview if needed (no focus or active change).
    fn show_one(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        let Some(t) = self.tab_mut(id) else { return };
        t.last_active = now_ms();
        if is_internal_url(&t.url) {
            t.loading = false;
            t.life = Life::Live;
            return;
        }
        if t.life == Life::Discarded {
            t.loading = true;
            let url = Url::parse(&t.url).unwrap_or_else(|_| omnibox::resolve(&t.url));
            fx.push(Effect::Create(id, url));
        } else {
            fx.push(Effect::Show(id));
        }
        t.life = Life::Live;
    }

    /// The visible tab, if it has a webview.
    pub fn active_live(&self) -> Option<TabId> {
        let id = self.active()?;
        self.tab(id).filter(|t| t.life != Life::Discarded).map(|t| t.id)
    }

    /// Sidebar order for a space: global Essentials first, then the space's Pinned, then Today.
    pub fn space_list(&self, space: SpaceId) -> Vec<TabId> {
        let list_profile = self.space(space).and_then(|s| s.profile.clone());
        let essentials = self.tabs.iter().filter(|t| t.essential && t.essential_profile == list_profile);
        let in_space = |pinned: bool| self.tabs.iter().filter(move |t| !t.essential && t.space == space && t.pinned == pinned);
        essentials.chain(in_space(true)).chain(in_space(false)).map(|t| t.id).collect()
    }

    fn neighbor(&self, id: TabId) -> Option<TabId> {
        let tab = self.tab(id)?;
        let space = if tab.essential { self.current_space } else { tab.space };
        let list = self.space_list(space);
        let i = list.iter().position(|t| *t == id)?;
        list.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))).copied()
    }

    fn essential_end(&self) -> usize {
        let cur = self.current_profile();
        self.tabs.iter().rposition(|t| t.essential && t.essential_profile == cur).map_or_else(
            || self.tabs.iter().position(|t| !t.essential).unwrap_or(self.tabs.len()),
            |i| i + 1,
        )
    }

    /// Vec index where a tab of `space` lands at the top of Today (or end of Pinned).
    fn section_index(&self, space: SpaceId, pinned: bool) -> usize {
        let pos = if pinned {
            self.tabs
                .iter()
                .rposition(|t| !t.essential && t.space == space && t.pinned)
                .map(|i| i + 1)
                .or_else(|| self.tabs.iter().position(|t| !t.essential && t.space == space))
        } else {
            self.tabs
                .iter()
                .position(|t| !t.essential && t.space == space && !t.pinned)
                .or_else(|| self.tabs.iter().rposition(|t| !t.essential && t.space == space).map(|i| i + 1))
        };
        pos.unwrap_or_else(|| self.tabs.len().max(self.essential_end()))
    }

    pub fn is_adaptive(&self) -> bool {
        self.settings.nav_in_page && self.settings.nav_style == "adaptive"
    }

    pub fn content_left_for(&self, window: WindowId) -> f64 {
        if self.sidebar_collapsed_of(window) {
            if self.is_adaptive() { 0.0 } else { INSET }
        } else {
            SIDEBAR_WIDTH
        }
    }

    fn hide_active(&mut self, fx: &mut Vec<Effect>) {
        if let Some(prev) = self.active() {
            if let Some(t) = self.tab_mut(prev) {
                t.last_active = now_ms();
                if t.life != Life::Discarded {
                    fx.push(Effect::Hide(prev));
                }
            }
        }
    }

    /// Picks (or creates) the right non-agent Space for a link opened from another
    /// app, honouring `settings.external_link_profile`:
    /// "current"/empty/unknown = stay in the current profile (but never in an agent
    /// Space), "personal" = the Personal profile, anything else = that user profile.
    fn ensure_external_space(&mut self, fx: &mut Vec<Effect>) {
        let pref = self.settings.external_link_profile.trim();
        let desired: Option<Option<String>> = if pref.is_empty() || pref == "current" {
            None
        } else if pref == "personal" {
            Some(None)
        } else if self.profiles.iter().any(|p| p.id == pref) {
            Some(Some(pref.to_string()))
        } else {
            None
        };
        let Some(target) = desired else {
            // Current profile — but external links never land in an agent Space.
            if self.space(self.current_space).is_some_and(|s| s.is_agent()) {
                if let Some(sid) = self.spaces.iter().find(|s| !s.is_agent()).map(|s| s.id) {
                    self.switch_space(sid, fx);
                }
            }
            return;
        };
        let already = self
            .space(self.current_space)
            .is_some_and(|s| !s.is_agent() && s.profile.as_deref() == target.as_deref());
        if already {
            return;
        }
        if let Some(sid) = self
            .spaces
            .iter()
            .find(|s| !s.is_agent() && s.profile.as_deref() == target.as_deref())
            .map(|s| s.id)
        {
            self.switch_space(sid, fx);
        } else {
            // The target profile has no Space yet: create one named after it.
            let id = self.next_id();
            let name = match &target {
                None => "Personal".to_string(),
                Some(pid) => self
                    .profiles
                    .iter()
                    .find(|p| p.id == *pid)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Personal".into()),
            };
            let hue = HUES[self.spaces.len() % HUES.len()];
        self.spaces.push(Space { id, name, hue, active: None, profile: target, private: false, agent: None, finished_at: None });
            self.switch_space(id, fx);
        }
    }

    fn open(&mut self, url: Url, fx: &mut Vec<Effect>) -> TabId {
        self.open_at(url, None, fx)
    }

    /// Opens a Today tab at the top of Today, or right after `after` when that is a Today tab.
    fn open_at(&mut self, url: Url, after: Option<TabId>, fx: &mut Vec<Effect>) -> TabId {
        let id = self.insert_tab(url, after);
        self.activate(id, fx);
        id
    }

    fn insert_tab(&mut self, url: Url, after: Option<TabId>) -> TabId {
        let id = self.next_id();
        let space = self.current_space;
        let at = after
            .filter(|a| self.tab(*a).is_some_and(|t| !t.essential && t.space == space && !t.pinned))
            .and_then(|a| self.index_of(a))
            .map_or_else(|| self.section_index(space, false), |i| i + 1);
        let home_eligible = self.space(space).is_some_and(|s| !s.is_agent() && !s.is_private());
        self.tabs.insert(
            at,
            Tab {
                id,
                space,
                essential: false,
                pinned: false,
                pinned_url: None,
                url: url.to_string(),
                title: String::new(),
                favicon: None,
                theme_color: None,
                loading: true,
                can_go_back: false,
                can_go_forward: false,
                audible: false,
                downloading: false,
                muted: false,
                life: Life::Discarded,
                last_active: now_ms(),
                keep_awake: false,
                opener: None,
                essential_profile: None,
                home_eligible,
            },
        );
        if is_internal_url(&self.tabs[at].url) {
            let t = &mut self.tabs[at];
            t.title = internal_title(&t.url).into();
            t.loading = false;
        }
        id
    }

    /// A page or extension opened a new window: it becomes a tab right after its opener (in the
    /// opener's space). The host adopts the returned Create effect as the new window's webview.
    /// Popups of agent task spaces join that space without switching the user's `current_space`.
    pub fn open_popup(&mut self, opener: Option<TabId>, url: &str) -> (TabId, Vec<Effect>) {
        let mut fx = Vec::new();
        let opener_space = opener.and_then(|o| self.tab(o)).map(|t| t.space);
        if let Some(space) = opener_space {
            if self.space(space).is_some_and(|s| s.agent.is_some()) {
                let url = Url::parse(url).unwrap_or_else(|_| Url::parse("about:blank").expect("valid"));
                self.agent_open(space, url, &mut fx);
                let id = self.space(space).and_then(|s| s.active).expect("agent_open activates");
                if let Some(t) = self.tab_mut(id) {
                    t.opener = opener;
                }
                return (id, fx);
            }
            if space != self.current_space {
                self.hide_active(&mut fx);
                self.current_space = space;
            }
        }
        let url = Url::parse(url).unwrap_or_else(|_| Url::parse("about:blank").expect("valid"));
        let id = self.open_at(url, opener, &mut fx);
        if let Some(t) = self.tab_mut(id) {
            t.opener = opener;
        }
        (id, fx)
    }

    fn activate(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        let Some((tab_space, essential, essential_profile)) =
            self.tab(id).map(|t| (t.space, t.essential, t.essential_profile.clone()))
        else {
            return;
        };
        let mut target_space = if essential { self.current_space } else { tab_space };
        if essential {
            // An essential is only at home in Spaces of its own profile. Activated
            // from elsewhere (command bar), first switch to that profile's Space.
            let cur = self.current_profile();
            if essential_profile != cur {
                if let Some(sp) = self
                    .spaces
                    .iter()
                    .rev()
                    .find(|s| s.profile == essential_profile && !s.is_agent())
                    .map(|s| s.id)
                {
                    target_space = sp;
                }
            }
        }
        if let Some(window) = self.window_of_tab(id) {
            if window != self.focused_window {
                fx.push(Effect::FocusWindow(window));
                return;
            }
        }
        if let Some(window) = self.window_of_space(target_space) {
            if window != self.focused_window {
                self.set_active(target_space, Some(id));
                fx.push(Effect::FocusWindow(window));
                return;
            }
        }
        if target_space == self.current_space && self.active() == Some(id) && self.active_live().is_some() {
            // Already active: only a no-op when every visible pane is actually live.
            // After a session restore all tabs are discarded, and the split partner
            // must still be recreated below.
            let all_live = self
                .visible_tabs()
                .iter()
                .all(|v| self.tab(*v).is_some_and(|t| t.life != Life::Discarded || is_internal_url(&t.url)));
            if all_live {
                return;
            }
        }
        let old_vis = self.visible_tabs();
        let old_split = self.active_split().cloned();
        if let Some(prev) = self.active() {
            if prev != id {
                if let Some(t) = self.tab_mut(prev) {
                    t.last_active = now_ms();
                }
            }
        }
        self.current_space = target_space;
        self.set_active(target_space, Some(id));
        let new_vis = self.visible_tabs();
        let new_split = self.active_split().cloned();
        // Hide panes that left the screen, create/show panes that entered it.
        for &o in &old_vis {
            if !new_vis.contains(&o) {
                if let Some(t) = self.tab(o) {
                    if t.life != Life::Discarded && !is_internal_url(&t.url) {
                        fx.push(Effect::Hide(o));
                    }
                }
            }
        }
        for &n in &new_vis {
            let needs_create = self.tab(n).is_some_and(|t| t.life == Life::Discarded && !is_internal_url(&t.url));
            if !old_vis.contains(&n) || needs_create {
                self.show_one(n, fx);
            }
        }
        let internal = self.tab(id).is_some_and(|t| is_internal_url(&t.url));
        if let Some(t) = self.tab_mut(id) {
            t.last_active = now_ms();
        }
        if internal {
            fx.push(Effect::FocusUi);
        } else if old_vis.contains(&id) {
            // Focus moving between two already-visible panes of the same split:
            // no hide/show, just move keyboard focus. (A discarded pane was already
            // recreated by the loop above.)
            fx.push(Effect::Focus(id));
        }
        if old_split != new_split {
            fx.push(Effect::Relayout);
        }
    }

    /// Makes `id` the visible tab of `space` (creating its webview if needed).
    /// Internal mirage:// pages have no webview: the chrome UI renders them in
    /// the page area, so they only need focus moved to the UI.
    fn show_tab(&mut self, id: TabId, space: SpaceId, fx: &mut Vec<Effect>) {
        self.set_active(space, Some(id));
        let Some(t) = self.tab_mut(id) else { return };
        t.last_active = now_ms();
        if is_internal_url(&t.url) {
            t.loading = false;
            t.life = Life::Live;
            fx.push(Effect::FocusUi);
            return;
        }
        if t.life == Life::Discarded {
            t.loading = true;
            let url = Url::parse(&t.url).unwrap_or_else(|_| omnibox::resolve(&t.url));
            fx.push(Effect::Create(id, url));
        } else {
            fx.push(Effect::Show(id));
        }
        t.life = Life::Live;
    }

    /// Activates `next` (or shows nothing) after the visible tab went away.
    fn select_after_removal(&mut self, space: SpaceId, next: Option<TabId>, fx: &mut Vec<Effect>) {
        self.set_active(space, None);
        if space == self.current_space {
            if let Some(next) = next {
                self.activate(next, fx);
            }
        }
    }

    fn close(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        let Some(tab) = self.tab(id).cloned() else { return };
        let active_spaces: Vec<SpaceId> = self.spaces.iter().filter(|s| s.active == Some(id)).map(|s| s.id).collect();
        let was_current_active = active_spaces.contains(&self.current_space);
        // Closing one half of a split dissolves it; the partner takes over full-width.
        let partner = self.split_of(id).map(|s| if s.left == id { s.right } else { s.left }).filter(|p| self.tab(*p).is_some());
        if self.remove_splits_for(&[id]) {
            fx.push(Effect::Relayout);
        }
        let back = tab.opener.filter(|o| self.tab(*o).is_some_and(|t| t.essential || t.space == self.current_space));
        let next = if was_current_active { partner.or(back).or_else(|| self.neighbor(id)) } else { None };
        if tab.life != Life::Discarded {
            fx.push(Effect::Close(id));
        }
        if tab.pinned || tab.essential {
            // Arc/Zen semantics: closing an essential or pinned tab unloads it and resets it home.
            let t = self.tab_mut(id).expect("exists");
            t.life = Life::Discarded;
            t.loading = false;
            t.audible = false;
            t.can_go_back = false;
            t.can_go_forward = false;
            if let Some(home) = t.pinned_url.clone().filter(|h| *h != t.url) {
                t.url = home;
                t.title.clear();
                t.theme_color = None;
            }
        } else {
            self.tabs.retain(|t| t.id != id);
            self.remember(tab.clone());
        }
        for sp in active_spaces {
            let pick = if sp == self.current_space { next } else { None };
            self.select_after_removal(sp, pick, fx);
        }
    }

    fn force_close(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        let Some(tab) = self.tab(id).cloned() else { return };
        let active_spaces: Vec<SpaceId> = self.spaces.iter().filter(|s| s.active == Some(id)).map(|s| s.id).collect();
        let was_current_active = active_spaces.contains(&self.current_space);
        let partner = self.split_of(id).map(|s| if s.left == id { s.right } else { s.left }).filter(|p| self.tab(*p).is_some());
        if self.remove_splits_for(&[id]) {
            fx.push(Effect::Relayout);
        }
        let next = if was_current_active { partner.or_else(|| self.neighbor(id)) } else { None };
        if tab.life != Life::Discarded {
            fx.push(Effect::Close(id));
        }
        self.tabs.retain(|t| t.id != id);
        self.remember(tab);
        for sp in active_spaces {
            let pick = if sp == self.current_space { next } else { None };
            self.select_after_removal(sp, pick, fx);
        }
    }

    fn remember(&mut self, tab: Tab) {
        if self.space(tab.space).is_some_and(Space::is_private) {
            return;
        }
        let home_eligible = tab.home_eligible && !tab.essential && self.space(tab.space).is_some_and(|s| !s.is_agent());
        self.closed.push(Closed { url: tab.url, title: tab.title, favicon: tab.favicon, space: tab.space, home_eligible });
        let excess = self.closed.len().saturating_sub(MAX_CLOSED);
        self.closed.drain(..excess);
    }

    /// Closed tabs are newest-last. The command bar snapshot only has the last
    /// ten globally, which can omit the current Space entirely.
    pub fn home_task(&self, id: SpaceId) -> Option<&Closed> {
        let space = self.space(id)?;
        if space.active.is_some() || space.is_agent() || space.is_private() {
            return None;
        }
        self.closed.iter().rev().find(|c| {
            c.space == id && c.home_eligible && Url::parse(&c.url).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https") && url.username().is_empty() && url.password().is_none()
                    && !matches!(url.host_str(), Some("mirage.ui" | "mirage.pdf"))
            })
        })
    }

    fn step(&mut self, delta: isize, fx: &mut Vec<Effect>) {
        let list = self.space_list(self.current_space);
        if list.is_empty() {
            return;
        }
        let n = list.len() as isize;
        let cur = self.active().and_then(|a| list.iter().position(|t| *t == a)).map_or(-1, |i| i as isize);
        let next = if cur < 0 && delta < 0 { n - 1 } else { (cur + delta).rem_euclid(n) };
        self.activate(list[next as usize], fx);
    }

    fn place(&mut self, id: TabId, before: Option<TabId>, pinned: bool, essential: bool) {
        if essential
            && (self.space(self.current_space).is_some_and(Space::is_private)
                || self.tab(id).is_some_and(|tab| !tab.essential && self.space(tab.space).is_some_and(Space::is_private)))
        {
            return;
        }
        let Some(i) = self.index_of(id) else { return };
        let mut tab = self.tabs.remove(i);
        if essential {
            tab.essential = true;
            // Essentials can outlive their original Space and its profile.
            tab.home_eligible = false;
            tab.pinned = false;
            tab.essential_profile = self.space(self.current_space).and_then(|s| s.profile.clone());
            if tab.pinned_url.is_none() {
                tab.pinned_url = Some(tab.url.clone());
            }
            let at = before
                .filter(|b| *b != id && self.tab(*b).is_some_and(|t| t.essential))
                .and_then(|b| self.index_of(b))
                .unwrap_or_else(|| self.essential_end());
            self.tabs.insert(at, tab);
            return;
        }
        if tab.essential {
            tab.essential = false;
            // A tab's webview keeps the profile of its home space; only re-home it
            // into the current space when both share a profile.
            if self.same_profile(tab.space, self.current_space) {
                tab.space = self.current_space;
            }
            for s in &mut self.spaces {
                if s.id != tab.space && s.active == Some(id) {
                    s.active = None;
                }
            }
            if !pinned {
                tab.pinned_url = None;
            }
        }
        if tab.pinned != pinned {
            tab.pinned = pinned;
            tab.pinned_url = pinned.then(|| tab.url.clone());
        }
        let space = tab.space;
        let at = before
            .filter(|b| *b != id && self.tab(*b).is_some_and(|t| !t.essential && t.space == space && t.pinned == pinned))
            .and_then(|b| self.index_of(b))
            .unwrap_or_else(|| {
                if pinned {
                    self.section_index(space, true)
                } else {
                    self.tabs
                        .iter()
                        .rposition(|t| !t.essential && t.space == space)
                        .map_or_else(|| self.tabs.len().max(self.essential_end()), |i| i + 1)
                }
            });
        self.tabs.insert(at, tab);
    }

    fn switch_space(&mut self, id: SpaceId, fx: &mut Vec<Effect>) {
        if id == self.current_space || !self.spaces.iter().any(|s| s.id == id) {
            return;
        }
        if self.space(self.current_space).is_some_and(Space::is_private) || self.space(id).is_some_and(Space::is_private) {
            return;
        }
        if let Some(window) = self.window_of_space(id) {
            if window != self.focused_window {
                fx.push(Effect::FocusWindow(window));
                return;
            }
        }
        let prev = self.active();
        let next = self.spaces.iter().find(|s| s.id == id).and_then(|s| s.active);
        if prev == next && self.active_live().is_some() && self.active_split().is_none() {
            self.current_space = id;
            return;
        }
        let old_vis = self.visible_tabs();
        let old_split = self.active_split().cloned();
        if let Some(p) = prev {
            if let Some(t) = self.tab_mut(p) {
                t.last_active = now_ms();
            }
        }
        self.current_space = id;
        let new_vis = self.visible_tabs();
        let new_split = self.active_split().cloned();
        for &o in &old_vis {
            if !new_vis.contains(&o) {
                if let Some(t) = self.tab(o) {
                    if t.life != Life::Discarded && !is_internal_url(&t.url) {
                        fx.push(Effect::Hide(o));
                    }
                }
            }
        }
        for &n in &new_vis {
            let needs_create = self.tab(n).is_some_and(|t| t.life == Life::Discarded && !is_internal_url(&t.url));
            if !old_vis.contains(&n) || needs_create {
                self.show_one(n, fx);
            }
        }
        if new_vis.is_empty() || old_split != new_split {
            fx.push(Effect::Relayout);
        }
    }

    /// Removes tabs in bulk (no neighbour activation) and records them so they can be reopened.
    fn remove_tabs(&mut self, ids: &[TabId], fx: &mut Vec<Effect>) {
        if self.remove_splits_for(ids) {
            fx.push(Effect::Relayout);
        }
        let removed: Vec<Tab> = self.tabs.iter().filter(|t| ids.contains(&t.id)).cloned().collect();
        for t in removed {
            if t.life != Life::Discarded {
                fx.push(Effect::Close(t.id));
            }
            self.remember(t);
        }
        self.tabs.retain(|t| !ids.contains(&t.id));
        for s in &mut self.spaces {
            s.active = s.active.filter(|a| !ids.contains(a));
        }
    }

    /// Removes a tab object outright (no closed-list record). Used for split pickers and tear-off.
    fn drop_tab_object(&mut self, id: TabId) {
        self.tabs.retain(|t| t.id != id);
        for s in &mut self.spaces {
            if s.active == Some(id) {
                s.active = None;
            }
        }
    }

    /// Dissolves the split containing `id` (or the active tab): picker panes are dropped,
    /// the surviving real tab becomes active, the hidden partner's webview is hidden.
    fn unsplit_inner(&mut self, id: Option<TabId>, fx: &mut Vec<Effect>) {
        let Some(target) = id.or_else(|| self.active()) else { return };
        let Some(sp) = self.split_of(target).cloned() else { return };
        let sides = [sp.left, sp.right];
        // Whether this split is the one on screen decides if panes hide and focus moves.
        let was_active_split = self.active().map_or(true, |a| sides.contains(&a));
        self.splits.retain(|s| s.left != sp.left || s.right != sp.right);
        let picker = sides.into_iter().find(|i| self.tab(*i).is_some_and(|t| t.url == "mirage://split"));
        if let Some(p) = picker {
            self.drop_tab_object(p);
        }
        // The surviving pane: the current active when it's a real side of this split,
        // otherwise whichever non-picker side still exists.
        let cur = self.active();
        let na = sides
            .into_iter()
            .find(|i| Some(*i) == cur && Some(*i) != picker && self.tab(*i).is_some())
            .or_else(|| sides.into_iter().find(|i| Some(*i) != picker && self.tab(*i).is_some()));
        if let Some(na) = na {
            if was_active_split {
                // Every other visible pane leaves the screen — including the inactive
                // half when the active one was the right side.
                for side in sides {
                    if side != na
                        && Some(side) != picker
                        && self.tab(side).is_some_and(|t| t.life != Life::Discarded && !is_internal_url(&t.url))
                    {
                        fx.push(Effect::Hide(side));
                    }
                }
                if self.active() != Some(na) {
                    self.set_active(self.current_space, Some(na));
                }
                if self.tab(na).is_some_and(|t| is_internal_url(&t.url)) {
                    fx.push(Effect::FocusUi);
                } else {
                    fx.push(Effect::Focus(na));
                }
            }
        }
        fx.push(Effect::Relayout);
    }

    pub fn reduce(&mut self, action: Action) -> Vec<Effect> {
        self.invalidate_tab_undo(&action);
        let mut fx = Vec::new();
        match action {
            Action::NewTab { url: None } | Action::CommandBar => fx.push(Effect::Ui("command-bar")),
            Action::Sweep { now, suspend_after, discard_after } => fx = self.sweep(now, suspend_after, discard_after),
            _ => self.reduce_inner(action, &mut fx),
        }
        self.sync_focused();
        fx
    }

    fn reduce_inner(&mut self, action: Action, fx: &mut Vec<Effect>) {
        match action {
            Action::OpenExternal { url } if !url.trim().is_empty() => {
                self.ensure_external_space(fx);
                self.open(omnibox::resolve_with(&url, &self.settings.search), fx);
            }
            Action::OpenExternal { .. } => {}
            Action::NewTab { url: Some(input) } if !input.trim().is_empty() => {
                self.open(omnibox::resolve_with(&input, &self.settings.search), fx);
            }
            Action::NewTab { .. } | Action::CommandBar | Action::Sweep { .. } => {}
            Action::Navigate { input } if input.trim().is_empty() => {}
            Action::Navigate { input } => {
                let url = omnibox::resolve_with(&input, &self.settings.search);
                let to_internal = is_internal_url(url.as_str());
                match self.active_live() {
                    Some(id) => {
                        let was_internal = self.tab(id).is_some_and(|t| is_internal_url(&t.url));
                        let t = self.tab_mut(id).expect("active tab exists");
                        t.url = url.to_string();
                        if to_internal {
                            // A web tab becoming internal loses its webview entirely.
                            if !was_internal {
                                fx.push(Effect::Close(id));
                            }
                            t.title = internal_title(url.as_str()).into();
                            t.favicon = None;
                            t.theme_color = None;
                            t.loading = false;
                            t.can_go_back = false;
                            t.can_go_forward = false;
                            fx.push(Effect::FocusUi);
                        } else if was_internal {
                            // Internal page navigating out to the web: it has no
                            // webview yet, so create one instead of navigating.
                            t.title.clear();
                            t.loading = true;
                            fx.push(Effect::Create(id, url));
                        } else {
                            t.loading = true;
                            fx.push(Effect::Navigate(id, url));
                        }
                    }
                    None => {
                        self.open(url, fx);
                    }
                }
            }
            Action::Activate { id } => self.activate(id, fx),
            Action::CloseTab { id } => {
                if let Some(id) = id.or(self.active()) {
                    self.close(id, fx);
                }
            }
            Action::SelectIndex { .. } | Action::SelectLast => {
                let list = self.space_list(self.current_space);
                let id = match action {
                    Action::SelectIndex { index } => list.get(index),
                    _ => list.last(),
                };
                if let Some(&id) = id {
                    self.activate(id, fx);
                }
            }
            Action::NextTab => self.step(1, fx),
            Action::PrevTab => self.step(-1, fx),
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
            Action::TogglePin { id } => {
                if let Some(t) = id.or(self.active()).and_then(|id| self.tab(id)) {
                    let (id, pinned, space) = (t.id, !t.pinned, if t.essential { self.current_space } else { t.space });
                    let before = if pinned {
                        None
                    } else {
                        self.tabs.iter().find(|x| !x.essential && x.space == space && !x.pinned).map(|x| x.id)
                    };
                    self.place(id, before, pinned, false);
                }
            }
            Action::ToggleEssential { id } => {
                if self.space(self.current_space).is_some_and(Space::is_private) {
                    return;
                }
                if let Some(t) = id.or(self.active()).and_then(|id| self.tab(id)) {
                    let (id, make_essential) = (t.id, !t.essential);
                    let space = self.current_space;
                    let before = if make_essential {
                        None
                    } else {
                        self.tabs.iter().find(|x| !x.essential && x.space == space && !x.pinned).map(|x| x.id)
                    };
                    self.place(id, before, false, make_essential);
                }
            }
            Action::ForceCloseTab { id } => self.force_close(id, fx),
            Action::Move { id, before, pinned, essential } => {
                self.drop_in_sidebar(id, before, pinned, essential);
            }
            Action::Duplicate { id } => {
                if let Some(url) = self.tab(id).and_then(|t| Url::parse(&t.url).ok()) {
                    self.open_at(url, Some(id), fx);
                }
            }
            Action::ResetPinned { id } => {
                let home = self.tab(id).and_then(|t| t.pinned_url.clone()).and_then(|u| Url::parse(&u).ok());
                if let Some(home) = home {
                    let live = self.tab(id).is_some_and(|t| t.life != Life::Discarded);
                    if let Some(t) = self.tab_mut(id) {
                        t.url = home.to_string();
                    }
                    if live {
                        fx.push(Effect::Navigate(id, home));
                    }
                }
            }
            Action::DropOnSpace { id, space } => {
                if self.can_drop_on_space(id, space) {
                    self.reduce_inner(Action::MoveToSpace { id, space }, fx);
                }
            }
            Action::SplitAtEdge { id, active, left } => self.split_at_edge(id, active, left, fx),
            Action::UndoTabChange { token } => self.undo_tab_change(token, fx),
            Action::DismissTabUndo { token } => self.dismiss_tab_undo(token),
            Action::MoveToSpace { id, space } => {
                // Tabs carry their space's WebView2 profile; never move across profiles.
                let src = self.tab(id).map(|t| if t.essential { self.current_space } else { t.space });
                let cross_profile = src.is_some_and(|s| !self.same_profile(s, space));
                let private_mismatch = src.is_some_and(|source| {
                    self.space(source).is_some_and(Space::is_private) != self.space(space).is_some_and(Space::is_private)
                });
                let agent_involved = self.space(space).is_some_and(|s| s.is_agent())
                    || src.is_some_and(|s| self.space(s).is_some_and(|sp| sp.is_agent()));
                let valid = self.spaces.iter().any(|s| s.id == space)
                    && self.tab(id).is_some_and(|t| t.essential || t.space != space)
                    && !agent_involved
                    && !private_mismatch;
                if valid {
                    if self.can_drop_on_space(id, space) {
                        self.remember_move(id);
                    }
                    let visible = self.is_visible(id);
                    let partner = self.split_of(id).map(|sp| if sp.left == id { sp.right } else { sp.left });
                    if self.remove_splits_for(&[id]) {
                        fx.push(Effect::Relayout);
                    }
                    let old = self.tab(id).map(|t| if t.essential { self.current_space } else { t.space }).expect("exists");
                    let was_active = self.spaces.iter().any(|s| s.active == Some(id));
                    let next = if was_active { partner.or_else(|| self.neighbor(id)) } else { None };
                    if visible && self.tab(id).is_some_and(|t| t.life != Life::Discarded) {
                        fx.push(Effect::Hide(id));
                    }
                    let i = self.index_of(id).expect("exists");
                    let mut tab = self.tabs.remove(i);
                    tab.essential = false;
                    tab.space = space;
                    if cross_profile {
                        tab.home_eligible = false;
                    }
                    tab.pinned = false;
                    tab.pinned_url = None;
                    // Moving across profiles: the webview belongs to the old profile,
                    // so discard it; it re-creates in the new profile when shown.
                    if cross_profile && tab.life != Life::Discarded {
                        fx.push(Effect::Close(id));
                        tab.life = Life::Discarded;
                        tab.loading = false;
                    }
                    let at = self.section_index(space, false);
                    self.tabs.insert(at, tab);
                    for s in self.spaces.iter().map(|s| s.id).collect::<Vec<_>>() {
                        if self.spaces.iter().any(|sp| sp.id == s && sp.active == Some(id)) {
                            let pick = if s == old { next } else { None };
                            self.select_after_removal(s, pick, fx);
                        }
                    }
                }
            }
            Action::ReopenClosed => {
                if self.space(self.current_space).is_some_and(Space::is_private) {
                    return;
                }
                if let Some(c) = self.closed.pop() {
                    if self.spaces.iter().any(|s| s.id == c.space) && c.space != self.current_space {
                        self.hide_active(fx);
                        self.current_space = c.space;
                    }
                    let url = Url::parse(&c.url).unwrap_or_else(|_| omnibox::resolve(&c.url));
                    let id = self.open(url, fx);
                    if let Some(t) = self.tab_mut(id) {
                        t.title = c.title;
                        t.favicon = c.favicon;
                        t.home_eligible &= c.home_eligible && t.space == c.space;
                    }
                }
            }
            Action::ClearToday => {
                let space = self.current_space;
                let vis = self.visible_tabs();
                let ids: Vec<TabId> = self
                    .tabs
                    .iter()
                    .filter(|t| !t.essential && t.space == space && !t.pinned && !vis.contains(&t.id))
                    .map(|t| t.id)
                    .collect();
                self.remember_clear(&ids);
                self.remove_tabs(&ids, fx);
            }
            Action::NewSpace { name, profile } => {
                if self.space(self.current_space).is_some_and(Space::is_private) {
                    return;
                }
                let id = self.next_id();
                let hue = HUES[self.spaces.len() % HUES.len()];
                let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("Space {}", self.spaces.len() + 1));
                // An explicit profile overrides inheritance: "" means Personal, a known user
                // profile id means that profile; anything else falls back to inheriting the
                // current Space's profile, unless that's an agent Space.
                let explicit = profile.as_deref().and_then(|p| {
                    if p.is_empty() {
                        Some(None)
                    } else if !p.starts_with("agent-") && p != "mirage-ui" && self.profiles.iter().any(|x| x.id == p) {
                        Some(Some(p.to_string()))
                    } else {
                        None
                    }
                });
                let profile = explicit.unwrap_or_else(|| {
                    self.space(self.current_space)
                        .filter(|s| !s.is_agent())
                        .and_then(|s| s.profile.clone())
                });
                self.spaces.push(Space { id, name, hue, active: None, profile, private: false, agent: None, finished_at: None });
                self.switch_space(id, fx);
            }
            Action::SwitchSpace { id } => self.switch_space(id, fx),
            Action::SwitchSpaceIndex { index } => {
                if self.space(self.current_space).is_some_and(Space::is_private) {
                    return;
                }
                // Ctrl+Shift+1..9 indexes personal spaces only, matching the SpaceBar.
                let personal: Vec<SpaceId> = self
                    .spaces
                    .iter()
                    .filter(|s| !s.is_agent() && !s.is_private())
                    .map(|s| s.id)
                    .collect();
                if let Some(id) = personal.get(index).copied() {
                    self.switch_space(id, fx);
                }
            }
            Action::UpdateSpace { id, name, hue } => {
                if let Some(s) = self.space_mut(id) {
                    if s.is_private() {
                        return;
                    }
                    if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
                        s.name = name.trim().chars().take(40).collect();
                    }
                    if let Some(hue) = hue {
                        s.hue = hue % 360;
                    }
                }
            }
            Action::DeleteSpace { id } => {
                if self.spaces.len() > 1 && self.space(id).is_some_and(|space| !space.is_private()) {
                    self.delete_space(id, fx);
                }
            }
            Action::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
                fx.push(Effect::Relayout);
            }
            Action::FocusOmnibox => {
                fx.push(Effect::Ui("focus-omnibox"));
            }
            Action::Find => fx.push(Effect::Ui("find")),
            Action::FindNext => fx.push(Effect::Ui("find-next")),
            Action::FindPrev => fx.push(Effect::Ui("find-prev")),
            Action::Print => fx.push(Effect::Print),
            Action::ToggleFullscreen => fx.push(Effect::ToggleFullscreen),
            Action::ZoomIn => self.push_zoom(ZoomStep::In, fx),
            Action::ZoomOut => self.push_zoom(ZoomStep::Out, fx),
            Action::ZoomReset => self.push_zoom(ZoomStep::Reset, fx),
            Action::UpdateSettings { patch } => {
                let before = self.settings.clone();
                let mut value = serde_json::to_value(&self.settings).unwrap_or_default();
                if let (Some(obj), Some(p)) = (value.as_object_mut(), patch.as_object()) {
                    for (k, v) in p {
                        obj.insert(k.clone(), v.clone());
                    }
                }
                if let Ok(mut s) = serde_json::from_value::<Settings>(value) {
                    s.tint = s.tint.clamp(0.0, 1.0);
                    self.settings = s;
                }
                if before.theme != self.settings.theme || before.material != self.settings.material {
                    fx.push(Effect::Theme);
                }
                if before.nav_in_page != self.settings.nav_in_page || before.nav_style != self.settings.nav_style {
                    fx.push(Effect::Relayout);
                }
            }
            Action::ToggleMute { id } => {
                if let Some(t) = id.or(self.active()).and_then(|id| self.tab_mut(id)) {
                    t.muted = !t.muted;
                    let (id, muted, live) = (t.id, t.muted, t.life != Life::Discarded);
                    if live {
                        fx.push(Effect::Mute(id, muted));
                    }
                }
            }
            Action::ToggleKeepAwake { id } => {
                if let Some(t) = id.or(self.active()).and_then(|id| self.tab_mut(id)) {
                    t.keep_awake = !t.keep_awake;
                }
            }
            Action::SetTabDownloading { id, on } => {
                if let Some(t) = self.tab_mut(id) {
                    t.downloading = on;
                }
            }
            Action::CopyUrl => fx.push(Effect::Ui("copy-url")),
            Action::OpenPdf => fx.push(Effect::OpenPdf),
            Action::OpenSettings => {
                // Activate an existing settings tab as-is (keep the user's
                // section); only open the root page when none exists.
                let existing = self
                    .tabs
                    .iter()
                    .find(|t| {
                        !t.essential
                            && t.space == self.current_space
                            && internal_root(&t.url) == "mirage://settings"
                    })
                    .map(|t| t.id);
                if let Some(id) = existing {
                    self.activate(id, fx);
                } else {
                    self.reduce_inner(Action::OpenInternal { url: "mirage://settings".into() }, fx);
                }
            }
            Action::SpacesOverview => fx.push(Effect::Ui("spaces-overview")),
            Action::DownloadsPage => self.reduce_inner(Action::OpenInternal { url: "mirage://downloads".into() }, fx),
            Action::OpenInternal { url } => {
                if !is_internal_url(&url) {
                    return;
                }
                let root = internal_root(&url).to_owned();
                let existing = self
                    .tabs
                    .iter()
                    .find(|t| {
                        !t.essential
                            && t.space == self.current_space
                            && is_internal_url(&t.url)
                            && internal_root(&t.url) == root
                    })
                    .map(|t| t.id);
                if let Some(id) = existing {
                    // Reuse the tab and follow the requested section URL,
                    // including back up to the bare root (e.g. Appearance).
                    let current = self.tab(id).map(|t| t.url.clone()).unwrap_or_default();
                    if url != current {
                        if let Some(t) = self.tab_mut(id) {
                            t.url = url.clone();
                            t.title = internal_title(&url).into();
                        }
                    }
                    self.activate(id, fx);
                } else if let Ok(parsed) = Url::parse(&url) {
                    self.open(parsed, fx);
                }
            }
            Action::Screenshot { mode } => match (mode.as_str(), self.active_live()) {
                ("region", Some(_)) => fx.push(Effect::Ui("screenshot-region")),
                (_, Some(id)) => fx.push(Effect::Screenshot(id, mode)),
                _ => {}
            },
            Action::FocusContent => {
                if let Some(id) = self.active_live() {
                    fx.push(Effect::Focus(id));
                }
            }
            Action::CreateProfile { name, move_space } => {
                let name = name.trim().chars().take(40).collect::<String>();
                if name.is_empty() {
                    return;
                }
                let slug: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
                let slug = slug.trim_matches('-').chars().take(24).collect::<String>();
                let slug = if slug.is_empty() { "profile".into() } else { slug };
                let mut n = 1;
                let mut id = format!("user-{slug}-{n}");
                while self.profiles.iter().any(|p| p.id == id) {
                    n += 1;
                    id = format!("user-{slug}-{n}");
                }
                self.profiles.push(UserProfile { id: id.clone(), name });
                if let Some(space) = move_space {
                    if self.space(space).is_some_and(|s| !s.is_agent() && !s.is_private() && s.profile.as_ref() != Some(&id)) {
                        if let Some(s) = self.space_mut(space) {
                            s.profile = Some(id);
                        }
                        self.recreate_space_tabs(space, fx);
                    }
                }
            }
            Action::RenameProfile { id, name } => {
                let name = name.trim().chars().take(40).collect::<String>();
                if name.is_empty() {
                    return;
                }
                if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
                    p.name = name;
                }
            }
            Action::DeleteProfile { id } => {
                if !self.profiles.iter().any(|p| p.id == id) {
                    return;
                }
                self.profiles.retain(|p| p.id != id);
                if self.settings.external_link_profile == id {
                    self.settings.external_link_profile = "current".into();
                }
                // Essentials of the deleted profile are removed (reopenable).
                let ess: Vec<TabId> = self
                    .tabs
                    .iter()
                    .filter(|t| t.essential && t.essential_profile.as_deref() == Some(id.as_str()))
                    .map(|t| t.id)
                    .collect();
                self.remove_tabs(&ess, fx);
                // Its Spaces become Personal; live tabs re-create in the personal profile.
                let affected: Vec<SpaceId> = self
                    .spaces
                    .iter()
                    .filter(|s| s.profile.as_deref() == Some(id.as_str()))
                    .map(|s| s.id)
                    .collect();
                for sp in &mut self.spaces {
                    if sp.profile.as_deref() == Some(id.as_str()) {
                        sp.profile = None;
                    }
                }
                for space in affected {
                    self.recreate_space_tabs(space, fx);
                }
                fx.push(Effect::DeleteProfileData(id));
            }
            Action::SetSpaceProfile { space, profile } => {
                let ok = self.space(space).is_some_and(|s| !s.is_agent() && !s.is_private())
                    && match &profile {
                        None => true,
                        Some(p) => !p.starts_with("agent-") && p != "mirage-ui" && self.profiles.iter().any(|x| &x.id == p),
                    };
                if !ok {
                    return;
                }
                let unchanged = self.space(space).is_some_and(|s| s.profile == profile);
                if unchanged {
                    return;
                }
                if let Some(s) = self.space_mut(space) {
                    s.profile = profile;
                }
                self.recreate_space_tabs(space, fx);
            }
            Action::SplitView => {
                if self.active_split().is_some() {
                    self.unsplit_inner(None, fx);
                } else {
                    let agent = self.space(self.current_space).is_some_and(|s| s.is_agent());
                    let active = self.active();
                    if agent || active.is_none() {
                        return;
                    }
                    let active = active.expect("checked");
                    let picker = self.next_id();
                    let space = self.current_space;
                    let after = Some(active)
                        .filter(|a| self.tab(*a).is_some_and(|t| !t.essential && t.space == space && !t.pinned))
                        .and_then(|a| self.index_of(a))
                        .map_or_else(|| self.section_index(space, false), |i| i + 1);
                    self.tabs.insert(
                        after,
                        Tab {
                            id: picker,
                            space,
                            essential: false,
                            pinned: false,
                            pinned_url: None,
                            url: "mirage://split".into(),
                            title: "Split View".into(),
                            favicon: None,
                            theme_color: None,
                            loading: false,
                            can_go_back: false,
                            can_go_forward: false,
                            audible: false,
                            downloading: false,
                            muted: false,
                            life: Life::Live,
                            last_active: now_ms(),
                            keep_awake: false,
                            opener: None,
                            essential_profile: None,
                            home_eligible: false,
                        },
                    );
                    self.splits.push(Split { left: active, right: picker, ratio: 0.5 });
                    self.set_active(space, Some(picker));
                    fx.push(Effect::Relayout);
                    fx.push(Effect::FocusUi);
                }
            }
            Action::SplitWith { id } => {
                let Some(active) = self.active() else { return };
                if active == id || !self.tabs.iter().any(|t| t.id == id) {
                    return;
                }
                let agent = self.space(self.current_space).is_some_and(|s| s.is_agent())
                    || self.tab(id).is_some_and(|t| self.space(t.space).is_some_and(|sp| sp.is_agent() && !t.essential));
                if agent {
                    return;
                }
                // `id` must be in the current space or an essential of the current profile.
                let ok = self.tab(id).is_some_and(|t| {
                    (t.essential && t.essential_profile == self.current_profile()) || (!t.essential && t.space == self.current_space)
                });
                if !ok {
                    return;
                }
                // Panes on screen before re-pairing: a replaced partner must be hidden below.
                let old_vis = self.visible_tabs();
                // Replacing a picker pane keeps the split position; otherwise a fresh split.
                // The picker can be either side: the partner of `active` (the user picked a tab
                // while the real page was focused) or `active` itself (the picker was focused).
                let picker_split = self.split_of(active).cloned().and_then(|s| {
                    let partner = if s.left == active { s.right } else { s.left };
                    if self.tab(partner).is_some_and(|t| t.url == "mirage://split") {
                        Some((s, partner))
                    } else if self.tab(active).is_some_and(|t| t.url == "mirage://split") {
                        Some((s, active))
                    } else {
                        None
                    }
                });
                if let Some((s, picker)) = picker_split {
                    let _ = s;
                    self.remove_splits_for(&[id]);
                    if let Some(sp) = self.splits.iter_mut().find(|sp| sp.left == picker || sp.right == picker) {
                        if sp.left == picker {
                            sp.left = id;
                        } else {
                            sp.right = id;
                        }
                    }
                    self.drop_tab_object(picker);
                } else {
                    self.remove_splits_for(&[active, id]);
                    self.splits.push(Split { left: active, right: id, ratio: 0.5 });
                }
                if !self.is_visible(id) {
                    // The partner is always visible in a split; make sure it is live.
                }
                self.show_one(id, fx);
                self.set_active(self.current_space, Some(id));
                if self.tab(id).is_some_and(|t| is_internal_url(&t.url)) {
                    fx.push(Effect::FocusUi);
                } else {
                    fx.push(Effect::Focus(id));
                }
                // A prior real partner that is no longer paired leaves the screen.
                let new_vis = self.visible_tabs();
                for o in old_vis {
                    if !new_vis.contains(&o)
                        && self.tab(o).is_some_and(|t| t.life != Life::Discarded && !is_internal_url(&t.url))
                    {
                        fx.push(Effect::Hide(o));
                    }
                }
                fx.push(Effect::Relayout);
            }
            Action::SplitReplace { replace, with } => {
                let Some(sp) = self.split_of(replace).cloned() else { return };
                let partner = if sp.left == replace { sp.right } else { sp.left };
                if with == partner || !self.tabs.iter().any(|t| t.id == with) {
                    return;
                }
                // Same space (or matching essential) and never agent.
                let ok = self.tab(with).is_some_and(|t| {
                    let agent_tab = self.space(t.space).is_some_and(|sp| sp.is_agent() && !t.essential);
                    !agent_tab && ((t.essential && t.essential_profile == self.current_profile()) || (!t.essential && t.space == self.current_space))
                });
                if !ok {
                    return;
                }
                self.remove_splits_for(&[with]);
                if let Some(sp) = self.splits.iter_mut().find(|sp| sp.left == replace || sp.right == replace) {
                    if sp.left == replace {
                        sp.left = with;
                    } else {
                        sp.right = with;
                    }
                }
                self.drop_tab_object(replace);
                self.show_one(with, fx);
                self.set_active(self.current_space, Some(with));
                if self.tab(with).is_some_and(|t| is_internal_url(&t.url)) {
                    fx.push(Effect::FocusUi);
                } else {
                    fx.push(Effect::Focus(with));
                }
                fx.push(Effect::Relayout);
            }
            Action::Unsplit { id } => self.unsplit_inner(id, fx),
            Action::SwapSplit { id } => {
                if let Some(target) = id.or_else(|| self.active()) {
                    if let Some(sp) = self.splits.iter_mut().find(|s| s.left == target || s.right == target) {
                        std::mem::swap(&mut sp.left, &mut sp.right);
                        fx.push(Effect::Relayout);
                    }
                }
            }
            Action::OpenSplit { left, right, ratio } => {
                if !self.space(self.current_space).is_some_and(|s| !s.is_private() && !s.is_agent()) || !ratio.is_finite() {
                    return;
                }
                let (Some(left), Some(right)) = (split_url(&left), split_url(&right)) else { return };
                let left = self.insert_tab(left, None);
                let right = self.insert_tab(right, Some(left));
                self.splits.push(Split { left, right, ratio: ratio.clamp(0.2, 0.8) });
                self.activate(left, fx);
            }
            Action::SetSplitRatio { ratio } => {
                let active = self.active();
                if let Some(a) = active {
                    if let Some(sp) = self.splits.iter_mut().find(|s| s.left == a || s.right == a) {
                        sp.ratio = ratio.clamp(0.20, 0.80);
                        fx.push(Effect::Relayout);
                    }
                }
            }
            Action::NewWindow => self.open_window(None, false, fx),
            Action::NewPrivateWindow => self.open_window(None, true, fx),
            Action::Quit => fx.push(Effect::Quit),
            Action::OpenWindow { placement } => self.open_window(placement, false, fx),
            Action::MoveTabToNewWindow { id, placement } => self.move_tab_to_new_window(id, placement, fx),
            Action::CloseWindow { id } => self.close_window(id, fx),
            Action::SetWindowPlacement { id, placement } => {
                if let Some(window) = self.windows.iter_mut().find(|window| window.id == id) {
                    window.placement = placement;
                }
            }
            Action::DetachTab { id } => {
                let pinned_or_essential = self.tab(id).is_some_and(|t| t.pinned || t.essential);
                let private = self.tab(id).is_some_and(|t| self.space(t.space).is_some_and(Space::is_private));
                if pinned_or_essential || private || !self.tabs.iter().any(|t| t.id == id) {
                    return;
                }
                // Dissolve any split the tab was in; the partner or neighbor takes over.
                let partner = self.split_of(id).map(|s| if s.left == id { s.right } else { s.left }).filter(|p| self.tab(*p).is_some());
                if self.remove_splits_for(&[id]) {
                    fx.push(Effect::Relayout);
                }
                let was_active = self.active() == Some(id);
                if self.tab(id).is_some_and(|t| t.life != Life::Discarded) {
                    fx.push(Effect::Close(id));
                }
                // The neighbor must be computed before the tab object is dropped.
                let fallback = self.neighbor(id);
                self.drop_tab_object(id);
                if was_active {
                    let next = partner.or(fallback);
                    if let Some(n) = next {
                        self.activate(n, fx);
                    } else {
                        fx.push(Effect::Relayout);
                    }
                }
            }
            Action::AgentNewSpace { agent, name, profile } => {
                let id = self.next_id();
                let hue = HUES[self.spaces.len() % HUES.len()];
                // Agent task names come from the bindings contract and can be
                // longer than the 40-char user-rename cap.
                let name = name.trim().chars().take(200).collect::<String>();
                self.spaces.push(Space {
                    id,
                    name: if name.is_empty() { format!("Space {}", self.spaces.len() + 1) } else { name },
                    hue,
                    active: None,
                    profile,
                    private: false,
                    agent: Some(AgentSpace { agent, ..Default::default() }),
                    finished_at: None,
                });
            }
            Action::AgentClaimSpace { agent, id, name } => {
                if self.space(id).is_some_and(Space::is_private) {
                    return;
                }
                for tab in self.tabs.iter_mut().filter(|tab| tab.space == id && !tab.essential) {
                    tab.home_eligible = false;
                }
                if let Some(s) = self.space_mut(id) {
                    s.finished_at = None;
                    match s.agent.as_mut() {
                        Some(a) => {
                            a.agent = agent;
                            a.ownership = "agent".into();
                            a.reason = None;
                        }
                        None => s.agent = Some(AgentSpace { agent, ..Default::default() }),
                    }
                    if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
                        s.name = name.trim().chars().take(200).collect();
                    }
                }
            }
            Action::AgentCompleteSpace { id } => {
                if let Some(s) = self.space_mut(id) {
                    s.agent = None;
                    s.finished_at = is_agent_profile(&s.profile).then(|| now_ms());
                }
            }
            Action::AgentCloseSpace { id } => {
                let agent_owned = self.space(id).is_some_and(|s| s.agent.is_some());
                if agent_owned && self.spaces.len() > 1 {
                    self.delete_space(id, fx);
                }
            }
            Action::PruneAgentSpaces { before } => {
                let ids: Vec<SpaceId> = self
                    .spaces
                    .iter()
                    .filter(|s| is_agent_profile(&s.profile) && s.agent.is_none() && s.finished_at.is_some_and(|t| t < before))
                    .map(|s| s.id)
                    .collect();
                for id in ids {
                    self.delete_space(id, fx);
                }
            }
            Action::DeleteSpacesOfProfile { profile } => {
                let ids: Vec<SpaceId> = self.spaces.iter().filter(|s| s.profile.as_deref() == Some(profile.as_str())).map(|s| s.id).collect();
                if !ids.is_empty() && ids.len() == self.spaces.len() {
                    let id = self.next_id();
                    self.spaces.push(Space {
                        id,
                        name: "Personal".into(),
                        hue: HUES[0],
                        active: None,
                        profile: None,
                        private: false,
                        agent: None,
                        finished_at: None,
                    });
                }
                for id in ids {
                    self.delete_space(id, fx);
                }
            }
            Action::AgentHandOff { id, reason } => {
                if let Some(a) = self.space_mut(id).and_then(|s| s.agent.as_mut()) {
                    a.ownership = "agentDelegatedToUser".into();
                    a.reason = Some(if reason.is_empty() { "manual_takeover".into() } else { reason });
                }
            }
            Action::AgentTakeOver { id } => {
                if let Some(a) = self.space_mut(id).and_then(|s| s.agent.as_mut()) {
                    a.ownership = "agent".into();
                    a.reason = None;
                }
            }
            Action::AgentSetStatus { id, status } => {
                if let Some(a) = self.space_mut(id).and_then(|s| s.agent.as_mut()) {
                    a.status = status.trim().chars().take(200).collect();
                }
            }
            Action::AgentNewTab { space, url } => {
                let url = omnibox::resolve_with(&url, &self.settings.search);
                self.agent_open(space, url, fx);
            }
            Action::AgentActivateTab { space, id } => {
                let belongs = self.tab(id).is_some_and(|t| !t.essential && t.space == space);
                if !belongs {
                    return;
                }
                if space == self.current_space {
                    self.activate(id, fx);
                } else {
                    self.set_active(space, Some(id));
                }
            }
            Action::AgentCloseTab { id } => {
                let Some((space, was_active)) = self
                    .tab(id)
                    .filter(|t| !t.essential)
                    .map(|t| (t.space, self.space(t.space).is_some_and(|s| s.active == Some(id))))
                else {
                    return;
                };
                let next = was_active.then(|| self.neighbor(id)).flatten();
                self.close(id, fx);
                // close() only picks a neighbour for the visible space; agent spaces
                // keep an active tab too so the space is never left blank.
                if was_active && space != self.current_space {
                    self.set_active(space, next);
                }
            }
        }
    }

    fn push_zoom(&self, step: ZoomStep, fx: &mut Vec<Effect>) {
        if let Some(id) = self.active().filter(|id| self.tab(*id).is_some_and(|tab| !is_internal_url(&tab.url))) {
            fx.push(Effect::Zoom(id, step));
        }
    }

    /// Opens a tab in `space` without switching `current_space`. When the space is
    /// the visible one the new tab is shown; otherwise its webview is created hidden.
    fn agent_open(&mut self, space: SpaceId, url: url::Url, fx: &mut Vec<Effect>) {
        if !self.spaces.iter().any(|s| s.id == space) {
            return;
        }
        let visible = space == self.current_space;
        if visible {
            self.hide_active(fx);
        }
        let id = self.next_id();
        let at = self.section_index(space, false);
        self.tabs.insert(
            at,
            Tab {
                id,
                space,
                essential: false,
                pinned: false,
                pinned_url: None,
                url: url.to_string(),
                title: String::new(),
                favicon: None,
                theme_color: None,
                loading: true,
                can_go_back: false,
                can_go_forward: false,
                audible: false,
                downloading: false,
                muted: false,
                life: Life::Discarded,
                last_active: now_ms(),
                keep_awake: false,
                opener: None,
                essential_profile: None,
                home_eligible: false,
            },
        );
        self.set_active(space, Some(id));
        if let Some(t) = self.tab_mut(id) {
            t.life = Life::Live;
        }
        fx.push(Effect::Create(id, url));
    }

    /// Discards all live non-essential tabs of a space (their webviews belong to
    /// the old profile) and re-shows the active one, which re-creates in the new profile.
    fn recreate_space_tabs(&mut self, space: SpaceId, fx: &mut Vec<Effect>) {
        // A profile move preserves the Space ID, including on profile deletion.
        for closed in self.closed.iter_mut().filter(|c| c.space == space) {
            closed.home_eligible = false;
        }
        for tab in self.tabs.iter_mut().filter(|t| !t.essential && t.space == space) {
            tab.home_eligible = false;
        }
        let ids: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|t| !t.essential && t.space == space && t.life != Life::Discarded)
            .map(|t| t.id)
            .collect();
        for id in &ids {
            fx.push(Effect::Close(*id));
            if let Some(t) = self.tab_mut(*id) {
                t.life = Life::Discarded;
                t.loading = false;
            }
        }
        if space == self.current_space {
            if let Some(active) = self.space(space).and_then(|s| s.active) {
                if self.tab(active).is_some_and(|t| !t.essential && t.life == Life::Discarded) {
                    self.show_tab(active, space, fx);
                    // The split partner recreates alongside the active pane.
                    if let Some(sp) = self.active_split().cloned() {
                        let partner = if sp.left == active { sp.right } else { sp.left };
                        if partner != active && self.tab(partner).is_some_and(|t| !t.essential && t.life == Life::Discarded) {
                            self.show_one(partner, fx);
                        }
                    }
                }
            }
        }
    }

    fn open_window(&mut self, placement: Option<Placement>, private: bool, fx: &mut Vec<Effect>) {
        let space_id = self.next_id();
        let name = if private { "Private".into() } else { format!("Space {}", self.spaces.len() + 1) };
        let hue = if private { 0 } else { HUES[self.spaces.len() % HUES.len()] };
        let profile = if private {
            None
        } else {
            self.space(self.current_space).filter(|space| !space.is_agent()).and_then(|space| space.profile.clone())
        };
        self.spaces.push(Space {
            id: space_id,
            name,
            hue,
            active: None,
            profile,
            private,
            agent: None,
            finished_at: None,
        });
        let window_id = self.next_id();
        self.windows.push(WindowState {
            id: window_id,
            space: space_id,
            sidebar_collapsed: self.sidebar_collapsed,
            placement,
        });
        self.focus_window(window_id);
        fx.push(Effect::OpenWindow(window_id));
    }

    fn move_tab_to_new_window(&mut self, id: TabId, placement: Option<Placement>, fx: &mut Vec<Effect>) {
        let Some(tab) = self.tab(id).cloned() else { return };
        if self.space(tab.space).is_some_and(Space::is_private) {
            return;
        }
        if tab.pinned || tab.essential || internal_root(&tab.url) == "mirage://split" {
            return;
        }
        let Some(source) = self.space(tab.space).cloned() else { return };
        let source_window = self.window_of_space(source.id);
        let sidebar_collapsed = match source_window {
            Some(window) if window == self.focused_window => self.sidebar_collapsed,
            Some(window) => self.windows.iter().find(|state| state.id == window).map(|state| state.sidebar_collapsed).unwrap_or(false),
            None => self.sidebar_collapsed,
        };
        let was_active = source.active == Some(id);
        let partner = self.split_of(id).map(|split| if split.left == id { split.right } else { split.left }).filter(|tab| self.tab(*tab).is_some());
        let fallback = self.neighbor(id);
        let split_changed = self.remove_splits_for(&[id]);
        if was_active {
            self.set_active(source.id, partner.or(fallback));
        }

        let space_id = self.next_id();
        let window_id = self.next_id();
        let name = source.name.clone();
        let hue = source.hue;
        let profile = source.profile.clone();
        if let Some(tab) = self.tab_mut(id) {
            tab.space = space_id;
        }
        self.spaces.push(Space {
            id: space_id,
            name,
            hue,
            active: Some(id),
            profile,
            private: false,
            agent: None,
            finished_at: None,
        });
        self.windows.push(WindowState {
            id: window_id,
            space: space_id,
            sidebar_collapsed,
            placement,
        });
        self.focus_window(window_id);
        if split_changed || was_active {
            fx.push(Effect::Relayout);
        }
        fx.push(Effect::OpenWindow(window_id));
    }

    fn close_window(&mut self, id: WindowId, fx: &mut Vec<Effect>) {
        if self.windows.len() <= 1 {
            return;
        }
        self.sync_focused();
        let Some(index) = self.windows.iter().position(|window| window.id == id) else { return };
        let was_focused = id == self.focused_window;
        let space = if was_focused { self.current_space } else { self.windows[index].space };
        let private = self.space(space).is_some_and(Space::is_private);
        let visible = self.visible_tabs_in(space);
        self.windows.remove(index);
        for tab in visible {
            if !self.is_visible_anywhere(tab)
                && self.tab(tab).is_some_and(|tab| tab.life != Life::Discarded && !is_internal_url(&tab.url))
            {
                fx.push(Effect::Hide(tab));
            }
        }
        if was_focused {
            let next = self.windows[0].id;
            self.focus_window(next);
            fx.push(Effect::FocusWindow(next));
        }
        if private {
            self.delete_space(space, fx);
        }
    }

    /// Removes a space and its non-essential tabs (shared by user delete and agent close).
    fn delete_space(&mut self, id: SpaceId, fx: &mut Vec<Effect>) {
        if self.spaces.len() <= 1 || !self.spaces.iter().any(|space| space.id == id) {
            return;
        }
        let private = self.space(id).is_some_and(Space::is_private);
        let owner = self.window_of_space(id);
        let mut replacement = owner.and_then(|_| {
            self.spaces
                .iter()
                .filter(|space| space.id != id)
                .find(|space| !space.is_private() && self.window_of_space(space.id).is_none())
                .map(|space| space.id)
        });
        if owner.is_some() && replacement.is_none() {
            let space_id = self.next_id();
            let name = format!("Space {}", self.spaces.len());
            let hue = HUES[(self.spaces.len() - 1) % HUES.len()];
            self.spaces.push(Space {
                id: space_id,
                name,
                hue,
                active: None,
                profile: None,
                private: false,
                agent: None,
                finished_at: None,
            });
            replacement = Some(space_id);
        }
        if let (Some(owner_id), Some(space)) = (owner, replacement) {
            if owner_id == self.focused_window {
                self.switch_space(space, fx);
            } else if let Some(window) = self.windows.iter_mut().find(|window| window.id == owner_id) {
                window.space = space;
            }
        }
        let ids: Vec<TabId> = self.tabs.iter().filter(|t| !t.essential && t.space == id).map(|t| t.id).collect();
        self.remove_tabs(&ids, fx);
        if private {
            self.closed.retain(|closed| closed.space != id);
        }
        self.spaces.retain(|s| s.id != id);
    }

    /// Hibernation tiers for background tabs (never the visible one, audible, or downloading):
    /// hidden → suspended after `suspend_after` ms → discarded after `discard_after` ms.
    /// Also caps how many background webviews may stay alive.
    fn sweep(&mut self, now: u64, suspend_after: u64, discard_after: u64) -> Vec<Effect> {
        let mut fx = Vec::new();
        let visible = self.visible_tabs_all();
        let mut alive: Vec<(u64, TabId)> = Vec::new();
        // Agent task spaces — and Spaces still on an agent profile after
        // finish/complete — stay live: agents drive them while the user looks
        // elsewhere, and kept tabs must retain their webviews (targetIds) for
        // the SDK's cross-session page ledger.
        let agent_spaces: Vec<SpaceId> = self
            .spaces
            .iter()
            .filter(|s| s.agent.is_some() || is_agent_profile(&s.profile))
            .map(|s| s.id)
            .collect();
        for t in &mut self.tabs {
            if visible.contains(&t.id) || t.life == Life::Discarded || t.audible || t.downloading {
                continue;
            }
            // PDFs, open documents/editors, internal pages and user-pinned-awake
            // tabs never sleep: losing their webview loses unsaved work.
            if t.keep_awake || is_protected_document(&t.url) {
                continue;
            }
            // Agent task spaces stay live: agents drive them while the user looks elsewhere.
            if agent_spaces.contains(&t.space) {
                continue;
            }
            let idle = now.saturating_sub(t.last_active);
            if idle >= discard_after {
                fx.push(Effect::Close(t.id));
                t.life = Life::Discarded;
                t.loading = false;
            } else {
                if idle >= suspend_after && t.life == Life::Live {
                    fx.push(Effect::Suspend(t.id));
                    t.life = Life::Suspended;
                }
                alive.push((t.last_active, t.id));
            }
        }
        if alive.len() > MAX_LIVE {
            alive.sort_unstable();
            for &(_, id) in &alive[..alive.len() - MAX_LIVE] {
                if let Some(t) = self.tab_mut(id) {
                    t.life = Life::Discarded;
                    t.loading = false;
                    fx.retain(|e| *e != Effect::Suspend(id));
                    fx.push(Effect::Close(id));
                }
            }
        }
        fx
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(n: usize) -> State {
        let mut s = State::default();
        for i in 0..n {
            s.open(Url::parse(&format!("https://e{i}.com")).unwrap(), &mut Vec::new());
        }
        s
    }

    fn order(s: &State) -> Vec<TabId> {
        s.space_list(s.current_space)
    }

    fn add_space(s: &mut State, id: SpaceId, name: &str, active: Option<TabId>) {
        s.spaces.push(Space {
            id,
            name: name.into(),
            hue: HUES[s.spaces.len() % HUES.len()],
            active,
            profile: None,
            private: false,
            agent: None,
            finished_at: None,
        });
    }

    fn add_window(s: &mut State, id: WindowId, space: SpaceId, sidebar_collapsed: bool) {
        s.windows.push(WindowState { id, space, sidebar_collapsed, placement: None });
    }

    #[test]
    fn history_internal_page_and_search_suggestions_default() {
        assert_eq!(internal_title("mirage://history"), "History");
        assert_eq!(internal_root("mirage://history?q=rust"), "mirage://history");
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.search_suggestions);
    }

    #[test]
    fn new_tabs_go_to_top_of_today_and_hide_previous() {
        let mut s = with(2);
        assert_eq!(order(&s), vec![3, 2]);
        let fx = s.reduce(Action::NewTab { url: Some("x.com".into()) });
        assert_eq!(order(&s), vec![4, 3, 2]);
        assert!(matches!(fx[..], [Effect::Hide(3), Effect::Create(4, _)]));
    }

    #[test]
    fn home_task_is_local_to_an_empty_space_and_stops_at_profile_changes() {
        let mut s = with(1);
        s.reduce(Action::CloseTab { id: None });
        s.reduce(Action::NewSpace { name: None, profile: None });
        assert!(s.home_task(s.current_space).is_none());
        s.reduce(Action::NewTab { url: Some("https://elsewhere.example".into()) });
        s.reduce(Action::CloseTab { id: None });
        s.reduce(Action::SwitchSpace { id: 1 });
        s.reduce(Action::OpenInternal { url: "mirage://history".into() });
        assert!(s.home_task(1).is_none());
        s.reduce(Action::CloseTab { id: None });
        let mut s = s.persistable().restored();
        assert_eq!(s.home_task(1).unwrap().url, "https://e0.com/");
        s.reduce(Action::NewTab { url: Some("https://personal.example".into()) });
        s.reduce(Action::CreateProfile { name: "Work".into(), move_space: Some(1) });
        s.reduce(Action::CloseTab { id: None });
        assert!(s.home_task(1).is_none());
    }

    #[test]
    fn home_task_skips_legacy_and_sensitive_records() {
        let mut s = with(1);
        s.reduce(Action::CloseTab { id: None });
        let mut legacy = serde_json::to_value(&s).unwrap();
        legacy["closed"][0].as_object_mut().unwrap().remove("homeEligible").unwrap();
        let loaded: State = serde_json::from_value(legacy).unwrap();
        assert!(loaded.restored().home_task(1).is_none());
        for url in ["https://user@example.org/", "https://mirage.ui/index.html", "file:///C:/report.pdf"] {
            s.closed[0].url = url.into();
            assert!(s.home_task(1).is_none());
        }
    }

    #[test]
    fn home_task_excludes_agent_tabs_even_after_personal_space_is_released() {
        let mut s = with(1);
        s.reduce(Action::AgentClaimSpace { agent: "test".into(), id: 1, name: None });
        s.reduce(Action::AgentNewTab { space: 1, url: "https://task.example".into() });
        s.reduce(Action::AgentCompleteSpace { id: 1 });
        s.reduce(Action::CloseTab { id: None });
        s.reduce(Action::CloseTab { id: None });
        assert!(s.home_task(1).is_none());
    }

    #[test]
    fn close_active_selects_neighbor_and_records_closed() {
        let mut s = with(3); // order [4, 3, 2], active 4
        s.reduce(Action::Activate { id: 3 });
        let fx = s.reduce(Action::CloseTab { id: None });
        assert_eq!(s.active(), Some(2));
        assert_eq!(fx, vec![Effect::Close(3), Effect::Show(2)]);
        s.reduce(Action::CloseTab { id: None });
        assert_eq!(s.active(), Some(4));
        s.reduce(Action::CloseTab { id: None });
        assert_eq!(s.active(), None);
        assert_eq!(s.closed.len(), 3);
        let fx = s.reduce(Action::ReopenClosed);
        assert!(matches!(fx[..], [Effect::Create(_, ref u)] if u.as_str() == "https://e2.com/"));
    }

    #[test]
    fn unknown_tab_is_a_noop() {
        let mut s = with(2);
        assert!(s.reduce(Action::Activate { id: 999 }).is_empty());
        assert_eq!(s.active(), Some(3));
    }

    #[test]
    fn discarded_tab_is_recreated() {
        let mut s = with(2);
        s.tab_mut(2).unwrap().life = Life::Discarded;
        let fx = s.reduce(Action::Activate { id: 2 });
        assert!(matches!(fx[..], [Effect::Hide(3), Effect::Create(2, _)]));
        assert_eq!(s.tab(2).unwrap().life, Life::Live);
    }

    #[test]
    fn cycling_wraps_within_space() {
        let mut s = with(3); // [4, 3, 2], active 4
        s.reduce(Action::PrevTab);
        assert_eq!(s.active(), Some(2));
        s.reduce(Action::NextTab);
        assert_eq!(s.active(), Some(4));
        s.reduce(Action::SelectLast);
        assert_eq!(s.active(), Some(2));
        s.reduce(Action::SelectIndex { index: 1 });
        assert_eq!(s.active(), Some(3));
    }

    #[test]
    fn pinning_moves_to_pinned_section_and_close_unloads() {
        let mut s = with(3); // [4, 3, 2]
        s.reduce(Action::TogglePin { id: Some(2) });
        assert_eq!(order(&s), vec![2, 4, 3]);
        s.reduce(Action::TogglePin { id: Some(3) });
        assert_eq!(order(&s), vec![2, 3, 4]);
        s.reduce(Action::Activate { id: 2 });
        s.tab_mut(2).unwrap().url = "https://elsewhere.com/".into();
        let fx = s.reduce(Action::CloseTab { id: None });
        let t = s.tab(2).unwrap();
        assert_eq!((t.life, t.url.as_str()), (Life::Discarded, "https://e0.com/"));
        assert_eq!(fx[0], Effect::Close(2));
        assert_eq!(s.active(), Some(3));
        s.reduce(Action::TogglePin { id: Some(3) });
        assert_eq!(order(&s), vec![2, 3, 4]);
        assert!(!s.tab(3).unwrap().pinned);
    }

    #[test]
    fn drag_reorders_and_crosses_sections() {
        let mut s = with(3); // [4, 3, 2]
        s.reduce(Action::Move { id: 2, before: Some(4), pinned: false, essential: false });
        assert_eq!(order(&s), vec![2, 4, 3]);
        s.reduce(Action::Move { id: 3, before: None, pinned: true, essential: false });
        assert_eq!(order(&s), vec![3, 2, 4]);
        assert_eq!(s.tab(3).unwrap().pinned_url.as_deref(), Some("https://e1.com/"));
        s.reduce(Action::Move { id: 2, before: None, pinned: false, essential: false });
        assert_eq!(order(&s), vec![3, 4, 2]);
    }

    #[test]
    fn split_at_edge_orders_panes_and_rejects_stale_targets() {
        for left in [true, false] {
            let mut s = with(3);
            let fx = s.reduce(Action::SplitAtEdge { id: 2, active: 4, left });
            let split = s.active_split().unwrap();
            assert_eq!((split.left, split.right), if left { (2, 4) } else { (4, 2) });
            assert!(fx.contains(&Effect::Show(2)) && fx.contains(&Effect::Relayout));
            assert_eq!(s.active(), Some(2));
            let before = s.splits.clone();
            assert!(s.reduce(Action::SplitAtEdge { id: 3, active: 4, left }).is_empty());
            assert_eq!(s.splits, before);
        }
    }

    #[test]
    fn drops_refuse_other_profiles_private_agent_and_foreign_tabs() {
        let mut s = with(3);
        add_space(&mut s, 10, "Work", None);
        s.space_mut(10).unwrap().profile = Some("work".into());
        add_space(&mut s, 11, "Private", None);
        s.space_mut(11).unwrap().private = true;
        add_space(&mut s, 12, "Task", None);
        s.space_mut(12).unwrap().agent = Some(AgentSpace::default());
        s.tab_mut(2).unwrap().space = 10;
        for space in [1, 10, 11, 12, 13] {
            assert!(s.reduce(Action::DropOnSpace { id: 4, space }).is_empty());
        }
        s.reduce(Action::Move { id: 2, before: None, pinned: false, essential: true });
        s.reduce(Action::Move { id: 4, before: Some(2), pinned: false, essential: false });
        s.reduce(Action::SplitAtEdge { id: 2, active: 4, left: false });
        assert!(!s.tab(2).unwrap().essential);
        assert_eq!(order(&s), vec![4, 3]);
        assert!(s.splits.is_empty());
        assert!(s.tab_undo_notice(1).is_none());
    }

    #[test]
    fn undo_move_restores_position_and_pinned_home_without_reverting_live_page() {
        let mut s = with(3);
        add_space(&mut s, 10, "Other", None);
        s.reduce(Action::Move { id: 4, before: None, pinned: true, essential: false });
        let stale = s.tab_undo_notice(1).unwrap().token;
        let home = s.tab(4).unwrap().pinned_url.clone();
        let fx = s.reduce(Action::DropOnSpace { id: 4, space: 10 });
        assert!(fx.contains(&Effect::Hide(4)) && !fx.contains(&Effect::Close(4)));
        assert_eq!(s.active(), Some(3));
        let token = s.tab_undo_notice(1).unwrap().token;
        s.reduce(Action::UndoTabChange { token: stale });
        assert_eq!(s.tab(4).unwrap().space, 10);
        s.tab_mut(4).unwrap().url = "https://live.example/".into();
        let fx = s.reduce(Action::UndoTabChange { token });
        assert_eq!(s.active(), Some(4));
        assert_eq!(order(&s), vec![4, 3, 2]);
        assert_eq!(s.tab(4).unwrap().url, "https://live.example/");
        assert_eq!(s.tab(4).unwrap().pinned_url, home);
        assert!(s.tab(4).unwrap().pinned);
        assert!(fx.contains(&Effect::Show(4)) && fx.contains(&Effect::Hide(3)));
        assert!(s.reduce(Action::UndoTabChange { token }).is_empty());
    }

    #[test]
    fn undo_reorder_restores_exact_slot_and_dismiss_is_token_scoped() {
        let mut s = with(3);
        s.reduce(Action::Move { id: 3, before: Some(4), pinned: false, essential: false });
        assert_eq!(order(&s), vec![3, 4, 2]);
        let token = s.tab_undo_notice(1).unwrap().token;
        s.reduce(Action::DismissTabUndo { token: token + 1 });
        assert!(s.reduce(Action::UndoTabChange { token }).is_empty());
        assert_eq!(order(&s), vec![4, 3, 2]);
        s.reduce(Action::Move { id: 3, before: None, pinned: true, essential: false });
        let token = s.tab_undo_notice(1).unwrap().token;
        s.reduce(Action::DismissTabUndo { token });
        s.reduce(Action::UndoTabChange { token });
        assert!(s.tab(3).unwrap().pinned);
    }

    #[test]
    fn undo_private_clear_remains_in_memory_in_its_own_window() {
        let mut s = with(1);
        s.reduce(Action::NewPrivateWindow);
        let window = s.focused_window;
        let private = s.current_space;
        s.reduce(Action::NewTab { url: Some("https://private.example".into()) });
        s.reduce(Action::NewTab { url: Some("https://active.example".into()) });
        s.reduce(Action::ClearToday);
        let token = s.tab_undo_notice(window).unwrap().token;
        assert!(s.tab_undo_notice(1).is_none());
        assert!(!serde_json::to_string(&s.persistable()).unwrap().contains("private.example"));
        s.reduce(Action::UndoTabChange { token });
        assert_eq!(s.tabs.iter().filter(|tab| tab.space == private).count(), 2);
        assert!(s.closed.is_empty());
    }

    #[test]
    fn moving_unfocused_split_half_hides_it_and_undo_restores_both_views() {
        let (mut s, a, b) = split_pair();
        add_space(&mut s, 10, "Other", None);
        let fx = s.reduce(Action::DropOnSpace { id: a, space: 10 });
        assert!(fx.contains(&Effect::Hide(a)) && fx.contains(&Effect::Relayout));
        assert_eq!(s.visible_tabs(), vec![b]);
        let token = s.tab_undo_notice(1).unwrap().token;
        let fx = s.reduce(Action::UndoTabChange { token });
        assert!(fx.contains(&Effect::Show(a)) && fx.contains(&Effect::Relayout));
        assert_eq!(s.active(), Some(b));
        assert_eq!(s.visible_tabs(), vec![a, b]);
    }

    #[test]
    fn undo_clear_restores_order_closed_history_and_background_split_with_fresh_ids() {
        let mut s = with(MAX_CLOSED + 5);
        s.reduce(Action::CloseTab { id: None });
        let closed = s.closed.clone();
        let active = s.active().unwrap();
        s.reduce(Action::Activate { id: 2 });
        s.reduce(Action::SplitWith { id: 3 });
        s.reduce(Action::Activate { id: active });
        s.tab_mut(3).unwrap().opener = Some(2);
        s.tab_mut(2).unwrap().audible = true;
        let urls: Vec<_> = s.tabs.iter().map(|t| t.url.clone()).collect();
        let first_fresh = s.next_id;
        s.reduce(Action::ClearToday);
        let notice = s.tab_undo_notice(1).unwrap();
        assert_eq!(notice.cleared, urls.len() - 1);
        assert_eq!(s.closed.len(), MAX_CLOSED);
        assert!(s.persistable().tab_undo_notice(1).is_none());
        assert!(s.reduce(Action::UndoTabChange { token: notice.token }).is_empty());
        assert_eq!(s.closed, closed);
        assert_eq!(s.tabs.iter().map(|t| t.url.clone()).collect::<Vec<_>>(), urls);
        assert_eq!(s.visible_tabs(), vec![active]);
        assert!(s.tabs.iter().filter(|t| t.id != active).all(|t| {
            t.id >= first_fresh && t.life == Life::Discarded && !t.loading && !t.audible
        }));
        let split = &s.splits[0];
        assert_eq!(s.tab(split.right).unwrap().opener, Some(split.left));
        assert_eq!(s.tab(split.left).unwrap().url, "https://e0.com/");
    }

    #[test]
    fn undo_is_scoped_to_source_window_and_reopen_supersedes_clear() {
        let mut s = with(3);
        add_space(&mut s, 10, "Other", None);
        add_window(&mut s, 11, 10, false);
        s.reduce(Action::ClearToday);
        let token = s.tab_undo_notice(1).unwrap().token;
        s.focus_window(11);
        assert!(s.tab_undo_notice(11).is_none());
        s.reduce(Action::UndoTabChange { token });
        assert_eq!(s.tabs.len(), 1);
        s.focus_window(1);
        s.reduce(Action::ReopenClosed);
        assert!(s.tab_undo_notice(1).is_none());
        s.reduce(Action::UndoTabChange { token });
        assert_eq!(s.tabs.len(), 2);
    }

    #[test]
    fn essentials_are_global_across_spaces() {
        let mut s = with(2); // space 1: [3, 2]
        s.reduce(Action::ToggleEssential { id: Some(2) });
        assert!(s.tab(2).unwrap().essential);
        assert!(!s.tab(2).unwrap().pinned);
        assert_eq!(order(&s), vec![2, 3]);
        s.reduce(Action::NewSpace { name: Some("Dev.".into()), profile: None });
        let dev = s.current_space;
        // Essential tab 2 appears in Dev space too, and activating it stays in Dev space.
        assert_eq!(order(&s), vec![2]);
        s.reduce(Action::Activate { id: 2 });
        assert_eq!(s.current_space, dev);
        assert_eq!(s.active(), Some(2));
        // Deleting Dev space keeps global essentials intact.
        s.reduce(Action::DeleteSpace { id: dev });
        assert!(s.tab(2).is_some());
    }

    #[test]
    fn spaces_keep_their_own_active_tab() {
        let mut s = with(2); // space 1: [3, 2], active 3
        let fx = s.reduce(Action::NewSpace { name: Some("Work".into()), profile: None });
        assert_eq!(fx, vec![Effect::Hide(3), Effect::Relayout]);
        let work = s.current_space;
        s.reduce(Action::NewTab { url: Some("w.com".into()) });
        assert_eq!(order(&s).len(), 1);
        let fx = s.reduce(Action::SwitchSpace { id: 1 });
        assert!(matches!(fx[..], [Effect::Hide(_), Effect::Show(3)]));
        // Activating a tab from another space switches to it.
        let w = s.tabs.iter().find(|t| t.space == work).unwrap().id;
        s.reduce(Action::Activate { id: w });
        assert_eq!(s.current_space, work);
        // Deleting the current space closes its tabs and moves to another.
        let fx = s.reduce(Action::DeleteSpace { id: work });
        assert!(fx.contains(&Effect::Close(w)));
        assert_eq!(s.current_space, 1);
        assert_eq!(s.spaces.len(), 1);
        assert!(s.reduce(Action::DeleteSpace { id: 1 }).is_empty());
    }

    #[test]
    fn move_to_space_and_clear_today() {
        let mut s = with(3); // [4, 3, 2], active 4
        s.reduce(Action::TogglePin { id: Some(2) });
        s.reduce(Action::NewSpace { name: None, profile: None });
        let other = s.current_space;
        s.reduce(Action::SwitchSpace { id: 1 });
        let fx = s.reduce(Action::MoveToSpace { id: 4, space: other });
        assert_eq!(fx[0], Effect::Hide(4));
        assert_eq!(s.tab(4).unwrap().space, other);
        assert_eq!(s.active(), Some(3));
        s.reduce(Action::NewTab { url: Some("c.com".into()) });
        s.reduce(Action::Activate { id: 3 });
        let fx = s.reduce(Action::ClearToday);
        // The active tab survives; the other unpinned Today tab is cleared.
        assert_eq!(fx, vec![Effect::Close(6)]);
        assert_eq!(order(&s), vec![2, 3]);
        assert_eq!(s.active(), Some(3));
        assert_eq!(s.tab(3).unwrap().life, Life::Live);
        assert_eq!(s.closed.last().unwrap().url, "https://c.com/");
        // Duplicate lands right after its source.
        s.reduce(Action::NewTab { url: Some("a.com".into()) });
        s.reduce(Action::NewTab { url: Some("b.com".into()) });
        let list = order(&s);
        s.reduce(Action::Duplicate { id: list[2] });
        assert_eq!(s.tab(order(&s)[3]).unwrap().url, "https://a.com/");
    }

    #[test]
    fn open_internal_updates_section_both_directions() {
        let mut st = State::default();
        st.reduce(Action::OpenInternal { url: "mirage://settings/passwords".into() });
        let tabs_before = st.tabs.len();
        let id = st.tabs[0].id;
        assert_eq!(st.tabs[0].url, "mirage://settings/passwords");
        // A more specific section, then back up to the bare root: same tab updated.
        st.reduce(Action::OpenInternal { url: "mirage://settings".into() });
        assert_eq!(st.tabs.len(), tabs_before, "no second tab");
        assert_eq!(st.tabs[0].url, "mirage://settings");
        // OpenSettings preserves the section the user is on.
        st.reduce(Action::OpenInternal { url: "mirage://settings/passwords".into() });
        st.reduce(Action::OpenSettings);
        assert_eq!(st.tabs.len(), tabs_before);
        assert_eq!(st.tabs[0].url, "mirage://settings/passwords");
        assert_eq!(st.space(st.tabs[0].space).and_then(|sp| sp.active), Some(id));
    }

    #[test]
    fn sites_settings_url_is_an_internal_settings_page() {
        let url = "mirage://settings/sites";
        assert!(is_internal_url(url));
        assert_eq!(internal_root(url), "mirage://settings");
        assert_eq!(internal_title(url), "Settings");

        let mut state = State::default();
        state.reduce(Action::OpenInternal { url: url.into() });
        assert_eq!(state.tabs[0].url, url);
    }

    #[test]
    fn protected_documents_never_sleep() {
        let mut s = State::default();
        let mut fx = Vec::new();
        for (i, url) in [
            "https://example.com/paper.pdf",
            "https://mirage.pdf/editor?src=x",
            "https://docs.google.com/document/d/abc",
            "file:///C:/notes/todo.txt",
            "mirage://settings",
        ]
        .iter()
        .enumerate()
        {
            s.open(Url::parse(url).unwrap(), &mut fx);
            let id = s.active().unwrap();
            s.tab_mut(id).unwrap().last_active = 0;
            let _ = i;
        }
        // All but the last are hidden background tabs now.
        let fx = s.reduce(Action::Sweep { now: 10_000_000, suspend_after: 1000, discard_after: 2000 });
        assert!(fx.is_empty(), "protected tabs must not suspend or discard: {fx:?}");
        assert!(s.tabs.iter().all(|t| t.life == Life::Live));
    }

    #[test]
    fn keep_awake_tab_never_sleeps() {
        let mut s = with(2);
        s.reduce(Action::ToggleKeepAwake { id: Some(2) });
        assert!(s.tab(2).unwrap().keep_awake);
        s.tab_mut(2).unwrap().last_active = 0;
        // Even beyond the MAX_LIVE cap, keep_awake is never evicted.
        for i in 0..12 {
            let mut fx = Vec::new();
            s.open(Url::parse(&format!("https://f{i}.com")).unwrap(), &mut fx);
        }
        s.reduce(Action::Activate { id: 2 });
        s.reduce(Action::Activate { id: s.space_list(1)[0] });
        s.tab_mut(2).unwrap().last_active = 0;
        let fx = s.reduce(Action::Sweep { now: 10_000_000, suspend_after: 1000, discard_after: 2000 });
        assert!(!fx.iter().any(|e| matches!(e, Effect::Close(2) | Effect::Suspend(2))));
        assert_ne!(s.tab(2).unwrap().life, Life::Discarded);
    }

    #[test]
    fn overlays_are_ui_only() {
        let mut s = with(2);
        assert_eq!(s.reduce(Action::CommandBar), vec![Effect::Ui("command-bar")]);
        assert_eq!(s.reduce(Action::NewTab { url: None }), vec![Effect::Ui("command-bar")]);
        assert_eq!(s.reduce(Action::FocusOmnibox), vec![Effect::Ui("focus-omnibox")]);
        assert_eq!(s.reduce(Action::FocusContent), vec![Effect::Focus(3)]);
        assert_eq!(s.reduce(Action::ToggleSidebar), vec![Effect::Relayout]);
        assert_eq!(s.content_left_for(s.focused_window), INSET);
    }

    #[test]
    fn find_and_print_actions_reduce_to_effects() {
        let mut s = with(2);
        assert_eq!(s.reduce(Action::Find), vec![Effect::Ui("find")]);
        assert_eq!(s.reduce(Action::FindNext), vec![Effect::Ui("find-next")]);
        assert_eq!(s.reduce(Action::FindPrev), vec![Effect::Ui("find-prev")]);
        assert_eq!(s.reduce(Action::Print), vec![Effect::Print]);
    }

    #[test]
    fn fullscreen_toggle_emits_effect_without_changing_state() {
        let mut s = with(2);
        let before = serde_json::to_value(&s).unwrap();
        assert_eq!(s.reduce(Action::ToggleFullscreen), vec![Effect::ToggleFullscreen]);
        assert_eq!(serde_json::to_value(&s).unwrap(), before);
    }

    #[test]
    fn zoom_actions_target_the_active_web_tab_only() {
        let mut s = with(2);
        let active = s.active().unwrap();
        assert_eq!(s.reduce(Action::ZoomIn), vec![Effect::Zoom(active, ZoomStep::In)]);
        assert_eq!(s.reduce(Action::ZoomOut), vec![Effect::Zoom(active, ZoomStep::Out)]);
        assert_eq!(s.reduce(Action::ZoomReset), vec![Effect::Zoom(active, ZoomStep::Reset)]);

        s.tab_mut(active).unwrap().url = "mirage://settings".into();
        assert!(s.reduce(Action::ZoomIn).is_empty());
    }

    #[test]
    fn popups_open_next_to_opener_and_return_on_close() {
        let mut s = with(3); // [4, 3, 2], active 4
        s.reduce(Action::Activate { id: 2 });
        let (id, fx) = s.open_popup(Some(2), "https://auth.example/login");
        assert_eq!(order(&s), vec![4, 3, 2, id]);
        assert!(matches!(fx[..], [Effect::Hide(2), Effect::Create(i, ref u)] if i == id && u.as_str() == "https://auth.example/login"));
        // window.close() from the popup goes back to the opener, not the neighbour.
        s.reduce(Action::Activate { id: 3 });
        s.reduce(Action::Activate { id });
        s.reduce(Action::CloseTab { id: Some(id) });
        assert_eq!(s.active(), Some(2));
    }

    #[test]
    fn sweep_suspends_then_discards_idle_background_tabs() {
        let mut s = with(3); // [4, 3, 2], active 4
        let t0 = now_ms();
        for t in &mut s.tabs {
            t.last_active = t0;
        }
        s.tab_mut(3).unwrap().audible = true;
        let sweep = |s: &mut State, dt| s.reduce(Action::Sweep { now: t0 + dt, suspend_after: 100, discard_after: 1000 });
        assert!(sweep(&mut s, 50).is_empty());
        assert_eq!(sweep(&mut s, 150), vec![Effect::Suspend(2)]);
        assert_eq!(s.tab(2).unwrap().life, Life::Suspended);
        assert!(sweep(&mut s, 500).is_empty(), "already suspended; audible tab exempt");
        assert_eq!(sweep(&mut s, 1500), vec![Effect::Close(2)]);
        assert_eq!(s.tab(2).unwrap().life, Life::Discarded);
        assert_eq!(s.tab(4).unwrap().life, Life::Live, "visible tab untouched");
        // A suspended tab is shown again when activated.
        let fx = s.reduce(Action::Activate { id: 2 });
        assert!(matches!(fx[..], [Effect::Hide(4), Effect::Create(2, _)]));
    }

    #[test]
    fn sweep_keeps_downloading_tabs_live() {
        let mut s = with(2);
        assert!(s.reduce(Action::SetTabDownloading { id: 2, on: true }).is_empty());
        s.tab_mut(2).unwrap().last_active = 0;
        let fx = s.reduce(Action::Sweep { now: 10_000, suspend_after: 100, discard_after: 200 });
        assert!(!fx.iter().any(|e| matches!(e, Effect::Suspend(2) | Effect::Close(2))));
        assert_eq!(s.tab(2).unwrap().life, Life::Live);
    }

    #[test]
    fn downloading_flag_is_not_persisted() {
        let mut s = with(1);
        let id = s.active().unwrap();
        s.tab_mut(id).unwrap().downloading = true;
        let value = serde_json::to_value(&s).unwrap();
        let tab = value["tabs"].as_array().unwrap().iter().find(|tab| tab["id"].as_u64() == Some(id)).unwrap();
        assert!(tab.get("downloading").is_none());
        let restored: State = serde_json::from_value(value).unwrap();
        assert!(!restored.tab(id).unwrap().downloading);
        assert!(!s.restored().tab(id).unwrap().downloading);
    }

    #[test]
    fn sweep_caps_live_background_tabs() {
        let mut s = with(MAX_LIVE + 3);
        for (i, t) in s.tabs.iter_mut().enumerate() {
            t.last_active = 1000 + i as u64;
        }
        let fx = s.reduce(Action::Sweep { now: 2000, suspend_after: u64::MAX, discard_after: u64::MAX });
        let closed = fx.iter().filter(|e| matches!(e, Effect::Close(_))).count();
        assert_eq!(closed, 2); // MAX_LIVE + 2 background tabs -> 2 over the cap
        let live = s.tabs.iter().filter(|t| t.life != Life::Discarded).count();
        assert_eq!(live, MAX_LIVE + 1); // + the visible tab
    }

    fn agent_space(s: &mut State, name: &str, profile: Option<&str>) -> SpaceId {
        s.reduce(Action::AgentNewSpace {
            agent: "qa-agent".into(),
            name: name.into(),
            profile: profile.map(str::to_string),
        });
        s.spaces.iter().find(|sp| sp.name == name).expect("agent space").id
    }

    #[test]
    fn agent_space_create_complete_close_claim() {
        let mut s = with(1); // space 1 personal, tab 2
        let cur = s.current_space;
        let id = agent_space(&mut s, "agent-run", Some("agent-qa"));
        let sp = s.space(id).unwrap();
        assert_eq!(sp.profile.as_deref(), Some("agent-qa"));
        assert_eq!(sp.agent.as_ref().unwrap().ownership, "agent");
        assert_eq!(s.current_space, cur, "agent space must not steal the user's space");
        assert!(s.space_list(id).is_empty());

        // claim a user space keeps id, tabs and profile (personal -> approval is bridge-side)
        let claimed = agent_space(&mut s, "user-space", None);
        // make it a plain user space first, then claim
        s.space_mut(claimed).unwrap().agent = None;
        s.reduce(Action::AgentNewTab { space: claimed, url: "https://a.com".into() });
        let tab = s.space_list(claimed)[0];
        s.reduce(Action::AgentClaimSpace { agent: "qa-agent".into(), id: claimed, name: Some("renamed".into()) });
        let sp = s.space(claimed).unwrap();
        assert_eq!(sp.name, "renamed");
        assert!(sp.agent.is_some());
        assert_eq!(sp.profile, None);
        assert_eq!(s.tab(tab).unwrap().space, claimed, "claim keeps tabs");

        // complete -> user-owned, profile kept
        s.reduce(Action::AgentCompleteSpace { id: claimed });
        assert!(s.space(claimed).unwrap().agent.is_none());
        assert!(s.space(claimed).unwrap().profile.is_none());

        // close removes the space and its tabs
        s.reduce(Action::AgentClaimSpace { agent: "qa-agent".into(), id: claimed, name: None });
        let fx = s.reduce(Action::AgentCloseSpace { id: claimed });
        assert!(s.space(claimed).is_none());
        assert!(s.tab(tab).is_none());
        assert!(fx.iter().any(|e| matches!(e, Effect::Close(t) if *t == tab)));

        // close on a user space is a no-op
        assert!(s.reduce(Action::AgentCloseSpace { id: 1 }).is_empty());
        assert!(s.space(1).is_some());
        let _ = id;
    }

    #[test]
    fn restoring_releases_agent_space_ownership() {
        let mut s = State::default();
        let personal = s.spaces[0].id;
        let agent = agent_space(&mut s, "agent-run", Some("agent-qa"));
        assert!(s.space(agent).unwrap().agent.is_some());

        let restored = s.restored();

        assert!(restored.space(personal).unwrap().agent.is_none());
        assert!(restored.space(agent).unwrap().agent.is_none());
        assert!(restored.space(agent).unwrap().finished_at.is_some());
    }

    #[test]
    fn pruning_only_removes_old_finished_agent_spaces() {
        let mut s = State::default();
        let old = agent_space(&mut s, "old", Some("agent-qa"));
        let exact = agent_space(&mut s, "exact", Some("agent-qa"));
        let future = agent_space(&mut s, "future", Some("agent-qa"));
        let owned = agent_space(&mut s, "owned", Some("agent-qa"));
        let user_profile = agent_space(&mut s, "user-profile", Some("work-profile"));
        for (id, finished_at) in [(old, Some(999)), (exact, Some(1000)), (future, Some(1001)), (owned, Some(1)), (user_profile, Some(1))] {
            let space = s.spaces.iter_mut().find(|space| space.id == id).unwrap();
            space.finished_at = finished_at;
            if id != owned {
                space.agent = None;
            }
        }
        let personal = s.spaces[0].id;
        s.spaces[0].finished_at = Some(1);

        s.reduce(Action::PruneAgentSpaces { before: 1000 });

        assert!(s.space(old).is_none());
        assert!(s.space(exact).is_some());
        assert!(s.space(future).is_some());
        assert!(s.space(owned).is_some());
        assert!(s.space(user_profile).is_some());
        assert!(s.space(personal).is_some());
    }

    #[test]
    fn pruning_repairs_a_window_showing_the_removed_space() {
        let mut s = State::default();
        let id = agent_space(&mut s, "finished", Some("agent-qa"));
        let space = s.spaces.iter_mut().find(|space| space.id == id).unwrap();
        space.agent = None;
        space.finished_at = Some(10);
        s.current_space = id;
        s.windows[0].space = id;

        s.reduce(Action::PruneAgentSpaces { before: 11 });

        assert!(s.space(id).is_none());
        assert_eq!(s.current_space, 1);
        assert_eq!(s.windows[0].space, 1);
    }

    #[test]
    fn deleting_only_spaces_of_a_profile_creates_personal_and_repairs_window() {
        let mut s = State::default();
        let id = s.spaces[0].id;
        s.spaces[0].profile = Some("agent-qa".into());
        s.spaces[0].agent = Some(AgentSpace::default());
        s.current_space = id;
        s.windows[0].space = id;

        s.reduce(Action::DeleteSpacesOfProfile { profile: "agent-qa".into() });

        assert!(s.space(id).is_none());
        assert_eq!(s.spaces.len(), 1);
        let personal = &s.spaces[0];
        assert_eq!(personal.name, "Personal");
        assert!(personal.profile.is_none());
        assert!(personal.agent.is_none());
        assert_eq!(s.current_space, personal.id);
        assert_eq!(s.windows[0].space, personal.id);
    }

    #[test]
    fn agent_tabs_stay_in_their_space_and_profile() {
        let mut s = with(1); // personal space 1, tab 2 live? (Discarded until shown)
        let cur = s.current_space;
        let ag = agent_space(&mut s, "bot", Some("agent-bot"));
        let fx = s.reduce(Action::AgentNewTab { space: ag, url: "https://bot.example".into() });
        assert_eq!(s.current_space, cur);
        let new_id = *s.space_list(ag).first().unwrap();
        assert!(matches!(fx[..], [Effect::Create(i, _)] if i == new_id));
        assert_eq!(s.space(ag).unwrap().active, Some(new_id));
        assert_eq!(s.tab(new_id).unwrap().space, ag);
        assert_eq!(s.space(ag).unwrap().profile.as_deref(), Some("agent-bot"));

        // activating inside the agent space does not switch the user's space
        s.reduce(Action::AgentNewTab { space: ag, url: "https://two.example".into() });
        let two = *s.space_list(ag).first().unwrap();
        let fx = s.reduce(Action::AgentActivateTab { space: ag, id: new_id });
        assert!(fx.is_empty(), "background activation emits no show/hide");
        assert_eq!(s.space(ag).unwrap().active, Some(new_id));
        assert_eq!(s.current_space, cur);

        // closing the active agent tab picks a neighbour in that space
        s.reduce(Action::AgentCloseTab { id: new_id });
        assert_eq!(s.space(ag).unwrap().active, Some(two));
        assert!(s.tab(new_id).is_none());

        // cannot activate a tab of another space through the agent action
        assert!(s.reduce(Action::AgentActivateTab { space: ag, id: 2 }).is_empty());
    }

    #[test]
    fn agent_ownership_transitions() {
        let mut s = with(1);
        let ag = agent_space(&mut s, "ctl", None);
        s.reduce(Action::AgentHandOff { id: ag, reason: "manual_takeover".into() });
        let a = s.space(ag).unwrap().agent.clone().unwrap();
        assert_eq!(a.ownership, "agentDelegatedToUser");
        assert_eq!(a.reason.as_deref(), Some("manual_takeover"));
        s.reduce(Action::AgentTakeOver { id: ag });
        let a = s.space(ag).unwrap().agent.clone().unwrap();
        assert_eq!(a.ownership, "agent");
        assert_eq!(a.reason, None);
        s.reduce(Action::AgentSetStatus { id: ag, status: "  Waiting for checkout  ".into() });
        assert_eq!(s.space(ag).unwrap().agent.as_ref().unwrap().status, "Waiting for checkout");
        // user space has no agent block: transitions are no-ops
        assert!(s.reduce(Action::AgentHandOff { id: 1, reason: String::new() }).is_empty());
        assert!(s.reduce(Action::AgentTakeOver { id: 1 }).is_empty());
        assert!(s.reduce(Action::AgentSetStatus { id: 1, status: "x".into() }).is_empty());
    }

    #[test]
    fn tabs_cannot_move_across_profiles() {
        let mut s = with(2); // space 1: [3, 2]
        let ag = agent_space(&mut s, "iso", Some("agent-iso"));
        s.reduce(Action::SwitchSpace { id: 1 });
        // personal -> agent profile: blocked
        assert!(s.reduce(Action::MoveToSpace { id: 3, space: ag }).is_empty());
        assert_eq!(s.tab(3).unwrap().space, 1);
        // agent -> personal: blocked the other way too
        s.reduce(Action::AgentNewTab { space: ag, url: "https://iso.example".into() });
        let iso_tab = *s.space_list(ag).first().unwrap();
        s.reduce(Action::SwitchSpace { id: 1 });
        assert!(s.reduce(Action::MoveToSpace { id: iso_tab, space: 1 }).is_empty());
        assert_eq!(s.tab(iso_tab).unwrap().space, ag);
        // same-profile move still works: two personal spaces
        s.reduce(Action::NewSpace { name: Some("Also personal".into()), profile: None });
        let other = s.current_space;
        s.reduce(Action::SwitchSpace { id: 1 });
        assert!(!s.reduce(Action::MoveToSpace { id: 3, space: other }).is_empty() || s.tab(3).unwrap().space == other);
        assert_eq!(s.tab(3).unwrap().space, other);
    }

    #[test]
    fn agent_space_tabs_are_exempt_from_hibernation() {
        let mut s = with(3); // [4, 3, 2], active 4 in personal space
        let ag = agent_space(&mut s, "live", Some("agent-live"));
        s.reduce(Action::AgentNewTab { space: ag, url: "https://live.example".into() });
        let at = *s.space_list(ag).first().unwrap();
        let t0 = now_ms();
        for t in &mut s.tabs {
            t.last_active = t0;
        }
        let sweep = |s: &mut State, dt| s.reduce(Action::Sweep { now: t0 + dt, suspend_after: 100, discard_after: 1000 });
        assert!(sweep(&mut s, 1500).iter().all(|e| !matches!(e, Effect::Close(i) | Effect::Suspend(i) if *i == at)));
        assert_eq!(s.tab(at).unwrap().life, Life::Live, "agent tab stays live");
    }

    #[test]
    fn restore_normalizes_and_survives_roundtrip() {
        let mut s = with(2);
        s.reduce(Action::TogglePin { id: Some(2) });
        let json = serde_json::to_string(&s).unwrap();
        let r = serde_json::from_str::<State>(&json).unwrap().restored();
        assert!(r.tabs.iter().all(|t| t.life == Life::Discarded && !t.loading));
        assert_eq!(r.active(), Some(3));
        assert_eq!(r.next_id, s.next_id);
        assert!(r.tab(2).unwrap().pinned);
        let broken = serde_json::from_str::<State>(r#"{"spaces":[],"currentSpace":9,"tabs":[],"nextId":0}"#).unwrap();
        assert_eq!(broken.restored().spaces.len(), 1);
    }

    #[test]
    fn command_palette_defaults_and_survives_session_restore() {
        let mut s = with(1);
        for (name, expected) in [
            ("classic", CommandPalette::Classic),
            ("afterglow", CommandPalette::Afterglow),
            ("drift", CommandPalette::Drift),
            ("current", CommandPalette::Drift),
            ("unknown", CommandPalette::Drift),
        ] {
            s.reduce(Action::UpdateSettings { patch: serde_json::json!({"commandPalette": name}) });
            let saved = serde_json::to_string(&s).unwrap();
            s = serde_json::from_str::<State>(&saved).unwrap().restored();
            assert_eq!(s.settings.command_palette, expected);
        }
    }

    #[test]
    fn settings_json_without_reduce_motion_deserializes() {
        // Old settings payloads predate the field; serde default must fill it in.
        let json = r#"{"theme":"dark","material":"mica","nav_in_page":false,"nav_style":"framed","tint":0.5,"search":"google"}"#;
        let s: Settings = serde_json::from_str(json).expect("old settings json parses");
        assert!(!s.reduce_motion);
        assert_eq!(s.command_palette, CommandPalette::Drift);
        assert_eq!(s.theme, "dark");
        assert!(s.download_open_panel, "default_true fields still default");
    }
    fn with_profile(name: &str) -> State {
        let mut s = State::default();
        s.reduce(Action::CreateProfile { name: name.into(), move_space: None });
        s
    }

    fn work_id(s: &State) -> String {
        s.profiles.first().expect("profile").id.clone()
    }

    #[test]
    fn new_space_explicit_profile_overrides_inheritance() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        // Explicit known profile wins even though the current Space is Personal.
        s.reduce(Action::NewSpace { name: None, profile: Some(work.clone()) });
        assert_eq!(s.spaces.last().unwrap().profile.as_deref(), Some(work.as_str()));
        // An unknown id falls back to inheritance (the current Space is in Work now).
        s.reduce(Action::NewSpace { name: None, profile: Some("user-bogus-9".into()) });
        assert_eq!(s.spaces.last().unwrap().profile.as_deref(), Some(work.as_str()));
        // Explicit "" means Personal even when the current Space is in Work.
        s.reduce(Action::NewSpace { name: None, profile: Some(String::new()) });
        assert_eq!(s.spaces.last().unwrap().profile, None);
    }

    #[test]
    fn create_profile_move_space_moves_and_recreates() {
        let mut s = State::default();
        s.reduce(Action::NewTab { url: Some("https://x.com".into()) });
        let tab = s.active().unwrap();
        let fx = s.reduce(Action::CreateProfile { name: "Work".into(), move_space: Some(1) });
        let work = s.profiles.first().unwrap().id.clone();
        assert_eq!(s.space(1).unwrap().profile.as_deref(), Some(work.as_str()));
        assert!(fx.iter().any(|e| matches!(e, crate::state::Effect::Close(id) if *id == tab)), "live tab recreated: {fx:?}");
        // The active tab is re-shown in the new profile right away.
        assert_eq!(s.tab(tab).unwrap().life, crate::state::Life::Live);
    }

    #[test]
    fn essentials_are_filtered_per_profile() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        // Personal space 1, plus a Work space.
        s.reduce(Action::NewSpace { name: Some("Work".into()), profile: None });
        let wspace = s.spaces.last().unwrap().id;
        s.reduce(Action::SetSpaceProfile { space: wspace, profile: Some(work.clone()) });
        s.reduce(Action::NewTab { url: Some("https://work.com".into()) });
        let wtab = s.active().unwrap();
        s.reduce(Action::ToggleEssential { id: Some(wtab) });
        assert_eq!(s.tab(wtab).unwrap().essential_profile.as_deref(), Some(work.as_str()));
        // Visible in the work space.
        assert!(s.space_list(wspace).contains(&wtab));
        // Not visible in the personal space.
        assert!(!s.space_list(1).contains(&wtab));
    }

    #[test]
    fn activating_cross_profile_essential_switches_space() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        s.reduce(Action::NewSpace { name: Some("Work".into()), profile: None });
        let wspace = s.spaces.last().unwrap().id;
        s.reduce(Action::SetSpaceProfile { space: wspace, profile: Some(work.clone()) });
        s.reduce(Action::NewTab { url: Some("https://work.com".into()) });
        let wtab = s.active().unwrap();
        s.reduce(Action::ToggleEssential { id: Some(wtab) });
        // Go back to personal space.
        s.reduce(Action::SwitchSpace { id: 1 });
        assert_eq!(s.current_space, 1);
        s.reduce(Action::Activate { id: wtab });
        assert_eq!(s.current_space, wspace);
        assert_eq!(s.active(), Some(wtab));
    }

    #[test]
    fn set_space_profile_recreates_live_tabs() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        s.reduce(Action::NewTab { url: Some("https://a.com".into()) });
        let tab = s.active().unwrap();
        let fx = s.reduce(Action::SetSpaceProfile { space: 1, profile: Some(work.clone()) });
        assert!(fx.contains(&Effect::Close(tab)));
        assert_eq!(s.tab(tab).unwrap().life, Life::Live, "active tab re-shown");
        assert!(fx.iter().any(|e| matches!(e, Effect::Create(id, _) if *id == tab)));
    }

    #[test]
    fn move_across_profiles_recreates_tab() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        s.reduce(Action::NewTab { url: Some("https://a.com".into()) });
        let tab = s.active().unwrap();
        s.reduce(Action::NewSpace { name: Some("Work".into()), profile: None });
        let wspace = s.spaces.last().unwrap().id;
        s.reduce(Action::SetSpaceProfile { space: wspace, profile: Some(work.clone()) });
        let fx = s.reduce(Action::MoveToSpace { id: tab, space: wspace });
        assert!(fx.contains(&Effect::Close(tab)));
        assert_eq!(s.tab(tab).unwrap().life, Life::Discarded);
        assert_eq!(s.tab(tab).unwrap().space, wspace);
    }

    #[test]
    fn new_space_inherits_profile() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        s.reduce(Action::SetSpaceProfile { space: 1, profile: Some(work.clone()) });
        s.reduce(Action::NewSpace { name: None, profile: None });
        assert_eq!(s.spaces.last().unwrap().profile.as_deref(), Some(work.as_str()));
    }

    #[test]
    fn imported_bookmarks_action_cannot_be_deserialized_from_ui_json() {
        let action = serde_json::json!({
            "type": "importBookmarks",
            "name": "Imported",
            "profile": null,
            "items": [["https://example.test/", "Example"]],
        });
        assert!(serde_json::from_value::<Action>(action).is_err());
    }

    #[test]
    fn delete_profile_moves_spaces_and_removes_essentials() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        s.reduce(Action::NewSpace { name: Some("Work".into()), profile: None });
        let wspace = s.spaces.last().unwrap().id;
        s.reduce(Action::SetSpaceProfile { space: wspace, profile: Some(work.clone()) });
        s.reduce(Action::NewTab { url: Some("https://work.com".into()) });
        let wtab = s.active().unwrap();
        s.reduce(Action::ToggleEssential { id: Some(wtab) });
        let fx = s.reduce(Action::DeleteProfile { id: work.clone() });
        assert!(s.profiles.is_empty());
        assert_eq!(s.space(wspace).unwrap().profile, None);
        assert!(s.tab(wtab).is_none(), "essential removed");
        assert!(fx.contains(&Effect::DeleteProfileData(work)));
    }

    #[test]
    fn spacebar_index_includes_user_profile_spaces() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        s.reduce(Action::NewSpace { name: Some("Work".into()), profile: None });
        let wspace = s.spaces.last().unwrap().id;
        s.reduce(Action::SetSpaceProfile { space: wspace, profile: Some(work) });
        s.reduce(Action::SwitchSpace { id: 1 });
        s.reduce(Action::SwitchSpaceIndex { index: 1 });
        assert_eq!(s.current_space, wspace);
    }

    #[test]
    fn old_session_json_without_profiles_restores() {
        let json = json_str();
        let s: State = serde_json::from_str(&json).expect("deserializes");
        assert!(s.profiles.is_empty());
    }

    fn json_str() -> String {
        r#"{"spaces":[{"id":1,"name":"Personal","hue":262}],"currentSpace":1,"tabs":[],"nextId":2}"#.to_string()
    }


    // ---------- split view ----------

    #[test]
    fn open_split_creates_both_panes_in_order_and_keeps_existing_pair() {
        let (mut s, a, b) = split_pair();
        let fx = s.reduce(Action::OpenSplit {
            left: "https://left.example/#one".into(),
            right: "file:///C:/report.pdf".into(),
            ratio: 0.37,
        });
        let pair = s.active_split().unwrap();
        assert_eq!(s.active(), Some(pair.left));
        assert_eq!(pair.ratio, 0.37);
        assert_eq!(s.tab(pair.left).unwrap().url, "https://left.example/#one");
        assert_eq!(s.tab(pair.right).unwrap().url, "file:///C:/report.pdf");
        assert_eq!(s.index_of(pair.left).unwrap() + 1, s.index_of(pair.right).unwrap());
        assert_eq!(s.split_of(a).unwrap().right, b);
        assert!(fx.contains(&Effect::Hide(a)) && fx.contains(&Effect::Hide(b)));
        assert_eq!(fx.iter().filter(|e| matches!(e, Effect::Create(..))).count(), 2);
        assert!(fx.contains(&Effect::Relayout));
    }

    #[test]
    fn open_split_checks_both_urls_and_space_before_inserting_tabs() {
        let mut s = with(1);
        let open = |right: &str| Action::OpenSplit {
            left: "https://left.example/".into(),
            right: right.into(),
            ratio: 1.0,
        };
        for url in ["mirage://split", "javascript:alert(1)", "about:blank", "invalid"] {
            assert!(s.reduce(open(url)).is_empty());
        }
        s.spaces[0].private = true;
        assert!(s.reduce(open("https://right.example/")).is_empty());
        s.spaces[0].private = false;
        s.spaces[0].agent = Some(AgentSpace::default());
        assert!(s.reduce(open("https://right.example/")).is_empty());
        assert_eq!(s.tabs.len(), 1);
        s.spaces[0].agent = None;
        s.reduce(open("mirage://history"));
        let pair = s.active_split().unwrap();
        assert_eq!(pair.ratio, 0.8);
        assert_eq!(s.tab(pair.right).unwrap().title, "History");
    }

    fn split_pair() -> (State, TabId, TabId) {
        // State with tabs 2 and 3 split side by side, 3 active.
        let mut s = with(2);
        s.reduce(Action::Activate { id: 2 });
        s.reduce(Action::SplitWith { id: 3 });
        (s, 2, 3)
    }

    #[test]
    fn split_view_creates_picker_and_pairs() {
        let mut s = with(1);
        let active = s.active().unwrap();
        let fx = s.reduce(Action::SplitView);
        assert_eq!(s.splits.len(), 1);
        let sp = &s.splits[0];
        assert_eq!(sp.left, active);
        assert_eq!(sp.ratio, 0.5);
        let picker = s.tab(sp.right).expect("picker tab exists");
        assert_eq!(picker.url, "mirage://split");
        assert_eq!(s.active(), Some(sp.right));
        assert!(fx.contains(&Effect::Relayout));
        assert!(fx.contains(&Effect::FocusUi));
        assert_eq!(s.visible_tabs(), vec![sp.left, sp.right]);
    }

    #[test]
    fn split_view_toggles_off_and_drops_picker() {
        let mut s = with(1);
        s.reduce(Action::SplitView);
        let picker = s.splits[0].right;
        s.reduce(Action::SplitView);
        assert!(s.splits.is_empty());
        assert!(s.tab(picker).is_none(), "picker tab removed, not closed-recorded");
        assert!(s.closed.iter().all(|c| c.url != "mirage://split"));
    }

    #[test]
    fn split_with_pairs_two_real_tabs() {
        let (s, a, b) = split_pair();
        assert_eq!(s.splits.len(), 1);
        let sp = &s.splits[0];
        assert_eq!((sp.left, sp.right), (a, b));
        assert_eq!(s.active(), Some(b));
        assert!(s.is_visible(a) && s.is_visible(b));
    }

    #[test]
    fn split_with_replaces_picker_in_place() {
        let mut s = with(2);
        s.reduce(Action::Activate { id: 2 });
        s.reduce(Action::SplitView);
        let picker = s.splits[0].right;
        s.reduce(Action::SplitWith { id: 3 });
        assert_eq!(s.splits.len(), 1);
        assert_eq!((s.splits[0].left, s.splits[0].right), (2, 3));
        assert!(s.tab(picker).is_none());
    }

    #[test]
    fn split_replace_substitutes_and_drops_picker() {
        let mut s = with(2);
        s.reduce(Action::Activate { id: 2 });
        s.reduce(Action::SplitView);
        let picker = s.splits[0].right;
        let fx = s.reduce(Action::SplitReplace { replace: picker, with: 3 });
        assert_eq!(s.splits.len(), 1);
        assert_eq!((s.splits[0].left, s.splits[0].right), (2, 3));
        assert!(s.tab(picker).is_none());
        assert!(fx.contains(&Effect::Relayout));
        assert_eq!(s.active(), Some(3));
    }

    #[test]
    fn unsplit_dissolves_and_hides_partner() {
        let (mut s, a, b) = split_pair();
        let fx = s.reduce(Action::Unsplit { id: None });
        assert!(s.splits.is_empty());
        assert!(fx.contains(&Effect::Relayout));
        assert!(s.tab(a).is_some() && s.tab(b).is_some(), "real tabs survive unsplit");
    }

    #[test]
    fn swap_split_flips_sides() {
        let (mut s, a, b) = split_pair();
        let fx = s.reduce(Action::SwapSplit { id: None });
        assert_eq!((s.splits[0].left, s.splits[0].right), (b, a));
        assert!(fx.contains(&Effect::Relayout));
    }

    #[test]
    fn set_split_ratio_clamps() {
        let (mut s, _, _) = split_pair();
        s.reduce(Action::SetSplitRatio { ratio: 0.05 });
        assert_eq!(s.splits[0].ratio, 0.20);
        s.reduce(Action::SetSplitRatio { ratio: 0.95 });
        assert_eq!(s.splits[0].ratio, 0.80);
        s.reduce(Action::SetSplitRatio { ratio: 0.62 });
        assert_eq!(s.splits[0].ratio, 0.62);
    }

    #[test]
    fn closing_one_half_promotes_partner() {
        let (mut s, a, b) = split_pair();
        // b is active; closing it must activate the partner full-width.
        let _fx = s.reduce(Action::CloseTab { id: Some(b) });
        assert!(s.splits.is_empty());
        assert_eq!(s.active(), Some(a));
        assert_eq!(s.visible_tabs(), vec![a]);
    }

    #[test]
    fn clear_today_preserves_both_split_halves() {
        let (mut s, a, b) = split_pair();
        // A third, non-visible Today tab is the only one cleared.
        s.reduce(Action::NewTab { url: Some("x.com".into()) });
        let third = s.active().unwrap();
        assert_ne!(third, a);
        // Re-establish the split as active view.
        s.reduce(Action::Activate { id: b });
        let fx = s.reduce(Action::ClearToday);
        assert!(s.tab(a).is_some() && s.tab(b).is_some(), "split halves survive ClearToday");
        assert!(fx.iter().any(|e| matches!(e, Effect::Close(id) if *id == third)));
        assert_eq!(s.splits.len(), 1);
    }

    #[test]
    fn sweep_exempts_both_split_halves() {
        let (mut s, a, b) = split_pair();
        for id in [a, b] {
            s.tab_mut(id).unwrap().last_active = 0;
        }
        let fx = s.reduce(Action::Sweep { now: now_ms(), suspend_after: 1000, discard_after: 2000 });
        assert!(!fx.iter().any(|e| matches!(e, Effect::Suspend(id) if *id == a || *id == b)));
        assert!(!fx.iter().any(|e| matches!(e, Effect::Close(id) if *id == a || *id == b)));
    }

    #[test]
    fn restored_prunes_broken_splits_and_pickers() {
        let (mut s, a, b) = split_pair();
        // Break it: left == right self-pair, a missing tab, a duplicated tab, bad ratio,
        // plus a stray picker tab without any split.
        let stray = s.next_id;
        s.next_id += 1;
        let mut picker = s.tab(a).unwrap().clone();
        picker.id = stray;
        picker.url = "mirage://split".into();
        s.tabs.push(picker);
        s.splits.push(Split { left: a, right: a, ratio: 0.5 });
        s.splits.push(Split { left: 999, right: stray, ratio: 0.5 });
        s.splits[0].ratio = 4.0;
        let s = s.restored();
        assert_eq!(s.splits.len(), 1, "only the original valid split survives");
        assert_eq!((s.splits[0].left, s.splits[0].right), (a, b));
        assert_eq!(s.splits[0].ratio, 0.80, "ratio clamped");
        assert!(s.tab(stray).is_none(), "stray picker pruned");
    }

    #[test]
    fn restored_tracks_personal_agent_ownership_for_restart_release() {
        let mut s = with(1);
        let id = s.current_space;
        let space = s.space_mut(id).unwrap();
        space.profile = None;
        space.agent = Some(AgentSpace { agent: "qa-agent".into(), ..Default::default() });

        let restored = s.restored();

        assert_eq!(restored.restarted_agent_spaces, vec![id]);
        let space = restored.space(id).unwrap();
        assert!(space.agent.is_none());
        assert!(space.finished_at.is_none());
    }

    #[test]
    fn detach_tab_removes_without_closed_record_and_dissolves_split() {
        let (mut s, a, b) = split_pair();
        let closed_before = s.closed.len();
        let fx = s.reduce(Action::DetachTab { id: b });
        assert!(s.tab(b).is_none());
        assert_eq!(s.closed.len(), closed_before, "detach is not a close");
        assert!(s.splits.is_empty());
        assert_eq!(s.active(), Some(a), "partner takes over");
        assert!(fx.iter().any(|e| matches!(e, Effect::Close(id) if *id == b)));
    }

#[test]
    fn detach_active_non_split_tab_activates_neighbor() {
        // Bug 1: neighbor() was computed after the tab was dropped, leaving no active tab.
        let mut s = with(2); // order [3, 2], active 3
        assert_eq!(s.active(), Some(3));
        s.reduce(Action::DetachTab { id: 3 });
        assert!(s.tab(3).is_none());
        assert_eq!(s.active(), Some(2), "neighbor takes over after detaching the active tab");
    }

    #[test]
    fn restored_split_recreates_both_panes_on_activate() {
        // Bug 2: after a session restore both panes are discarded; activating the split's
        // active tab must recreate the partner too, not just the active pane.
        let (s, a, b) = split_pair();
        let mut s = s.restored();
        assert!(s.tab(a).unwrap().life == Life::Discarded && s.tab(b).unwrap().life == Life::Discarded);
        assert_eq!(s.splits.len(), 1, "valid split survives restore");
        let active = s.active().expect("split active tab survives restore");
        let fx = s.reduce(Action::Activate { id: active });
        let creates: Vec<TabId> = fx
            .iter()
            .filter_map(|e| match e {
                Effect::Create(id, _) => Some(*id),
                _ => None,
            })
            .collect();
        assert!(creates.contains(&a), "left pane recreated: {creates:?}");
        assert!(creates.contains(&b), "right pane recreated: {creates:?}");
    }

    #[test]
    fn unsplit_hides_inactive_left_pane_when_right_is_active() {
        // Bug 3: with (left: 2, right: 3) and active 3, unsplitting must hide pane 2.
        let (mut s, a, b) = split_pair();
        assert_eq!(s.active(), Some(b));
        let fx = s.reduce(Action::Unsplit { id: None });
        assert!(s.splits.is_empty());
        assert!(fx.iter().any(|e| matches!(e, Effect::Hide(id) if *id == a)), "inactive left pane hidden: {fx:?}");
        assert!(fx.iter().any(|e| matches!(e, Effect::Focus(id) if *id == b)), "surviving pane focused: {fx:?}");
        assert_eq!(s.active(), Some(b));
    }

    #[test]
    fn split_with_replaces_existing_real_split_and_hides_old_partner() {
        // Bug 4: re-pairing an already-split tab hides the partner it replaces.
        let mut s = with(3); // tabs 2, 3, 4
        s.reduce(Action::Activate { id: 2 });
        s.reduce(Action::SplitWith { id: 3 });
        assert_eq!((s.splits[0].left, s.splits[0].right), (2, 3));
        let fx = s.reduce(Action::SplitWith { id: 4 });
        assert_eq!(s.splits.len(), 1);
        assert_eq!((s.splits[0].left, s.splits[0].right), (3, 4));
        assert!(fx.iter().any(|e| matches!(e, Effect::Hide(id) if *id == 2)), "old partner hidden: {fx:?}");
        assert_eq!(s.active(), Some(4));
    }

    #[test]
    fn detach_pinned_is_noop() {
        let mut s = with(1);
        let id = s.active().unwrap();
        s.reduce(Action::TogglePin { id: Some(id) });
        s.reduce(Action::DetachTab { id });
        assert!(s.tab(id).is_some());
    }

    // ---- external links from other apps ----

    fn work_space(s: &mut State) -> (String, SpaceId) {
        let work = work_id(s);
        s.reduce(Action::NewSpace { name: Some("Work".into()), profile: Some(work.clone()) });
        (work, s.spaces.last().unwrap().id)
    }

    #[test]
    fn external_link_current_stays_in_active_profile() {
        let mut s = with_profile("Work");
        let (work, wspace) = work_space(&mut s);
        // current_space is now the Work space; default "current" keeps links there.
        assert_eq!(s.space(s.current_space).unwrap().profile.as_deref(), Some(work.as_str()));
        s.reduce(Action::OpenExternal { url: "https://ext.example".into() });
        assert_eq!(s.current_space, wspace);
        let tab = s.active().unwrap();
        assert_eq!(s.tab(tab).unwrap().url, "https://ext.example/");
        assert_eq!(s.tab(tab).unwrap().space, wspace);
    }

    #[test]
    fn external_link_current_avoids_agent_space() {
        let mut s = with(1);
        let ag = agent_space(&mut s, "bot", Some("agent-bot"));
        // Move onto the agent space (simulating user peeks at the agent's work).
        s.current_space = ag;
        s.reduce(Action::OpenExternal { url: "https://ext.example".into() });
        assert_ne!(s.current_space, ag, "links never land in agent spaces");
        assert!(!s.space(s.current_space).unwrap().is_agent());
    }

    #[test]
    fn external_link_specific_personal_switches_from_work() {
        let mut s = with_profile("Work");
        let (_work, wspace) = work_space(&mut s);
        assert_eq!(s.current_space, wspace);
        s.settings.external_link_profile = "personal".into();
        s.reduce(Action::OpenExternal { url: "https://ext.example".into() });
        let cur = s.space(s.current_space).unwrap();
        assert_eq!(cur.profile, None, "landed in a Personal space");
        assert_eq!(s.tab(s.active().unwrap()).unwrap().space, s.current_space);
    }

    #[test]
    fn external_link_specific_named_profile_switches_from_personal() {
        let mut s = with_profile("Work");
        let (work, _wspace) = work_space(&mut s);
        s.reduce(Action::SwitchSpace { id: 1 }); // back to Personal
        s.settings.external_link_profile = work.clone();
        s.reduce(Action::OpenExternal { url: "https://ext.example".into() });
        assert_eq!(s.space(s.current_space).unwrap().profile.as_deref(), Some(work.as_str()));
    }

    #[test]
    fn external_link_specific_profile_with_no_spaces_creates_space() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        // No Work space exists — only the Personal default.
        assert!(!s.spaces.iter().any(|sp| sp.profile.as_deref() == Some(work.as_str())));
        let before = s.spaces.len();
        s.settings.external_link_profile = work.clone();
        s.reduce(Action::OpenExternal { url: "https://ext.example".into() });
        assert_eq!(s.spaces.len(), before + 1, "a Work space was created");
        let cur = s.space(s.current_space).unwrap();
        assert_eq!(cur.profile.as_deref(), Some(work.as_str()));
        assert_eq!(cur.name, "Work");
    }

    #[test]
    fn deleting_external_link_profile_resets_to_current() {
        let mut s = with_profile("Work");
        let work = work_id(&s);
        s.settings.external_link_profile = work.clone();
        s.reduce(Action::DeleteProfile { id: work });
        assert_eq!(s.settings.external_link_profile, "current");
    }

    #[test]
    fn external_link_reuses_current_space_when_profile_already_matches() {
        let mut s = with(1);
        // Two Personal spaces; the user is on the second one.
        s.reduce(Action::NewSpace { name: Some("Also personal".into()), profile: Some(String::new()) });
        let second = s.current_space;
        assert_ne!(second, 1);
        s.settings.external_link_profile = "personal".into();
        s.reduce(Action::OpenExternal { url: "https://ext.example".into() });
        assert_eq!(s.current_space, second, "stays on the active Personal space");
    }

    #[test]
    fn default_state_has_one_window() {
        let s = State::default();
        assert_eq!(s.windows.len(), 1);
        assert_eq!(s.windows[0].space, s.current_space);
        assert_eq!(s.focused_window, s.windows[0].id);
    }

    #[test]
    fn window_layout_state_helpers_use_focused_live_values() {
        let mut s = State::default();
        add_space(&mut s, 10, "Other", None);
        s.windows[0].id = 100;
        s.focused_window = 100;
        s.current_space = 1;
        s.sidebar_collapsed = true;
        add_window(&mut s, 101, 10, false);
        assert_eq!(s.space_of(100), 1);
        assert!(s.sidebar_collapsed_of(100));
        assert_eq!(s.space_of(101), 10);
        assert!(!s.sidebar_collapsed_of(101));
        assert_eq!(s.content_left_for(100), INSET);
        assert_eq!(s.content_left_for(101), SIDEBAR_WIDTH);
    }

    #[test]
    fn old_session_without_windows_migrates_to_one_window() {
        let mut value = serde_json::to_value(State::default()).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("windows");
        object.remove("focusedWindow");
        let s = serde_json::from_value::<State>(value).unwrap().restored();
        assert_eq!(s.windows.len(), 1);
        assert_eq!(s.windows[0].space, s.current_space);
        assert_eq!(s.windows[0].sidebar_collapsed, s.sidebar_collapsed);
        assert_eq!(s.focused_window, s.windows[0].id);
    }

    #[test]
    fn restored_drops_dangling_and_duplicate_windows_and_repairs_focus() {
        let mut s = State::default();
        add_space(&mut s, 10, "Work", None);
        s.windows = vec![
            WindowState { id: 30, space: 1, sidebar_collapsed: true, placement: None },
            WindowState { id: 31, space: 99, sidebar_collapsed: false, placement: None },
            WindowState { id: 32, space: 1, sidebar_collapsed: false, placement: None },
            WindowState { id: 33, space: 10, sidebar_collapsed: false, placement: None },
        ];
        s.current_space = 10;
        s.focused_window = 999;
        let s = s.restored();
        assert_eq!(s.windows.iter().map(|window| window.id).collect::<Vec<_>>(), vec![30, 33]);
        assert_eq!(s.focused_window, 30);
        assert_eq!(s.current_space, 1);
        assert!(s.sidebar_collapsed);
    }

    #[test]
    fn open_window_creates_space_focuses_it_and_keeps_previous_tabs_visible() {
        let mut s = with(1);
        s.space_mut(s.current_space).unwrap().profile = Some("work".into());
        s.sidebar_collapsed = true;
        let old_space = s.current_space;
        let old_visible = s.visible_tabs_all();
        let placement = Placement { x: 10, y: 20, w: 900, h: 700, maximized: false };
        let effects = s.reduce(Action::OpenWindow { placement: Some(placement.clone()) });
        let window = s.windows.last().unwrap();
        let new_space = s.space(window.space).unwrap();
        assert_eq!(effects, vec![Effect::OpenWindow(window.id)]);
        assert_eq!(s.windows.len(), 2);
        assert_eq!(s.windows[0].space, old_space);
        assert_eq!(new_space.name, "Space 2");
        assert_eq!(new_space.hue, HUES[1]);
        assert_eq!(new_space.profile.as_deref(), Some("work"));
        assert_eq!(window.placement, Some(placement));
        assert!(window.sidebar_collapsed);
        assert_eq!(s.current_space, window.space);
        assert_eq!(s.focused_window, window.id);
        assert_eq!(s.visible_tabs_all(), old_visible);
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Hide(_))));
    }

    #[test]
    fn switching_to_a_space_in_another_window_only_focuses_that_window() {
        let mut s = State::default();
        add_space(&mut s, 10, "Other", None);
        add_window(&mut s, 20, 10, false);
        let effects = s.reduce(Action::SwitchSpace { id: 10 });
        assert_eq!(effects, vec![Effect::FocusWindow(20)]);
        assert_eq!(s.current_space, 1);
        assert_eq!(s.focused_window, 1);
        assert_eq!(s.windows[1].space, 10);
    }

    #[test]
    fn activating_an_essential_visible_in_another_window_focuses_that_window() {
        let mut s = with(1);
        let essential = s.active().unwrap();
        s.tab_mut(essential).unwrap().essential = true;
        s.space_mut(1).unwrap().active = None;
        add_space(&mut s, 10, "Other", Some(essential));
        add_window(&mut s, 20, 10, false);
        let effects = s.reduce(Action::Activate { id: essential });
        assert_eq!(effects, vec![Effect::FocusWindow(20)]);
        assert_eq!(s.focused_window, 1);
        assert_eq!(s.current_space, 1);
    }

    #[test]
    fn focus_window_round_trips_space_and_sidebar_state() {
        let mut s = State::default();
        add_space(&mut s, 10, "Other", None);
        s.windows[0].id = 100;
        s.focused_window = 100;
        add_window(&mut s, 101, 10, true);
        assert!(s.focus_window(101));
        assert_eq!((s.current_space, s.sidebar_collapsed), (10, true));
        s.sidebar_collapsed = false;
        assert!(s.focus_window(100));
        assert_eq!((s.current_space, s.sidebar_collapsed), (1, false));
        assert!(s.focus_window(101));
        assert_eq!((s.current_space, s.sidebar_collapsed), (10, false));
        let before = (s.current_space, s.sidebar_collapsed, s.focused_window);
        assert!(!s.focus_window(999));
        assert_eq!((s.current_space, s.sidebar_collapsed, s.focused_window), before);
    }

    #[test]
    fn move_tab_to_new_window_keeps_the_webview_and_falls_back_from_split() {
        let mut s = with(2);
        let source = s.space(1).unwrap().clone();
        s.splits.push(Split { left: 2, right: 3, ratio: 0.5 });
        let effects = s.reduce(Action::MoveTabToNewWindow { id: 3, placement: None });
        let new_space = s.tab(3).unwrap().space;
        assert_ne!(new_space, 1);
        assert_eq!(s.space(1).unwrap().active, Some(2));
        assert_eq!(s.space(new_space).unwrap().active, Some(3));
        assert_eq!(s.space(new_space).unwrap().name, source.name);
        assert_eq!(s.space(new_space).unwrap().hue, source.hue);
        assert_eq!(s.space(new_space).unwrap().profile, source.profile);
        assert!(s.splits.is_empty());
        assert_eq!(s.tabs.len(), 2);
        assert!(s.closed.is_empty());
        assert_eq!(s.tab(3).unwrap().life, Life::Live);
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Close(3))));
        assert!(matches!(effects.last(), Some(Effect::OpenWindow(_))));
    }

    #[test]
    fn move_tab_to_new_window_falls_back_to_neighbor_without_a_split() {
        let mut s = with(2);
        let effects = s.reduce(Action::MoveTabToNewWindow { id: 3, placement: None });
        assert_eq!(s.space(1).unwrap().active, Some(2));
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Close(3))));
        assert!(matches!(effects.last(), Some(Effect::OpenWindow(_))));
    }

    #[test]
    fn move_tab_to_new_window_refuses_pinned_essential_and_split_picker_tabs() {
        for guard in 0..4 {
            let mut s = with(1);
            match guard {
                0 => s.tab_mut(2).unwrap().pinned = true,
                1 => s.tab_mut(2).unwrap().essential = true,
                2 => s.tab_mut(2).unwrap().url = "mirage://split".into(),
                _ => {}
            }
            let id = if guard == 3 { 999 } else { 2 };
            let effects = s.reduce(Action::MoveTabToNewWindow { id, placement: None });
            assert!(effects.is_empty());
            assert_eq!(s.windows.len(), 1);
            assert_eq!(s.tab(2).unwrap().space, 1);
        }
    }

    #[test]
    fn close_window_refuses_last_window_and_hides_only_tabs_not_visible_elsewhere() {
        let mut last = State::default();
        assert!(last.reduce(Action::CloseWindow { id: 999 }).is_empty());
        assert!(last.reduce(Action::CloseWindow { id: 1 }).is_empty());
        assert_eq!(last.windows.len(), 1);

        let mut s = with(3);
        s.tab_mut(2).unwrap().essential = true;
        s.space_mut(1).unwrap().active = Some(2);
        s.tab_mut(4).unwrap().space = 10;
        add_space(&mut s, 10, "Other", Some(4));
        add_window(&mut s, 20, 10, false);
        s.splits.push(Split { left: 2, right: 4, ratio: 0.5 });
        let spaces = s.spaces.iter().map(|space| space.id).collect::<Vec<_>>();
        let effects = s.reduce(Action::CloseWindow { id: 20 });
        assert_eq!(effects, vec![Effect::Hide(4)]);
        assert_eq!(s.spaces.iter().map(|space| space.id).collect::<Vec<_>>(), spaces);
        assert!(s.tab(2).is_some());
        assert!(s.tab(4).is_some());
        assert_eq!(s.windows.len(), 1);

        let mut focused = State::default();
        add_space(&mut focused, 10, "Other", None);
        add_window(&mut focused, 20, 10, true);
        assert_eq!(focused.reduce(Action::CloseWindow { id: 1 }), vec![Effect::FocusWindow(20)]);
        assert_eq!(focused.focused_window, 20);
        assert_eq!((focused.current_space, focused.sidebar_collapsed), (10, true));
    }

    #[test]
    fn deleting_space_in_an_unfocused_window_assigns_an_unshown_replacement() {
        let mut s = State::default();
        add_space(&mut s, 10, "Work", None);
        add_space(&mut s, 11, "Unused", None);
        add_window(&mut s, 20, 10, false);
        let effects = s.reduce(Action::DeleteSpace { id: 10 });
        assert!(effects.is_empty());
        assert_eq!(s.windows[0].space, 1);
        assert_eq!(s.windows[1].space, 11);
        assert_eq!(s.spaces.iter().map(|space| space.id).collect::<Vec<_>>(), vec![1, 11]);
        assert_eq!(s.windows.iter().map(|window| window.space).collect::<Vec<_>>(), vec![1, 11]);
    }

    #[test]
    fn deleting_focused_space_creates_a_replacement_when_all_spaces_are_open() {
        let mut s = State::default();
        add_space(&mut s, 10, "Work", None);
        add_space(&mut s, 11, "Other", None);
        add_window(&mut s, 20, 10, false);
        add_window(&mut s, 21, 11, false);
        s.reduce(Action::DeleteSpace { id: 1 });
        let replacement = s.current_space;
        assert_eq!(s.focused_window, 1);
        assert_eq!(s.space(replacement).unwrap().name, "Space 3");
        assert_eq!(s.space(replacement).unwrap().profile, None);
        assert_eq!(s.windows.iter().map(|window| window.space).collect::<Vec<_>>(), vec![replacement, 10, 11]);
        let mut shown = s.windows.iter().map(|window| window.space).collect::<Vec<_>>();
        shown.sort_unstable();
        shown.dedup();
        assert_eq!(shown.len(), s.windows.len());
    }

    #[test]
    fn sweep_keeps_tabs_visible_in_unfocused_windows_live() {
        let mut s = with(2);
        s.tab_mut(2).unwrap().essential = true;
        add_space(&mut s, 10, "Other", Some(2));
        add_window(&mut s, 20, 10, false);
        s.tab_mut(2).unwrap().last_active = 0;
        let effects = s.reduce(Action::Sweep { now: 1000, suspend_after: 1, discard_after: 2 });
        assert!(s.visible_tabs_all().contains(&2));
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Suspend(2) | Effect::Close(2))));
        assert_eq!(s.tab(2).unwrap().life, Life::Live);
    }

    #[test]
    fn set_window_placement_updates_state_without_effects() {
        let mut s = State::default();
        let placement = Placement { x: 4, y: 5, w: 800, h: 600, maximized: true };
        assert!(s.reduce(Action::SetWindowPlacement { id: 1, placement: Some(placement.clone()) }).is_empty());
        assert_eq!(s.windows[0].placement, Some(placement));
    }

    #[test]
    fn new_window_opens_a_new_empty_space_and_focuses_it() {
        let mut s = State::default();
        let old_space = s.current_space;
        let effects = s.reduce(Action::NewWindow);
        let window = s.windows.last().unwrap();
        assert_eq!(effects, vec![Effect::OpenWindow(window.id)]);
        assert_eq!(s.windows.len(), 2);
        assert_ne!(window.space, old_space);
        assert_eq!(s.space(window.space).unwrap().active, None);
        assert_eq!(s.current_space, window.space);
        assert_eq!(s.focused_window, window.id);
    }

    #[test]
    fn quit_keeps_all_windows_in_state() {
        let mut s = State::default();
        add_space(&mut s, 10, "Other", None);
        add_window(&mut s, 20, 10, false);
        let windows = s.windows.clone();
        assert_eq!(s.reduce(Action::Quit), vec![Effect::Quit]);
        assert_eq!(s.windows, windows);
    }

    #[test]
    fn spaces_shown_elsewhere_excludes_the_receivers_space() {
        let mut s = State::default();
        add_space(&mut s, 10, "Other", None);
        add_window(&mut s, 20, 10, false);
        assert_eq!(s.spaces_shown_elsewhere(1), vec![10]);
        assert_eq!(s.spaces_shown_elsewhere(20), vec![1]);
    }

    #[test]
    fn private_window_has_one_neutral_space_and_cannot_switch_spaces() {
        let mut s = with(1);
        let normal_space = s.current_space;
        let effects = s.reduce(Action::NewPrivateWindow);
        let private_window = s.focused_window;
        let private_space = s.current_space;
        let space = s.space(private_space).unwrap();
        assert_eq!(effects, vec![Effect::OpenWindow(private_window)]);
        assert_eq!(space.name, "Private");
        assert_eq!(space.profile, None);
        assert!(space.is_private());
        assert_eq!(space.hue, 0);
        assert!(s.spaces_shown_elsewhere(1).is_empty());
        assert!(s.spaces_shown_elsewhere(private_window).is_empty());
        assert!(s.reduce(Action::SwitchSpace { id: normal_space }).is_empty());
        assert!(s.reduce(Action::SwitchSpaceIndex { index: 0 }).is_empty());
        assert_eq!(s.current_space, private_space);
        assert!(s.focus_window(1));
        assert!(s.reduce(Action::SwitchSpace { id: private_space }).is_empty());
        assert_eq!(s.current_space, normal_space);
        let old: Space = serde_json::from_value(serde_json::json!({"id": 3, "name": "Old", "hue": 1})).unwrap();
        assert!(!old.private);
    }

    #[test]
    fn closing_private_window_removes_its_tabs_without_reopen_records() {
        let mut s = with(1);
        s.closed.clear();
        s.reduce(Action::NewPrivateWindow);
        let private_space = s.current_space;
        let private_window = s.focused_window;
        s.reduce(Action::NewTab { url: Some("https://private.example".into()) });
        let private_tab = s.active().unwrap();
        assert!(s.tab(private_tab).is_some_and(|tab| tab.space == private_space));
        s.reduce(Action::CloseWindow { id: private_window });
        assert!(s.space(private_space).is_none());
        assert!(s.tab(private_tab).is_none());
        assert!(s.closed.iter().all(|closed| closed.space != private_space));
        assert_eq!(s.windows.len(), 1);
        assert_eq!(s.current_space, 1);
    }

    #[test]
    fn private_reducer_guards_block_moves_import_and_essentials() {
        let mut s = with(1);
        let normal_space = s.current_space;
        let normal_tab = s.active().unwrap();
        s.reduce(Action::NewPrivateWindow);
        let private_space = s.current_space;
        s.reduce(Action::NewTab { url: Some("https://private.example".into()) });
        let private_tab = s.active().unwrap();
        let windows = s.windows.clone();

        assert!(s.reduce(Action::MoveToSpace { id: normal_tab, space: private_space }).is_empty());
        assert!(s.reduce(Action::MoveToSpace { id: private_tab, space: normal_space }).is_empty());
        assert!(s.reduce(Action::ToggleEssential { id: Some(private_tab) }).is_empty());
        assert!(s
            .reduce(Action::Move { id: normal_tab, before: None, pinned: false, essential: true })
            .is_empty());
        assert!(s.reduce(Action::DetachTab { id: private_tab }).is_empty());
        assert!(s.reduce(Action::MoveTabToNewWindow { id: private_tab, placement: None }).is_empty());
        assert!(s.reduce(Action::SetSpaceProfile { space: private_space, profile: Some("work".into()) }).is_empty());
        assert!(s.reduce(Action::UpdateSpace { id: private_space, name: Some("Changed".into()), hue: Some(20) }).is_empty());
        assert!(s.reduce(Action::DeleteSpace { id: private_space }).is_empty());
        assert!(s.reduce(Action::NewSpace { name: Some("New".into()), profile: None }).is_empty());
        assert!(s.reduce(Action::AgentClaimSpace { agent: "qa-agent".into(), id: private_space, name: None }).is_empty());
        assert_eq!(s.windows, windows);
        assert_eq!(s.tab(normal_tab).unwrap().space, normal_space);
        assert_eq!(s.tab(private_tab).unwrap().space, private_space);
        assert!(!s.tab(private_tab).unwrap().essential);
        assert_eq!(s.space(private_space).unwrap().profile, None);
        assert_eq!(s.space(private_space).unwrap().name, "Private");
        assert_eq!(s.spaces.len(), 2);
    }

    #[test]
    fn persistence_and_restore_remove_private_state_and_recover_a_normal_window() {
        let mut s = with(1);
        let normal_tab = s.active().unwrap();
        s.reduce(Action::NewPrivateWindow);
        let private_space = s.current_space;
        s.reduce(Action::NewTab { url: Some("https://private.example".into()) });
        let private_tab = s.active().unwrap();
        s.closed.push(Closed {
            url: "https://closed-private.example".into(),
            title: String::new(),
            favicon: None,
            space: private_space,
            home_eligible: false,
        });
        s.splits.push(Split { left: normal_tab, right: private_tab, ratio: 0.5 });

        let persisted = s.persistable();
        assert!(persisted.spaces.iter().all(|space| !space.is_private()));
        assert!(persisted.tabs.iter().all(|tab| tab.space != private_space));
        assert!(persisted.windows.iter().all(|window| window.space != private_space));
        assert!(persisted.closed.iter().all(|closed| closed.space != private_space));
        assert!(persisted.splits.is_empty());
        assert!(persisted.tab(normal_tab).is_some());

        let restored = s.clone().restored();
        assert!(restored.spaces.iter().all(|space| !space.is_private()));
        assert!(restored.tabs.iter().all(|tab| tab.space != private_space));
        assert!(restored.windows.iter().all(|window| window.space != private_space));
        assert!(restored.closed.iter().all(|closed| closed.space != private_space));
        assert!(restored.splits.is_empty());

        let mut only_private = State::default();
        let only_private_id = only_private.current_space;
        only_private.space_mut(only_private_id).unwrap().private = true;
        only_private.space_mut(only_private_id).unwrap().name = "Private".into();
        let saved = only_private.persistable();
        assert!(saved.windows.is_empty());
        assert!(saved.spaces.iter().all(|space| !space.is_private()));
        assert_eq!(saved.current_space, saved.spaces[0].id);
        let recovered = saved.restored();
        assert_eq!(recovered.windows.len(), 1);
        assert_eq!(recovered.focused_window, recovered.windows[0].id);
        assert_eq!(recovered.current_space, recovered.windows[0].space);
        assert!(!recovered.space(recovered.current_space).unwrap().is_private());
    }

    #[test]
    fn placement_round_trips_through_serde() {
        let placement = Placement { x: -120, y: 45, w: 1280, h: 820, maximized: true };
        let value = serde_json::to_value(&placement).unwrap();
        assert_eq!(serde_json::from_value::<Placement>(value).unwrap(), placement);
    }

}
