//! Crash/freeze recovery: when the WebView2 runtime dies (browser process exit)
//! or the UI thread stops pumping messages, the window degrades to a blurred,
//! unresponsive shell. Recovery respawns Mirage and exits; the session writer
//! restores tabs on launch. A guard file caps restarts so a crash loop can't
//! spawn endlessly.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::session::data_dir;

static RESTARTING: AtomicBool = AtomicBool::new(false);
/// Secondary windows never respawn: the primary owns the session.
static SECONDARY: AtomicBool = AtomicBool::new(false);

pub fn set_secondary(v: bool) {
    SECONDARY.store(v, Ordering::SeqCst);
}
static LAST_BEAT: AtomicU64 = AtomicU64::new(0);
static STALL_SINCE: AtomicU64 = AtomicU64::new(0);

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn guard_path() -> std::path::PathBuf {
    data_dir().join("crash-restarts")
}

fn log_path() -> std::path::PathBuf {
    data_dir().join("hang.log")
}

fn log(line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
    {
        let _ = writeln!(f, "{line}");
    }
}

/// Recent restart count within `window_secs`, after pruning the guard file.
fn recent_restarts(window_secs: u64) -> usize {
    let now = now_secs();
    let path = guard_path();
    let mut times: Vec<u64> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse().ok())
        .filter(|t| now.saturating_sub(*t) < window_secs)
        .collect();
    times.push(now);
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(
        &path,
        times.iter().map(u64::to_string).collect::<Vec<_>>().join(" "),
    );
    times.len()
}

/// Relaunches Mirage and exits this process. Coalesced across webviews; capped
/// at 3 restarts per 10 minutes so a persistent crash loops stops spawning.
/// Returns false when the cap is hit (the process keeps running, broken).
pub fn restart(reason: &str) -> bool {
    if RESTARTING.swap(true, Ordering::SeqCst) {
        return true;
    }
    if SECONDARY.load(Ordering::SeqCst) {
        log(&format!("{} restart skipped (secondary): {reason}", now_secs()));
        std::process::exit(0);
    }
    log(&format!("{} restart: {reason}", now_secs()));
    if recent_restarts(600) > 3 {
        log(&format!("{} restart suppressed (cap): {reason}", now_secs()));
        RESTARTING.store(false, Ordering::SeqCst);
        return false;
    }
    let exe = std::env::current_exe().ok();
    if let Some(exe) = exe {
        let _ = std::process::Command::new(exe).spawn();
    }
    // Skip destructors: the WebView2 runtime this process depends on may be
    // dead or hung, and unwinding through it can block forever.
    std::process::exit(0);
}

/// Watchdog: posts a heartbeat to the UI thread every 2 s. If none is processed
/// for 6 s the UI thread is stalled (typically a synchronous WebView2 COM call
/// blocked on a hung browser process); log it. After 12 s of continuous stall,
/// relaunch — in-process recovery is impossible once RPC is stuck.
pub fn start_watchdog() {
    LAST_BEAT.store(now_secs(), Ordering::SeqCst);
    std::thread::spawn(|| {
        let started = now_secs();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let now = now_secs();
            super::post(|_| {
                LAST_BEAT.store(now_secs(), Ordering::SeqCst);
            });
            let age = now.saturating_sub(LAST_BEAT.load(Ordering::SeqCst));
            if age <= 6 {
                STALL_SINCE.store(0, Ordering::SeqCst);
                continue;
            }
            // Grace period: startup with a big session can legitimately busy
            // the UI thread for a while.
            if now.saturating_sub(started) < 30 {
                continue;
            }
            let since = STALL_SINCE.load(Ordering::SeqCst);
            if since == 0 {
                STALL_SINCE.store(now, Ordering::SeqCst);
                log(&format!("{now} ui thread stalled (>6s without heartbeat)"));
                continue;
            }
            if now.saturating_sub(since) >= 12 {
                log(&format!("{now} ui thread still stalled; auto-restarting"));
                restart("ui thread stalled");
                return;
            }
        }
    });
}
