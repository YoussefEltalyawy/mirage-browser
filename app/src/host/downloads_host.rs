//! Download manager host side: WebView2 DownloadStarting on every tab webview,
//! the save-location dialog, operation tracking and the UI op bridge.
//! Agent-profile tabs with an active setDownloadBehavior stay on the CDP path
//! (agent::cdp::download_starting); everything else lands here.

use std::path::{Path, PathBuf};

use serde_json::json;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{BytesReceivedChangedEventHandler, EstimatedEndTimeChangedEventHandler, StateChangedEventHandler};
use windows::core::{w, HSTRING, Interface, PCWSTR, PWSTR, BOOL};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::{defer, Host};
use crate::downloads::{self, DlState, Download};
use crate::state::{Action, TabId};

fn take(p: PWSTR) -> String {
    webview2_com::take_pwstr(p)
}

fn pwstr_of(f: impl FnOnce(&mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    f(&mut p).map(|_| take(p)).unwrap_or_default()
}

/// Effective download directory: the custom setting or the user's Downloads
/// known folder.
pub fn download_dir(settings: &crate::state::Settings) -> PathBuf {
    let custom = settings.download_dir.trim();
    if !custom.is_empty() {
        return PathBuf::from(custom);
    }
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None)
            .ok()
            .map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as _));
                PathBuf::from(s)
            })
            .unwrap_or_else(std::env::temp_dir)
    }
}

/// IFileSaveDialog for "ask where to save". Returns the chosen file path.
fn pick_save_file(hwnd: HWND, suggested: &str, dir: &Path) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetFileName(&HSTRING::from(suggested));
        if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None) {
            let _ = dlg.SetFolder(&folder);
        }
        dlg.Show(Some(hwnd)).ok()?;
        let item = dlg.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as _));
        path
    }
}

/// Folder picker for Settings -> Downloads (same dialog as screenshots).
fn pick_folder(hwnd: HWND, initial: &Path) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dlg.GetOptions().unwrap_or_default();
        let _ = dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST);
        let _ = dlg.SetTitle(w!("Choose Download Folder"));
        if initial.exists() {
            if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(initial.as_os_str()), None) {
                let _ = dlg.SetFolder(&folder);
            }
        }
        dlg.Show(Some(hwnd)).ok()?;
        let item = dlg.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as _));
        path
    }
}

fn interrupt_reason(r: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> &'static str {
    match r {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => "Canceled",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => "Paused",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN => "Interrupted",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => "Disk full",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => "Access denied",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE => "File too large",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => "Blocked as unsafe",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY => "Blocked by policy",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED => "Network error",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH => "Server error",
        _ => "Download failed",
    }
}

impl Host {
    pub fn emit_downloads(&self) {
        let mut list = self.downloads.clone();
        // Lazily flag completed files that vanished from disk.
        for d in &mut list {
            if d.state == DlState::Completed && !d.path.is_empty() && !d.deleted {
                if !Path::new(&d.path).exists() {
                    d.deleted = true;
                }
            }
        }
        self.broadcast(json!({
            "kind": "downloads",
            "list": list,
            "dir": download_dir(&self.state.settings).display().to_string(),
        }));
        // Persist any deleted flags discovered above.
        if list.iter().any(|d| d.deleted) {
            downloads::save(&list);
        }
    }

    fn refresh_download(&mut self, id: u64, immediate: bool) {
        let now = crate::state::now_ms();
        if immediate {
            self.download_emit_at.remove(&id);
        } else if self.download_emit_at.get(&id).map_or(false, |t| now.saturating_sub(*t) < 250) {
            return;
        }
        self.download_emit_at.insert(id, now);
        self.emit_downloads();
    }

    pub(super) fn tab_has_active_download(&self, tab: TabId) -> bool {
        self.downloads
            .iter()
            .any(|d| d.tab == tab && matches!(d.state, DlState::InProgress | DlState::Paused))
    }

    fn close_parked_if_idle(&mut self, tab: TabId) {
        if self.tab_has_active_download(tab) {
            return;
        }
        let Some(view) = self.parked_views.remove(&tab) else { return };
        let layer = self.win(view.win).map(|win| win.tabs_layer.clone());
        if let Some(layer) = layer {
            view.close(&layer);
        } else {
            view.close_detached();
        }
        eprintln!("[downloads] released parked source tab {tab}");
    }

    fn sync_tab_downloading(&mut self, tab: TabId) {
        let on = self.tab_has_active_download(tab);
        if self.state.tab(tab).is_some_and(|t| t.downloading != on) {
            self.dispatch(Action::SetTabDownloading { id: tab, on });
        }
        self.close_parked_if_idle(tab);
    }

    /// WebView2 DownloadStarting for every tab. Agent-profile tabs with an
    /// active setDownloadBehavior stay on the CDP emulation path; everything
    /// else is managed here. `deferral` was taken synchronously in the event
    /// callback.
    pub fn download_starting(&mut self, tab: TabId, args: ICoreWebView2DownloadStartingEventArgs, deferral: Option<ICoreWebView2Deferral>) {
        self.download_nav.insert(tab, crate::state::now_ms());
        let agent_routed = self
            .state
            .tab(tab)
            .and_then(|t| self.state.space(t.space))
            .is_some_and(|s| crate::state::is_agent_profile(&s.profile))
            && (self.agent.download_dir.is_some() || self.agent.download_denied);
        if agent_routed {
            return crate::agent::cdp::download_starting(self, tab, args, deferral);
        }
        let Some(t) = self.state.tab(tab) else { return };
        let space = t.space;
        if let Some(v) = self.views.get(&tab) {
            unsafe {
                if let Ok(w9) = v.core.cast::<ICoreWebView2_9>() {
                    let mut open = BOOL(0);
                    if w9.IsDefaultDownloadDialogOpen(&mut open).is_ok() && open.as_bool() {
                        let _ = w9.CloseDefaultDownloadDialog();
                    }
                }
            }
        }
        let profile = self.state.space(space).and_then(|s| s.profile.clone());
        // SetHandled was already applied synchronously in the event callback.
        unsafe {
            let _ = args.SetHandled(true);
        }
        unsafe {
            let op = match args.DownloadOperation() {
                Ok(o) => o,
                Err(_) => {
                    if let Some(d) = &deferral { let _ = d.Complete(); }
                    return;
                }
            };
            let url = pwstr_of(|p| op.Uri(p));
            let cd = pwstr_of(|p| op.ContentDisposition(p));
            let mime = pwstr_of(|p| op.MimeType(p));
            let suggested = crate::agent::cdp::suggested_filename(&cd, &url);
            crate::agent::activity::download(self, tab, &suggested, false);
            let dir = download_dir(&self.state.settings);
            let _ = std::fs::create_dir_all(&dir);

            // Destination: ask via IFileSaveDialog, else dedup into the folder.
            if self.state.settings.download_ask {
                // The save dialog is MODAL: shown with HOST unborrowed (run_unborrowed)
                // so its message pump can paint and pump deferred work re-entrantly.
                // The deferral keeps the download waiting; without one we can't hold it.
                let Some(deferral) = deferral else {
                    let _ = op.Cancel();
                    return;
                };
                let Some(hwnd) = self.win(self.win_of_tab(tab)).map(|win| win.hwnd) else { return };
                super::run_unborrowed(move || {
                    let chosen = pick_save_file(hwnd, &suggested, &dir);
                    defer(move |h| h.finish_download_starting(tab, space, profile, args, op, url, mime, Some(deferral), chosen));
                });
                return;
            }
            let mut taken = downloads::dir_names(&dir);
            taken.extend(self.downloads.iter().filter(|d| !d.state.terminal()).map(|d| {
                Path::new(&d.path).file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned()
            }));
            let name = downloads::dedup_name(&taken, &suggested);
            let target = Some(dir.join(name));
            self.finish_download_starting(tab, space, profile, args, op, url, mime, deferral, target);
        }
    }

    /// Second half of `download_starting`, shared by the ask (post-dialog) and the
    /// direct paths: cancel when the user aborted the save dialog, otherwise set the
    /// result file, complete the deferral, register the entry and wire progress events.
    #[allow(clippy::too_many_arguments)]
    fn finish_download_starting(
        &mut self,
        tab: TabId,
        space: crate::state::SpaceId,
        profile: Option<String>,
        args: ICoreWebView2DownloadStartingEventArgs,
        op: ICoreWebView2DownloadOperation,
        url: String,
        mime: String,
        deferral: Option<ICoreWebView2Deferral>,
        chosen: Option<PathBuf>,
    ) {
        unsafe {
            let Some(path) = chosen else {
                let _ = op.Cancel();
                if let Some(d) = &deferral { let _ = d.Complete(); }
                return;
            };
            let hr = args.SetResultFilePath(&HSTRING::from(path.as_os_str()));
            let _ = hr;
            // Release the download before subscribing: subscribing to the operation's
            // events while the deferral is still open leaves the operation wedged
            // IN_PROGRESS forever (observed live: file fully written, State()=0, no
            // events). The re-arming poll below folds in fast completions instead.
            if let Some(dfr) = &deferral { let _ = dfr.Complete(); }

            // Chromium auto-retries failed downloads; collapse a retry of the
            // same URL into the previous entry instead of stacking rows.
            // The retry's DownloadStarting can arrive before the previous
            // attempt's StateChanged, so match any recent non-completed entry
            // for the same URL (concurrent same-URL downloads are rare and the
            // file-name dedup makes collapsing harmless).
            let retry_idx = self.downloads.iter().position(|d| {
                d.url == url
                    && d.state != DlState::Completed
                    && crate::state::now_ms().saturating_sub(d.started) < 15_000
            });
            let retry_tab = retry_idx.map(|i| self.downloads[i].tab);
            let (id, is_retry) = match retry_idx {
                Some(i) => (self.downloads[i].id, true),
                None => {
                    self.next_download_id += 1;
                    (self.next_download_id, false)
                }
            };
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("download").to_owned();
            let mut d = Download {
                id,
                url: url.clone(),
                name,
                path: path.to_string_lossy().into_owned(),
                mime,
                total: -1,
                received: 0,
                state: DlState::InProgress,
                reason: String::new(),
                started: crate::state::now_ms(),
                est_end: String::new(),
                tab,
                space,
                profile,
                deleted: false,
            };
            // Seed progress fields.
            let mut total = 0i64;
            let _ = op.TotalBytesToReceive(&mut total);
            if total > 0 { d.total = total; }
            let mut received = 0i64;
            let _ = op.BytesReceived(&mut received);
            d.received = received;
            d.est_end = pwstr_of(|p| op.EstimatedEndTime(p));

            // Progress/state events -> entry updates + throttled UI emits.
            {
                let mut token = 0i64;
                let op1 = op.clone();
                let _ = op.add_BytesReceivedChanged(
                    &BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
                        let o = op1.clone();
                        defer(move |h| h.download_progress(id, &o, false));
                        Ok(())
                    })),
                    &mut token,
                );
                let op2 = op.clone();
                let _ = op.add_EstimatedEndTimeChanged(
                    &EstimatedEndTimeChangedEventHandler::create(Box::new(move |_, _| {
                        let o = op2.clone();
                        defer(move |h| h.download_est_end(id, &o));
                        Ok(())
                    })),
                    &mut token,
                );
                let op3 = op.clone();
                let _ = op.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |_, _| {
                        let o = op3.clone();
                        defer(move |h| h.download_state_changed(id, &o));
                        Ok(())
                    })),
                    &mut token,
                );
            }

            if is_retry {
                if let Some(i) = retry_idx {
                    self.downloads.remove(i);
                }
            }
            self.downloads.insert(0, d);
            self.download_ops.insert(id, op.clone());
            self.download_emit_at.remove(&id);
            self.sync_tab_downloading(tab);
            if let Some(retry_tab) = retry_tab.filter(|retry_tab| *retry_tab != tab) {
                self.sync_tab_downloading(retry_tab);
            }
            self.emit_downloads();
            downloads::save(&self.downloads);
            if self.state.settings.download_open_panel {
                self.broadcast(json!({ "kind": "ui-action", "name": "downloads-panel" }));
            }

            // It may already be done (tiny files): fold that in right away.
            self.download_state_changed(id, &op);
            // Safety net: poll while anything is in progress. If the WV2
            // events fire this is redundant; if they don't (observed on some
            // runtimes when subscribed before the deferral completes) the poll
            // still drives every download to completion.
            self.arm_download_poll();
        }
    }

    /// Re-arming poll: while any download is in progress, refresh it from the
    /// operation objects directly and schedule the next pass.
    fn arm_download_poll(&mut self) {
        if self.download_poll_armed {
            return;
        }
        self.download_poll_armed = true;
        self.after(500, |h| h.download_poll());
    }

    fn download_poll(&mut self) {
        self.download_poll_armed = false;
        let active: Vec<u64> = self
            .downloads
            .iter()
            .filter(|d| d.state == DlState::InProgress || d.state == DlState::Paused)
            .map(|d| d.id)
            .collect();
        for id in active {
            if let Some(op) = self.download_ops.get(&id).cloned() {
                self.download_state_changed(id, &op);
            }
        }
        if self.downloads.iter().any(|d| d.state == DlState::InProgress) {
            self.arm_download_poll();
        }
    }

    /// BytesReceivedChanged: refresh counters, throttled emit.
    fn download_progress(&mut self, id: u64, op: &ICoreWebView2DownloadOperation, _force: bool) {
        unsafe {
            let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) else { return };
            let _ = op.BytesReceived(&mut d.received);
            let mut total = 0i64;
            if op.TotalBytesToReceive(&mut total).is_ok() && total > 0 {
                d.total = total;
            }
            if d.state == DlState::InProgress || d.state == DlState::Paused {
                self.refresh_download(id, false);
            }
        }
    }

    fn download_est_end(&mut self, id: u64, op: &ICoreWebView2DownloadOperation) {
        unsafe {
            let est = pwstr_of(|p| op.EstimatedEndTime(p));
            if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                d.est_end = est;
            }
            self.refresh_download(id, false);
        }
    }

    /// StateChanged: map WV2 state + interrupt reason onto the entry.
    fn download_state_changed(&mut self, id: u64, op: &ICoreWebView2DownloadOperation) {
        unsafe {
            let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
            let _ = op.State(&mut state);
            let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE;
            let _ = op.InterruptReason(&mut reason);
            let mut received = 0i64;
            let _ = op.BytesReceived(&mut received);
            let mut total = 0i64;
            let _ = op.TotalBytesToReceive(&mut total);

            let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) else { return };
            d.received = received;
            if total > 0 { d.total = total; }
            match state {
                COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => {
                    d.state = DlState::Completed;
                    d.reason.clear();
                }
                COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => {
                    // WV2 models Pause() as an interrupt with USER_PAUSED; the
                    // operation stays resumable via Resume().
                    d.state = match reason {
                        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
                        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE => DlState::Canceled,
                        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => DlState::Paused,
                        _ => DlState::Failed,
                    };
                    d.reason = if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
                        String::new()
                    } else {
                        interrupt_reason(reason).to_owned()
                    };
                }
                _ => {}
            }
            // WV2 quirk: when the download finishes while the deferral is still
            // open (tiny files), the operation's state machine can wedge at
            // IN_PROGRESS even though every byte arrived. Fold byte-completion in.
            if d.state == DlState::InProgress && d.total > 0 && d.received >= d.total {
                d.state = DlState::Completed;
                d.reason.clear();
            }
            let terminal = d.state.terminal();
            let tab = d.tab;
            self.refresh_download(id, true);
            if terminal {
                self.download_ops.remove(&id);
                self.download_emit_at.remove(&id);
                downloads::save(&self.downloads);
            }
            self.sync_tab_downloading(tab);
        }
    }

    /// UI -> host download ops and folder pickers.
    pub fn on_download_message(&mut self, w: crate::state::WindowId, msg: &serde_json::Value) {
        match msg["op"].as_str() {
            Some("pickDir") => {
                let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
                let current = download_dir(&self.state.settings);
                super::run_unborrowed(move || {
                    if let Some(chosen) = pick_folder(hwnd, &current) {
                        defer(move |h| {
                            h.focus_from_window(w);
                            h.dispatch(Action::UpdateSettings {
                                patch: json!({ "downloadDir": chosen.display().to_string() }),
                            });
                            h.emit_downloads();
                        });
                    }
                });
            }
            Some("openDir") => {
                let dir = download_dir(&self.state.settings);
                let _ = std::fs::create_dir_all(&dir);
                unsafe {
                    let path = HSTRING::from(dir.as_os_str());
                    ShellExecuteW(None, w!("open"), &path, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                }
            }
            Some("pause") | Some("resume") | Some("cancel") => {
                let op = msg["op"].as_str().unwrap_or("").to_owned();
                let id = msg["id"].as_u64().unwrap_or(0);
                let tab = self.downloads.iter().find(|d| d.id == id).map(|d| d.tab);
                if let Some(dlop) = self.download_ops.get(&id).cloned() {
                    unsafe {
                        match op.as_str() {
                            "pause" => { let _ = dlop.Pause(); }
                            "resume" => { let _ = dlop.Resume(); }
                            _ => { let _ = dlop.Cancel(); }
                        }
                    }
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        match op.as_str() {
                            "pause" => d.state = DlState::Paused,
                            "resume" => d.state = DlState::InProgress,
                            _ => {} // cancel lands via StateChanged
                        }
                    }
                    self.refresh_download(id, true);
                    if let Some(tab) = tab {
                        self.sync_tab_downloading(tab);
                    }
                }
            }
            Some("retry") => self.download_retry(msg["id"].as_u64().unwrap_or(0)),
            Some("open") => {
                let id = msg["id"].as_u64().unwrap_or(0);
                if let Some(d) = self.downloads.iter().find(|d| d.id == id).cloned() {
                    if Path::new(&d.path).exists() {
                        unsafe {
                            ShellExecuteW(None, w!("open"), &HSTRING::from(d.path.as_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                        }
                    } else {
                        self.mark_deleted(id);
                    }
                }
            }
            Some("showInFolder") => {
                let id = msg["id"].as_u64().unwrap_or(0);
                if let Some(d) = self.downloads.iter().find(|d| d.id == id).cloned() {
                    if Path::new(&d.path).exists() {
                        let sel = format!("/select,\"{}\"", d.path);
                        unsafe {
                            ShellExecuteW(None, w!("open"), w!("explorer.exe"), &HSTRING::from(sel.as_str()), PCWSTR::null(), SW_SHOWNORMAL);
                        }
                    } else {
                        self.mark_deleted(id);
                    }
                }
            }
            Some("remove") => {
                let id = msg["id"].as_u64().unwrap_or(0);
                if let Some(tab) = self.downloads.iter().find(|d| d.id == id).map(|d| d.tab) {
                    if let Some(op) = self.download_ops.remove(&id) {
                        unsafe { let _ = op.Cancel(); }
                    }
                    self.download_emit_at.remove(&id);
                    self.downloads.retain(|d| d.id != id);
                    self.sync_tab_downloading(tab);
                    self.emit_downloads();
                    downloads::save(&self.downloads);
                }
            }
            Some("clearCompleted") => {
                self.downloads.retain(|d| d.state != DlState::Completed);
                self.emit_downloads();
                downloads::save(&self.downloads);
            }
            Some("clearAll") => {
                let tabs: Vec<_> = self.downloads.iter().map(|d| d.tab).collect();
                for (_, op) in self.download_ops.drain() {
                    unsafe { let _ = op.Cancel(); }
                }
                self.download_emit_at.clear();
                self.downloads.clear();
                self.emit_downloads();
                downloads::save(&self.downloads);
                for tab in tabs {
                    self.sync_tab_downloading(tab);
                }
            }
            _ => {}
        }
    }

    fn mark_deleted(&mut self, id: u64) {
        if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
            d.deleted = true;
        }
        self.emit_downloads();
        downloads::save(&self.downloads);
    }

    /// Retry: re-request the URL. Simplest robust route is navigating the
    /// originating tab (its profile keeps cookies/referer context); if that
    /// webview is gone, open a background tab in the same space+profile.
    fn download_retry(&mut self, id: u64) {
        let Some(d) = self.downloads.iter().find(|d| d.id == id).cloned() else { return };
        if let Some(v) = self.views.get(&d.tab) {
            unsafe {
                let _ = v.core.Navigate(&HSTRING::from(d.url.as_str()));
            }
            return;
        }
        if self.state.tab(d.tab).is_some() || self.state.space(d.space).is_some() {
            self.dispatch(Action::AgentNewTab { space: d.space, url: d.url });
        }
    }
}
