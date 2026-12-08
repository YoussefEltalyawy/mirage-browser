use serde::Serialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

const SKILL_NAME: &str = "mirage-browser";
const SKILLS_SUBDIR: &str = "skills";
const MANAGED_MARKER: &str = ".mirage-managed";
const NODE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatus {
    pub cli: Check,
    pub on_path: Check,
    pub runtime: Check,
    pub skills: Vec<SkillTarget>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SkillTarget {
    pub app: String,
    pub dir: String,
    pub state: SkillState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SkillState {
    Installed,
    Outdated,
    Missing,
    UserOwned,
    AppAbsent,
}

pub fn check(exe_dir: &Path, home: &Path) -> SetupStatus {
    let agent_dir = resolve_agent_dir(exe_dir);
    let cli = agent_dir
        .as_ref()
        .map(|dir| dir.join("mirage-browser.exe").is_file())
        .unwrap_or(false);
    let cli_check = Check {
        ok: cli,
        detail: agent_dir
            .as_ref()
            .map(|dir| dir.display().to_string())
            .unwrap_or_else(|| "Agent directory not found".into()),
    };

    let (path_value, path_error) = match read_user_path() {
        Ok(value) => (value, None),
        Err(error) => (String::new(), Some(error)),
    };
    let on_path_ok = agent_dir
        .as_ref()
        .is_some_and(|dir| path_contains(&path_value, &dir.display().to_string()));
    let on_path = Check {
        ok: on_path_ok,
        detail: path_error.unwrap_or_else(|| {
            if on_path_ok {
                "Agent directory is in the user PATH".into()
            } else {
                "Agent directory is not in the user PATH".into()
            }
        }),
    };

    let runtime = match agent_dir.as_ref() {
        Some(dir) => check_runtime(&dir.join("runtime").join("node.exe")),
        None => Check {
            ok: false,
            detail: "Agent directory not found".into(),
        },
    };

    let bundled = agent_dir
        .as_ref()
        .map(|dir| dir.join("skill").join(SKILL_NAME));
    let bundled_text = bundled
        .as_ref()
        .and_then(|dir| fs::read_to_string(dir.join("SKILL.md")).ok());
    let mut skills = vec![skill_target(
        "Codex, Cursor, Gemini CLI, Copilot",
        &home.join(".agents").join(SKILLS_SUBDIR),
        bundled_text.as_deref(),
        true,
    )];
    let claude_root = home.join(".claude");
    skills.push(skill_target(
        "Claude Code",
        &claude_root.join(SKILLS_SUBDIR),
        bundled_text.as_deref(),
        claude_root.is_dir(),
    ));

    SetupStatus {
        cli: cli_check,
        on_path,
        runtime,
        skills,
    }
}

fn skill_target(app: &str, root: &Path, bundled: Option<&str>, app_present: bool) -> SkillTarget {
    let skill_dir = root.join(SKILL_NAME);
    let existing = fs::read_to_string(skill_dir.join("SKILL.md")).ok();
    let managed = skill_dir.join(MANAGED_MARKER).is_file();
    let state = bundled
        .map(|bundled| skill_state(bundled, existing.as_deref(), managed, app_present))
        .unwrap_or_else(|| {
            if !app_present {
                SkillState::AppAbsent
            } else if existing.is_some() && !managed {
                SkillState::UserOwned
            } else if existing.is_some() {
                SkillState::Outdated
            } else {
                SkillState::Missing
            }
        });
    SkillTarget {
        app: app.to_owned(),
        dir: skill_dir.display().to_string(),
        state,
    }
}

pub fn resolve_agent_dir(exe_dir: &Path) -> Option<PathBuf> {
    exe_dir
        .ancestors()
        .take(3)
        .map(|parent| parent.join("agent"))
        .find(|candidate| candidate.is_dir())
}

pub fn skill_state(
    bundled: &str,
    existing: Option<&str>,
    managed: bool,
    app_present: bool,
) -> SkillState {
    if !app_present {
        return SkillState::AppAbsent;
    }
    let Some(existing) = existing else {
        return SkillState::Missing;
    };
    if !managed {
        return SkillState::UserOwned;
    }
    if normalize_lines(bundled) == normalize_lines(existing) {
        SkillState::Installed
    } else {
        SkillState::Outdated
    }
}

pub fn path_contains(path_value: &str, dir: &str) -> bool {
    let expected = normalize_path(dir);
    !expected.is_empty()
        && path_value
            .split(';')
            .any(|entry| normalize_path(entry) == expected)
}

pub fn parse_node_major(output: &str) -> Option<u32> {
    output
        .trim()
        .strip_prefix('v')?
        .split('.')
        .next()?
        .parse()
        .ok()
}

pub fn install_skill(bundled_dir: &Path, root: &Path) -> io::Result<()> {
    let destination = root.join(SKILL_NAME);
    let existing = destination.join("SKILL.md");
    if existing.is_file() && !destination.join(MANAGED_MARKER).exists() {
        return Ok(());
    }
    if !bundled_dir.join("SKILL.md").is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Bundled skill not found at {}", bundled_dir.display()),
        ));
    }
    copy_tree(bundled_dir, &destination)?;
    fs::write(destination.join(MANAGED_MARKER), "installed by Mirage")?;
    Ok(())
}

pub fn install_eligible_skills(
    bundled_dir: &Path,
    home: &Path,
    targets: &[SkillTarget],
) -> io::Result<usize> {
    let mut installed = 0;
    for target in targets.iter().filter(|target| {
        matches!(target.state, SkillState::Missing | SkillState::Outdated)
    }) {
        let root = if target.app == "Claude Code" {
            home.join(".claude").join("skills")
        } else {
            home.join(".agents").join("skills")
        };
        install_skill(bundled_dir, &root)?;
        installed += 1;
    }
    Ok(installed)
}

fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&source_path, &destination_path)?;
        } else if kind.is_file() {
            fs::copy(source_path, destination_path)?;
        }
    }
    Ok(())
}

fn normalize_lines(value: &str) -> String {
    value.replace("\r\n", "\n")
}

fn normalize_path(value: &str) -> String {
    value
        .trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn check_runtime(node: &Path) -> Check {
    if !node.is_file() {
        return Check {
            ok: false,
            detail: "Bundled Node runtime not found".into(),
        };
    }
    match node_version(node) {
        Ok(output) => {
            let major = parse_node_major(&output);
            let ok = major.is_some_and(|major| major >= 22);
            let detail = output.trim().to_owned();
            Check {
                ok,
                detail: if ok {
                    detail
                } else {
                    format!("{detail} (Node 22 or newer is required)")
                },
            }
        }
        Err(error) => Check {
            ok: false,
            detail: error,
        },
    }
}

fn node_version(node: &Path) -> Result<String, String> {
    use std::os::windows::process::CommandExt;

    let mut child = Command::new(node)
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start bundled Node: {error}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                let output = child
                    .wait_with_output()
                    .map_err(|error| format!("Could not read bundled Node version: {error}"))?;
                if !output.status.success() {
                    return Err("Bundled Node --version failed".into());
                }
                return String::from_utf8(output.stdout)
                    .map_err(|_| "Bundled Node returned a non-text version".into());
            }
            Ok(None) if started.elapsed() < NODE_TIMEOUT => {
                thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Bundled Node timed out after 5 seconds".into());
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Could not check bundled Node: {error}"));
            }
        }
    }
}

fn read_user_path() -> Result<String, String> {
    let Some((value, value_type)) = read_path_value()? else {
        return Ok(String::new());
    };
    if value_type == REG_EXPAND_SZ {
        Ok(expand_environment(&value))
    } else {
        Ok(value)
    }
}

pub fn fix_path(agent_dir: &Path) -> Result<bool, String> {
    let (existing, value_type) = read_path_value()?.unwrap_or_default();
    if path_contains(&expand_if_needed(&existing, value_type), &agent_dir.display().to_string()) {
        return Ok(false);
    }
    let value_type = if value_type == REG_VALUE_TYPE::default() {
        REG_EXPAND_SZ
    } else {
        value_type
    };
    if value_type != REG_EXPAND_SZ && value_type != REG_SZ {
        return Err("User PATH has an unsupported registry type".into());
    }
    let separator = if existing.is_empty() || existing.ends_with(';') {
        ""
    } else {
        ";"
    };
    let value = format!("{existing}{separator}{}", agent_dir.display());
    write_path_value(&value, value_type)?;
    broadcast_environment_change();
    Ok(true)
}

fn expand_if_needed(value: &str, value_type: REG_VALUE_TYPE) -> String {
    if value_type == REG_EXPAND_SZ {
        expand_environment(value)
    } else {
        value.to_owned()
    }
}

fn expand_environment(value: &str) -> String {
    let source = HSTRING::from(value);
    let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), None) };
    if needed == 0 {
        return value.to_owned();
    }
    let mut buffer = vec![0u16; needed as usize];
    let written = unsafe {
        ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), Some(buffer.as_mut_slice()))
    };
    if written == 0 {
        return value.to_owned();
    }
    String::from_utf16_lossy(&buffer[..written.saturating_sub(1) as usize])
}

fn read_path_value() -> Result<Option<(String, REG_VALUE_TYPE)>, String> {
    unsafe {
        let mut key = Default::default();
        let status = RegOpenKeyExW(HKEY_CURRENT_USER, w!("Environment"), None, KEY_READ, &mut key);
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(format!("Could not read user PATH ({})", status.0));
        }
        let mut value_type = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let query = RegQueryValueExW(key, w!("Path"), None, Some(&mut value_type), None, Some(&mut size));
        if query == ERROR_FILE_NOT_FOUND {
            let _ = RegCloseKey(key);
            return Ok(None);
        }
        if query != ERROR_SUCCESS {
            let _ = RegCloseKey(key);
            return Err(format!("Could not read user PATH ({})", query.0));
        }
        let mut bytes = vec![0u8; size as usize];
        let query = RegQueryValueExW(
            key,
            w!("Path"),
            None,
            Some(&mut value_type),
            Some(bytes.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if query != ERROR_SUCCESS {
            return Err(format!("Could not read user PATH ({})", query.0));
        }
        let units = bytes[..size as usize]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect::<Vec<_>>();
        Ok(Some((String::from_utf16_lossy(&units), value_type)))
    }
}

fn write_path_value(value: &str, value_type: REG_VALUE_TYPE) -> Result<(), String> {
    unsafe {
        let mut key = Default::default();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Environment"),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if status != ERROR_SUCCESS {
            return Err(format!("Could not open user PATH ({})", status.0));
        }
        let mut wide = value.encode_utf16().collect::<Vec<_>>();
        wide.push(0);
        let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
        let status = RegSetValueExW(key, w!("Path"), None, value_type, Some(bytes));
        let _ = RegCloseKey(key);
        if status != ERROR_SUCCESS {
            return Err(format!("Could not update user PATH ({})", status.0));
        }
    }
    Ok(())
}

fn broadcast_environment_change() {
    let environment = HSTRING::from("Environment");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(environment.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_contains_matches_case_and_trailing_slashes() {
        assert!(path_contains(
            "C:\\Tools\\;c:\\Users\\Me\\Programs\\Mirage\\agent\\",
            "C:\\Users\\Me\\Programs\\Mirage\\agent"
        ));
        assert!(!path_contains(
            "C:\\Users\\Me\\Programs\\Mirage\\agent-old",
            "C:\\Users\\Me\\Programs\\Mirage\\agent"
        ));
    }

    #[test]
    fn parses_node_major_from_version_output() {
        assert_eq!(parse_node_major("v24.23.0\r\n"), Some(24));
        assert_eq!(parse_node_major("v21.7.3"), Some(21));
        assert_eq!(parse_node_major("unknown"), None);
    }

    #[test]
    fn classifies_skill_state() {
        assert_eq!(skill_state("bundled", None, false, true), SkillState::Missing);
        assert_eq!(skill_state("bundled", Some("custom"), false, true), SkillState::UserOwned);
        assert_eq!(skill_state("new\r\nline", Some("new\nline"), true, true), SkillState::Installed);
        assert_eq!(skill_state("new", Some("old"), true, true), SkillState::Outdated);
        assert_eq!(skill_state("bundled", None, false, false), SkillState::AppAbsent);
    }

    #[test]
    fn resolves_repo_and_install_agent_layouts() {
        let root = std::env::temp_dir().join(format!("mirage-agent-setup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let repo_exe_dir = root.join("repo").join("target").join("debug");
        let repo_agent = root.join("repo").join("agent");
        let install_exe_dir = root.join("install");
        fs::create_dir_all(&repo_exe_dir).unwrap();
        fs::create_dir_all(&repo_agent).unwrap();
        fs::create_dir_all(install_exe_dir.join("agent")).unwrap();
        assert_eq!(resolve_agent_dir(&repo_exe_dir), Some(repo_agent));
        assert_eq!(
            resolve_agent_dir(&install_exe_dir),
            Some(install_exe_dir.join("agent"))
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn install_all_updates_managed_skills_and_preserves_user_owned_copies() {
        let root = std::env::temp_dir().join(format!(
            "mirage-agent-setup-install-all-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bundled = root.join("bundled");
        let home = root.join("home");
        let user_skill = home.join(".agents/skills").join(SKILL_NAME);
        let managed_skill = home.join(".claude/skills").join(SKILL_NAME);
        fs::create_dir_all(bundled.join("nested")).unwrap();
        fs::create_dir_all(&user_skill).unwrap();
        fs::create_dir_all(&managed_skill).unwrap();
        fs::write(bundled.join("SKILL.md"), "bundled skill").unwrap();
        fs::write(bundled.join("nested/guide.md"), "bundled guide").unwrap();
        fs::write(user_skill.join("SKILL.md"), "user-owned skill").unwrap();
        fs::write(managed_skill.join("SKILL.md"), "outdated managed skill").unwrap();
        fs::write(managed_skill.join(MANAGED_MARKER), "installed by Mirage").unwrap();
        let user_skill_before = fs::read(user_skill.join("SKILL.md")).unwrap();
        let targets = [
            SkillTarget {
                app: "Codex, Cursor, Gemini CLI, Copilot".into(),
                dir: user_skill.display().to_string(),
                state: SkillState::UserOwned,
            },
            SkillTarget {
                app: "Claude Code".into(),
                dir: managed_skill.display().to_string(),
                state: SkillState::Outdated,
            },
            SkillTarget {
                app: "Absent app".into(),
                dir: String::new(),
                state: SkillState::AppAbsent,
            },
        ];

        assert_eq!(
            install_eligible_skills(&bundled, &home, &targets).unwrap(),
            1
        );
        assert_eq!(fs::read(user_skill.join("SKILL.md")).unwrap(), user_skill_before);
        assert!(!user_skill.join(MANAGED_MARKER).exists());
        assert_eq!(
            fs::read(managed_skill.join("SKILL.md")).unwrap(),
            b"bundled skill"
        );
        assert_eq!(
            fs::read(managed_skill.join("nested/guide.md")).unwrap(),
            b"bundled guide"
        );
        assert!(managed_skill.join(MANAGED_MARKER).is_file());
        let _ = fs::remove_dir_all(root);
    }
}
