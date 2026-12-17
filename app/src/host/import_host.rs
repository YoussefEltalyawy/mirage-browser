use std::thread;

use serde_json::{json, Value};

use crate::import::ImportedUrl;

use super::Host;

struct WorkerResult {
    history: Option<Vec<ImportedUrl>>,
    passwords: Option<(Vec<(String, String, String)>, usize)>,
    bookmarks: Option<Vec<(String, String)>>,
    errors: Vec<String>,
}

impl Host {
    pub fn on_import_message(&mut self, w: crate::state::WindowId, msg: &Value) {
        match msg["op"].as_str() {
            Some("detect") => {
                let sources = crate::import::detect()
                    .into_iter()
                    .map(|source| {
                        json!({
                            "id": source.id,
                            "browser": source.browser,
                            "profileName": source.profile_name,
                        })
                    })
                    .collect::<Vec<_>>();
                self.send_to(w, json!({ "kind": "importSources", "sources": sources }));
            }
            Some("run") => self.run_import(w, msg),
            _ => {}
        }
    }

    fn run_import(&mut self, w: crate::state::WindowId, msg: &Value) {
        if self.is_private_window(w) {
            self.send_import_result(w, None, None, None, vec!["Import is unavailable in private windows".into()]);
            return;
        }
        if self.import_running {
            self.send_import_result(w, None, None, None, vec!["Import already running".into()]);
            return;
        }
        let space_id = self.state.space_of(w);
        if self.state.space(space_id).is_none_or(|space| space.is_agent()) {
            self.send_import_result(w, None, None, None, vec!["Switch to a personal Space to import".into()]);
            return;
        }
        let Some(source_id) = msg["source"].as_str() else {
            self.send_import_result(w, None, None, None, vec!["Select a browser profile to import".into()]);
            return;
        };
        let Some(source) = crate::import::detect().into_iter().find(|source| source.id == source_id) else {
            self.send_import_result(w, None, None, None, vec!["The selected browser profile is no longer available".into()]);
            return;
        };
        let history = msg["history"].as_bool().unwrap_or(false);
        let passwords = msg["passwords"].as_bool().unwrap_or(false);
        let bookmarks = msg["bookmarks"].as_bool().unwrap_or(false);
        let profile_key = self.pw_key_current();
        let space_profile = self.state.space(space_id).and_then(|space| space.profile.clone());
        let browser = source.browser;
        let source_dir = source.dir;
        self.import_running = true;

        let spawn = thread::Builder::new().name("mirage-browser-import".into()).spawn(move || {
            let mut result = WorkerResult { history: None, passwords: None, bookmarks: None, errors: Vec::new() };
            let root_local_state = source_dir.parent().unwrap_or(&source_dir).join("Local State");
            if history {
                match crate::import::read_history(&source_dir, crate::state::now_ms() as i64) {
                    Ok(urls) => result.history = Some(urls),
                    Err(error) => result.errors.push(format_import_error(browser, "History", error)),
                }
            }
            if passwords {
                match crate::import::read_passwords(&source_dir, &root_local_state) {
                    Ok(entries) => result.passwords = Some(entries),
                    Err(error) => result.errors.push(format_import_error(browser, "Passwords", error)),
                }
            }
            if bookmarks {
                match crate::import::read_bookmarks(&source_dir) {
                    Ok(items) => result.bookmarks = Some(items),
                    Err(error) => result.errors.push(format_import_error(browser, "Bookmarks", error)),
                }
            }
            crate::host::post(move |host| host.finish_import(w, browser, profile_key, space_profile, result));
        });
        if let Err(error) = spawn {
            self.import_running = false;
            self.send_import_result(w, None, None, None, vec![format!("Could not start import: {error}")]);
        }
    }

    fn finish_import(
        &mut self,
        w: crate::state::WindowId,
        _browser: &'static str,
        profile_key: String,
        space_profile: Option<String>,
        mut result: WorkerResult,
    ) {
        let passwords = result.passwords.take().map(|(entries, skipped)| {
            let (added, existing) = self.vault(&profile_key).import_entries(entries);
            if self.pw_key_current() == profile_key {
                self.emit_passwords();
            }
            (added, existing, skipped)
        });
        let bookmark_profile = space_profile.unwrap_or_default();
        let bookmarks = result.bookmarks.take().map(|items| {
            match self.bookmarks.import(&bookmark_profile, items) {
                Ok(count) => {
                    if count > 0 {
                        self.emit_bookmarks();
                    }
                    count
                }
                Err(error) => {
                    result.errors.push(format!("Bookmarks: {error}"));
                    0
                }
            }
        });

        if let Some(urls) = result.history.take() {
            self.history.import(profile_key, urls, move |host, count| {
                host.import_running = false;
                host.send_import_result(w, Some(count), passwords, bookmarks, result.errors);
            });
        } else {
            self.import_running = false;
            self.send_import_result(w, None, passwords, bookmarks, result.errors);
        }
    }

    fn send_import_result(
        &mut self,
        w: crate::state::WindowId,
        history: Option<usize>,
        passwords: Option<(usize, usize, usize)>,
        bookmarks: Option<usize>,
        errors: Vec<String>,
    ) {
        self.send_to(
            w,
            json!({
                "kind": "importResult",
                "history": history,
                "passwords": passwords.map(|(added, existing, skipped)| json!({
                    "added": added,
                    "existing": existing,
                    "skipped": skipped,
                })),
                "bookmarks": bookmarks,
                "errors": errors,
            }),
        );
    }
}

fn format_import_error(browser: &str, item: &str, error: String) -> String {
    if error.starts_with("copy failed:") {
        format!("{browser} is running — close it and try again.")
    } else {
        format!("{item}: {error}")
    }
}
