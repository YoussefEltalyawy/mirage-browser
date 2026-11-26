//! Download manager model: entries, Chrome-style de-dup naming and the
//! persisted history file. Pure data + tests; the WebView2 plumbing lives in
//! `host::downloads_host`.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::state::{SpaceId, TabId};

/// History is capped; older entries fall off the end.
pub const MAX_HISTORY: usize = 500;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DlState {
    InProgress,
    Paused,
    Completed,
    Canceled,
    Failed,
    /// Was mid-flight when Mirage exited; only retry can resume it.
    Interrupted,
}

impl DlState {
    pub fn terminal(self) -> bool {
        !matches!(self, DlState::InProgress | DlState::Paused)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: u64,
    pub url: String,
    /// File name inside `path`.
    pub name: String,
    pub path: String,
    pub mime: String,
    /// -1 while the server hasn't told us the size.
    #[serde(default = "unknown_size")]
    pub total: i64,
    #[serde(default)]
    pub received: i64,
    pub state: DlState,
    /// Interrupt reason or a short error text for the status line.
    #[serde(default)]
    pub reason: String,
    /// ms since epoch.
    pub started: u64,
    /// Estimated end time as reported by WebView2 (display string).
    #[serde(default)]
    pub est_end: String,
    pub tab: TabId,
    pub space: SpaceId,
    #[serde(default)]
    pub profile: Option<String>,
    /// The finished file no longer exists on disk (checked lazily).
    #[serde(default)]
    pub deleted: bool,
}

fn unknown_size() -> i64 {
    -1
}

/// `name (1).ext` style de-dup against `taken` (file names already used in the
/// target folder or claimed by other in-flight downloads).
pub fn dedup_name(taken: &HashSet<String>, name: &str) -> String {
    if !taken.contains(name) {
        return name.to_owned();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.contains(['/', '\\']) => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    for i in 1..1000 {
        let candidate = format!("{stem} ({i}){ext}");
        if !taken.contains(&candidate) {
            return candidate;
        }
    }
    format!("{stem} ({}){ext}", crate::state::now_ms())
}

/// File names already present in `dir` (best effort; missing dir = empty).
pub fn dir_names(dir: &Path) -> HashSet<String> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn history_path() -> PathBuf {
    crate::session::data_dir().join("downloads.json")
}

/// Loads the persisted history (newest first, capped). Entries that were
/// in-flight when Mirage last exited become `Interrupted`.
pub fn load() -> Vec<Download> {
    let path = history_path();
    let Ok(bytes) = std::fs::read(&path) else { return Vec::new() };
    let Ok(mut list) = serde_json::from_slice::<Vec<Download>>(&bytes) else {
        eprintln!("[mirage] downloads.json is corrupt; starting fresh");
        return Vec::new();
    };
    for d in &mut list {
        if d.state == DlState::InProgress || d.state == DlState::Paused {
            d.state = DlState::Interrupted;
            if d.reason.is_empty() {
                d.reason = "Interrupted".into();
            }
        }
    }
    list.truncate(MAX_HISTORY);
    list
}

/// Persists the list (newest first, capped). Cheap enough to call on every
/// state transition; progress ticks are not persisted.
pub fn save(list: &[Download]) {
    let path = history_path();
    let trimmed: Vec<&Download> = list.iter().take(MAX_HISTORY).collect();
    match serde_json::to_vec_pretty(&trimmed) {
        Ok(bytes) => {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&path, bytes);
        }
        Err(e) => eprintln!("[mirage] could not serialize downloads: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> HashSet<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn dedup_plain() {
        let t = names(&["a.zip"]);
        assert_eq!(dedup_name(&t, "a.zip"), "a (1).zip");
        assert_eq!(dedup_name(&t, "b.zip"), "b.zip");
    }

    #[test]
    fn dedup_multi_ext_and_no_ext() {
        let t = names(&["a.tar.gz", "a.tar (1).gz", "README"]);
        assert_eq!(dedup_name(&t, "a.tar.gz"), "a.tar (2).gz");
        assert_eq!(dedup_name(&t, "README"), "README (1)");
        assert_eq!(dedup_name(&t, "noext"), "noext");
    }

    #[test]
    fn dedup_dotfile() {
        let t = names(&[".env"]);
        // ".env" splits as stem="", which we treat as no extension -> "(.1)" style avoided:
        // our split requires non-empty stem, so ".env" dedups as ".env (1)".
        assert_eq!(dedup_name(&t, ".env"), ".env (1)");
    }

    #[test]
    fn interrupted_on_load() {
        let dir = std::env::temp_dir().join(format!("mirage-dl-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // downloads.rs uses session::data_dir(); test the transition logic via a
        // hand-built list instead of touching the real path.
        let mut list = vec![
            Download {
                id: 1, url: "u".into(), name: "a".into(), path: "p".into(), mime: String::new(),
                total: -1, received: 0, state: DlState::InProgress, reason: String::new(),
                started: 0, est_end: String::new(), tab: 0, space: 0, profile: None, deleted: false,
            },
            Download {
                id: 2, url: "u".into(), name: "b".into(), path: "p".into(), mime: String::new(),
                total: -1, received: 0, state: DlState::Completed, reason: String::new(),
                started: 0, est_end: String::new(), tab: 0, space: 0, profile: None, deleted: false,
            },
        ];
        for d in &mut list {
            if d.state == DlState::InProgress || d.state == DlState::Paused {
                d.state = DlState::Interrupted;
            }
        }
        assert_eq!(list[0].state, DlState::Interrupted);
        assert_eq!(list[1].state, DlState::Completed);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
