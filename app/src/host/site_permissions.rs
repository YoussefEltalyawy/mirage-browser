use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use url::Url;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SitePermissions {
    map: HashMap<String, HashMap<String, HashMap<String, bool>>>,
}

fn path() -> PathBuf {
    crate::session::data_dir().join("site-permissions.json")
}

pub fn origin_key(uri: &str) -> Option<String> {
    let origin = Url::parse(uri).ok()?.origin().ascii_serialization();
    (origin != "null").then_some(origin)
}

impl SitePermissions {
    pub fn load() -> Self {
        std::fs::read(path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Ok(bytes) = serde_json::to_vec_pretty(self) else {
            return;
        };
        let _ = crate::session::write_atomic(&path(), &bytes);
    }

    pub fn get(&self, profile: &str, origin: &str, kind: &str) -> Option<bool> {
        self.map
            .get(profile)?
            .get(origin)?
            .get(kind)
            .copied()
    }

    pub fn set(&mut self, profile: &str, origin: &str, kind: &str, allow: bool) {
        self.map
            .entry(profile.to_owned())
            .or_default()
            .entry(origin.to_owned())
            .or_default()
            .insert(kind.to_owned(), allow);
    }

    pub fn list(&self, profile: &str) -> Vec<(String, String, bool)> {
        let mut entries: Vec<_> = self
            .map
            .get(profile)
            .into_iter()
            .flat_map(|origins| {
                origins.iter().flat_map(|(origin, kinds)| {
                    kinds
                        .iter()
                        .map(move |(kind, allow)| (origin.clone(), kind.clone(), *allow))
                })
            })
            .collect();
        entries.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        entries
    }

    pub fn remove(&mut self, profile: &str, origin: &str, kind: &str) -> bool {
        let (removed, remove_profile) = {
            let Some(origins) = self.map.get_mut(profile) else {
                return false;
            };
            let Some(kinds) = origins.get_mut(origin) else {
                return false;
            };
            let removed = kinds.remove(kind).is_some();
            if kinds.is_empty() {
                origins.remove(origin);
            }
            (removed, origins.is_empty())
        };
        if remove_profile {
            self.map.remove(profile);
        }
        removed
    }

    pub fn clear_profile(&mut self, profile: &str) {
        self.map.remove(profile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_set_and_json_round_trip() {
        let mut permissions = SitePermissions::default();
        permissions.set("profile-a", "https://example.test:8443", "notifications", true);
        assert_eq!(
            permissions.get("profile-a", "https://example.test:8443", "notifications"),
            Some(true)
        );

        let json = serde_json::to_vec(&permissions).unwrap();
        let restored: SitePermissions = serde_json::from_slice(&json).unwrap();
        assert_eq!(
            restored.get("profile-a", "https://example.test:8443", "notifications"),
            Some(true)
        );
    }

    #[test]
    fn clear_profile_only_clears_that_profile() {
        let mut permissions = SitePermissions::default();
        permissions.set("profile-a", "https://example.test", "camera", true);
        permissions.set("profile-b", "https://example.test", "camera", false);

        permissions.clear_profile("profile-a");

        assert_eq!(permissions.get("profile-a", "https://example.test", "camera"), None);
        assert_eq!(
            permissions.get("profile-b", "https://example.test", "camera"),
            Some(false)
        );
    }

    #[test]
    fn same_origin_decisions_are_independent_per_profile() {
        let mut permissions = SitePermissions::default();
        permissions.set("profile-a", "https://example.test", "geolocation", true);
        permissions.set("profile-b", "https://example.test", "geolocation", false);

        assert_eq!(
            permissions.get("profile-a", "https://example.test", "geolocation"),
            Some(true)
        );
        assert_eq!(
            permissions.get("profile-b", "https://example.test", "geolocation"),
            Some(false)
        );
    }

    #[test]
    fn origin_keys_include_the_port() {
        assert_eq!(
            origin_key("http://127.0.0.1:18440/permissions").as_deref(),
            Some("http://127.0.0.1:18440")
        );
        assert_ne!(
            origin_key("http://127.0.0.1:18440/permissions"),
            origin_key("http://127.0.0.1:18442/permissions")
        );
    }

    #[test]
    fn opaque_origins_are_not_remembered() {
        assert_eq!(origin_key("data:text/html,permission"), None);
    }

    #[test]
    fn list_and_remove_permission_entries() {
        let mut permissions = SitePermissions::default();
        permissions.set("profile-a", "https://example.test", "camera", true);
        permissions.set("profile-a", "https://example.test", "notifications", false);
        permissions.set("profile-b", "https://example.test", "camera", false);

        assert_eq!(
            permissions.list("profile-a"),
            vec![
                ("https://example.test".to_owned(), "camera".to_owned(), true),
                (
                    "https://example.test".to_owned(),
                    "notifications".to_owned(),
                    false
                )
            ]
        );
        assert!(permissions.remove("profile-a", "https://example.test", "camera"));
        assert_eq!(
            permissions.get("profile-a", "https://example.test", "camera"),
            None
        );
        assert_eq!(
            permissions.get("profile-a", "https://example.test", "notifications"),
            Some(false)
        );
        assert_eq!(
            permissions.get("profile-b", "https://example.test", "camera"),
            Some(false)
        );
        assert!(!permissions.remove("profile-a", "https://example.test", "camera"));
    }
}
