use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use url::Url;

mod splits;

const MAX_BOOKMARKLET_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: u64,
    pub profile: String,
    pub title: String,
    pub url: String,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmarks {
    #[serde(default)]
    items: Vec<Bookmark>,
    #[serde(default)]
    splits: Vec<splits::SavedSplit>,
    #[serde(default = "default_next_id")]
    next_id: u64,
}

fn default_next_id() -> u64 {
    1
}

fn path() -> PathBuf {
    crate::session::data_dir().join("bookmarks.json")
}

pub fn is_bookmarklet(url: &str) -> bool {
    url.len() >= "javascript:".len() && url[.. "javascript:".len()].eq_ignore_ascii_case("javascript:")
}

pub fn validate_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("Enter a bookmark URL.".into());
    }
    if is_bookmarklet(url) {
        if url.len() == "javascript:".len() {
            return Err("This bookmarklet does not contain any code.".into());
        }
        if url.len() > MAX_BOOKMARKLET_BYTES + "javascript:".len() {
            return Err("This bookmarklet is too large.".into());
        }
        return Ok(url.to_string());
    }
    let parsed = Url::parse(url).map_err(|_| "Enter a valid URL.".to_string())?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some() => Ok(parsed.to_string()),
        "file" | "mirage" => Ok(parsed.to_string()),
        _ => Err("Bookmarks support web, file, Mirage, and javascript: URLs.".into()),
    }
}

pub fn bookmarklet_script(url: &str) -> Option<String> {
    if !is_bookmarklet(url) {
        return None;
    }
    let encoded = &url["javascript:".len()..];
    if encoded.trim().is_empty() {
        return None;
    }
    Some(percent_decode_str(encoded).decode_utf8_lossy().into_owned())
}

fn fallback_title(url: &str) -> String {
    if is_bookmarklet(url) {
        return "Bookmarklet".into();
    }
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "Bookmark".into())
}

impl Bookmarks {
    pub fn load() -> Self {
        let mut bookmarks: Self = fs::read(path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if bookmarks.next_id == 0 {
            bookmarks.next_id = 1;
        }
        let ids = bookmarks.items.iter().map(|item| item.id).chain(bookmarks.splits.iter().map(|item| item.id));
        if let Some(max_id) = ids.max() {
            bookmarks.next_id = bookmarks.next_id.max(max_id + 1);
        }
        bookmarks
    }

    fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| format!("serialize bookmarks: {error}"))?;
        crate::session::write_atomic(&path(), &bytes).map_err(|error| format!("save bookmarks: {error}"))
    }

    pub fn items(&self, profile: &str) -> Vec<Bookmark> {
        self.items
            .iter()
            .filter(|item| item.profile == profile)
            .cloned()
            .collect()
    }

    pub fn find(&self, profile: &str, id: u64) -> Option<Bookmark> {
        self.items
            .iter()
            .find(|item| item.profile == profile && item.id == id)
            .cloned()
    }

    pub fn find_by_url(&self, profile: &str, url: &str) -> Option<Bookmark> {
        self.items
            .iter()
            .find(|item| item.profile == profile && item.url == url)
            .cloned()
    }

    pub fn add(&mut self, profile: &str, title: &str, raw_url: &str) -> Result<Bookmark, String> {
        let url = validate_url(raw_url)?;
        if let Some(existing) = self.items.iter_mut().find(|item| item.profile == profile && item.url == url) {
            let mut changed = false;
            if !title.trim().is_empty() && existing.title != title.trim() {
                existing.title = title.trim().to_string();
                existing.updated_at = crate::state::now_ms();
                changed = true;
            }
            let bookmark = existing.clone();
            if changed {
                self.save()?;
            }
            return Ok(bookmark);
        }
        let now = crate::state::now_ms();
        let bookmark = Bookmark {
            id: self.next_id,
            profile: profile.to_string(),
            title: if title.trim().is_empty() { fallback_title(&url) } else { title.trim().to_string() },
            url,
            created_at: now,
            updated_at: now,
        };
        self.next_id += 1;
        self.items.push(bookmark.clone());
        self.save()?;
        Ok(bookmark)
    }

    pub fn update(&mut self, profile: &str, id: u64, title: &str, raw_url: &str) -> Result<Bookmark, String> {
        let url = validate_url(raw_url)?;
        if self.items.iter().any(|item| item.profile == profile && item.id != id && item.url == url) {
            return Err("That bookmark already exists.".into());
        }
        let now = crate::state::now_ms();
        let Some(item) = self.items.iter_mut().find(|item| item.profile == profile && item.id == id) else {
            return Err("Bookmark not found.".into());
        };
        item.title = if title.trim().is_empty() { fallback_title(&url) } else { title.trim().to_string() };
        item.url = url;
        item.updated_at = now;
        let bookmark = item.clone();
        self.save()?;
        Ok(bookmark)
    }

    pub fn remove(&mut self, profile: &str, id: u64) -> Result<bool, String> {
        let before = self.items.len();
        self.items.retain(|item| !(item.profile == profile && item.id == id));
        let removed = self.items.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn import(&mut self, profile: &str, items: Vec<(String, String)>) -> Result<usize, String> {
        let mut added = 0;
        for (raw_url, title) in items {
            let Ok(url) = validate_url(&raw_url) else { continue };
            if self.items.iter().any(|item| item.profile == profile && item.url == url) {
                continue;
            }
            let now = crate::state::now_ms();
            self.items.push(Bookmark {
                id: self.next_id,
                profile: profile.to_string(),
                title: if title.trim().is_empty() { fallback_title(&url) } else { title.trim().to_string() },
                url,
                created_at: now,
                updated_at: now,
            });
            self.next_id += 1;
            added += 1;
        }
        if added > 0 {
            self.save()?;
        }
        Ok(added)
    }

    pub fn delete_profile(&mut self, profile: &str) -> Result<(), String> {
        let before = self.items.len() + self.splits.len();
        self.items.retain(|item| item.profile != profile);
        self.splits.retain(|item| item.profile != profile);
        if self.items.len() + self.splits.len() != before {
            self.save()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_bookmarklets_and_normal_urls() {
        assert_eq!(validate_url(" javascript:alert(1) ").unwrap(), "javascript:alert(1)");
        assert_eq!(validate_url("https://example.com").unwrap(), "https://example.com/");
        assert!(validate_url("javascript:").is_err());
        assert!(validate_url("chrome://settings").is_err());
        assert!(validate_url("data:text/html,x").is_err());
    }

    #[test]
    fn bookmarklet_script_percent_decodes() {
        assert_eq!(
            bookmarklet_script("javascript:alert(%22hello%20world%22)").as_deref(),
            Some("alert(\"hello world\")"),
        );
        assert_eq!(bookmarklet_script("https://example.com/"), None);
    }
}
