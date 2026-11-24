//! Pure browser state machine: `State::reduce(Action) -> Vec<Effect>`. No Tauri calls in here,
//! which keeps it unit-testable and lets `browser.rs` apply effects outside the state lock.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::omnibox;

pub type TabId = u64;
pub type SpaceId = u64;

/// Keep in sync with `--inset`, `--sidebar-w` and `--radius` in src/styles.css.
pub const INSET: f64 = 8.0;
/// Height of the top bar above the page (window controls, optional navigation bar).
pub const TOPBAR: f64 = 40.0;
pub const SIDEBAR_WIDTH: f64 = 248.0;
pub const RADIUS: f64 = 8.0;
const MAX_CLOSED: usize = 25;
/// Background tabs with a webview beyond this count are discarded, least recently used first.
pub const MAX_LIVE: usize = 8;
const HUES: [u16; 6] = [262, 200, 152, 24, 340, 46];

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
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub life: Life,
    /// Unix ms of the last time this tab was shown or hidden.
    #[serde(default)]
    pub last_active: u64,
    /// Tab whose `window.open` created this one; closing returns there.
    #[serde(skip)]
    pub opener: Option<TabId>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    pub hue: u16,
    #[serde(default)]
    pub active: Option<TabId>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Closed {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub space: SpaceId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub spaces: Vec<Space>,
    pub current_space: SpaceId,
    /// Global order. The sidebar shows a space's pinned tabs first, then its Today tabs.
    pub tabs: Vec<Tab>,
    pub next_id: u64,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub closed: Vec<Closed>,
    #[serde(default)]
    pub settings: Settings,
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
    /// Strength of the space colour tint, 0..1.
    pub tint: f64,
    /// "google" | "bing" | "duckduckgo" | "brave"
    pub search: String,
    /// Prompt to save or update logins when submitting forms.
    #[serde(default = "default_true")]
    pub save_passwords: bool,
    /// Screenshot behavior: "both" | "copy" | "save"
    #[serde(default = "default_screenshot_action")]
    pub screenshot_action: String,
    /// Custom screenshot directory (empty = default `Pictures\Mirage`).
    #[serde(default)]
    pub screenshot_dir: String,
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
            tint: 0.5,
            search: "google".into(),
            save_passwords: true,
            screenshot_action: "both".into(),
            screenshot_dir: String::new(),
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            spaces: vec![Space { id: 1, name: "Personal".into(), hue: HUES[0], active: None }],
            current_space: 1,
            tabs: Vec::new(),
            next_id: 2,
            sidebar_collapsed: false,
            closed: Vec::new(),
            settings: Settings::default(),
        }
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
    NewSpace { name: Option<String> },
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
    /// "visible" | "full" | "region"
    Screenshot { mode: String },
    /// Hibernation pass (sent by a timer): suspend, then discard, idle background tabs.
    Sweep { now: u64, suspend_after: u64, discard_after: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Back,
    Forward,
    Reload,
    Stop,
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
    /// Theme setting changed (window frame + page colour scheme).
    Theme,
    OpenPdf,
    Screenshot(TabId, String),
    /// UI-only action, forwarded to the chrome webview (focusing it first).
    Ui(&'static str),
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl State {
    /// Normalizes a state loaded from disk: nothing is live yet, ids are consistent.
    pub fn restored(mut self) -> Self {
        if self.spaces.is_empty() {
            return Self::default();
        }
        let spaces: Vec<SpaceId> = self.spaces.iter().map(|s| s.id).collect();
        let first = spaces[0];
        if !spaces.contains(&self.current_space) {
            self.current_space = first;
        }
        for t in &mut self.tabs {
            t.life = Life::Discarded;
            t.loading = false;
            t.audible = false;
            t.can_go_back = false;
            t.can_go_forward = false;
            if t.essential {
                t.pinned = false;
            }
            if !spaces.contains(&t.space) {
                t.space = first;
            }
        }
        let max_id = self.tabs.iter().map(|t| t.id).chain(spaces.iter().copied()).max().unwrap_or(0);
        self.next_id = self.next_id.max(max_id + 1);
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

    /// The active tab of the current space.
    pub fn active(&self) -> Option<TabId> {
        self.spaces.iter().find(|s| s.id == self.current_space)?.active
    }

    fn set_active(&mut self, space: SpaceId, id: Option<TabId>) {
        if let Some(s) = self.space_mut(space) {
            s.active = id;
        }
    }

    /// The visible tab, if it has a webview.
    pub fn active_live(&self) -> Option<TabId> {
        let id = self.active()?;
        self.tab(id).filter(|t| t.life != Life::Discarded).map(|t| t.id)
    }

    /// Sidebar order for a space: global Essentials first, then the space's Pinned, then Today.
    pub fn space_list(&self, space: SpaceId) -> Vec<TabId> {
        let essentials = self.tabs.iter().filter(|t| t.essential);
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
        self.tabs.iter().rposition(|t| t.essential).map_or(0, |i| i + 1)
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

    pub fn content_left(&self) -> f64 {
        if self.sidebar_collapsed {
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

    fn open(&mut self, url: Url, fx: &mut Vec<Effect>) -> TabId {
        self.open_at(url, None, fx)
    }

    /// Opens a Today tab at the top of Today, or right after `after` when that is a Today tab.
    fn open_at(&mut self, url: Url, after: Option<TabId>, fx: &mut Vec<Effect>) -> TabId {
        let id = self.next_id();
        let space = self.current_space;
        let at = after
            .filter(|a| self.tab(*a).is_some_and(|t| !t.essential && t.space == space && !t.pinned))
            .and_then(|a| self.index_of(a))
            .map_or_else(|| self.section_index(space, false), |i| i + 1);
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
                muted: false,
                life: Life::Discarded,
                last_active: now_ms(),
                opener: None,
            },
        );
        self.activate(id, fx);
        id
    }

    /// A page or extension opened a new window: it becomes a tab right after its opener (in the
    /// opener's space). The host adopts the returned Create effect as the new window's webview.
    pub fn open_popup(&mut self, opener: Option<TabId>, url: &str) -> (TabId, Vec<Effect>) {
        let mut fx = Vec::new();
        if let Some(space) = opener.and_then(|o| self.tab(o)).map(|t| t.space) {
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
        let Some((tab_space, essential)) = self.tab(id).map(|t| (t.space, t.essential)) else { return };
        let target_space = if essential { self.current_space } else { tab_space };
        if target_space == self.current_space && self.active() == Some(id) && self.active_live().is_some() {
            return;
        }
        if self.active() != Some(id) {
            self.hide_active(fx);
        }
        self.current_space = target_space;
        self.show_tab(id, target_space, fx);
    }

    /// Makes `id` the visible tab of `space` (creating its webview if needed).
    fn show_tab(&mut self, id: TabId, space: SpaceId, fx: &mut Vec<Effect>) {
        self.set_active(space, Some(id));
        let Some(t) = self.tab_mut(id) else { return };
        t.last_active = now_ms();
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
        let back = tab.opener.filter(|o| self.tab(*o).is_some_and(|t| t.essential || t.space == self.current_space));
        let next = if was_current_active { back.or_else(|| self.neighbor(id)) } else { None };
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
        let next = if was_current_active { self.neighbor(id) } else { None };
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
        self.closed.push(Closed { url: tab.url, title: tab.title, favicon: tab.favicon, space: tab.space });
        let excess = self.closed.len().saturating_sub(MAX_CLOSED);
        self.closed.drain(..excess);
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
        let Some(i) = self.index_of(id) else { return };
        let mut tab = self.tabs.remove(i);
        if essential {
            tab.essential = true;
            tab.pinned = false;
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
            tab.space = self.current_space;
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
        let prev = self.active();
        let next = self.spaces.iter().find(|s| s.id == id).and_then(|s| s.active);
        if prev == next && self.active_live().is_some() {
            self.current_space = id;
            return;
        }
        self.hide_active(fx);
        self.current_space = id;
        match self.active() {
            Some(tab) => self.show_tab(tab, id, fx),
            None => fx.push(Effect::Relayout),
        }
    }

    /// Removes tabs in bulk (no neighbour activation) and records them so they can be reopened.
    fn remove_tabs(&mut self, ids: &[TabId], fx: &mut Vec<Effect>) {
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

    pub fn reduce(&mut self, action: Action) -> Vec<Effect> {
        let mut fx = Vec::new();
        match action {
            Action::NewTab { url: None } | Action::CommandBar => fx.push(Effect::Ui("command-bar")),
            Action::Sweep { now, suspend_after, discard_after } => return self.sweep(now, suspend_after, discard_after),
            _ => self.reduce_inner(action, &mut fx),
        }
        fx
    }

    fn reduce_inner(&mut self, action: Action, fx: &mut Vec<Effect>) {
        match action {
            Action::NewTab { url: Some(input) } if !input.trim().is_empty() => {
                self.open(omnibox::resolve_with(&input, &self.settings.search), fx);
            }
            Action::NewTab { .. } | Action::CommandBar | Action::Sweep { .. } => {}
            Action::Navigate { input } if input.trim().is_empty() => {}
            Action::Navigate { input } => {
                let url = omnibox::resolve_with(&input, &self.settings.search);
                match self.active_live() {
                    Some(id) => {
                        let t = self.tab_mut(id).expect("active tab exists");
                        t.url = url.to_string();
                        t.loading = true;
                        fx.push(Effect::Navigate(id, url));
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
            Action::Move { id, before, pinned, essential } => self.place(id, before, pinned, essential),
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
            Action::MoveToSpace { id, space } => {
                let valid = self.spaces.iter().any(|s| s.id == space)
                    && self.tab(id).is_some_and(|t| t.essential || t.space != space);
                if valid {
                    let old = self.tab(id).map(|t| if t.essential { self.current_space } else { t.space }).expect("exists");
                    let was_active = self.spaces.iter().any(|s| s.active == Some(id));
                    let next = if was_active { self.neighbor(id) } else { None };
                    if was_active && self.active() == Some(id) && self.tab(id).is_some_and(|t| t.life != Life::Discarded) {
                        fx.push(Effect::Hide(id));
                    }
                    let i = self.index_of(id).expect("exists");
                    let mut tab = self.tabs.remove(i);
                    tab.essential = false;
                    tab.space = space;
                    tab.pinned = false;
                    tab.pinned_url = None;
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
                    }
                }
            }
            Action::ClearToday => {
                let space = self.current_space;
                let ids: Vec<TabId> = self.tabs.iter().filter(|t| !t.essential && t.space == space && !t.pinned).map(|t| t.id).collect();
                self.remove_tabs(&ids, fx);
            }
            Action::NewSpace { name } => {
                let id = self.next_id();
                let hue = HUES[self.spaces.len() % HUES.len()];
                let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("Space {}", self.spaces.len() + 1));
                self.spaces.push(Space { id, name, hue, active: None });
                self.switch_space(id, fx);
            }
            Action::SwitchSpace { id } => self.switch_space(id, fx),
            Action::SwitchSpaceIndex { index } => {
                if let Some(id) = self.spaces.get(index).map(|s| s.id) {
                    self.switch_space(id, fx);
                }
            }
            Action::UpdateSpace { id, name, hue } => {
                if let Some(s) = self.space_mut(id) {
                    if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
                        s.name = name.trim().chars().take(40).collect();
                    }
                    if let Some(hue) = hue {
                        s.hue = hue % 360;
                    }
                }
            }
            Action::DeleteSpace { id } => {
                if self.spaces.len() > 1 && self.spaces.iter().any(|s| s.id == id) {
                    if id == self.current_space {
                        let other = self.spaces.iter().find(|s| s.id != id).expect("another space").id;
                        self.switch_space(other, fx);
                    }
                    let ids: Vec<TabId> = self.tabs.iter().filter(|t| !t.essential && t.space == id).map(|t| t.id).collect();
                    self.remove_tabs(&ids, fx);
                    self.spaces.retain(|s| s.id != id);
                }
            }
            Action::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
                fx.push(Effect::Relayout);
            }
            Action::FocusOmnibox => {
                fx.push(Effect::Ui("focus-omnibox"));
            }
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
            Action::CopyUrl => fx.push(Effect::Ui("copy-url")),
            Action::OpenPdf => fx.push(Effect::OpenPdf),
            Action::OpenSettings => fx.push(Effect::Ui("toggle-settings")),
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
        }
    }

    /// Hibernation tiers for background tabs (never the visible one, never one playing audio):
    /// hidden → suspended after `suspend_after` ms → discarded after `discard_after` ms.
    /// Also caps how many background webviews may stay alive.
    fn sweep(&mut self, now: u64, suspend_after: u64, discard_after: u64) -> Vec<Effect> {
        let mut fx = Vec::new();
        let visible = self.active();
        let mut alive: Vec<(u64, TabId)> = Vec::new();
        for t in &mut self.tabs {
            if Some(t.id) == visible || t.life == Life::Discarded || t.audible {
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

    #[test]
    fn new_tabs_go_to_top_of_today_and_hide_previous() {
        let mut s = with(2);
        assert_eq!(order(&s), vec![3, 2]);
        let fx = s.reduce(Action::NewTab { url: Some("x.com".into()) });
        assert_eq!(order(&s), vec![4, 3, 2]);
        assert!(matches!(fx[..], [Effect::Hide(3), Effect::Create(4, _)]));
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
    fn essentials_are_global_across_spaces() {
        let mut s = with(2); // space 1: [3, 2]
        s.reduce(Action::ToggleEssential { id: Some(2) });
        assert!(s.tab(2).unwrap().essential);
        assert!(!s.tab(2).unwrap().pinned);
        assert_eq!(order(&s), vec![2, 3]);
        s.reduce(Action::NewSpace { name: Some("Dev.".into()) });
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
        let fx = s.reduce(Action::NewSpace { name: Some("Work".into()) });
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
        s.reduce(Action::NewSpace { name: None });
        let other = s.current_space;
        s.reduce(Action::SwitchSpace { id: 1 });
        let fx = s.reduce(Action::MoveToSpace { id: 4, space: other });
        assert_eq!(fx[0], Effect::Hide(4));
        assert_eq!(s.tab(4).unwrap().space, other);
        assert_eq!(s.active(), Some(3));
        let fx = s.reduce(Action::ClearToday);
        assert_eq!(fx, vec![Effect::Close(3)]);
        assert_eq!(order(&s), vec![2]);
        assert_eq!(s.active(), None);
        assert_eq!(s.closed.last().unwrap().url, "https://e1.com/");
        // Duplicate lands right after its source.
        s.reduce(Action::NewTab { url: Some("a.com".into()) });
        s.reduce(Action::NewTab { url: Some("b.com".into()) });
        let list = order(&s);
        s.reduce(Action::Duplicate { id: list[2] });
        assert_eq!(s.tab(order(&s)[3]).unwrap().url, "https://a.com/");
    }

    #[test]
    fn overlays_are_ui_only() {
        let mut s = with(2);
        assert_eq!(s.reduce(Action::CommandBar), vec![Effect::Ui("command-bar")]);
        assert_eq!(s.reduce(Action::NewTab { url: None }), vec![Effect::Ui("command-bar")]);
        assert_eq!(s.reduce(Action::FocusOmnibox), vec![Effect::Ui("focus-omnibox")]);
        assert_eq!(s.reduce(Action::FocusContent), vec![Effect::Focus(3)]);
        assert_eq!(s.reduce(Action::ToggleSidebar), vec![Effect::Relayout]);
        assert_eq!(s.content_left(), INSET);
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
}
