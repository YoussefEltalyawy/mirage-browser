use serde_json::{json, Value};
use windows::core::HSTRING;

use super::{Host, Target};
use crate::bookmarks::{bookmarklet_script, is_bookmarklet, Bookmark};
use crate::state::{is_internal_url, Action, WindowId};

fn bookmark_json(item: &Bookmark) -> Value {
    json!({
        "id": item.id,
        "title": item.title,
        "url": item.url,
        "createdAt": item.created_at,
        "updatedAt": item.updated_at,
        "bookmarklet": is_bookmarklet(&item.url),
    })
}

fn bookmarklet_target_allowed(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return false };
    if parsed.scheme() == "file" {
        return true;
    }
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    parsed.host_str() != Some("mirage.pdf")
}

impl Host {
    fn bookmark_profile(&self, window: WindowId) -> String {
        self.state
            .space(self.state.space_of(window))
            .and_then(|space| space.profile.clone())
            .unwrap_or_default()
    }

    fn bookmarks_blocked(&self, window: WindowId) -> bool {
        self.state
            .space(self.state.space_of(window))
            .is_some_and(|space| space.is_private() || space.is_agent())
    }

    pub fn emit_bookmarks_to(&self, window: WindowId) {
        let profile = self.bookmark_profile(window);
        if self.bookmarks_blocked(window) {
            self.send_to(window, json!({ "kind": "bookmarks", "items": [], "splits": [], "profile": profile }));
            return;
        }
        let items = self
            .bookmarks
            .items(&profile)
            .iter()
            .map(bookmark_json)
            .collect::<Vec<_>>();
        let splits = self.bookmarks.splits(&profile);
        self.send_to(window, json!({ "kind": "bookmarks", "items": items, "splits": splits, "profile": profile }));
    }

    pub fn emit_bookmarks(&self) {
        for window in self.wins.keys().copied().collect::<Vec<_>>() {
            self.emit_bookmarks_to(window);
        }
    }

    fn bookmark_error(&self, window: WindowId, text: &str) {
        self.send_to(window, json!({ "kind": "toast", "text": text }));
    }

    fn mutate_bookmarks(&mut self, window: WindowId, result: Result<(), String>) {
        match result {
            Ok(()) => self.emit_bookmarks(),
            Err(error) => self.bookmark_error(window, &error),
        }
    }

    pub fn on_bookmark_message(&mut self, window: WindowId, msg: &Value) {
        if self.bookmarks_blocked(window) {
            self.bookmark_error(window, "Bookmarks are unavailable in private and agent spaces.");
            return;
        }
        let profile = self.bookmark_profile(window);
        match msg["op"].as_str() {
            Some("list") => self.emit_bookmarks_to(window),
            Some("saveSplit") => {
                let (Some(left), Some(right)) = (msg["left"].as_u64(), msg["right"].as_u64()) else { return };
                let name = msg["name"].as_str().unwrap_or_default();
                let result = self.bookmarks.save_split(&self.state, name, left, right);
                if result.is_ok() {
                    self.send_to(window, json!({ "kind": "toast", "text": "Split saved to Bookmarks" }));
                }
                self.mutate_bookmarks(window, result);
            }
            Some("removeSplit") => {
                let Some(id) = msg["id"].as_u64() else { return };
                let result = self.bookmarks.remove_split(&profile, id);
                self.mutate_bookmarks(window, result);
            }
            Some("openSplit") => {
                let Some(id) = msg["id"].as_u64() else { return };
                let Some(action) = self.bookmarks.open_split(&profile, id) else {
                    self.bookmark_error(window, "Saved split not found.");
                    return;
                };
                self.dispatch(action);
            }
            Some("toggle") => {
                let Some(tab) = self.visible_tab(window).and_then(|id| self.state.tab(id)) else {
                    self.bookmark_error(window, "Open a page to bookmark.");
                    return;
                };
                let url = tab.url.clone();
                let title = tab.title.clone();
                let result = if let Some(existing) = self.bookmarks.find_by_url(&profile, &url) {
                    self.bookmarks.remove(&profile, existing.id).map(|_| ())
                } else {
                    self.bookmarks.add(&profile, &title, &url).map(|_| ())
                };
                self.mutate_bookmarks(window, result);
            }
            Some("add") => {
                let title = msg["title"].as_str().unwrap_or_default();
                let url = msg["url"].as_str().unwrap_or_default();
                let result = self.bookmarks.add(&profile, title, url).map(|_| ());
                self.mutate_bookmarks(window, result);
            }
            Some("update") => {
                let Some(id) = msg["id"].as_u64() else { return };
                let title = msg["title"].as_str().unwrap_or_default();
                let url = msg["url"].as_str().unwrap_or_default();
                let result = self.bookmarks.update(&profile, id, title, url).map(|_| ());
                self.mutate_bookmarks(window, result);
            }
            Some("remove") => {
                let Some(id) = msg["id"].as_u64() else { return };
                let result = self.bookmarks.remove(&profile, id).map(|_| ());
                self.mutate_bookmarks(window, result);
            }
            Some("open") => {
                let Some(id) = msg["id"].as_u64() else { return };
                let Some(bookmark) = self.bookmarks.find(&profile, id) else {
                    self.bookmark_error(window, "Bookmark not found.");
                    return;
                };
                if is_bookmarklet(&bookmark.url) {
                    self.run_bookmarklet(window, &bookmark.url);
                } else if msg["newTab"].as_bool().unwrap_or(false) {
                    self.dispatch(Action::NewTab { url: Some(bookmark.url) });
                } else {
                    self.dispatch(Action::Navigate { input: bookmark.url });
                }
            }
            _ => {}
        }
    }

    fn run_bookmarklet(&mut self, window: WindowId, url: &str) {
        let Some(script) = bookmarklet_script(url) else {
            self.bookmark_error(window, "This bookmarklet does not contain any code.");
            return;
        };
        let Some(tab) = self.visible_tab(window) else {
            self.bookmark_error(window, "Open a web page to run this bookmarklet.");
            return;
        };
        let Some(tab_state) = self.state.tab(tab) else { return };
        if is_internal_url(&tab_state.url) || !bookmarklet_target_allowed(&tab_state.url) {
            self.bookmark_error(window, "Bookmarklets can only run on web pages.");
            return;
        }
        let Some(view) = self.views.get(&tab) else {
            self.bookmark_error(window, "This page is not ready yet.");
            return;
        };
        unsafe {
            let _ = view.core.ExecuteScript(&HSTRING::from(script), None);
        }
        self.focus(window, Target::Tab(tab));
    }
}
