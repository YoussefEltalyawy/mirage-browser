//! Built-in Password Manager vault, encrypted at rest with Windows DPAPI (`CryptProtectData`).
//! Plaintext passwords are never broadcast in state snapshots: the UI receives metadata only
//! (`id`, `origin`, `host`, `username`, timestamps) and requests individual secrets on demand.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

const ENTROPY: &[u8] = b"Mirage.PasswordVault.v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
    pub id: u64,
    pub origin: String,
    pub host: String,
    pub username: String,
    pub password: String,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub last_used: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct VaultData {
    next_id: u64,
    entries: Vec<Credential>,
    never_save: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct PendingPrompt {
    pub origin: String,
    pub host: String,
    pub username: String,
    pub password: String,
    pub existing_id: Option<u64>,
}

pub struct PasswordVault {
    path: PathBuf,
    data: VaultData,
    pub pending: Option<PendingPrompt>,
    pub autofill_rect: Option<[f64; 4]>,
}

/// Vault file for a profile key ("" = Personal, otherwise passwords-<key>.dat).
pub fn vault_path_for(key: &str) -> PathBuf {
    if key.is_empty() {
        crate::session::data_dir().join("passwords.dat")
    } else {
        crate::session::data_dir().join(format!("passwords-{key}.dat"))
    }
}

/// Normalizes a URL or bare domain into `(origin, normalized_host)` (e.g. `("https://github.com", "github.com")`).
pub fn normalize_site(input: &str) -> Option<(String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).or_else(|_| url::Url::parse(&format!("https://{trimmed}"))).ok()?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return None;
    }
    let host_raw = parsed.host_str()?.to_ascii_lowercase();
    let origin = match parsed.port() {
        Some(port) => format!("{}://{}:{}", parsed.scheme(), host_raw, port),
        None => format!("{}://{}", parsed.scheme(), host_raw),
    };
    let clean_host = host_raw.strip_prefix("www.").unwrap_or(&host_raw).to_string();
    Some((origin, clean_host))
}

pub fn identifier_matches(id_host: &str, page_host: &str, age_ms: u64) -> bool {
    if age_ms > 10 * 60 * 1000 || id_host.is_empty() || page_host.is_empty() {
        return false;
    }
    let is_subdomain = |child: &str, parent: &str| {
        child.strip_suffix(parent).is_some_and(|prefix| prefix.len() > 1 && prefix.ends_with('.'))
    };
    id_host == page_host || is_subdomain(id_host, page_host) || is_subdomain(page_host, id_host)
}

pub fn identifier_matches_for_scheme(
    id_scheme: &str,
    id_host: &str,
    page_scheme: &str,
    page_host: &str,
    age_ms: u64,
) -> bool {
    id_scheme == page_scheme && identifier_matches(id_host, page_host, age_ms)
}

/// Security check for autofilling: `http://` never receives `https://` credentials; `www.` is treated
/// equivalently to bare apex on the same scheme/port.
pub fn matches_url(cred: &Credential, page_url: &str) -> bool {
    let Ok(page) = url::Url::parse(page_url) else { return false };
    let Ok(saved) = url::Url::parse(&cred.origin) else { return false };
    if saved.scheme() == "https" && page.scheme() != "https" {
        return false;
    }
    if saved.port_or_known_default() != page.port_or_known_default() {
        return false;
    }
    let Some(ph) = page.host_str().map(|h| h.to_ascii_lowercase()) else { return false };
    let ph_clean = ph.strip_prefix("www.").unwrap_or(&ph);
    ph_clean == cred.host
}

fn dpapi_encrypt(plain: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let in_blob = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI encrypt failed: {e}"))?;
        let out = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as _)));
        Ok(out)
    }
}

fn dpapi_decrypt(cipher: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let in_blob = CRYPT_INTEGER_BLOB { cbData: cipher.len() as u32, pbData: cipher.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 };
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(
            &in_blob,
            None,
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI decrypt failed: {e}"))?;
        let out = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as _)));
        Ok(out)
    }
}

fn csprng_bytes(buf: &mut [u8]) {
    unsafe {
        let _ = BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    }
}

fn csprng_index(bound: usize) -> usize {
    if bound <= 1 {
        return 0;
    }
    let threshold = usize::MAX - (usize::MAX % bound);
    loop {
        let mut bytes = [0u8; std::mem::size_of::<usize>()];
        csprng_bytes(&mut bytes);
        let v = usize::from_le_bytes(bytes);
        if v < threshold {
            return v % bound;
        }
    }
}

/// Cryptographically strong random password generator (`BCryptGenRandom`).
pub fn generate_password(length: usize, symbols: bool) -> String {
    const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const DIGITS: &[u8] = b"23456789";
    const SYMS: &[u8] = b"!@#$%^&*-_=+?";

    let len = length.clamp(8, 64);
    let mut pool = Vec::with_capacity(80);
    pool.extend_from_slice(LOWER);
    pool.extend_from_slice(UPPER);
    pool.extend_from_slice(DIGITS);
    if symbols {
        pool.extend_from_slice(SYMS);
    }

    let mut chars = Vec::with_capacity(len);
    // Guarantee at least one from each character class.
    chars.push(LOWER[csprng_index(LOWER.len())]);
    chars.push(UPPER[csprng_index(UPPER.len())]);
    chars.push(DIGITS[csprng_index(DIGITS.len())]);
    if symbols {
        chars.push(SYMS[csprng_index(SYMS.len())]);
    }
    while chars.len() < len {
        chars.push(pool[csprng_index(pool.len())]);
    }
    // Fisher-Yates shuffle.
    for i in (1..chars.len()).rev() {
        let j = csprng_index(i + 1);
        chars.swap(i, j);
    }
    String::from_utf8(chars).unwrap_or_default()
}

impl PasswordVault {
    pub fn load_key(key: &str) -> Self {
        Self::load_from(vault_path_for(key))
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut data: VaultData = std::fs::read(&path)
            .ok()
            .and_then(|cipher| dpapi_decrypt(&cipher).ok())
            .and_then(|plain| serde_json::from_slice(&plain).ok())
            .unwrap_or_default();
        let max_id = data.entries.iter().map(|e| e.id).max().unwrap_or(0);
        data.next_id = data.next_id.max(max_id + 1);
        Self { path, data, pending: None, autofill_rect: None }
    }

    fn save(&self) {
        let Ok(json) = serde_json::to_vec(&self.data) else { return };
        let Ok(cipher) = dpapi_encrypt(&json) else { return };
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("dat.tmp");
        if let Ok(mut f) = std::fs::File::create(&tmp) {
            if f.write_all(&cipher).is_ok() && f.sync_all().is_ok() {
                drop(f);
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.data.next_id.max(1);
        self.data.next_id = id + 1;
        id
    }

    /// Metadata-only view for the chrome UI (never includes plaintext passwords!).
    pub fn public_snapshot(&self) -> Value {
        let items: Vec<_> = self
            .data
            .entries
            .iter()
            .map(|e| {
                json!({
                    "id": e.id,
                    "origin": e.origin,
                    "host": e.host,
                    "username": e.username,
                    "updatedAt": e.updated_at,
                    "lastUsed": e.last_used,
                })
            })
            .collect();
        json!({
            "items": items,
            "neverSave": self.data.never_save,
        })
    }

    pub fn for_url(&self, page_url: &str) -> Vec<&Credential> {
        let mut out: Vec<&Credential> = self.data.entries.iter().filter(|c| matches_url(c, page_url)).collect();
        out.sort_by(|a, b| b.last_used.cmp(&a.last_used).then_with(|| b.updated_at.cmp(&a.updated_at)));
        out
    }

    pub fn get(&self, id: u64) -> Option<&Credential> {
        self.data.entries.iter().find(|c| c.id == id)
    }

    pub fn touch_used(&mut self, id: u64) {
        if let Some(c) = self.data.entries.iter_mut().find(|c| c.id == id) {
            c.last_used = crate::state::now_ms();
            self.save();
        }
    }

    /// Evaluates a submitted login form. Returns `Some(PendingPrompt)` if Mirage should offer Save or Update.
    pub fn check_submission(&self, page_url: &str, username: &str, password: &str) -> Option<PendingPrompt> {
        let pw = password.trim();
        if pw.is_empty() || pw.len() > 512 {
            return None;
        }
        let user = username.trim().chars().take(256).collect::<String>();
        let (origin, host) = normalize_site(page_url)?;
        if self.data.never_save.iter().any(|h| h == &host) {
            return None;
        }
        let existing = self
            .data
            .entries
            .iter()
            .find(|c| c.host == host && c.username.eq_ignore_ascii_case(&user));
        match existing {
            Some(c) if c.password == password => None, // Already up to date!
            Some(c) => Some(PendingPrompt {
                origin,
                host,
                username: if user.is_empty() { c.username.clone() } else { user },
                password: password.to_string(),
                existing_id: Some(c.id),
            }),
            None => Some(PendingPrompt {
                origin,
                host,
                username: user,
                password: password.to_string(),
                existing_id: None,
            }),
        }
    }

    pub fn upsert(&mut self, site_input: &str, username: &str, password: &str) -> Option<u64> {
        if password.is_empty() {
            return None;
        }
        let (origin, host) = normalize_site(site_input)?;
        let user = username.trim().to_string();
        let now = crate::state::now_ms();
        if let Some(c) = self.data.entries.iter_mut().find(|c| c.host == host && c.username.eq_ignore_ascii_case(&user)) {
            c.origin = origin;
            c.username = user;
            c.password = password.to_string();
            c.updated_at = now;
            let id = c.id;
            self.save();
            return Some(id);
        }
        let id = self.alloc_id();
        self.data.entries.insert(
            0,
            Credential {
                id,
                origin,
                host,
                username: user,
                password: password.to_string(),
                created_at: now,
                updated_at: now,
                last_used: now,
            },
        );
        self.save();
        Some(id)
    }

    pub fn update(&mut self, id: u64, site_input: Option<&str>, username: Option<&str>, password: Option<&str>) -> bool {
        let Some(c) = self.data.entries.iter_mut().find(|c| c.id == id) else { return false };
        if let Some(site) = site_input.and_then(normalize_site) {
            c.origin = site.0;
            c.host = site.1;
        }
        if let Some(u) = username {
            c.username = u.trim().to_string();
        }
        if let Some(p) = password.filter(|p| !p.is_empty()) {
            c.password = p.to_string();
        }
        c.updated_at = crate::state::now_ms();
        self.save();
        true
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let len = self.data.entries.len();
        self.data.entries.retain(|c| c.id != id);
        let changed = self.data.entries.len() != len;
        if changed {
            self.save();
        }
        changed
    }

    pub fn add_never_save(&mut self, site_input: &str) {
        if let Some((_, host)) = normalize_site(site_input) {
            if !self.data.never_save.iter().any(|h| h == &host) {
                self.data.never_save.push(host);
                self.save();
            }
        }
    }

    pub fn remove_never_save(&mut self, host: &str) {
        self.data.never_save.retain(|h| h != host);
        self.save();
    }

    pub fn import_entries(&mut self, rows: Vec<(String, String, String)>) -> (usize, usize) {
        let mut added = 0;
        let mut existing = 0;
        let now = crate::state::now_ms();
        for (site, username, mut password) in rows {
            if password.is_empty() {
                continue;
            }
            let Some((origin, host)) = normalize_site(&site) else {
                zeroize_secret(&mut password);
                continue;
            };
            let username = username.trim().to_string();
            if self
                .data
                .entries
                .iter()
                .any(|entry| entry.host.eq_ignore_ascii_case(&host) && entry.username.eq_ignore_ascii_case(&username))
            {
                existing += 1;
                zeroize_secret(&mut password);
                continue;
            }
            let id = self.alloc_id();
            self.data.entries.insert(
                0,
                Credential {
                    id,
                    origin,
                    host,
                    username,
                    password,
                    created_at: now,
                    updated_at: now,
                    last_used: now,
                },
            );
            added += 1;
        }
        if added > 0 {
            self.save();
        }
        (added, existing)
    }

    /// Imports a Chrome / Edge / Bitwarden compatible CSV (`name,url,username,password` or `url,username,password`).
    pub fn import_csv(&mut self, csv_text: &str) -> usize {
        let rows = parse_csv(csv_text);
        if rows.is_empty() {
            return 0;
        }
        let header: Vec<String> = rows[0].iter().map(|s| s.trim().to_ascii_lowercase()).collect();
        let url_col = header.iter().position(|h| matches!(h.as_str(), "url" | "login_uri" | "origin" | "website"));
        let user_col = header.iter().position(|h| matches!(h.as_str(), "username" | "login_username" | "user" | "email"));
        let pw_col = header.iter().position(|h| matches!(h.as_str(), "password" | "login_password"));
        let (u_idx, usr_idx, pw_idx, start_row) = match (url_col, user_col, pw_col) {
            (Some(u), Some(usr), Some(pw)) => (u, usr, pw, 1),
            _ => (0, 1, 2, 0),
        };
        let mut count = 0usize;
        for r in rows.iter().skip(start_row) {
            let Some(site) = r.get(u_idx).map(|s| s.as_str()) else { continue };
            let user = r.get(usr_idx).map(|s| s.as_str()).unwrap_or("");
            let Some(pw) = r.get(pw_idx).map(|s| s.as_str()).filter(|p| !p.is_empty()) else { continue };
            if self.upsert(site, user, pw).is_some() {
                count += 1;
            }
        }
        count
    }

    pub fn export_csv(&self) -> String {
        let esc = |s: &str| {
            if s.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_string()
            }
        };
        let mut out = String::from("name,url,username,password\n");
        for e in &self.data.entries {
            out.push_str(&format!("{},{},{},{}\n", esc(&e.host), esc(&e.origin), esc(&e.username), esc(&e.password)));
        }
        out
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn zeroize_secret(secret: &mut String) {
    unsafe {
        secret.as_bytes_mut().fill(0);
    }
    secret.clear();
}

fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut in_quotes = false;

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    if row.iter().any(|s| !s.is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    if row.iter().any(|s| !s.is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        if row.iter().any(|s| !s.is_empty()) {
            rows.push(row);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifier_matches_same_parent_child_and_expiry() {
        assert!(identifier_matches("example.com", "example.com", 0));
        assert!(identifier_matches("example.com", "login.example.com", 0));
        assert!(identifier_matches("login.example.com", "example.com", 0));
        assert!(!identifier_matches("evil-example.com", "example.com", 0));
        assert!(!identifier_matches("example.com", "example.com", 10 * 60 * 1000 + 1));
        assert!(identifier_matches("example.com", "example.com", 10 * 60 * 1000));
    }

    #[test]
    fn identifier_matches_require_the_same_scheme() {
        assert!(identifier_matches_for_scheme(
            "https",
            "example.com",
            "https",
            "login.example.com",
            0
        ));
        assert!(!identifier_matches_for_scheme(
            "http",
            "example.com",
            "https",
            "example.com",
            0
        ));
    }

    #[test]
    fn dpapi_vault_roundtrip_and_matching() {
        let dir = std::env::temp_dir().join(format!("mirage-pw-test-{}", crate::state::now_ms()));
        let file = dir.join("passwords.dat");
        let mut v = PasswordVault::load_from(file.clone());
        let id = v.upsert("https://www.github.com/login", "alice", "s3cr3t!").unwrap();
        assert!(v.for_url("https://github.com/session").iter().any(|c| c.id == id));
        assert!(v.for_url("http://github.com/session").is_empty(), "https creds never fill http");
        assert!(v.for_url("https://evilgithub.com").is_empty());

        // File on disk must be encrypted (plaintext password must not appear in raw file bytes!).
        let raw = std::fs::read(&file).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"s3cr3t!"));

        // Reload decrypts cleanly.
        let v2 = PasswordVault::load_from(file);
        assert_eq!(v2.get(id).unwrap().password, "s3cr3t!");
        assert!(v2.check_submission("https://github.com/login", "alice", "s3cr3t!").is_none());
        let upd = v2.check_submission("https://github.com/login", "alice", "newpass!").unwrap();
        assert_eq!(upd.existing_id, Some(id));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn csv_import_export_and_generator() {
        let dir = std::env::temp_dir().join(format!("mirage-csv-test-{}", crate::state::now_ms()));
        let mut v = PasswordVault::load_from(dir.join("pw.dat"));
        let n = v.import_csv("name,url,username,password\nGitHub,https://github.com,bob,\"pa,ss\"\"1\"\n");
        assert_eq!(n, 1);
        let csv = v.export_csv();
        assert!(csv.contains("\"pa,ss\"\"1\""));

        let pw = generate_password(20, true);
        assert_eq!(pw.len(), 20);
        assert!(pw.bytes().any(|b| b.is_ascii_lowercase()));
        assert!(pw.bytes().any(|b| b.is_ascii_uppercase()));
        assert!(pw.bytes().any(|b| b.is_ascii_digit()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn imported_entries_do_not_overwrite_matching_credentials() {
        let dir = std::env::temp_dir().join(format!("mirage-pw-import-test-{}", crate::state::now_ms()));
        let mut vault = PasswordVault::load_from(dir.join("pw.dat"));
        let existing_id = vault.upsert("https://www.example.test/login", "Alice", "original").unwrap();
        let (added, existing) = vault.import_entries(vec![
            ("http://example.test/".into(), "alice".into(), "replacement".into()),
            ("https://new.example.test/".into(), "Bob".into(), "first".into()),
            ("https://NEW.example.test/".into(), "BOB".into(), "second".into()),
            ("chrome://settings/".into(), "internal".into(), "ignored".into()),
            ("https://empty.example/".into(), "empty".into(), String::new()),
        ]);
        assert_eq!((added, existing), (1, 2));
        assert_eq!(vault.get(existing_id).unwrap().password, "original");
        assert_eq!(vault.data.entries.iter().find(|entry| entry.host == "new.example.test").unwrap().password, "first");
        let _ = std::fs::remove_dir_all(dir);
    }
}
