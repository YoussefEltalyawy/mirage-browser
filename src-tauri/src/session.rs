//! Session persistence: one JSON file, written atomically by a debounced background thread.
//! The thread blocks on a channel, so there are no idle wakeups.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;
use tauri::{AppHandle, Manager};

use crate::browser::Browser;
use crate::state::State;

const DEBOUNCE: Duration = Duration::from_millis(800);

pub fn path(app: &AppHandle) -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        if let Ok(p) = std::env::var("MIRAGE_SESSION") {
            return Some(PathBuf::from(p));
        }
    }
    Some(app.path().app_data_dir().ok()?.join("session.json"))
}

pub fn load(path: Option<&Path>) -> State {
    path.and_then(|p| std::fs::read(p).ok())
        .and_then(|bytes| serde_json::from_slice::<State>(&bytes).ok())
        .map(State::restored)
        .unwrap_or_default()
}

pub fn save(app: &AppHandle) {
    let Some(path) = path(app) else { return };
    let Ok(json) = serde_json::to_vec(&*app.state::<Browser>().state()) else { return };
    if let Err(e) = write_atomic(&path, &json) {
        eprintln!("[mirage] failed to save session: {e}");
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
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
                    // Coalesce bursts (typing, page loads) into a single write.
                    loop {
                        match rx.recv_timeout(DEBOUNCE) {
                            Ok(()) => continue,
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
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
