//! Host integration for Mirage's built-in Password Manager:
//! - receives form focus/submit signals from `autofill.js` (strictly origin-checked via `args.Source()`)
//! - drives the trusted chrome UI's Autofill Popover & Save/Update Password prompt
//! - executes autofill only on user selection after re-verifying the active tab's live origin
//! - handles vault CRUD, CSPRNG password generation, and CSV import/export dialogs.

use serde_json::{json, Value};
use std::path::PathBuf;
use windows::core::{w, HSTRING, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;

use super::{defer, Host};
use crate::passwords::{self, PendingPrompt};
use crate::state::{AgentSpace, TabId, WindowId};

pub const AUTOFILL_SCRIPT: &str = include_str!("autofill.js");

fn should_suppress_password_capture(agent: Option<&AgentSpace>) -> bool {
    agent.is_some_and(|agent| agent.ownership == "agent")
}

fn pick_open_csv(hwnd: HWND) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC { pszName: w!("CSV Files (*.csv)"), pszSpec: w!("*.csv") }];
        let _ = dlg.SetFileTypes(&filter);
        let _ = dlg.SetTitle(w!("Import Passwords from CSV"));
        dlg.Show(Some(hwnd)).ok()?;
        let item = dlg.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as _));
        path
    }
}

fn pick_save_csv(hwnd: HWND) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC { pszName: w!("CSV File (*.csv)"), pszSpec: w!("*.csv") }];
        let _ = dlg.SetFileTypes(&filter);
        let _ = dlg.SetDefaultExtension(w!("csv"));
        let _ = dlg.SetFileName(w!("mirage-passwords.csv"));
        let _ = dlg.SetTitle(w!("Export Passwords to CSV"));
        dlg.Show(Some(hwnd)).ok()?;
        let item = dlg.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as _));
        path
    }
}

impl Host {
    pub fn emit_passwords(&mut self) {
        for w in self.wins.keys().copied().collect::<Vec<_>>() {
            let Some(space) = self.state.space(self.state.space_of(w)) else { continue };
            let name = self.state.profile_name(&space.profile);
            let key = space.profile.clone().unwrap_or_default();
            let vault = self.vault(&key).public_snapshot();
            self.send_to(w, json!({
                "kind": "passwords",
                "vault": vault,
                "profile": key,
                "profileName": name,
            }));
        }
    }

    pub fn dismiss_autofill(&mut self, w: WindowId) {
        if self.win_mut(w).and_then(|win| win.autofill_tab.take()).is_some() {
            self.send_to(w, json!({ "kind": "autofill", "open": false }));
        }
    }

    pub fn dismiss_autofill_for_tab(&mut self, tab: TabId) {
        let w = self.win_of_tab(tab);
        if self.win(w).is_some_and(|win| win.autofill_tab == Some(tab)) {
            self.dismiss_autofill(w);
        }
    }

    /// Handles `autofill.js` events from a web page (`source` is verified by WebView2 `args.Source()`).
    pub fn on_page_password_event(&mut self, tab: TabId, source: &str, json_str: &str) {
        let w = self.win_of_tab(tab);
        if !(source.starts_with("https://") || source.starts_with("http://")) {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Value>(json_str) else { return };
        if self.state.window_of_tab(tab) == Some(w) {
            self.focus_from_window(w);
        }
        let agent_owns_space = self
            .state
            .tab(tab)
            .and_then(|tab| self.state.space(tab.space))
            .is_some_and(|space| should_suppress_password_capture(space.agent.as_ref()));
        if agent_owns_space {
            self.pw_identifiers.remove(&tab);
        }
        match msg["miragePw"].as_str() {
            Some("blur") => {
                // Ignore page blur if the user is actively pressing Mirage's UI overlay (e.g. clicking Autofill!).
                if self.win(w).is_some_and(|win| win.input.capture == Some(super::Target::Ui)) {
                    return;
                }
                if self.state.window_of_tab(tab) == Some(w) {
                    self.dismiss_autofill_for_tab(tab);
                }
            }
            Some("focus") => {
                if self.state.window_of_tab(tab) != Some(w) {
                    return;
                }
                let Some((vl, vt)) = self.views.get(&tab).map(|v| (v.rect.left, v.rect.top)) else { return };
                let field = msg["field"].as_str().unwrap_or("password");
                let rect: [f64; 4] = serde_json::from_value(msg["rect"].clone()).unwrap_or([0.0, 0.0, 180.0, 32.0]);
                let key = self.pw_key_tab(tab);
                let matches: Vec<_> = self
                    .vault(&key)
                    .for_url(source)
                    .into_iter()
                    .map(|c| json!({ "id": c.id, "username": c.username, "host": c.host }))
                    .collect();
                let suggest_new = field == "new-password";
                if matches.is_empty() && !suggest_new {
                    self.dismiss_autofill_for_tab(tab);
                    return;
                }
                let scale = self.win(w).map_or(1.0, |win| win.scale);
                let page_x = vl as f64 / scale;
                let page_y = vt as f64 / scale;
                let x = (page_x + rect[0]).max(8.0);
                let input_top = page_y + rect[1];
                let y = (input_top + rect[3] + 4.0).max(44.0);
                let width = rect[2].clamp(220.0, 320.0);
                // The UI reports actual overlay bounds after clamping or flipping the menu.
                if let Some(win) = self.win_mut(w) {
                    win.autofill_tab = Some(tab);
                }
                self.send_for_tab(tab, json!({
                    "kind": "autofill",
                    "open": true,
                    "tab": tab,
                    "x": x,
                    "y": y,
                    "inputTop": input_top,
                    "width": width,
                    "field": field,
                    "items": matches,
                    "suggest": suggest_new,
                }));
            }
            Some("identifier") => {
                if agent_owns_space {
                    return;
                }
                if self.is_private_tab(tab) {
                    return;
                }
                let username: String = msg["username"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(256)
                    .collect();
                if username.is_empty() {
                    return;
                }
                let Some((origin, host)) = crate::passwords::normalize_site(source) else { return };
                let Some((scheme, _)) = origin.split_once("://") else { return };
                self.pw_identifiers.insert(
                    tab,
                    (scheme.to_string(), host, username, crate::state::now_ms()),
                );
            }
            Some("submit") => {
                self.dismiss_autofill_for_tab(tab);
                if agent_owns_space || self.is_private_tab(tab) || !self.state.settings.save_passwords {
                    return;
                }
                let mut username = msg["username"].as_str().unwrap_or("").trim().to_string();
                let password = msg["password"].as_str().unwrap_or("");
                if username.is_empty() {
                    if let Some((origin, page_host)) = crate::passwords::normalize_site(source) {
                        if let Some((page_scheme, _)) = origin.split_once("://") {
                            if let Some((id_scheme, id_host, id_username, timestamp)) = self.pw_identifiers.get(&tab) {
                                let age_ms = crate::state::now_ms().saturating_sub(*timestamp);
                                if crate::passwords::identifier_matches_for_scheme(
                                    id_scheme,
                                    id_host,
                                    page_scheme,
                                    &page_host,
                                    age_ms,
                                ) {
                                    username = id_username.clone();
                                }
                            }
                        }
                    }
                }
                let key = self.pw_key_tab(tab);
                let prompt = self.vault(&key).check_submission(source, &username, password);
                if let Some(prompt) = prompt {
                    self.pw_identifiers.remove(&tab);
                    self.send_for_tab(tab, json!({
                        "kind": "pwPrompt",
                        "open": true,
                        "update": prompt.existing_id.is_some(),
                        "host": prompt.host,
                        "origin": prompt.origin,
                        "username": prompt.username,
                        "password": prompt.password,
                    }));
                    self.vaults.values_mut().for_each(|v| v.pending = None);
                    self.vault(&key).pending = Some(prompt);
                }
            }
            _ => {}
        }
    }

    fn execute_fill_in_tab(&mut self, tab: TabId, username: &str, password: &str, generated_only: bool) {
        let Some(v) = self.views.get(&tab) else { return };
        let u_json = serde_json::to_string(username).unwrap_or_else(|_| "\"\"".into());
        let p_json = serde_json::to_string(password).unwrap_or_else(|_| "\"\"".into());
        let js = format!("window.__mirageFillLogin && window.__mirageFillLogin({u_json}, {p_json}, {generated_only})");
        unsafe {
            let _ = v.core.ExecuteScript(&HSTRING::from(js), None);
        }
        let w = self.win_of_tab(tab);
        self.focus(w, super::Target::Tab(tab));
    }

    /// Handles privileged `kind: "password"` commands from Mirage's chrome UI.
    pub fn on_password_ui_message(&mut self, w: WindowId, msg: &Value) {
        match msg["op"].as_str() {
            Some("dismissAutofill") => self.dismiss_autofill(w),
            Some("add") => {
                let site = msg["site"].as_str().unwrap_or("");
                let user = msg["username"].as_str().unwrap_or("");
                let pw = msg["password"].as_str().unwrap_or("");
                if self.vault_current().upsert(site, user, pw).is_some() {
                    self.emit_passwords();
                }
            }
            Some("update") => {
                let Some(id) = msg["id"].as_u64() else { return };
                let site = msg["site"].as_str();
                let user = msg["username"].as_str();
                let pw = msg["password"].as_str();
                if self.vault_current().update(id, site, user, pw) {
                    self.emit_passwords();
                }
            }
            Some("remove") => {
                if let Some(id) = msg["id"].as_u64() {
                    if self.vault_current().remove(id) {
                        self.emit_passwords();
                    }
                }
            }
            Some("reveal") => {
                let Some(id) = msg["id"].as_u64() else { return };
                let purpose = msg["purpose"].as_str().unwrap_or("view");
                let pw = self.vault_current().get(id).map(|c| c.password.clone());
                if let Some(pw) = pw {
                    self.send_to(w, json!({
                        "kind": "pwRevealed",
                        "id": id,
                        "purpose": purpose,
                        "password": pw,
                    }));
                }
            }
            Some("autofill") => {
                self.dismiss_autofill(w);
                let Some(cred_id) = msg["id"].as_u64() else { return };
                let Some(tab) = self.visible_tab(w) else { return };
                // Re-verify the active tab's live top-level URL before injecting credentials!
                let live_url = self.views.get(&tab).and_then(|v| unsafe {
                    let mut p = PWSTR::null();
                    v.core.Source(&mut p).ok()?;
                    Some(webview2_com::take_pwstr(p))
                });
                let key = self.pw_key_tab(tab);
                let Some((user, pw)) = live_url.and_then(|u| {
                    let c = self.vault(&key).get(cred_id)?;
                    passwords::matches_url(c, &u).then(|| (c.username.clone(), c.password.clone()))
                }) else {
                    return;
                };
                self.vault(&key).touch_used(cred_id);
                self.execute_fill_in_tab(tab, &user, &pw, false);
                self.emit_passwords();
            }
            Some("generate") => {
                let len = msg["length"].as_u64().unwrap_or(18) as usize;
                let symbols = msg["symbols"].as_bool().unwrap_or(true);
                let pw = passwords::generate_password(len, symbols);
                self.send_to(w, json!({ "kind": "pwGenerated", "password": pw }));
            }
            Some("fillGenerated") => {
                self.dismiss_autofill(w);
                let Some(tab) = self.visible_tab(w) else { return };
                let pw = passwords::generate_password(18, true);
                let live_url = self.views.get(&tab).and_then(|v| unsafe {
                    let mut p = PWSTR::null();
                    v.core.Source(&mut p).ok()?;
                    Some(webview2_com::take_pwstr(p))
                });
                self.execute_fill_in_tab(tab, "", &pw, true);
                if let Some((origin, host)) = live_url.as_deref().and_then(passwords::normalize_site) {
                    let key = self.pw_key_tab(tab);
                    self.vaults.values_mut().for_each(|v| v.pending = None);
                    self.vault(&key).pending = Some(PendingPrompt {
                        origin: origin.clone(),
                        host: host.clone(),
                        username: String::new(),
                        password: pw.clone(),
                        existing_id: None,
                    });
                    self.send_for_tab(tab, json!({
                        "kind": "pwPrompt",
                        "open": true,
                        "update": false,
                        "host": host,
                        "origin": origin,
                        "username": "",
                        "password": pw,
                    }));
                }
            }
            Some("promptSave") => {
                let key = self.pw_key_pending();
                let Some(p) = self.vault(&key).pending.take() else { return };
                let user = msg["username"].as_str().unwrap_or(&p.username);
                let pw = msg["password"].as_str().unwrap_or(&p.password);
                if let Some(existing_id) = p.existing_id {
                    self.vault(&key).update(existing_id, Some(&p.origin), Some(user), Some(pw));
                } else {
                    self.vault(&key).upsert(&p.origin, user, pw);
                }
                self.send_to(w, json!({ "kind": "pwPrompt", "open": false }));
                self.emit_passwords();
            }
            Some("promptNever") => {
                let key = self.pw_key_pending();
                if let Some(p) = self.vault(&key).pending.take() {
                    self.vault(&key).add_never_save(&p.origin);
                    self.send_to(w, json!({ "kind": "pwPrompt", "open": false }));
                    self.emit_passwords();
                }
            }
            Some("promptDismiss") => {
                let key = self.pw_key_pending();
                self.vault(&key).pending = None;
                self.send_to(w, json!({ "kind": "pwPrompt", "open": false }));
            }
            Some("allowHost") => {
                if let Some(host) = msg["host"].as_str() {
                    self.vault_current().remove_never_save(host);
                    self.emit_passwords();
                }
            }
            Some("importCsv") => {
                let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
                super::run_unborrowed(move || {
                    if let Some(path) = pick_open_csv(hwnd) {
                        // Reading the file off-borrow keeps the modal-free path short.
                        let text = std::fs::read_to_string(&path).ok();
                        defer(move |h| {
                            if let Some(text) = text {
                                let count = h.vault_current().import_csv(&text);
                                h.emit_passwords();
                                h.send_to(w, json!({ "kind": "pwImported", "count": count }));
                            }
                        });
                    }
                });
            }
            Some("exportCsv") => {
                let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
                let csv = self.vault_current().export_csv();
                super::run_unborrowed(move || {
                    if let Some(path) = pick_save_csv(hwnd) {
                        defer(move |h| {
                            if std::fs::write(&path, csv).is_ok() {
                                h.send_to(w, json!({ "kind": "pwExported", "path": path.display().to_string() }));
                            }
                        });
                    }
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_capture_is_suppressed_only_while_the_agent_owns_the_space() {
        assert!(!should_suppress_password_capture(None));

        let mut agent = AgentSpace::default();
        assert!(should_suppress_password_capture(Some(&agent)));

        agent.ownership = "agentDelegatedToUser".into();
        agent.reason = Some("manual_takeover".into());
        assert!(!should_suppress_password_capture(Some(&agent)));
    }
}
