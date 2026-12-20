//! A drop may change tab placement, never the WebView2 profile of a live tab.
use super::{Action, Closed, Effect, Life, SpaceId, Split, State, Tab, TabId, WindowId};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Debug)]
enum Change {
    Move {
        index: usize,
        tab: Box<Tab>,
        active_spaces: Vec<SpaceId>,
        split: Option<Split>,
    },
    Clear {
        tabs: Vec<(usize, Tab)>,
        splits: Vec<Split>,
        closed: Vec<Closed>,
    },
}

#[derive(Clone, Debug)]
pub(super) struct TabUndo {
    window: WindowId,
    space: SpaceId,
    profile: Option<String>,
    change: Change,
}

/// Only the source window receives the notice. The restoration data stays in Rust.
#[derive(Serialize)]
pub(crate) struct UndoNotice {
    pub token: u64,
    pub cleared: usize,
}

impl State {
    fn draggable(&self, id: TabId) -> bool {
        let Some(source) = self.space(self.current_space) else { return false };
        let Some(tab) = self.tab(id) else { return false };
        if source.is_agent() || tab.url == "mirage://split" {
            return false;
        }
        if tab.essential {
            !source.private && tab.essential_profile == source.profile
                && self.window_of_tab(id).is_none_or(|w| w == self.focused_window)
        } else {
            tab.space == source.id
        }
    }

    pub(super) fn can_drop_on_space(&self, id: TabId, space: SpaceId) -> bool {
        self.draggable(id)
            && self.same_profile(self.current_space, space)
            && self.space(space).is_some_and(|s| !s.private && !s.is_agent())
            && (space != self.current_space || self.tab(id).is_some_and(|tab| tab.essential))
            && self.split_of(id).is_none_or(|split| {
                let partner = if split.left == id { split.right } else { split.left };
                self.tab(partner).is_some_and(|tab| tab.url != "mirage://split")
            })
    }

    pub(super) fn drop_in_sidebar(&mut self, id: TabId, before: Option<TabId>, pinned: bool, essential: bool) {
        if !self.draggable(id) {
            return;
        }
        if essential && (pinned || self.space(self.current_space).is_some_and(|s| s.private) || self.split_of(id).is_some()) {
            return;
        }
        let profile = self.current_profile();
        let section = |t: &&Tab| {
            t.essential == essential && t.pinned == pinned
                && if essential { t.essential_profile == profile } else { t.space == self.current_space }
        };
        if let Some(target) = before {
            if target == id || !self.tabs.iter().filter(section).any(|t| t.id == target) {
                return;
            }
        }
        let mut rows = self.tabs.iter().filter(section);
        if rows.any(|t| t.id == id) && rows.next().map(|t| t.id) == before {
            return;
        }
        self.remember_move(id);
        // An Essential belongs to its own profile even after its original Space
        // moved to another profile. Its drop destination is the current Space.
        if !essential {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id && t.essential) {
                tab.space = self.current_space;
            }
        }
        self.place(id, before, pinned, essential);
    }

    pub(super) fn split_at_edge(&mut self, id: TabId, active: TabId, left: bool, fx: &mut Vec<Effect>) {
        if self.active() != Some(active) || id == active || !self.draggable(id) || !self.draggable(active)
            || [id, active].iter().any(|&i| self.tab(i).is_some_and(|t| t.essential))
            || self.split_of(id).is_some()
        {
            return;
        }
        self.reduce_inner(Action::SplitWith { id }, fx);
        if let Some(split) = self.splits.iter_mut().find(|s| s.left == id || s.right == id) {
            if (split.left == id) != left {
                std::mem::swap(&mut split.left, &mut split.right);
            }
        }
    }

    fn remember_change(&mut self, change: Change) {
        self.undo_generation += 1;
        self.tab_undo = Some(TabUndo {
            window: self.focused_window,
            space: self.current_space,
            profile: self.current_profile(),
            change,
        });
    }

    pub(super) fn remember_move(&mut self, id: TabId) {
        let Some(index) = self.index_of(id) else { return };
        self.remember_change(Change::Move {
            index,
            tab: Box::new(self.tabs[index].clone()),
            active_spaces: self.spaces.iter().filter(|s| s.active == Some(id)).map(|s| s.id).collect(),
            split: self.split_of(id).cloned(),
        });
    }

    pub(super) fn remember_clear(&mut self, ids: &[TabId]) {
        if ids.is_empty() || self.space(self.current_space).is_none_or(|s| s.is_agent()) {
            return;
        }
        self.remember_change(Change::Clear {
            tabs: self.tabs.iter().enumerate().filter(|(_, t)| ids.contains(&t.id)).map(|(i, t)| (i, t.clone())).collect(),
            splits: self.splits.iter().filter(|s| ids.contains(&s.left) || ids.contains(&s.right)).cloned().collect(),
            // The bounded closed list can evict older entries even during a single Clear.
            closed: self.closed.clone(),
        });
    }

    // A subsequent edit (including Ctrl+Shift+T) supersedes the one-step undo.
    // Host bookkeeping, loading and focus events must not consume it.
    pub(super) fn invalidate_tab_undo(&mut self, action: &Action) {
        if !matches!(action, Action::UndoTabChange { .. } | Action::DismissTabUndo { .. }
            | Action::SetTabDownloading { .. } | Action::SetWindowPlacement { .. } | Action::Sweep { .. }
            | Action::FocusContent | Action::ToggleMute { .. } | Action::ToggleKeepAwake { .. }
            | Action::ToggleSidebar | Action::AgentSetStatus { .. } | Action::CommandBar
            | Action::NewTab { url: None } | Action::Reload | Action::Stop | Action::Back | Action::Forward)
        {
            self.tab_undo = None;
        }
    }

    pub(crate) fn tab_undo_notice(&self, window: WindowId) -> Option<UndoNotice> {
        let undo = self.tab_undo.as_ref()?;
        if undo.window != window || self.space_of(window) != undo.space
            || self.space(undo.space).is_none_or(|s| s.is_agent() || s.profile != undo.profile)
        {
            return None;
        }
        let cleared = match &undo.change {
            Change::Move { .. } => 0,
            Change::Clear { tabs, .. } => tabs.len(),
        };
        Some(UndoNotice { token: self.undo_generation, cleared })
    }

    pub(super) fn dismiss_tab_undo(&mut self, token: u64) {
        if self.tab_undo_notice(self.focused_window).is_some_and(|notice| notice.token == token) {
            self.tab_undo = None;
        }
    }

    pub(super) fn undo_tab_change(&mut self, token: u64, fx: &mut Vec<Effect>) {
        if self.tab_undo_notice(self.focused_window).is_none_or(|notice| notice.token != token) {
            return;
        }
        let Some(undo) = self.tab_undo.take() else { return };
        match undo.change {
            Change::Move { index, tab, active_spaces, split } => {
                let Some(current) = self.index_of(tab.id) else { return };
                if self.tab_profile(&self.tabs[current]) != undo.profile || index >= self.tabs.len() {
                    return;
                }
                let visible = self.visible_tabs();
                let old_split = self.active_split().cloned();
                // Keep the live controller, current URL, title and media state.
                let mut moved = self.tabs.remove(current);
                moved.space = tab.space;
                moved.pinned = tab.pinned;
                moved.pinned_url = tab.pinned_url;
                moved.essential = tab.essential;
                moved.essential_profile = tab.essential_profile;
                self.tabs.insert(index, moved);
                if let Some(split) = split.filter(|_| self.split_of(tab.id).is_none()) {
                    self.splits.push(split);
                }
                for space in active_spaces {
                    self.set_active(space, Some(tab.id));
                }
                if self.active_split() != old_split.as_ref() {
                    fx.push(Effect::Relayout);
                }
                let restored = self.visible_tabs();
                for old in visible.iter().filter(|id| !restored.contains(id)) {
                    fx.push(Effect::Hide(*old));
                }
                for id in restored.iter().filter(|id| !visible.contains(id)) {
                    self.show_one(*id, fx);
                }
                if self.active() == Some(tab.id) && !visible.contains(&tab.id) {
                    let internal = self.tab(tab.id).is_some_and(|t| super::is_internal_url(&t.url));
                    fx.push(if internal { Effect::FocusUi } else { Effect::Focus(tab.id) });
                }
            }
            Change::Clear { tabs, mut splits, closed } => {
                // A closed controller may still have pending callbacks. Reuse neither
                // its ID nor its transient navigation, audio or download state.
                let mut ids = HashMap::new();
                for (index, mut tab) in tabs {
                    let fresh = self.next_id();
                    ids.insert(tab.id, fresh);
                    tab.id = fresh;
                    tab.life = Life::Discarded;
                    tab.loading = false;
                    tab.audible = false;
                    tab.downloading = false;
                    tab.can_go_back = false;
                    tab.can_go_forward = false;
                    self.tabs.insert(index.min(self.tabs.len()), tab);
                }
                for tab in &mut self.tabs {
                    if let Some(fresh) = tab.opener.and_then(|old| ids.get(&old)) {
                        tab.opener = Some(*fresh);
                    }
                }
                for split in &mut splits {
                    split.left = ids.get(&split.left).copied().unwrap_or(split.left);
                    split.right = ids.get(&split.right).copied().unwrap_or(split.right);
                }
                self.splits.extend(splits);
                self.closed = closed;
            }
        }
    }
}
