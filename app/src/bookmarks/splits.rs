use serde::{Deserialize, Serialize};

use super::Bookmarks;
use crate::state::{split_url, Action, State, TabId};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct SavedSplit {
    pub(super) id: u64,
    pub(super) profile: String,
    name: String,
    left: String,
    right: String,
    ratio: f64,
}

impl Bookmarks {
    pub fn splits(&self, profile: &str) -> Vec<&SavedSplit> {
        self.splits.iter().rev().filter(|s| s.profile == profile).collect()
    }

    pub fn open_split(&self, profile: &str, id: u64) -> Option<Action> {
        let pair = self.splits.iter().find(|s| s.profile == profile && s.id == id)?;
        Some(Action::OpenSplit {
            left: pair.left.clone(),
            right: pair.right.clone(),
            ratio: pair.ratio,
        })
    }

    pub fn save_split(&mut self, state: &State, name: &str, left: TabId, right: TabId) -> Result<(), String> {
        let pair = self.capture_split(state, name, left, right)?;
        self.splits.push(pair);
        self.next_id += 1;
        if let Err(error) = self.save() {
            self.splits.pop();
            self.next_id -= 1;
            return Err(error);
        }
        Ok(())
    }

    fn capture_split(&self, state: &State, name: &str, left: TabId, right: TabId) -> Result<SavedSplit, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 120 {
            return Err("Enter a split name of up to 120 characters.".into());
        }
        let pair = state.active_split()
            .filter(|s| s.left == left && s.right == right && s.ratio.is_finite())
            .ok_or("The split has changed. Try saving it again.")?;
        let profile = state.current_profile();
        let pane = |id| {
            let tab = state.tab(id)?;
            let space = state.space(tab.space)?;
            if space.is_private() || space.is_agent() || state.tab_profile(tab) != profile {
                return None;
            }
            split_url(&tab.url).map(|u| u.to_string())
        };
        let (Some(left), Some(right)) = (pane(left), pane(right)) else {
            return Err("Open a page in each pane before saving a split.".into());
        };
        Ok(SavedSplit {
            id: self.next_id,
            profile: profile.unwrap_or_default(),
            name: name.to_owned(),
            left,
            right,
            ratio: pair.ratio.clamp(0.2, 0.8),
        })
    }

    pub fn remove_split(&mut self, profile: &str, id: u64) -> Result<(), String> {
        let index = self.splits.iter().position(|s| s.profile == profile && s.id == id)
            .ok_or("Saved split not found.")?;
        let removed = self.splits.remove(index);
        if let Err(error) = self.save() {
            self.splits.insert(index, removed);
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_bookmarks_and_saved_pairs_round_trip_with_profile_isolation() {
        let mut bookmarks: Bookmarks = serde_json::from_str(r#"{"items":[],"nextId":7}"#).unwrap();
        assert!(bookmarks.splits("").is_empty());
        let mut state = State::default();
        state.spaces[0].profile = Some("work".into());
        state.reduce(Action::OpenSplit {
            left: "https://a.example/".into(),
            right: "https://b.example/".into(),
            ratio: 0.68,
        });
        let pair = state.active_split().unwrap().clone();
        assert!(bookmarks.capture_split(&state, "  ", pair.left, pair.right).is_err());
        assert!(bookmarks.capture_split(&state, "Changed", pair.right, pair.left).is_err());
        let entry = bookmarks.capture_split(&state, "  Research ", pair.left, pair.right).unwrap();
        assert_eq!(entry.name, "Research");
        bookmarks.splits.push(entry);
        let mut restored: Bookmarks = serde_json::from_slice(&serde_json::to_vec(&bookmarks).unwrap()).unwrap();
        assert_eq!(restored.splits("work"), bookmarks.splits("work"));
        assert!(restored.splits("").is_empty());
        assert!(restored.open_split("", 7).is_none());
        assert!(restored.remove_split("", 7).is_err());
        state.reduce(restored.open_split("work", 7).unwrap());
        let reopened = state.active_split().unwrap();
        assert_ne!(reopened.left, pair.left);
        assert_eq!(reopened.ratio, 0.68);
        assert_eq!(state.tab(reopened.left).unwrap().url, "https://a.example/");
        assert_eq!(state.tab(reopened.right).unwrap().url, "https://b.example/");
    }
}
