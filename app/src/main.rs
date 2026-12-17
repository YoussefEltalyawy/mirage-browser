#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod agents;
mod bookmarks;
mod update;
mod downloads;
mod ext;
mod fonts;
mod host;
mod history;
mod import;
mod net;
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
use std::path::PathBuf;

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
    pub apply_update: Option<PathBuf>,
    pub wait_pid: Option<u32>,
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
            "--apply-update" => opts.apply_update = take(&mut i).map(PathBuf::from),
            "--wait-pid" => opts.wait_pid = take(&mut i).and_then(|v| v.parse().ok()),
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

fn pump_title() -> HSTRING {
    HSTRING::from(format!("MiragePump-{}", instance_key()))
}

/// Result of the single-instance mutex check.
enum Instance {
    /// First process: owns the session file.
    Primary,
    /// This process forwarded its arguments to the existing instance and exits.
    Forward,
}

fn forward_payload(opts: &LaunchOpts) -> String {
    let mut args = Vec::new();
    if opts.new_window || opts.urls.is_empty() {
        args.push(host::window::OPEN_NEW_WINDOW_TOKEN.to_string());
    }
    args.extend(opts.urls.iter().cloned());
    args.join("\u{1f}")
}

/// One process per data dir. All later launches are forwarded to its pump.
fn instance_kind(opts: &LaunchOpts) -> Instance {
    unsafe {
        let key = instance_key();
        let name = HSTRING::from(format!("Local\\Mirage-{key}"));
        let mutex = CreateMutexW(None, true, &name);
        if GetLastError() != ERROR_ALREADY_EXISTS {
            std::mem::forget(mutex);
            return Instance::Primary;
        }
        let title = HSTRING::from(format!("MiragePump-{key}"));
        let mut pump = None;
        for _ in 0..100 {
            if let Ok(hwnd) = FindWindowExW(Some(HWND_MESSAGE), None, w!("MiragePump"), &title) {
                pump = Some(hwnd);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let Some(hwnd) = pump else {
            fatal("Could not find the running Mirage message pump.");
            return Instance::Forward;
        };
        let data = forward_payload(opts);
        let cds = COPYDATASTRUCT { dwData: host::window::COPYDATA_OPEN, cbData: data.len() as u32, lpData: data.as_ptr() as _ };
        if SendMessageW(hwnd, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize))).0 == 0 {
            fatal("The running Mirage instance did not accept the launch request.");
        }
        Instance::Forward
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

    #[test]
    fn parses_update_apply_arguments() {
        let o = parse_args(&args(&[
            "--apply-update",
            r"C:\Users\Tester\AppData\Local\Programs\Mirage",
            "--wait-pid",
            "1234",
        ]));
        assert_eq!(
            o.apply_update.as_deref(),
            Some(std::path::Path::new(
                r"C:\Users\Tester\AppData\Local\Programs\Mirage"
            ))
        );
        assert_eq!(o.wait_pid, Some(1234));
    }

    #[test]
    fn parses_equals_update_apply_arguments() {
        let o = parse_args(&args(&[
            "--apply-update=C:\\Mirage",
            "--wait-pid=1234",
        ]));
        assert_eq!(o.apply_update.as_deref(), Some(std::path::Path::new(r"C:\Mirage")));
        assert_eq!(o.wait_pid, Some(1234));
    }

    #[test]
    fn forwarded_new_window_payload_starts_with_token() {
        let opts = LaunchOpts { new_window: true, urls: vec!["https://example.test".into()], ..Default::default() };
        assert_eq!(
            forward_payload(&opts),
            format!("{}\u{1f}https://example.test", host::window::OPEN_NEW_WINDOW_TOKEN)
        );
    }

    #[test]
    fn forwarded_plain_relaunch_requests_a_new_window() {
        assert_eq!(forward_payload(&LaunchOpts::default()), host::window::OPEN_NEW_WINDOW_TOKEN);
    }

    #[test]
    fn forwarded_url_only_launch_has_no_new_window_token() {
        let opts = LaunchOpts { urls: vec!["https://example.test".into()], ..Default::default() };
        assert_eq!(forward_payload(&opts), "https://example.test");
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let opts = opts();
        if let Some(install_dir) = opts.apply_update.as_deref() {
            let Some(wait_pid) = opts.wait_pid else {
                return fatal("Invalid update apply arguments.");
            };
            if let Err(error) = update::apply_from_staged(install_dir, wait_pid) {
                update::record_error(&error);
                fatal(&error);
            }
            return;
        }
        let kind = instance_kind(&opts);
        if matches!(kind, Instance::Forward) {
            return;
        }
        // OLE (not just COM) for drag & drop and the clipboard.
        if OleInitialize(None).is_err() {
            fatal("Failed to initialize COM.");
        }
        let pump_title = pump_title();
        if let Err(e) = host::window::create_pump(&pump_title) {
            return fatal(&format!("Failed to create the message pump: {e}"));
        }
        let path = session::path();
        let state = session::load(&path);
        let focused = state.focused_window;
        let placement = state.windows.iter().find(|window| window.id == focused).and_then(|window| window.placement.clone());
        let hwnd = match host::window::create(placement.clone(), focused) {
            Ok(h) => h,
            Err(e) => return fatal(&format!("Failed to create the window: {e}")),
        };
        let writer = session::Writer::spawn(path);
        let mut h = match host::Host::new(hwnd, state, writer) {
            Ok(h) => h,
            Err(e) => return fatal(&format!("Failed to initialize the compositor: {e}")),
        };
        let other_windows: Vec<_> = h.state.windows.iter().map(|window| window.id).filter(|id| *id != focused).collect();
        for id in other_windows {
            h.open_window(id);
        }
        h.on_resize(focused);
        h.start();
        agent::start();
        let initial = opts.urls.join("\u{1f}");
        host::install(h);
        host::recover::start_watchdog();
        if !initial.is_empty() {
            host::defer(move |h| h.open_args(&initial));
        }
        // Shown at once: the Mica frame appears immediately and the chrome paints into it.
        let command = if placement.as_ref().is_some_and(|placement| placement.maximized) { SW_SHOWMAXIMIZED } else { SW_SHOW };
        let _ = ShowWindow(hwnd, command);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
