use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use rusqlite::{params, Connection, OpenFlags};
use serde_json::Value;
#[cfg(test)]
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

const CHROME_EPOCH_OFFSET_MS: i64 = 11_644_473_600_000;
static TEMP_COPY_SEQ: AtomicU64 = AtomicU64::new(0);

struct SecretBytes(Vec<u8>);

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub browser: &'static str,
    pub profile_name: String,
    pub dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedUrl {
    pub url: String,
    pub title: String,
    pub visit_count: i64,
    pub typed_count: i64,
    pub last_visit_ms: i64,
    pub visits: Vec<i64>,
}

#[derive(Clone)]
struct Root {
    id: &'static str,
    browser: &'static str,
    dir: PathBuf,
}

pub fn detect() -> Vec<Source> {
    let roots = debug_roots().unwrap_or_else(installed_roots);
    roots.into_iter().flat_map(|root| sources_in_root(&root)).collect()
}

fn debug_roots() -> Option<Vec<Root>> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let value = std::env::var_os("MIRAGE_IMPORT_ROOTS")?;
    Some(
        value
            .to_string_lossy()
            .split(';')
            .filter_map(|entry| {
                let (label, path) = entry.split_once('=')?;
                let (id, browser) = browser_info(label.trim())?;
                let path = path.trim();
                (!path.is_empty()).then(|| Root { id, browser, dir: PathBuf::from(path) })
            })
            .collect(),
    )
}

fn installed_roots() -> Vec<Root> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return Vec::new();
    };
    [
        ("chrome", "Google Chrome", "Google\\Chrome\\User Data"),
        ("edge", "Microsoft Edge", "Microsoft\\Edge\\User Data"),
        ("brave", "Brave", "BraveSoftware\\Brave-Browser\\User Data"),
    ]
    .into_iter()
    .map(|(id, browser, path)| Root { id, browser, dir: local.join(path) })
    .collect()
}

fn browser_info(label: &str) -> Option<(&'static str, &'static str)> {
    match label.to_ascii_lowercase().as_str() {
        "chrome" | "google chrome" => Some(("chrome", "Google Chrome")),
        "edge" | "microsoft edge" => Some(("edge", "Microsoft Edge")),
        "brave" => Some(("brave", "Brave")),
        _ => None,
    }
}

fn sources_in_root(root: &Root) -> Vec<Source> {
    let local_state_path = root.dir.join("Local State");
    let local_state = fs::read_to_string(&local_state_path).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let mut profiles = local_state
        .as_ref()
        .and_then(|value| value.pointer("/profile/info_cache"))
        .and_then(Value::as_object)
        .map(|cache| {
            cache
                .iter()
                .map(|(dir, info)| {
                    let name = info.get("name").and_then(Value::as_str).filter(|name| !name.trim().is_empty()).unwrap_or(dir);
                    (dir.clone(), name.to_string())
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    if profiles.is_empty() {
        let default = root.dir.join("Default");
        if default.is_dir() && (default.join("History").is_file() || default.join("Login Data").is_file()) {
            profiles.push(("Default".into(), "Default".into()));
        }
    }
    profiles.sort_by(|a, b| a.0.cmp(&b.0));

    profiles
        .into_iter()
        .filter_map(|(dir, profile_name)| {
            let profile_dir = root.dir.join(&dir);
            profile_dir.is_dir().then(|| Source {
                id: format!("{}:{dir}", root.id),
                browser: root.browser,
                profile_name,
                dir: profile_dir,
            })
        })
        .collect()
}

pub fn read_history(dir: &Path, now_ms: i64) -> Result<Vec<ImportedUrl>, String> {
    let (_copy, conn) = copied_database(dir, "History")?;
    let cutoff_ms = now_ms.saturating_sub(crate::history::RETENTION_MS);
    let cutoff_chrome = unix_ms_to_chrome_time(cutoff_ms);
    let mut statement = conn
        .prepare(
            "SELECT id, url, title, visit_count, typed_count, last_visit_time
             FROM urls WHERE last_visit_time >= ?1 ORDER BY last_visit_time DESC",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([cutoff_chrome], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(statement);

    let mut visits_query = conn
        .prepare("SELECT visit_time FROM visits WHERE url = ?1 AND visit_time >= ?2 ORDER BY visit_time DESC LIMIT 50")
        .map_err(|error| error.to_string())?;
    let mut imported = Vec::new();
    for (id, raw_url, title, visit_count, typed_count, last_visit) in rows {
        let Some(url) = crate::history::recordable_url(&raw_url) else {
            continue;
        };
        let visits = visits_query
            .query_map(params![id, cutoff_chrome], |row| row.get::<_, i64>(0))
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(chrome_time_to_unix_ms)
            .collect();
        imported.push(ImportedUrl {
            url,
            title,
            visit_count,
            typed_count,
            last_visit_ms: chrome_time_to_unix_ms(last_visit),
            visits,
        });
    }
    Ok(imported)
}

pub fn read_passwords(
    dir: &Path,
    root_local_state: &Path,
) -> Result<(Vec<(String, String, String)>, usize), String> {
    let (_copy, conn) = copied_database(dir, "Login Data")?;
    let key = SecretBytes(chrome_key(root_local_state)?);
    let mut statement = conn
        .prepare("SELECT origin_url, username_value, password_value FROM logins WHERE blacklisted_by_user = 0")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(statement);

    let mut imported = Vec::new();
    let mut skipped = 0;
    for (origin, username, encrypted) in rows {
        if encrypted.is_empty() || !is_http_origin(&origin) {
            continue;
        }
        let plaintext = match decrypt_password_value(&encrypted, &key.0) {
            Ok(Some(plaintext)) => plaintext,
            Ok(None) | Err(_) => {
                skipped += 1;
                continue;
            }
        };
        match secret_string(plaintext) {
            Ok(password) if !password.is_empty() => imported.push((origin, username, password)),
            Ok(_) => {}
            Err(_) => skipped += 1,
        }
    }
    Ok((imported, skipped))
}

pub fn read_bookmarks(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let text = fs::read_to_string(dir.join("Bookmarks")).map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let mut items = Vec::new();
    if let Some(bar) = value.pointer("/roots/bookmark_bar") {
        flatten_bookmarks(bar, &mut items);
    }
    Ok(items)
}

fn flatten_bookmarks(node: &Value, items: &mut Vec<(String, String)>) {
    if items.len() >= 50 {
        return;
    }
    match node.get("type").and_then(Value::as_str) {
        Some("url") => {
            let Some(raw_url) = node.get("url").and_then(Value::as_str) else { return };
            let Ok(url) = url::Url::parse(raw_url) else { return };
            if !matches!(url.scheme(), "http" | "https") {
                return;
            }
            let name = node.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            items.push((url.to_string(), name));
        }
        Some("folder") => {
            if let Some(children) = node.get("children").and_then(Value::as_array) {
                for child in children {
                    flatten_bookmarks(child, items);
                    if items.len() >= 50 {
                        break;
                    }
                }
            }
        }
        _ => {}
    }
}

fn is_http_origin(origin: &str) -> bool {
    url::Url::parse(origin).is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

fn copied_database(dir: &Path, name: &str) -> Result<(TempCopy, Connection), String> {
    let source = dir.join(name);
    if !source.is_file() {
        return Err(format!("{name} database not found"));
    }
    let seq = TEMP_COPY_SEQ.fetch_add(1, Ordering::Relaxed);
    let copy_path = std::env::temp_dir().join(format!("mirage-import-{}-{seq}.sqlite", std::process::id()));
    fs::copy(&source, &copy_path).map_err(|error| format!("copy failed: {error}"))?;
    let copy = TempCopy(copy_path.clone());
    let conn = Connection::open_with_flags(&copy_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| format!("open failed: {error}"))?;
    Ok((copy, conn))
}

struct TempCopy(PathBuf);

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn chrome_time_to_unix_ms(chrome_time: i64) -> i64 {
    chrome_time / 1_000 - CHROME_EPOCH_OFFSET_MS
}

fn unix_ms_to_chrome_time(unix_ms: i64) -> i64 {
    unix_ms.saturating_add(CHROME_EPOCH_OFFSET_MS).saturating_mul(1_000)
}

fn chrome_key(local_state_path: &Path) -> Result<Vec<u8>, String> {
    let text = fs::read_to_string(local_state_path).map_err(|error| error.to_string())?;
    let state: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let encoded = state
        .pointer("/os_crypt/encrypted_key")
        .and_then(Value::as_str)
        .ok_or_else(|| "Chrome encryption key is missing".to_string())?;
    let mut encrypted = STANDARD.decode(encoded).map_err(|error| error.to_string())?;
    if !encrypted.starts_with(b"DPAPI") {
        encrypted.fill(0);
        return Err("Chrome encryption key has an invalid DPAPI prefix".into());
    }
    let decrypted = dpapi_unprotect(&encrypted[5..]);
    encrypted.fill(0);
    let mut key = decrypted?;
    if key.len() != 32 {
        key.fill(0);
        return Err("Chrome encryption key has an invalid length".into());
    }
    Ok(key)
}

fn decrypt_password_value(encrypted: &[u8], key: &[u8]) -> Result<Option<Vec<u8>>, String> {
    if encrypted.starts_with(b"v20") {
        return Ok(None);
    }
    if encrypted.starts_with(b"v10") || encrypted.starts_with(b"v11") {
        if encrypted.len() < 3 + 12 + 16 {
            return Err("encrypted password is too short".into());
        }
        let nonce = &encrypted[3..15];
        let tag_at = encrypted.len() - 16;
        return decrypt_aes_gcm(key, nonce, &encrypted[15..tag_at], &encrypted[tag_at..]).map(Some);
    }
    dpapi_unprotect(encrypted).map(Some)
}

fn secret_string(mut plaintext: Vec<u8>) -> Result<String, String> {
    let decoded = std::str::from_utf8(&plaintext).map(str::to_string).map_err(|_| "password is not valid UTF-8".to_string());
    plaintext.fill(0);
    decoded
}

fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: ciphertext.len() as u32, pbData: ciphertext.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            .map_err(|error| format!("DPAPI decrypt failed: {error}"))?;
        let plaintext = if output.cbData == 0 || output.pbData.is_null() {
            Vec::new()
        } else {
            let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize).fill(0);
            bytes
        };
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Ok(plaintext)
    }
}

#[cfg(test)]
fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: plaintext.len() as u32, pbData: plaintext.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            .map_err(|error| format!("DPAPI encrypt failed: {error}"))?;
        let cipher = if output.cbData == 0 || output.pbData.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec()
        };
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Ok(cipher)
    }
}

struct AesAlgorithm(BCRYPT_ALG_HANDLE);

impl Drop for AesAlgorithm {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}

struct AesKey(BCRYPT_KEY_HANDLE);

impl Drop for AesKey {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptDestroyKey(self.0);
        }
    }
}

fn with_aes_key<T>(key: &[u8], operation: impl FnOnce(BCRYPT_KEY_HANDLE) -> Result<T, String>) -> Result<T, String> {
    if key.len() != 32 {
        return Err("AES key must be 256 bits".into());
    }
    unsafe {
        let mut algorithm = BCRYPT_ALG_HANDLE::default();
        if BCryptOpenAlgorithmProvider(&mut algorithm, BCRYPT_AES_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).is_err() {
            return Err("could not open AES provider".into());
        }
        let _algorithm = AesAlgorithm(algorithm);
        let mode: Vec<u16> = "ChainingModeGCM".encode_utf16().chain(std::iter::once(0)).collect();
        let mode_bytes = std::slice::from_raw_parts(mode.as_ptr() as *const u8, mode.len() * std::mem::size_of::<u16>());
        if BCryptSetProperty(algorithm.into(), BCRYPT_CHAINING_MODE, mode_bytes, 0).is_err() {
            return Err("could not set AES-GCM mode".into());
        }
        let mut handle = BCRYPT_KEY_HANDLE::default();
        if BCryptGenerateSymmetricKey(algorithm, &mut handle, None, key, 0).is_err() {
            return Err("could not create AES key".into());
        }
        let _key = AesKey(handle);
        operation(handle)
    }
}

fn decrypt_aes_gcm(key: &[u8], nonce: &[u8], ciphertext: &[u8], tag: &[u8]) -> Result<Vec<u8>, String> {
    if nonce.len() != 12 || tag.len() != 16 || ciphertext.len() > u32::MAX as usize {
        return Err("AES-GCM input has an invalid length".into());
    }
    with_aes_key(key, |handle| unsafe {
        let mut nonce = nonce.to_vec();
        let mut tag = tag.to_vec();
        let mut plaintext = vec![0; ciphertext.len()];
        let auth = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce.as_mut_ptr(),
            cbNonce: nonce.len() as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: tag.len() as u32,
            ..Default::default()
        };
        let mut written = 0u32;
        let status = BCryptDecrypt(
            handle,
            Some(ciphertext),
            Some(&auth as *const _ as *const core::ffi::c_void),
            None,
            Some(&mut plaintext),
            &mut written,
            BCRYPT_FLAGS(0),
        );
        nonce.fill(0);
        tag.fill(0);
        if status.is_err() {
            plaintext.fill(0);
            return Err("AES-GCM password decryption failed".into());
        }
        plaintext.truncate(written as usize);
        Ok(plaintext)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    const DAY_MS: i64 = 24 * 60 * 60 * 1000;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "mirage-import-{}-{}-{}",
                std::process::id(),
                crate::state::now_ms(),
                name
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn encrypt_aes_gcm(key: &[u8], nonce: &[u8], plaintext: &[u8]) -> (Vec<u8>, Vec<u8>) {
        with_aes_key(key, |handle| unsafe {
            let mut nonce = nonce.to_vec();
            let mut tag = vec![0; 16];
            let mut ciphertext = vec![0; plaintext.len()];
            let auth = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
                cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
                dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
                pbNonce: nonce.as_mut_ptr(),
                cbNonce: nonce.len() as u32,
                pbTag: tag.as_mut_ptr(),
                cbTag: tag.len() as u32,
                ..Default::default()
            };
            let mut written = 0u32;
            let status = BCryptEncrypt(
                handle,
                Some(plaintext),
                Some(&auth as *const _ as *const core::ffi::c_void),
                None,
                Some(&mut ciphertext),
                &mut written,
                BCRYPT_FLAGS(0),
            );
            nonce.fill(0);
            if status.is_err() {
                return Err("AES-GCM test encryption failed".into());
            }
            ciphertext.truncate(written as usize);
            Ok((ciphertext, tag))
        })
        .unwrap()
    }

    fn encrypted_v10(key: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let nonce = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let (ciphertext, tag) = encrypt_aes_gcm(key, &nonce, plaintext);
        [b"v10".as_slice(), &nonce, &ciphertext, &tag].concat()
    }

    fn write_local_state(root: &Path, key: &[u8]) {
        let mut protected = b"DPAPI".to_vec();
        protected.extend(dpapi_protect(key).unwrap());
        let value = serde_json::json!({ "os_crypt": { "encrypted_key": STANDARD.encode(protected) } });
        fs::write(root.join("Local State"), serde_json::to_vec(&value).unwrap()).unwrap();
    }

    #[test]
    fn chrome_time_conversion_uses_the_1601_epoch() {
        let unix_ms = 1_700_000_000_123;
        assert_eq!(chrome_time_to_unix_ms(unix_ms_to_chrome_time(unix_ms)), unix_ms);
    }

    #[test]
    fn local_state_profiles_and_default_fallback() {
        let dir = TestDir::new("profiles");
        fs::create_dir_all(dir.path().join("Default")).unwrap();
        fs::create_dir_all(dir.path().join("Profile 1")).unwrap();
        fs::write(dir.path().join("Default\\History"), []).unwrap();
        fs::write(dir.path().join("Local State"), br#"{"profile":{"info_cache":{"Profile 1":{"name":"Work"}}}}"#).unwrap();
        let root = Root { id: "edge", browser: "Microsoft Edge", dir: dir.path().to_path_buf() };
        let sources = sources_in_root(&root);
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].id, "edge:Profile 1");
        assert_eq!(sources[0].profile_name, "Work");

        fs::write(dir.path().join("Local State"), br#"{"profile":{}}"#).unwrap();
        let sources = sources_in_root(&root);
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].id, "edge:Default");
        assert_eq!(sources[0].profile_name, "Default");
    }

    #[test]
    fn bookmark_bar_flattens_folders_skips_non_http_and_caps_at_fifty() {
        let mut children = vec![
            serde_json::json!({"type":"url","name":"One","url":"https://one.example"}),
            serde_json::json!({"type":"url","name":"Internal","url":"chrome://settings"}),
            serde_json::json!({"type":"folder","name":"Nested","children":[
                {"type":"url","name":"Two","url":"http://two.example/path"}
            ]}),
        ];
        for index in 0..55 {
            children.push(serde_json::json!({"type":"url","name":format!("Page {index}"),"url":format!("https://page{index}.example/")}));
        }
        let value = serde_json::json!({"roots":{"bookmark_bar":{"type":"folder","children":children}}});
        let mut items = Vec::new();
        flatten_bookmarks(&value["roots"]["bookmark_bar"], &mut items);
        assert_eq!(items.len(), 50);
        assert_eq!(items[0], ("https://one.example/".into(), "One".into()));
        assert_eq!(items[1], ("http://two.example/path".into(), "Two".into()));
    }

    #[test]
    fn aes_gcm_round_trip_matches_v10_payload_decryption() {
        let key = [42; 32];
        let encrypted = encrypted_v10(&key, b"test-password");
        assert_eq!(decrypt_password_value(&encrypted, &key).unwrap().unwrap(), b"test-password");
    }

    #[test]
    fn dpapi_wrapped_key_round_trip() {
        let dir = TestDir::new("key");
        let key = [17; 32];
        write_local_state(dir.path(), &key);
        assert_eq!(chrome_key(&dir.path().join("Local State")).unwrap(), key);
    }

    #[test]
    fn history_import_reader_filters_old_and_unrecordable_urls() {
        let dir = TestDir::new("history");
        let history_path = dir.path().join("History");
        let conn = Connection::open(&history_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, typed_count INTEGER, last_visit_time INTEGER);
             CREATE TABLE visits (id INTEGER PRIMARY KEY, url INTEGER, visit_time INTEGER);",
        )
        .unwrap();
        let now = 1_700_000_000_000i64;
        let recent = unix_ms_to_chrome_time(now - 1_000);
        let older_visit = unix_ms_to_chrome_time(now - 2_000);
        conn.execute(
            "INSERT INTO urls VALUES (1, 'https://example.test/page', 'Example', 9, 2, ?1)",
            [recent],
        )
        .unwrap();
        conn.execute("INSERT INTO visits(url, visit_time) VALUES (1, ?1), (1, ?2)", params![recent, older_visit]).unwrap();
        conn.execute(
            "INSERT INTO urls VALUES (2, 'https://old.test/', 'Old', 1, 0, ?1)",
            [unix_ms_to_chrome_time(now - 100 * DAY_MS)],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO urls VALUES (3, 'chrome://settings/', 'Settings', 1, 0, ?1)",
            [recent],
        )
        .unwrap();
        drop(conn);

        let imported = read_history(dir.path(), now).unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].url, "https://example.test/page");
        assert_eq!(imported[0].title, "Example");
        assert_eq!((imported[0].visit_count, imported[0].typed_count), (9, 2));
        assert_eq!(imported[0].last_visit_ms, now - 1_000);
        assert_eq!(imported[0].visits, vec![now - 1_000, now - 2_000]);
    }

    #[test]
    fn password_import_reader_decrypts_v10_and_legacy_and_counts_v20() {
        let dir = TestDir::new("passwords");
        let key = [31; 32];
        write_local_state(dir.path(), &key);
        let db_dir = dir.path().join("Default");
        fs::create_dir_all(&db_dir).unwrap();
        let conn = Connection::open(db_dir.join("Login Data")).unwrap();
        conn.execute_batch(
            "CREATE TABLE logins (origin_url TEXT, username_value TEXT, password_value BLOB, blacklisted_by_user INTEGER);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO logins VALUES (?1, ?2, ?3, 0)",
            params!["https://example.test/login", "alice", encrypted_v10(&key, b"v10-password")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO logins VALUES (?1, ?2, ?3, 0)",
            params!["https://legacy.test/", "bob", dpapi_protect(b"legacy-password").unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO logins VALUES (?1, ?2, ?3, 0)",
            params!["https://app-bound.test/", "carol", b"v20not-decryptable".as_slice()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO logins VALUES (?1, ?2, ?3, 0)",
            params!["https://empty.test/", "empty", Vec::<u8>::new()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO logins VALUES (?1, ?2, ?3, 0)",
            params!["chrome://settings/", "internal", dpapi_protect(b"never-import").unwrap()],
        )
        .unwrap();
        drop(conn);

        let (passwords, skipped) = read_passwords(&db_dir, &dir.path().join("Local State")).unwrap();
        assert_eq!(skipped, 1);
        assert_eq!(
            passwords,
            vec![
                ("https://example.test/login".into(), "alice".into(), "v10-password".into()),
                ("https://legacy.test/".into(), "bob".into(), "legacy-password".into())
            ]
        );
    }
}
