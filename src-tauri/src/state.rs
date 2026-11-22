//! Pure browser state machine: `State::reduce(Action) -> Vec<Effect>`. No Tauri calls in here,
//! which keeps it unit-testable and lets `browser.rs` apply effects outside the state lock.

use serde::{Deserialize, Serialize};
use tauri::Url;

use crate::omnibox;

pub type TabId = u64;
pub type SpaceId = u64;

/// Keep in sync with `--inset`, `--sidebar-w` and `--radius` in src/styles.css.
pub const INSET: f64 = 8.0;
pub const SIDEBAR_WIDTH: f64 = 248.0;
pub const RADIUS: f64 = 8.0;
const MAX_CLOSED: usize = 25;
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
    #[serde(default)]
    pub pinned: bool,
    /// Home URL of a pinned tab; "closing" a pinned tab unloads it and resets to this.
    #[serde(default)]
    pub pinned_url: Option<String>,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub favicon: Option<String>,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub can_go_back: bool,
    #[serde(default)]
    pub can_go_forward: bool,
    #[serde(default)]
    pub audible: bool,
    #[serde(default)]
    pub life: Life,
    /// Unix ms of the last time this tab was shown or hidden.
    #[serde(default)]
    pub last_active: u64,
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
    #[serde(skip)]
    pub peek: bool,
    #[serde(default)]
    pub closed: Vec<Closed>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            spaces: vec![Space { id: 1, name: "Personal".into(), hue: HUES[0], active: None }],
            current_space: 1,
            tabs: Vec::new(),
            next_id: 2,
            sidebar_collapsed: false,
            peek: false,
            closed: Vec::new(),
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
    /// Drag & drop: place `id` before `before` (or at the end of the section) as pinned/today.
    Move { id: TabId, before: Option<TabId>, pinned: bool },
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
    Peek { on: bool },
    FocusOmnibox,
    FocusContent,
    CommandBar,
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
    Relayout,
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
            s.active = s.active.filter(|a| tabs.iter().any(|t| t.id == *a && t.space == s.id));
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

    /// Sidebar order for a space: pinned first, then Today.
    pub fn space_list(&self, space: SpaceId) -> Vec<TabId> {
        let in_space = |pinned: bool| self.tabs.iter().filter(move |t| t.space == space && t.pinned == pinned);
        in_space(true).chain(in_space(false)).map(|t| t.id).collect()
    }

    fn neighbor(&self, id: TabId) -> Option<TabId> {
        let list = self.space_list(self.tab(id)?.space);
        let i = list.iter().position(|t| *t == id)?;
        list.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))).copied()
    }

    /// Vec index where a tab of `space` lands at the top of Today (or end of Pinned).
    fn section_index(&self, space: SpaceId, pinned: bool) -> usize {
        let pos = if pinned {
            self.tabs.iter().rposition(|t| t.space == space && t.pinned).map(|i| i + 1)
        } else {
            self.tabs.iter().position(|t| t.space == space && !t.pinned)
        };
        pos.unwrap_or(self.tabs.len())
    }

    pub fn content_left(&self) -> f64 {
        if self.sidebar_collapsed && !self.peek {
            INSET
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
            .filter(|a| self.tab(*a).is_some_and(|t| t.space == space && !t.pinned))
            .and_then(|a| self.index_of(a))
            .map_or_else(|| self.section_index(space, false), |i| i + 1);
        self.tabs.insert(
            at,
            Tab {
                id,
                space,
                pinned: false,
                pinned_url: None,
                url: url.to_string(),
                title: String::new(),
                favicon: None,
                loading: true,
                can_go_back: false,
                can_go_forward: false,
                audible: false,
                life: Life::Discarded,
                last_active: now_ms(),
            },
        );
        self.activate(id, fx);
        id
    }

    fn activate(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        let Some(space) = self.tab(id).map(|t| t.space) else { return };
        if space == self.current_space && self.active() == Some(id) && self.active_live().is_some() {
            return;
        }
        if self.active() != Some(id) {
            self.hide_active(fx);
        }
        self.current_space = space;
        self.show_tab(id, fx);
    }

    /// Makes `id` the visible tab of its space (creating its webview if needed).
    fn show_tab(&mut self, id: TabId, fx: &mut Vec<Effect>) {
        let Some(space) = self.tab(id).map(|t| t.space) else { return };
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
        let was_active = self.spaces.iter().any(|s| s.active == Some(id));
        let next = if was_active { self.neighbor(id) } else { None };
        if tab.life != Life::Discarded {
            fx.push(Effect::Close(id));
        }
        if tab.pinned {
            // Arc semantics: closing a pinned tab unloads it and resets it home.
            let t = self.tab_mut(id).expect("exists");
            t.life = Life::Discarded;
            t.loading = false;
            t.audible = false;
            t.can_go_back = false;
            t.can_go_forward = false;
            if let Some(home) = t.pinned_url.clone().filter(|h| *h != t.url) {
                t.url = home;
                t.title.clear();
            }
        } else {
            self.tabs.retain(|t| t.id != id);
            self.remember(tab.clone());
        }
        if was_active {
            self.select_after_removal(tab.space, next, fx);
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

    fn place(&mut self, id: TabId, before: Option<TabId>, pinned: bool) {
        let Some(i) = self.index_of(id) else { return };
        let mut tab = self.tabs.remove(i);
        if tab.pinned != pinned {
            tab.pinned = pinned;
            tab.pinned_url = pinned.then(|| tab.url.clone());
        }
        let space = tab.space;
        let at = before
            .filter(|b| *b != id && self.tab(*b).is_some_and(|t| t.space == space && t.pinned == pinned))
            .and_then(|b| self.index_of(b))
            .unwrap_or_else(|| {
                if pinned {
                    self.section_index(space, true)
                } else {
                    self.tabs.iter().rposition(|t| t.space == space).map_or(self.tabs.len(), |i| i + 1)
                }
            });
        self.tabs.insert(at, tab);
    }

    fn switch_space(&mut self, id: SpaceId, fx: &mut Vec<Effect>) {
        if id == self.current_space || !self.spaces.iter().any(|s| s.id == id) {
            return;
        }
        self.hide_active(fx);
        self.current_space = id;
        match self.active() {
            Some(tab) => self.show_tab(tab, fx),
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
            Action::NewTab { url: Some(input) } if !input.trim().is_empty() => {
                self.set_peek(false, &mut fx);
                self.open(omnibox::resolve(&input), &mut fx);
            }
            Action::NewTab { .. } | Action::CommandBar => {
                self.set_peek(true, &mut fx);
                fx.push(Effect::Ui("new-tab"));
            }
            Action::Navigate { input } if input.trim().is_empty() => {}
            Action::Navigate { input } => {
                self.set_peek(false, &mut fx);
                let url = omnibox::resolve(&input);
                match self.active_live() {
                    Some(id) => {
                        let t = self.tab_mut(id).expect("active tab exists");
                        t.url = url.to_string();
                        t.loading = true;
                        fx.push(Effect::Navigate(id, url));
                    }
                    None => {
                        self.open(url, &mut fx);
                    }
                }
            }
            Action::Activate { id } => self.activate(id, &mut fx),
            Action::CloseTab { id } => {
                if let Some(id) = id.or(self.active()) {
                    self.close(id, &mut fx);
                }
            }
            Action::SelectIndex { .. } | Action::SelectLast => {
                let list = self.space_list(self.current_space);
                let id = match action {
                    Action::SelectIndex { index } => list.get(index),
                    _ => list.last(),
                };
                if let Some(&id) = id {
                    self.activate(id, &mut fx);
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
            Action::TogglePin { id } => {
                if let Some(t) = id.or(self.active()).and_then(|id| self.tab(id)) {
                    let (id, pinned) = (t.id, !t.pinned);
                    let before = if pinned { None } else { self.tabs.iter().find(|x| x.space == t.space && !x.pinned).map(|x| x.id) };
                    self.place(id, before, pinned);
                }
            }
            Action::Move { id, before, pinned } => self.place(id, before, pinned),
            Action::Duplicate { id } => {
                if let Some(url) = self.tab(id).and_then(|t| Url::parse(&t.url).ok()) {
                    self.open_at(url, Some(id), &mut fx);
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
                let valid = self.spaces.iter().any(|s| s.id == space) && self.tab(id).is_some_and(|t| t.space != space);
                if valid {
                    let old = self.tab(id).expect("exists").space;
                    let was_active = self.spaces.iter().any(|s| s.active == Some(id));
                    let next = if was_active { self.neighbor(id) } else { None };
                    if was_active && old == self.current_space && self.tab(id).is_some_and(|t| t.life != Life::Discarded) {
                        fx.push(Effect::Hide(id));
                    }
                    let i = self.index_of(id).expect("exists");
                    let mut tab = self.tabs.remove(i);
                    tab.space = space;
                    tab.pinned = false;
                    tab.pinned_url = None;
                    let at = self.section_index(space, false);
                    self.tabs.insert(at, tab);
                    if was_active {
                        self.select_after_removal(old, next, &mut fx);
                    }
                }
            }
            Action::ReopenClosed => {
                if let Some(c) = self.closed.pop() {
                    if self.spaces.iter().any(|s| s.id == c.space) && c.space != self.current_space {
                        self.hide_active(&mut fx);
                        self.current_space = c.space;
                    }
                    let url = Url::parse(&c.url).unwrap_or_else(|_| omnibox::resolve(&c.url));
                    let id = self.open(url, &mut fx);
                    if let Some(t) = self.tab_mut(id) {
                        t.title = c.title;
                        t.favicon = c.favicon;
                    }
                }
            }
            Action::ClearToday => {
                let space = self.current_space;
                let ids: Vec<TabId> = self.tabs.iter().filter(|t| t.space == space && !t.pinned).map(|t| t.id).collect();
                self.remove_tabs(&ids, &mut fx);
            }
            Action::NewSpace { name } => {
                let id = self.next_id();
                let hue = HUES[self.spaces.len() % HUES.len()];
                let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("Space {}", self.spaces.len() + 1));
                self.spaces.push(Space { id, name, hue, active: None });
                self.switch_space(id, &mut fx);
            }
            Action::SwitchSpace { id } => self.switch_space(id, &mut fx),
            Action::SwitchSpaceIndex { index } => {
                if let Some(id) = self.spaces.get(index).map(|s| s.id) {
                    self.switch_space(id, &mut fx);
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
                        self.switch_space(other, &mut fx);
                    }
                    let ids: Vec<TabId> = self.tabs.iter().filter(|t| t.space == id).map(|t| t.id).collect();
                    self.remove_tabs(&ids, &mut fx);
                    self.spaces.retain(|s| s.id != id);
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
                fx.push(Effect::Ui("focus-omnibox"));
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

    /// Temporarily reveals the collapsed sidebar (no-op when it is open).
    fn set_peek(&mut self, on: bool, fx: &mut Vec<Effect>) {
        if self.sidebar_collapsed && self.peek != on {
            self.peek = on;
            fx.push(Effect::Relayout);
        }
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
        s.reduce(Action::Move { id: 2, before: Some(4), pinned: false });
        assert_eq!(order(&s), vec![2, 4, 3]);
        s.reduce(Action::Move { id: 3, before: None, pinned: true });
        assert_eq!(order(&s), vec![3, 2, 4]);
        assert_eq!(s.tab(3).unwrap().pinned_url.as_deref(), Some("https://e1.com/"));
        s.reduce(Action::Move { id: 2, before: None, pinned: false });
        assert_eq!(order(&s), vec![3, 4, 2]);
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
    fn keyboard_reveal_peeks_collapsed_sidebar() {
        let mut s = with(1);
        s.reduce(Action::ToggleSidebar);
        let fx = s.reduce(Action::NewTab { url: None });
        assert!(s.peek);
        assert_eq!(fx, vec![Effect::Relayout, Effect::Ui("new-tab")]);
        s.reduce(Action::NewTab { url: Some("a.com".into()) });
        assert!(!s.peek);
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
