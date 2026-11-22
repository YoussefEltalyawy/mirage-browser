//! Session persistence: one JSON file, written atomically by a debounced background thread.
//! The thread blocks on a channel, so there are no idle wakeups.
//!
//! Durability: each write goes to a temp file, is fsynced, the previous good file is kept as
//! `.bak`, then the temp file is renamed into place. A corrupt file is set aside, never overwritten.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

use crate::browser::Browser;
use crate::state::State;

/// Quiet period that ends a burst of changes...
const DEBOUNCE: Duration = Duration::from_millis(800);
/// ...but a constantly-changing page can't postpone a save longer than this.
const MAX_DELAY: Duration = Duration::from_secs(3);

static WRITE: Mutex<()> = Mutex::new(());

pub fn path(app: &AppHandle) -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        if let Ok(p) = std::env::var("MIRAGE_SESSION") {
            return Some(PathBuf::from(p));
        }
    }
    Some(app.path().app_data_dir().ok()?.join("session.json"))
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn parse(path: &Path) -> Result<Option<State>, ()> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<State>(&bytes).map(Some).map_err(|_| ()),
        Err(_) => Ok(None),
    }
}

pub fn load(path: Option<&Path>) -> State {
    let Some(path) = path else { return State::default() };
    let state = match parse(path) {
        Ok(Some(s)) => Some(s),
        Ok(None) => None,
        Err(()) => {
            let ts = crate::state::now_ms();
            let aside = sibling(path, &format!(".corrupt-{ts}"));
            eprintln!("[mirage] session file is corrupt; moved to {}", aside.display());
            let _ = std::fs::rename(path, aside);
            None
        }
    };
    state
        .or_else(|| parse(&sibling(path, ".bak")).ok().flatten())
        .map(State::restored)
        .unwrap_or_default()
}

pub fn save(app: &AppHandle) {
    let Some(path) = path(app) else { return };
    let Ok(json) = serde_json::to_vec(&*app.state::<Browser>().state()) else { return };
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(e) = write_atomic(&path, &json) {
        eprintln!("[mirage] failed to save session: {e}");
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = sibling(path, ".tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if path.exists() {
        let _ = std::fs::rename(path, sibling(path, ".bak"));
    }
    std::fs::rename(tmp, path)
}

/// Returns the sender that marks the session dirty, and a function starting the writer thread.
pub fn channel() -> (mpsc::Sender<()>, impl FnOnce(AppHandle)) {
    let (tx, rx) = mpsc::channel::<()>();
    let start = move |app: AppHandle| {
        std::thread::Builder::new()
            .name("mirage-session".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let deadline = Instant::now() + MAX_DELAY;
                    loop {
                        let wait = DEBOUNCE.min(deadline.saturating_duration_since(Instant::now()));
                        match rx.recv_timeout(wait) {
                            Ok(()) if Instant::now() < deadline => continue,
                            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    save(&app);
                }
            })
            .expect("spawn session thread");
    };
    (tx, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_file_is_set_aside_and_backup_used() {
        let dir = std::env::temp_dir().join(format!("mirage-test-{}", crate::state::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        let mut good = State::default();
        good.spaces[0].name = "Kept".into();
        write_atomic(&path, &serde_json::to_vec(&good).unwrap()).unwrap();
        write_atomic(&path, &serde_json::to_vec(&good).unwrap()).unwrap(); // creates .bak
        std::fs::write(&path, b"{\"spaces\":[{\"id\":1,").unwrap();
        let loaded = load(Some(&path));
        assert_eq!(loaded.spaces[0].name, "Kept");
        assert!(!path.exists(), "corrupt file must be moved aside, not overwritten");
        assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("corrupt")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
