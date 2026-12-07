//! Session persistence: one JSON file, written atomically by a debounced background thread.
//! The UI thread tags serialized snapshots so exit flushes supersede pending background saves.
//!
//! Durability: each write goes to a temp file, is fsynced, the previous good file is kept as
//! `.bak`, then the temp file is renamed into place. A corrupt file is set aside, never overwritten.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::state::State;

/// Quiet period that ends a burst of changes...
const DEBOUNCE: Duration = Duration::from_millis(800);
/// ...but a constantly-changing page can't postpone a save longer than this.
const MAX_DELAY: Duration = Duration::from_secs(3);

pub(crate) static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// `%LOCALAPPDATA%\Mirage` (or `MIRAGE_DATA` in debug builds, for QA isolation).
pub fn data_dir() -> PathBuf {
    if cfg!(debug_assertions) {
        if let Ok(p) = std::env::var("MIRAGE_DATA") {
            return PathBuf::from(p);
        }
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Mirage")
}

pub fn path() -> PathBuf {
    data_dir().join("session.json")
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

pub fn load(path: &Path) -> State {
    let state = match parse(path) {
        Ok(s) => s,
        Err(()) => {
            let aside = sibling(path, &format!(".corrupt-{}", crate::state::now_ms()));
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

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = sibling(path, ".tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if path.exists() {
        std::fs::copy(path, sibling(path, ".bak"))?;
    }
    std::fs::rename(tmp, path)
}

fn write_if_newer(path: &Path, written: &Mutex<u64>, seq: u64, bytes: &[u8]) -> std::io::Result<bool> {
    let mut last = written.lock().unwrap_or_else(|e| e.into_inner());
    if seq <= *last {
        return Ok(false);
    }
    write_atomic(path, bytes)?;
    *last = seq;
    Ok(true)
}

pub struct Writer {
    tx: Option<mpsc::Sender<(u64, Vec<u8>)>>,
    path: PathBuf,
    seq: Arc<AtomicU64>,
    written: Arc<Mutex<u64>>,
}

impl Writer {
    pub fn spawn(path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<(u64, Vec<u8>)>();
        let target = path.clone();
        let seq = Arc::new(AtomicU64::new(0));
        let written = Arc::new(Mutex::new(0));
        let thread_written = Arc::clone(&written);
        std::thread::Builder::new()
            .name("mirage-session".into())
            .spawn(move || {
                while let Ok(mut latest) = rx.recv() {
                    let deadline = Instant::now() + MAX_DELAY;
                    loop {
                        let wait = DEBOUNCE.min(deadline.saturating_duration_since(Instant::now()));
                        match rx.recv_timeout(wait) {
                            Ok(snapshot) => {
                                latest = snapshot;
                                if Instant::now() >= deadline {
                                    break;
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    let (seq, bytes) = latest;
                    if let Err(e) = write_if_newer(&target, &thread_written, seq, &bytes) {
                        eprintln!("[mirage] failed to save session: {e}");
                    }
                }
            })
            .expect("spawn session thread");
        Self { tx: Some(tx), path, seq, written }
    }

    /// Debounced save.
    pub fn save(&self, state: &State) {
        if let (Some(tx), Ok(bytes)) = (&self.tx, serde_json::to_vec(state)) {
            let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
            let _ = tx.send((seq, bytes));
        }
    }

    /// Synchronous save (on exit).
    pub fn flush(&self, state: &State) {
        if self.tx.is_none() {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(state) {
            let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
            if let Err(e) = write_if_newer(&self.path, &self.written, seq, &bytes) {
                eprintln!("[mirage] failed to save session: {e}");
            }
        }
    }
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
        let loaded = load(&path);
        assert_eq!(loaded.spaces[0].name, "Kept");
        assert!(!path.exists(), "corrupt file must be moved aside, not overwritten");
        assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("corrupt")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stale_debounced_write_after_flush_is_skipped() {
        let dir = std::env::temp_dir().join(format!("mirage-session-stale-{}", crate::state::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        let written = Mutex::new(0);
        assert!(write_if_newer(&path, &written, 2, b"flushed").unwrap());
        assert!(!write_if_newer(&path, &written, 1, b"stale").unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"flushed");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn repeated_atomic_writes_keep_session_and_backup() {
        let dir = std::env::temp_dir().join(format!("mirage-session-atomic-{}", crate::state::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        write_atomic(&path, b"first").unwrap();
        assert!(path.exists());
        write_atomic(&path, b"second").unwrap();
        assert!(path.exists());
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(std::fs::read(sibling(&path, ".bak")).unwrap(), b"first");
        let _ = std::fs::remove_dir_all(dir);
    }
}
