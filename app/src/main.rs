#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod agents;
mod downloads;
mod ext;
mod host;
mod omnibox;
mod passwords;
mod session;
mod shortcuts;
mod state;

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn fatal(msg: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(msg), w!("Mirage"), MB_ICONERROR | MB_OK);
    }
    std::process::exit(1);
}

/// Parsed command line: window behavior flags plus positional URLs.
#[derive(Default, Debug, PartialEq)]
pub struct LaunchOpts {
    pub new_window: bool,
    pub pos: Option<(i32, i32)>,
    pub size: Option<(i32, i32)>,
    pub profile: Option<String>,
    pub hue: Option<u16>,
    pub space_name: Option<String>,
    pub urls: Vec<String>,
}

fn parse_pair(s: &str) -> Option<(i32, i32)> {
    let (a, b) = s.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

pub fn parse_args(args: &[String]) -> LaunchOpts {
    let mut opts = LaunchOpts::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].clone();
        let flag = a.split('=').next().unwrap_or(&a).to_string();
        let take = |i: &mut usize| -> Option<String> {
            if let Some((_, v)) = a.split_once('=') {
                return Some(v.to_string());
            }
            *i += 1;
            args.get(*i).cloned()
        };
        match flag.as_str() {
            "--new-window" => opts.new_window = true,
            "--pos" => {
                if let Some(v) = take(&mut i) {
                    opts.pos = parse_pair(&v);
                }
            }
            "--size" => {
                if let Some(v) = take(&mut i) {
                    opts.size = parse_pair(&v);
                }
            }
            "--profile" => opts.profile = take(&mut i),
            "--hue" => {
                if let Some(v) = take(&mut i) {
                    opts.hue = v.parse().ok();
                }
            }
            "--space-name" => opts.space_name = take(&mut i),
            _ => {
                if !a.starts_with("--") {
                    opts.urls.push(a.clone());
                }
            }
        }
        i += 1;
    }
    opts
}

fn opts() -> LaunchOpts {
    parse_args(&std::env::args().skip(1).collect::<Vec<_>>())
}

fn instance_key() -> String {
    session::data_dir().display().to_string().replace(['\\', ':'], "/")
}

fn pump_title(secondary: bool) -> HSTRING {
    let title = format!("MiragePump-{}", instance_key());
    if secondary {
        HSTRING::from(format!("{title}-secondary-{}", std::process::id()))
    } else {
        HSTRING::from(title)
    }
}

/// Result of the single-instance mutex check.
enum Instance {
    /// First process: owns the session file.
    Primary,
    /// The user opened a link from another app: forward and exit.
    Forward,
    /// Explicit `--new-window` (or plain re-launch): a secondary window that
    /// shares the session read-only and never writes it.
    Secondary,
}

/// One primary process per data dir. Link launches forward their URLs to it;
/// explicit new-window launches become secondary windows.
fn instance_kind(opts: &LaunchOpts) -> Instance {
    unsafe {
        let key = instance_key();
        let name = HSTRING::from(format!("Local\\Mirage-{key}"));
        let mutex = CreateMutexW(None, true, &name);
        if GetLastError() != ERROR_ALREADY_EXISTS {
            std::mem::forget(mutex);
            return Instance::Primary;
        }
        if !opts.new_window && !opts.urls.is_empty() {
            let title = HSTRING::from(format!("MiragePump-{key}"));
            if let Ok(hwnd) = FindWindowExW(Some(HWND_MESSAGE), None, w!("MiragePump"), &title) {
                let data = opts.urls.join("\u{1f}");
                let cds = COPYDATASTRUCT { dwData: host::window::COPYDATA_OPEN, cbData: data.len() as u32, lpData: data.as_ptr() as _ };
                let _ = SendMessageW(hwnd, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
                return Instance::Forward;
            }
        }
        Instance::Secondary
    }
}

/// Session state for a secondary window: settings, profiles and essentials
/// carry over read-only; one fresh space per the launch flags.
fn secondary_state(base: state::State, opts: &LaunchOpts) -> state::State {
    use crate::state::*;
    let cur = base.spaces.iter().find(|s| s.id == base.current_space);
    // An explicit --profile (valid user profile) wins. Without one: a plain relaunch
    // (no --space-name either) inherits the current space's profile so a "Work" space
    // doesn't open on Personal cookies; an explicit --space-name without --profile
    // deliberately means Personal.
    let profile = match opts.profile.clone().filter(|p| base.profiles.iter().any(|up| &up.id == p)) {
        Some(p) => Some(p),
        None if opts.space_name.is_none() => cur.filter(|s| !s.is_agent()).and_then(|s| s.profile.clone()),
        None => None,
    };
    let space = Space {
        id: 1,
        name: opts
            .space_name
            .clone()
            .or_else(|| cur.map(|s| s.name.clone()))
            .unwrap_or_else(|| "Personal".into()),
        hue: opts.hue.or_else(|| cur.map(|s| s.hue)).unwrap_or(262),
        active: None,
        profile,
        agent: None,
    };
    let tabs: Vec<Tab> = base.tabs.iter().filter(|t| t.essential).cloned().collect();
    let max_id = tabs.iter().map(|t| t.id).max().unwrap_or(0);
    let mut next_id = base.next_id.max(max_id + 1);
    let window_id = next_id;
    next_id += 1;
    State {
        spaces: vec![space],
        current_space: 1,
        windows: vec![WindowState { id: window_id, space: 1, sidebar_collapsed: false, placement: None }],
        focused_window: window_id,
        tabs,
        next_id,
        sidebar_collapsed: false,
        closed: vec![],
        settings: base.settings,
        profiles: base.profiles,
        splits: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_flags_and_urls() {
        let o = parse_args(&args(&["--new-window", "--pos", "100,200", "--size", "1280,820", "--profile", "work", "--hue", "200", "--space-name", "My Space", "https://a.com", "https://b.com"]));
        assert!(o.new_window);
        assert_eq!(o.pos, Some((100, 200)));
        assert_eq!(o.size, Some((1280, 820)));
        assert_eq!(o.profile.as_deref(), Some("work"));
        assert_eq!(o.hue, Some(200));
        assert_eq!(o.space_name.as_deref(), Some("My Space"));
        assert_eq!(o.urls, vec!["https://a.com", "https://b.com"]);
    }

    #[test]
    fn parse_equals_form_and_empty() {
        let o = parse_args(&args(&["--pos=5,6", "--hue=42"]));
        assert_eq!(o.pos, Some((5, 6)));
        assert_eq!(o.hue, Some(42));
        assert!(!o.new_window);
        assert!(o.urls.is_empty());
        let empty = parse_args(&args(&[]));
        assert_eq!(empty, LaunchOpts::default());
    }

    #[test]
    fn parse_garbage_is_ignored() {
        let o = parse_args(&args(&["--pos", "junk", "--unknown-flag", "--hue"]));
        assert_eq!(o.pos, None);
        assert_eq!(o.hue, None);
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let opts = opts();
        let kind = instance_kind(&opts);
        if matches!(kind, Instance::Forward) {
            return;
        }
        let secondary = matches!(kind, Instance::Secondary);
        // OLE (not just COM) for drag & drop and the clipboard.
        if OleInitialize(None).is_err() {
            fatal("Failed to initialize COM.");
        }
        let pump_title = pump_title(secondary);
        if let Err(e) = host::window::create_pump(&pump_title) {
            return fatal(&format!("Failed to create the message pump: {e}"));
        }
        let geom = host::window::WindowGeom { pos: opts.pos, size: opts.size };
        let path = session::path();
        let state = if secondary {
            host::recover::set_secondary(true);
            let base = session::load(&path);
            secondary_state(base, &opts)
        } else {
            session::load(&path)
        };
        let hwnd = match host::window::create(Some(geom), secondary, state.focused_window) {
            Ok(h) => h,
            Err(e) => return fatal(&format!("Failed to create the window: {e}")),
        };
        let writer = if secondary { session::Writer::noop() } else { session::Writer::spawn(path) };
        let mut h = match host::Host::new(hwnd, state, writer) {
            Ok(h) => h,
            Err(e) => return fatal(&format!("Failed to initialize the compositor: {e}")),
        };
        let w = h.state.focused_window;
        h.on_resize(w);
        h.start();
        if !secondary {
            agent::start();
        }
        let initial = opts.urls.join("\u{1f}");
        host::install(h);
        host::recover::start_watchdog();
        if !initial.is_empty() {
            host::defer(move |h| h.open_args(&initial));
        }
        // Shown at once: the Mica frame appears immediately and the chrome paints into it.
        let _ = ShowWindow(hwnd, SW_SHOW);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
