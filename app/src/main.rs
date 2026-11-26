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

/// URLs/arguments joined with U+001F (unit separator) for WM_COPYDATA.
fn args() -> String {
    std::env::args().skip(1).collect::<Vec<_>>().join("\u{1f}")
}

/// One process per profile: a second launch forwards its arguments and exits.
fn forward_to_running_instance() -> bool {
    unsafe {
        let key = session::data_dir().display().to_string().replace(['\\', ':'], "/");
        let name = HSTRING::from(format!("Local\\Mirage-{key}"));
        let mutex = CreateMutexW(None, true, &name);
        if GetLastError() != ERROR_ALREADY_EXISTS {
            std::mem::forget(mutex);
            return false;
        }
        let Ok(hwnd) = FindWindowW(w!("MirageWindow"), None) else { return false };
        let data = args();
        let cds = COPYDATASTRUCT { dwData: host::window::COPYDATA_OPEN, cbData: data.len() as u32, lpData: data.as_ptr() as _ };
        let _ = SendMessageW(hwnd, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
        true
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if forward_to_running_instance() {
            return;
        }
        // OLE (not just COM) for drag & drop and the clipboard.
        if OleInitialize(None).is_err() {
            fatal("Failed to initialize COM.");
        }
        let hwnd = match host::window::create() {
            Ok(h) => h,
            Err(e) => return fatal(&format!("Failed to create the window: {e}")),
        };
        let path = session::path();
        let state = session::load(&path);
        let writer = session::Writer::spawn(path);
        let mut h = match host::Host::new(hwnd, state, writer) {
            Ok(h) => h,
            Err(e) => return fatal(&format!("Failed to initialize the compositor: {e}")),
        };
        h.on_resize();
        h.start();
        agent::start();
        let initial = args();
        host::install(h);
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
