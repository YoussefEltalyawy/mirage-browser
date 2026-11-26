//! Named-pipe server for agent connections.
//! `\\.\pipe\mirage-agent-<hash>` (hash of the canonical data dir) plus the
//! pipe name written to `<data>/agent-pipe`. DACL: current user only,
//! PIPE_REJECT_REMOTE_CLIENTS, newline-delimited JSON, one thread per connection.

use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, atomic::AtomicBool};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW};
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};

use super::{message, unregister, Sink};
use crate::host;

static NEXT_CONN: AtomicU64 = AtomicU64::new(1);

fn pipe_hash() -> String {
    let dir = crate::session::data_dir();
    let canon = dir.canonicalize().unwrap_or(dir);
    let hash = Sha256::digest(canon.to_string_lossy().as_bytes());
    hash[..6].iter().map(|b| format!("{b:02x}")).collect()
}

fn pipe_name() -> String {
    format!("\\\\.\\pipe\\mirage-agent-{}", pipe_hash())
}

/// Stable-per-run id handed to agents in the hello reply. Scoped by data dir
/// (pipe hash) and this process: page-ledger targetIds die with the webviews,
/// so a new Mirage process must not reuse the old scope.
pub fn instance_id() -> String {
    format!("mirage-{}-{}", pipe_hash(), std::process::id())
}

/// DACL allowing only the current user SID (SDDL -> SECURITY_DESCRIPTOR).
fn user_only_sa() -> Option<windows::Win32::Security::SECURITY_ATTRIBUTES> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        if GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut c_void), len, &mut len).is_err() {
            let _ = CloseHandle(token);
            return None;
        }
        let _ = CloseHandle(token);
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut sid_str = PWSTR::null();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid_str).is_err() {
            return None;
        }
        let sddl = format!("D:P(A;;GA;;;{})", sid_str.to_string().unwrap_or_default());
        let _ = CoTaskMemFree(Some(sid_str.0 as *const c_void));
        let mut sd = windows::Win32::Security::PSECURITY_DESCRIPTOR::default();
        let mut size = 0u32;
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(sddl.as_str()),
            1, // SDDL_REVISION_1
            &mut sd,
            Some(&mut size),
        )
        .is_err()
        {
            return None;
        }
        Some(windows::Win32::Security::SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<windows::Win32::Security::SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        })
    }
}

pub fn start() {
    let name = pipe_name();
    // Publish the pipe name for the CLI.
    let data = crate::session::data_dir();
    let _ = std::fs::create_dir_all(&data);
    let _ = std::fs::write(data.join("agent-pipe"), name.clone());
    eprintln!("[mirage] agent pipe: {name}");
    std::thread::spawn(move || {
        let sa = user_only_sa();
        loop {
            let handle = unsafe {
                CreateNamedPipeW(
                    &HSTRING::from(name.as_str()),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    PIPE_UNLIMITED_INSTANCES,
                    64 * 1024,
                    64 * 1024,
                    0,
                    sa.as_ref().map(|s| s as *const windows::Win32::Security::SECURITY_ATTRIBUTES),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                std::thread::sleep(std::time::Duration::from_secs(2));
                continue;
            }
            let connected = unsafe { ConnectNamedPipe(handle, None) };
            if connected.is_err() {
                let err = unsafe { windows::Win32::Foundation::GetLastError() };
                if err != windows::Win32::Foundation::ERROR_PIPE_CONNECTED {
                    unsafe { let _ = CloseHandle(handle); }
                    continue;
                }
            }
            let conn = NEXT_CONN.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = mpsc::channel::<String>();
            let hh = handle.0 as usize;
            // Two worker threads share the pipe handle; the last one out closes it.
            let done = Arc::new(AtomicUsize::new(2));
            spawn_reader(hh, conn, tx.clone(), done.clone());
            spawn_writer(hh, conn, rx, done);
        }
    });
}

/// Last thread out closes the shared pipe handle.
fn release_handle(hh: usize, done: &Arc<AtomicUsize>) {
    if done.fetch_sub(1, Ordering::Relaxed) == 1 {
        unsafe { let _ = CloseHandle(HANDLE(hh as *mut c_void)); }
    }
}

/// Overlapped reads: a synchronous ReadFile blocked on this handle starves
/// WriteFile on the writer thread (ERROR_NO_DATA / undelivered bytes), so the
/// reader must never sit inside a synchronous pipe call.
fn spawn_reader(hh: usize, conn: u64, tx: Sink, done: Arc<AtomicUsize>) {
    std::thread::spawn(move || {
        let handle = HANDLE(hh as *mut std::ffi::c_void);
        let mut buf = [0u8; 65536];
        let mut pending = String::new();
        let alive = Arc::new(AtomicBool::new(true));
        let event = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();
        let mut ov = OVERLAPPED::default();
        ov.hEvent = event;
        loop {
            let mut read = 0u32;
            let ok = unsafe { ReadFile(handle, Some(&mut buf[..]), Some(&mut read), Some(&mut ov as *mut OVERLAPPED)) };
            let n = if ok.is_ok() {
                read
            } else if unsafe { GetLastError() } == ERROR_IO_PENDING {
                unsafe { WaitForSingleObject(event, INFINITE) };
                let mut got = 0u32;
                match unsafe { GetOverlappedResult(handle, &ov, &mut got, true) } {
                    Ok(()) => got,
                    Err(_) => break,
                }
            } else {
                break;
            };
            if n == 0 {
                break;
            }
            pending.push_str(&String::from_utf8_lossy(&buf[..n as usize]));
            while let Some(pos) = pending.find('\n') {
                let line = pending[..pos].trim().to_string();
                pending.drain(..=pos);
                if line.is_empty() {
                    continue;
                }
                let tx2 = tx.clone();
                let alive2 = alive.clone();
                host::post(move |h| message(h, conn, tx2, alive2, &line));
            }
        }
        alive.store(false, Ordering::Relaxed);
        host::post(move |h| unregister(h, conn));
        unsafe { let _ = CloseHandle(event); }
        release_handle(hh, &done);
    });
}

fn spawn_writer(hh: usize, _conn: u64, rx: mpsc::Receiver<String>, done: Arc<AtomicUsize>) {
    std::thread::spawn(move || {
        let handle = HANDLE(hh as *mut std::ffi::c_void);
        while let Ok(line) = rx.recv() {
            let mut data = line.into_bytes();
            data.push(b'\n');
            let mut written = 0u32;
            let ok = unsafe { WriteFile(handle, Some(&data[..]), Some(&mut written), None) };
            if ok.is_err() || written == 0 {
                break;
            }
        }
        release_handle(hh, &done);
    });
}
