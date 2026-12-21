//! Session persistence: one JSON file, written atomically by a debounced background thread.
//! The UI thread serializes the state and hands bytes over a channel, so nothing is shared.
//!
//! Durability: each write goes to a temp file, is fsynced, the previous good file is kept as
//! `.bak`, then the temp file is renamed into place. A corrupt file is set aside, never overwritten.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use crate::state::State;

/// Quiet period that ends a burst of changes...
const DEBOUNCE: Duration = Duration::from_millis(800);
/// ...but a constantly-changing page can't postpone a save longer than this.
const MAX_DELAY: Duration = Duration::from_secs(3);

static WRITE: Mutex<()> = Mutex::new(());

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
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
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

pub struct Writer {
    tx: Option<mpsc::Sender<Vec<u8>>>,
    path: PathBuf,
}

impl Writer {
    pub fn spawn(path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let target = path.clone();
        std::thread::Builder::new()
            .name("mirage-session".into())
            .spawn(move || {
                while let Ok(mut latest) = rx.recv() {
                    let deadline = Instant::now() + MAX_DELAY;
                    loop {
                        let wait = DEBOUNCE.min(deadline.saturating_duration_since(Instant::now()));
                        match rx.recv_timeout(wait) {
                            Ok(bytes) => {
                                latest = bytes;
                                if Instant::now() >= deadline {
                                    break;
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    if let Err(e) = write_atomic(&target, &latest) {
                        eprintln!("[mirage] failed to save session: {e}");
                    }
                }
            })
            .expect("spawn session thread");
        Self { tx: Some(tx), path }
    }

    /// A writer that never writes: secondary windows share the session file
    /// with the primary, which alone owns it.
    pub fn noop() -> Self {
        Self { tx: None, path: PathBuf::new() }
    }

    /// Debounced save.
    pub fn save(&self, state: &State) {
        if let (Some(tx), Ok(bytes)) = (&self.tx, serde_json::to_vec(state)) {
            let _ = tx.send(bytes);
        }
    }

    /// Synchronous save (on exit).
    pub fn flush(&self, state: &State) {
        if self.tx.is_none() {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(state) {
            if let Err(e) = write_atomic(&self.path, &bytes) {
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
}
