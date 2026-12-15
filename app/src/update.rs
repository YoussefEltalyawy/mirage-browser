use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/YoussefEltalyawy/mirage-browser/releases/latest";
const RELEASES_MAX_BYTES: usize = 1024 * 1024;
const ARCHIVE_MAX_BYTES: usize = 300 * 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 1024 * 1024 * 1024;
const HTTP_TIMEOUT_MS: u32 = 20_000;
const EMBEDDED_UPDATE_KEY: &str = include_str!("update_key.txt");

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedState {
    #[serde(default)]
    pub staged: Option<String>,
    #[serde(default)]
    pub dir: Option<PathBuf>,
    #[serde(default)]
    pub checked_at: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AvailableUpdate {
    pub manifest: Manifest,
    pub archive_url: String,
}

#[derive(Clone, Debug)]
pub struct RuntimeState {
    pub persisted: PersistedState,
    pub checking: bool,
    pub downloading: bool,
    pub available: Option<AvailableUpdate>,
    pub progress: Option<(u64, Option<u64>)>,
    pub installed: bool,
    pub configured: bool,
    pub cleanup_scheduled: bool,
}

impl RuntimeState {
    pub fn load() -> Self {
        let persisted = load_state();
        Self {
            persisted,
            checking: false,
            downloading: false,
            available: None,
            progress: None,
            installed: is_installed(),
            configured: key_is_configured(),
            cleanup_scheduled: false,
        }
    }

    pub fn has_ready_update(&self) -> bool {
        let (Some(version), Some(dir)) = (
            self.persisted.staged.as_deref(),
            self.persisted.dir.as_deref(),
        ) else {
            return false;
        };
        crate::ext::update::version_newer(version, env!("CARGO_PKG_VERSION"))
            && installed_dir().is_some_and(|install| staged_update_matches(&install, dir, version))
    }

    pub fn staged_version(&self) -> Option<&str> {
        self.has_ready_update()
            .then(|| self.persisted.staged.as_deref())
            .flatten()
    }

    pub fn status(&self) -> &'static str {
        if !self.configured {
            "unconfigured"
        } else if !self.installed {
            "notInstalled"
        } else if self.checking {
            "checking"
        } else if self.downloading {
            "downloading"
        } else if self.has_ready_update() {
            "ready"
        } else if self.persisted.staged.as_deref().is_some_and(|version| {
            crate::ext::update::version_newer(version, env!("CARGO_PKG_VERSION"))
        }) || (self.persisted.staged.is_none() && self.persisted.dir.is_some())
        {
            "error"
        } else if self.persisted.error.is_some() {
            "error"
        } else if self.available.is_some() {
            "available"
        } else if self.persisted.checked_at.is_some() {
            "upToDate"
        } else {
            "idle"
        }
    }
}

#[derive(Debug, Deserialize)]
struct Release {
    draft: bool,
    prerelease: bool,
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub version: String,
    pub asset: String,
    pub size: u64,
    pub sha256: String,
    pub notes: String,
    pub published: String,
}

struct UpdateConfig {
    latest_url: String,
    public_key: Vec<u8>,
}

pub fn installed_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|local| PathBuf::from(local).join("Programs").join("Mirage"))
}

pub fn is_installed() -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return false;
    };
    let Ok(current) = std::env::current_exe() else {
        return false;
    };
    installed_path_matches(&current, &local)
}

fn installed_path_matches(current_exe: &Path, local_app_data: &Path) -> bool {
    let expected = local_app_data
        .join("Programs")
        .join("Mirage")
        .join("Mirage.exe");
    same_canonical_path(current_exe, &expected)
}

pub fn staged_update_matches(install_dir: &Path, staged_dir: &Path, version: &str) -> bool {
    valid_version(version)
        && same_canonical_path(staged_dir, &install_dir.join("update").join(version))
        && staged_dir.join("Mirage.exe").is_file()
        && staged_dir.join("agent").is_dir()
}

fn same_canonical_path(left: &Path, right: &Path) -> bool {
    let (Ok(left), Ok(right)) = (fs::canonicalize(left), fs::canonicalize(right)) else {
        return false;
    };
    path_key(&left) == path_key(&right)
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn key_is_configured() -> bool {
    let key = if cfg!(debug_assertions) {
        std::env::var("MIRAGE_APP_UPDATE_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty())
            .unwrap_or_else(|| EMBEDDED_UPDATE_KEY.to_string())
    } else {
        EMBEDDED_UPDATE_KEY.to_string()
    };
    !key.trim().is_empty() && key.trim() != "UNSET"
}

fn update_config() -> Result<UpdateConfig, String> {
    let latest_url = if cfg!(debug_assertions) {
        std::env::var("MIRAGE_APP_UPDATE_URL")
            .ok()
            .filter(|url| !url.trim().is_empty())
            .unwrap_or_else(|| LATEST_RELEASE_URL.to_string())
    } else {
        LATEST_RELEASE_URL.to_string()
    };
    let key = if cfg!(debug_assertions) {
        std::env::var("MIRAGE_APP_UPDATE_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty())
            .unwrap_or_else(|| EMBEDDED_UPDATE_KEY.to_string())
    } else {
        EMBEDDED_UPDATE_KEY.to_string()
    };
    if key.trim().is_empty() || key.trim() == "UNSET" {
        return Err("Updates aren't configured for this build.".into());
    }
    let public_key = base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .map_err(|_| "The app-update public key is invalid.".to_string())?;
    if public_key.is_empty() {
        return Err("The app-update public key is invalid.".into());
    }
    Ok(UpdateConfig {
        latest_url,
        public_key,
    })
}

pub fn load_state() -> PersistedState {
    fs::read(state_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn state_path() -> PathBuf {
    crate::session::data_dir().join("app-update.json")
}

pub(crate) fn save_state(state: &PersistedState) -> Result<(), String> {
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|e| format!("serialize update state: {e}"))?;
    crate::session::write_atomic(&state_path(), &bytes)
        .map_err(|e| format!("save update state: {e}"))
}

pub fn record_error(error: &str) {
    let mut state = load_state();
    state.checked_at = Some(unix_time_ms());
    state.error = Some(error.to_string());
    if let Err(save_error) = save_state(&state) {
        eprintln!("[mirage] failed to record update error: {save_error}");
    }
}

fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn check_latest() -> Result<Option<AvailableUpdate>, String> {
    if !is_installed() {
        return Err("Updates apply to installed builds only.".into());
    }
    let config = update_config()?;
    let response = crate::net::get_with_headers(
        &config.latest_url,
        RELEASES_MAX_BYTES,
        HTTP_TIMEOUT_MS,
        &[("Accept", "application/vnd.github+json")],
    )?;
    let release: Release = serde_json::from_slice(&response)
        .map_err(|e| format!("Invalid GitHub release response: {e}"))?;
    if release.draft || release.prerelease {
        return Ok(None);
    }

    let manifest_url = asset_url(&release.assets, "mirage-update.json")?;
    let signature_url = asset_url(&release.assets, "mirage-update.json.sig")?;
    let manifest_bytes = crate::net::get(&manifest_url, RELEASES_MAX_BYTES, HTTP_TIMEOUT_MS)?;
    let signature = crate::net::get(&signature_url, 16 * 1024, HTTP_TIMEOUT_MS)?;
    let manifest = parse_signed_manifest(&manifest_bytes, &signature, &config.public_key)?;
    if manifest.asset != format!("Mirage-{}-x64.zip", manifest.version) {
        return Err("The update archive name is invalid.".into());
    }
    if !crate::ext::update::version_newer(&manifest.version, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let archive_url = asset_url(&release.assets, &manifest.asset)?;
    Ok(Some(AvailableUpdate {
        manifest,
        archive_url,
    }))
}

pub fn download_and_stage(
    available: &AvailableUpdate,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(String, PathBuf), String> {
    if !is_installed() {
        return Err("Updates apply to installed builds only.".into());
    }
    let archive_size = available.manifest.size;
    let archive = crate::net::get_with_progress(
        &available.archive_url,
        ARCHIVE_MAX_BYTES,
        HTTP_TIMEOUT_MS,
        &[],
        &mut |downloaded, total| progress(downloaded, total.or(Some(archive_size))),
    )?;
    verify_archive(&available.manifest, &archive)?;
    let install_dir = installed_dir().ok_or("The installed directory is unavailable.")?;
    let staged_dir = stage_archive(&archive, &install_dir, &available.manifest.version)?;
    Ok((available.manifest.version.clone(), staged_dir))
}

fn asset_url(assets: &[ReleaseAsset], name: &str) -> Result<String, String> {
    assets
        .iter()
        .find(|asset| asset.name == name)
        .map(|asset| asset.browser_download_url.clone())
        .ok_or_else(|| format!("The release is missing {name}."))
}

pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, String> {
    let manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid update manifest: {e}"))?;
    if !valid_version(&manifest.version) {
        return Err("The update version is invalid.".into());
    }
    if manifest.asset.is_empty()
        || Path::new(&manifest.asset)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(manifest.asset.as_str())
    {
        return Err("The update archive name is invalid.".into());
    }
    if manifest.size == 0 || manifest.size > ARCHIVE_MAX_BYTES as u64 {
        return Err("The update archive size is invalid.".into());
    }
    if manifest.sha256.len() != 64 || !manifest.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("The update archive SHA-256 is invalid.".into());
    }
    if !valid_rfc3339(&manifest.published) {
        return Err("The update publication time is invalid.".into());
    }
    Ok(manifest)
}

fn parse_signed_manifest(
    bytes: &[u8],
    signature: &[u8],
    public_key: &[u8],
) -> Result<Manifest, String> {
    if !crate::ext::crx::verify_rsa_sha256(public_key, bytes, signature) {
        return Err("Update signature is invalid.".into());
    }
    parse_manifest(bytes)
}

fn valid_rfc3339(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 20
        && bytes.get(4) == Some(&b'-')
        && bytes.get(7) == Some(&b'-')
        && bytes.get(10) == Some(&b'T')
        && bytes.get(13) == Some(&b':')
        && bytes.get(16) == Some(&b':')
        && (value.ends_with('Z') || bytes[19..].contains(&b'+') || bytes[19..].contains(&b'-'))
}

fn valid_version(version: &str) -> bool {
    let parts: Vec<_> = version.split('.').collect();
    let well_formed = !parts.is_empty()
        && parts.len() <= 4
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    well_formed
        && (crate::ext::update::version_newer(version, "0.0.0.0")
            || version == "0.0.0"
            || version == "0.0.0.0")
}

fn verify_archive(manifest: &Manifest, archive: &[u8]) -> Result<(), String> {
    if archive.len() as u64 != manifest.size {
        return Err("The update archive size does not match its manifest.".into());
    }
    let digest = sha256_hex(archive);
    if !digest.eq_ignore_ascii_case(&manifest.sha256) {
        return Err("The update archive SHA-256 does not match its manifest.".into());
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let alphabet = b"0123456789abcdef";
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        output.push(alphabet[(byte >> 4) as usize] as char);
        output.push(alphabet[(byte & 0x0f) as usize] as char);
    }
    output
}

fn stage_archive(archive: &[u8], install_dir: &Path, version: &str) -> Result<PathBuf, String> {
    if !valid_version(version) {
        return Err("The update version is invalid.".into());
    }
    let update_root = install_dir.join("update");
    fs::create_dir_all(&update_root).map_err(|e| format!("create update directory: {e}"))?;
    let final_dir = update_root.join(version);
    let temporary = update_root.join(format!("{version}.tmp-{}", std::process::id()));
    if temporary.exists() {
        fs::remove_dir_all(&temporary)
            .map_err(|e| format!("remove stale staging directory: {e}"))?;
    }
    fs::create_dir_all(&temporary).map_err(|e| format!("create staging directory: {e}"))?;
    if let Err(error) = extract_archive(archive, &temporary) {
        let _ = fs::remove_dir_all(&temporary);
        return Err(error);
    }
    if !temporary.join("Mirage.exe").is_file() || !temporary.join("agent").is_dir() {
        let _ = fs::remove_dir_all(&temporary);
        return Err("The update archive is missing Mirage.exe or agent/.".into());
    }
    if final_dir.exists() {
        fs::remove_dir_all(&final_dir)
            .map_err(|e| format!("replace existing staged update: {e}"))?;
    }
    fs::rename(&temporary, &final_dir).map_err(|e| format!("stage update: {e}"))?;
    Ok(final_dir)
}

fn extract_archive(archive: &[u8], destination: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(archive))
        .map_err(|e| format!("Invalid update archive: {e}"))?;
    let mut expanded = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| format!("Read update archive: {e}"))?;
        let relative = entry
            .enclosed_name()
            .ok_or_else(|| "The update archive contains an unsafe path.".to_string())?
            .to_path_buf();
        if relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err("The update archive contains an unsafe path.".into());
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err("The update archive contains a symbolic link.".into());
        }
        let target = destination.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| format!("create staged directory: {e}"))?;
            continue;
        }
        let parent = target
            .parent()
            .ok_or("The update archive contains an invalid path.")?;
        fs::create_dir_all(parent).map_err(|e| format!("create staged directory: {e}"))?;
        let mut file = File::create(&target).map_err(|e| format!("create staged file: {e}"))?;
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let read = entry
                .read(&mut buffer)
                .map_err(|e| format!("extract update file: {e}"))?;
            if read == 0 {
                break;
            }
            expanded = expanded.saturating_add(read as u64);
            if expanded > MAX_UNPACKED_BYTES {
                return Err("The unpacked update exceeds the size limit.".into());
            }
            file.write_all(&buffer[..read])
                .map_err(|e| format!("write staged file: {e}"))?;
        }
        file.sync_all()
            .map_err(|e| format!("sync staged file: {e}"))?;
    }
    Ok(())
}

pub fn apply_from_staged(install_dir: &Path, wait_pid: u32) -> Result<(), String> {
    let expected = installed_dir().ok_or("The installed directory is unavailable.")?;
    if !same_canonical_path(install_dir, &expected) {
        return Err("The update install directory is invalid.".into());
    }
    let staged_exe =
        std::env::current_exe().map_err(|e| format!("locate staged executable: {e}"))?;
    let staged_dir = staged_exe
        .parent()
        .ok_or("The staged executable has no directory.")?;
    let update_root = expected.join("update");
    if !path_is_child(staged_dir, &update_root) {
        return Err("The staged executable is outside the update directory.".into());
    }
    wait_for_process(wait_pid)?;
    apply_files(&expected, staged_dir)?;
    Ok(())
}

fn path_is_child(path: &Path, parent: &Path) -> bool {
    let (Ok(path), Ok(parent)) = (fs::canonicalize(path), fs::canonicalize(parent)) else {
        return false;
    };
    path_key(&path)
        .strip_prefix(&path_key(&parent))
        .is_some_and(|suffix| suffix.starts_with('\\'))
}

fn wait_for_process(pid: u32) -> Result<(), String> {
    if pid == 0 || pid == std::process::id() {
        return Err("The update wait process id is invalid.".into());
    }
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    unsafe {
        let process = match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(process) => process,
            Err(_error) if GetLastError() == ERROR_INVALID_PARAMETER => return Ok(()),
            Err(error) => return Err(format!("open Mirage process {pid}: {error}")),
        };
        let result = WaitForSingleObject(process, 30_000);
        let _ = CloseHandle(process);
        if result == WAIT_OBJECT_0 {
            Ok(())
        } else if result == WAIT_TIMEOUT {
            Err("Timed out waiting for Mirage to exit before applying the update.".into())
        } else {
            Err("Failed while waiting for Mirage to exit.".into())
        }
    }
}

fn apply_files(install_dir: &Path, staged_dir: &Path) -> Result<(), String> {
    let installed_exe = install_dir.join("Mirage.exe");
    let staged_exe = staged_dir.join("Mirage.exe");
    let installed_agent = install_dir.join("agent");
    let staged_agent = staged_dir.join("agent");
    let old_exe = install_dir.join("Mirage.old.exe");
    let old_agent = install_dir.join("agent.old");
    if !staged_exe.is_file() || !staged_agent.is_dir() {
        return Err("The staged update is missing Mirage.exe or agent/.".into());
    }
    if old_exe.exists() || old_agent.exists() {
        return Err("A previous update backup still exists.".into());
    }
    fs::rename(&installed_exe, &old_exe)
        .map_err(|e| format!("back up installed executable: {e}"))?;
    let agent_backed_up = if installed_agent.exists() {
        if let Err(error) = fs::rename(&installed_agent, &old_agent) {
            let _ = fs::rename(&old_exe, &installed_exe);
            return Err(format!("back up installed agent files: {error}"));
        }
        true
    } else {
        false
    };

    let install_result = (|| {
        fs::copy(&staged_exe, &installed_exe)
            .map_err(|e| format!("install updated executable: {e}"))?;
        copy_directory(&staged_agent, &installed_agent)?;
        Command::new(&installed_exe)
            .current_dir(install_dir)
            .spawn()
            .map_err(|e| format!("start updated Mirage: {e}"))?;
        Ok(())
    })();
    if let Err(error) = install_result {
        let rollback = rollback_files(
            &installed_exe,
            &old_exe,
            &installed_agent,
            &old_agent,
            agent_backed_up,
        );
        return match rollback {
            Ok(()) => Err(error),
            Err(rollback_error) => Err(format!("{error}; rollback failed: {rollback_error}")),
        };
    }
    Ok(())
}

fn copy_directory(source: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|e| format!("create agent directory: {e}"))?;
    for entry in fs::read_dir(source).map_err(|e| format!("read staged agent directory: {e}"))? {
        let entry = entry.map_err(|e| format!("read staged agent entry: {e}"))?;
        let source = entry.path();
        let target = destination.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|e| format!("inspect staged agent entry: {e}"))?;
        if file_type.is_symlink() {
            return Err("The staged agent contains a symbolic link.".into());
        } else if file_type.is_dir() {
            copy_directory(&source, &target)?;
        } else if file_type.is_file() {
            fs::copy(&source, &target).map_err(|e| format!("copy staged agent file: {e}"))?;
        } else {
            return Err("The staged agent contains an unsupported file.".into());
        }
    }
    Ok(())
}

fn rollback_files(
    installed_exe: &Path,
    old_exe: &Path,
    installed_agent: &Path,
    old_agent: &Path,
    agent_backed_up: bool,
) -> Result<(), String> {
    if installed_exe.exists() {
        fs::remove_file(installed_exe).map_err(|e| format!("remove failed executable: {e}"))?;
    }
    fs::rename(old_exe, installed_exe).map_err(|e| format!("restore previous executable: {e}"))?;
    if installed_agent.exists() {
        fs::remove_dir_all(installed_agent)
            .map_err(|e| format!("remove partial agent files: {e}"))?;
    }
    if agent_backed_up {
        fs::rename(old_agent, installed_agent)
            .map_err(|e| format!("restore previous agent files: {e}"))?;
    }
    Ok(())
}

pub fn complete_after_stable_startup() -> Result<bool, String> {
    let mut state = load_state();
    if state.staged.as_deref() != Some(env!("CARGO_PKG_VERSION")) {
        return Ok(false);
    }
    let install_dir = installed_dir().ok_or("The installed directory is unavailable.")?;
    let old_exe = install_dir.join("Mirage.old.exe");
    if old_exe.exists() {
        fs::remove_file(&old_exe).map_err(|e| format!("remove previous executable: {e}"))?;
    }
    let old_agent = install_dir.join("agent.old");
    if old_agent.exists() {
        fs::remove_dir_all(&old_agent).map_err(|e| format!("remove previous agent files: {e}"))?;
    }
    let update_dir = install_dir.join("update");
    if update_dir.exists() {
        fs::remove_dir_all(&update_dir).map_err(|e| format!("remove staged update files: {e}"))?;
    }
    state.staged = None;
    state.dir = None;
    state.error = None;
    save_state(&state)?;
    update_display_version(&install_dir, env!("CARGO_PKG_VERSION"));
    Ok(true)
}

fn update_display_version(install_dir: &Path, version: &str) {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY_CURRENT_USER, KEY_READ,
        KEY_SET_VALUE, REG_SZ,
    };
    unsafe {
        let subkey =
            HSTRING::from("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Mirage");
        let mut key = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &subkey,
            None,
            KEY_READ | KEY_SET_VALUE,
            &mut key,
        )
        .0 != 0
        {
            return;
        }
        let install_name = HSTRING::from("InstallLocation");
        let mut value_type = Default::default();
        let mut size = 0u32;
        if RegQueryValueExW(
            key,
            &install_name,
            None,
            Some(&mut value_type),
            None,
            Some(&mut size),
        )
        .0 == 0
            && value_type == REG_SZ
            && size > 0
        {
            let mut bytes = vec![0u8; size as usize];
            if RegQueryValueExW(
                key,
                &install_name,
                None,
                Some(&mut value_type),
                Some(bytes.as_mut_ptr()),
                Some(&mut size),
            )
            .0 == 0
            {
                let units = bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .take_while(|unit| *unit != 0)
                    .collect::<Vec<_>>();
                let registered = PathBuf::from(String::from_utf16_lossy(&units));
                if same_canonical_path(&registered, install_dir) {
                    let version_name = HSTRING::from("DisplayVersion");
                    let value = format!("{version}\0").encode_utf16().collect::<Vec<_>>();
                    let data = std::slice::from_raw_parts(
                        value.as_ptr().cast::<u8>(),
                        value.len() * std::mem::size_of::<u16>(),
                    );
                    let _ = RegSetValueExW(key, &version_name, None, REG_SZ, Some(data));
                }
            }
        }
        let _ = RegCloseKey(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_PUBLIC_KEY: &str =
        include_str!("../tests/fixtures/TEST_ONLY_app-update-public-key.b64");
    const TEST_SIGNATURE: &str =
        include_str!("../tests/fixtures/TEST_ONLY_app-update-manifest.sig.b64");
    const TEST_MANIFEST: &[u8] =
        include_bytes!("../tests/fixtures/TEST_ONLY_app-update-manifest.json");

    #[test]
    fn parses_valid_manifest_and_rejects_garbage() {
        let manifest = parse_manifest(TEST_MANIFEST).unwrap();
        assert_eq!(manifest.version, "1.2.3");
        assert!(parse_manifest(b"not json").is_err());
    }

    #[test]
    fn accepts_test_signature_and_rejects_a_tampered_signature() {
        let key = base64::engine::general_purpose::STANDARD
            .decode(TEST_PUBLIC_KEY.trim())
            .unwrap();
        let mut signature = base64::engine::general_purpose::STANDARD
            .decode(TEST_SIGNATURE.trim())
            .unwrap();
        assert_eq!(
            parse_signed_manifest(TEST_MANIFEST, &signature, &key)
                .unwrap()
                .version,
            "1.2.3"
        );
        signature[0] ^= 1;
        assert!(parse_signed_manifest(TEST_MANIFEST, &signature, &key).is_err());
    }

    #[test]
    fn delegates_version_comparison_to_extension_update_logic() {
        assert!(crate::ext::update::version_newer("1.2.0", "1.1.9"));
        assert!(!crate::ext::update::version_newer("1.1.9", "1.2.0"));
    }

    #[test]
    fn verifies_archive_size_and_sha256() {
        let archive = b"test";
        let manifest = Manifest {
            version: "1.2.3".into(),
            asset: "Mirage-1.2.3-x64.zip".into(),
            size: archive.len() as u64,
            sha256: sha256_hex(archive),
            notes: String::new(),
            published: "2026-01-01T00:00:00Z".into(),
        };
        assert!(verify_archive(&manifest, archive).is_ok());
        assert!(verify_archive(&manifest, b"else").is_err());
    }

    #[test]
    fn reports_unconfigured_updates_before_install_location_status() {
        let state = RuntimeState {
            persisted: PersistedState::default(),
            checking: false,
            downloading: false,
            available: None,
            progress: None,
            installed: false,
            configured: false,
            cleanup_scheduled: false,
        };
        assert_eq!(state.status(), "unconfigured");
    }

    #[test]
    fn ignores_staged_version_matching_or_older_than_current() {
        let state = RuntimeState {
            persisted: PersistedState {
                staged: Some(env!("CARGO_PKG_VERSION").to_string()),
                dir: Some(PathBuf::from("C:\\nonexistent\\update")),
                checked_at: Some(1234),
                error: None,
            },
            checking: false,
            downloading: false,
            available: None,
            progress: None,
            installed: true,
            configured: true,
            cleanup_scheduled: false,
        };
        assert_eq!(state.status(), "upToDate");
        assert_eq!(state.staged_version(), None);
        assert!(!state.has_ready_update());
    }

    #[test]
    fn reports_available_and_downloading_states() {
        let manifest = Manifest {
            version: "99.0.0".into(),
            asset: "Mirage-99.0.0-x64.zip".into(),
            size: 40_000_000,
            sha256: "0".repeat(64),
            notes: String::new(),
            published: "2026-01-01T00:00:00Z".into(),
        };
        let mut state = RuntimeState {
            persisted: PersistedState {
                checked_at: Some(1234),
                ..PersistedState::default()
            },
            checking: false,
            downloading: false,
            available: Some(AvailableUpdate {
                manifest,
                archive_url: "https://example.invalid/Mirage-99.0.0-x64.zip".into(),
            }),
            progress: None,
            installed: true,
            configured: true,
            cleanup_scheduled: false,
        };
        assert_eq!(state.status(), "available");
        state.downloading = true;
        assert_eq!(state.status(), "downloading");
    }

    #[test]
    fn rejects_zip_slip_paths() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"unsafe").unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        let dir = std::env::temp_dir().join(format!("mirage-update-zip-slip-{}", unix_time_ms()));
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        assert!(extract_archive(&bytes, &root).is_err());
        assert!(!dir.join("escape.txt").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn detects_only_the_canonical_installed_executable_path() {
        let dir = std::env::temp_dir().join(format!("mirage-update-install-{}", unix_time_ms()));
        let local = dir.join("local");
        let install = local.join("Programs").join("Mirage");
        fs::create_dir_all(&install).unwrap();
        let exe = install.join("Mirage.exe");
        File::create(&exe).unwrap();
        assert!(installed_path_matches(&exe, &local));
        assert!(installed_path_matches(&install.join("mirage.exe"), &local));
        let other = dir.join("other.exe");
        File::create(&other).unwrap();
        assert!(!installed_path_matches(&other, &local));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_invalid_versions_and_paths() {
        assert!(valid_version("99.0.0"));
        assert!(!valid_version("../99.0.0"));
        assert!(!valid_version("1..2"));
        assert!(parse_manifest(
            br#"{"version":"1.2.3","asset":"../Mirage.zip","size":1,"sha256":"0000000000000000000000000000000000000000000000000000000000000000","notes":"","published":"2026-01-01T00:00:00Z"}"#
        )
        .is_err());
    }
}
