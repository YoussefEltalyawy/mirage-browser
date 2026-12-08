use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use url::Url;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SiteZoom {
    map: HashMap<String, HashMap<String, f64>>,
}

fn path() -> PathBuf {
    crate::session::data_dir().join("site-zoom.json")
}

pub fn host_for_url(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    (host != "mirage.pdf").then_some(host)
}

impl SiteZoom {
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

    pub fn get(&self, profile: &str, host: &str) -> Option<f64> {
        self.map
            .get(profile)?
            .get(&host.to_ascii_lowercase())
            .copied()
    }

    pub fn set(&mut self, profile: &str, host: &str, factor: f64) {
        if !factor.is_finite() {
            return;
        }
        if factor == 1.0 {
            self.remove(profile, host);
            return;
        }
        self.map
            .entry(profile.to_owned())
            .or_default()
            .insert(host.to_ascii_lowercase(), factor);
    }

    pub fn remove(&mut self, profile: &str, host: &str) {
        let remove_profile = if let Some(hosts) = self.map.get_mut(profile) {
            hosts.remove(&host.to_ascii_lowercase());
            hosts.is_empty()
        } else {
            false
        };
        if remove_profile {
            self.map.remove(profile);
        }
    }

    pub fn clear_profile(&mut self, profile: &str) {
        self.map.remove(profile);
    }

    pub fn clear_host(&mut self, profile: &str, host: &str) {
        self.remove(profile, host);
    }

    pub fn list(&self, profile: &str) -> Vec<(String, f64)> {
        let mut sites: Vec<_> = self
            .map
            .get(profile)
            .into_iter()
            .flat_map(|hosts| hosts.iter().map(|(host, factor)| (host.clone(), *factor)))
            .collect();
        sites.sort_by(|a, b| a.0.cmp(&b.0));
        sites
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting_one_removes_the_saved_zoom() {
        let mut zoom = SiteZoom::default();
        zoom.set("profile-a", "example.test", 1.25);
        zoom.set("profile-a", "example.test", 1.0);

        assert_eq!(zoom.get("profile-a", "example.test"), None);
        assert!(zoom.list("profile-a").is_empty());
    }

    #[test]
    fn host_extraction_strips_ports_and_rejects_non_http_urls() {
        assert_eq!(
            host_for_url("https://Example.test:8443/path").as_deref(),
            Some("example.test")
        );
        assert_eq!(host_for_url("http://localhost:8080/"), Some("localhost".to_owned()));
        assert_eq!(host_for_url("file:///tmp/page.html"), None);
        assert_eq!(host_for_url("mirage://settings/sites"), None);
        assert_eq!(host_for_url("https://mirage.pdf/document"), None);
    }

    #[test]
    fn clear_host_only_removes_that_hosts_zoom() {
        let mut zoom = SiteZoom::default();
        zoom.set("profile-a", "example.test", 1.25);
        zoom.set("profile-a", "other.test", 1.5);
        zoom.set("profile-b", "example.test", 1.75);

        zoom.clear_host("profile-a", "example.test");

        assert_eq!(zoom.get("profile-a", "example.test"), None);
        assert_eq!(zoom.get("profile-a", "other.test"), Some(1.5));
        assert_eq!(zoom.get("profile-b", "example.test"), Some(1.75));
    }
}
