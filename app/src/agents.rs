//! Registry of agent identities (`<data>/agents.json`) and their WebView2 profiles.
//! Agent profiles are named `agent-<slug>` inside the shared WebView2 environment.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentEntry {
    /// Profile id, e.g. "agent-claude-code". Also the WebView2 profile name.
    pub id: String,
    /// Display name, e.g. "Claude Code".
    pub name: String,
    /// "agent" | "user"
    #[serde(rename = "createdBy")]
    pub created_by: String,
    #[serde(rename = "createdAt")]
    pub created_at: u64,
}

pub const PERSONAL_ID: &str = "personal";
pub const PERSONAL_NAME: &str = "Personal";

fn path() -> PathBuf {
    crate::session::data_dir().join("agents.json")
}

pub fn load() -> Vec<AgentEntry> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save(agents: &[AgentEntry]) {
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string_pretty(agents) {
        let _ = std::fs::write(p, s);
    }
}

/// `agent-<slug>`: lowercase [a-z0-9-], slug capped so ids stay short.
pub fn slug(name: &str) -> String {
    let mut out = String::with_capacity(48);
    out.push_str("agent-");
    let mut last_dash = true; // trim leading dashes
    for c in name.chars().flat_map(char::to_lowercase) {
        let c = if c.is_ascii_alphanumeric() { c } else { '-' };
        if c == '-' {
            if !last_dash {
                out.push('-');
            }
            last_dash = true;
        } else {
            out.push(c);
            last_dash = false;
        }
        if out.len() >= 46 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out == "agent-" {
        out.push_str("agent");
    }
    out
}

/// The agent's own profile entry, creating it on first connect.
pub fn ensure(name: &str) -> AgentEntry {
    let id = slug(name);
    let mut agents = load();
    if let Some(e) = agents.iter().find(|e| e.id == id) {
        return e.clone();
    }
    let e = AgentEntry {
        id: id.clone(),
        name: name.to_string(),
        created_by: "agent".into(),
        created_at: crate::state::now_ms(),
    };
    agents.push(e.clone());
    save(&agents);
    e
}

/// User-created profile (`created_by` = "user"). Returns the existing entry
/// when the slug is already registered.
pub fn create(name: &str, created_by: &str) -> AgentEntry {
    let id = slug(name);
    let mut agents = load();
    if let Some(e) = agents.iter().find(|e| e.id == id) {
        return e.clone();
    }
    let e = AgentEntry {
        id,
        name: name.to_string(),
        created_by: created_by.into(),
        created_at: crate::state::now_ms(),
    };
    agents.push(e.clone());
    save(&agents);
    e
}

pub fn list() -> Vec<AgentEntry> {
    load()
}

pub fn rename(id: &str, name: &str) -> bool {
    let mut agents = load();
    let Some(e) = agents.iter_mut().find(|e| e.id == id) else { return false };
    e.name = name.to_string();
    save(&agents);
    true
}

/// Removes the registry entry. Returns the WebView2 profile name to wipe.
pub fn delete(id: &str) -> Option<String> {
    let mut agents = load();
    let pos = agents.iter().position(|e| e.id == id)?;
    agents.remove(pos);
    save(&agents);
    Some(id.to_string())
}

/// Finds a profile by the locator `listProfiles()` exposes (`"personal"` or an agent id).
pub fn find(id: &str) -> Option<AgentEntry> {
    load().into_iter().find(|e| e.id == id)
}
