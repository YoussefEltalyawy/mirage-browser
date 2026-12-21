use super::{post, Host};
use crate::update::{self, AvailableUpdate};
use serde_json::{json, Value};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const CHECK_INTERVAL_MS: u32 = 12 * 60 * 60 * 1000;

impl Host {
    fn app_update_message(&self) -> Value {
        json!({
            "kind": "appUpdate",
            "status": self.app_update.status(),
            "version": env!("CARGO_PKG_VERSION"),
            "available": self.app_update.available.as_ref().map(|item| item.manifest.version.as_str()),
            "availableSize": self.app_update.available.as_ref().map(|item| item.manifest.size),
            "staged": self.app_update.staged_version(),
            "error": self.app_update.persisted.error.as_deref(),
            "checkedAt": self.app_update.persisted.checked_at,
            "installed": self.app_update.installed,
            "configured": self.app_update.configured,
            "downloaded": self.app_update.progress.map(|(downloaded, _)| downloaded),
            "total": self.app_update.progress.and_then(|(_, total)| total),
        })
    }

    pub fn emit_app_update_to(&self, window: crate::state::WindowId) {
        self.send_to(window, self.app_update_message());
    }

    fn emit_app_update(&self) {
        self.broadcast(self.app_update_message());
    }

    pub fn schedule_app_update_check(&mut self, delay_ms: u32) {
        if !self.app_update.installed
            || !self.app_update.configured
            || self.app_update.status() == "ready"
        {
            return;
        }
        self.after(delay_ms, |host| {
            host.check_app_update();
            host.schedule_app_update_check(CHECK_INTERVAL_MS);
        });
    }

    pub fn check_app_update(&mut self) {
        if !self.app_update.installed
            || !self.app_update.configured
            || self.app_update.checking
            || self.app_update.downloading
            || self.app_update.status() == "ready"
        {
            self.emit_app_update();
            return;
        }
        self.app_update.checking = true;
        self.app_update.persisted.error = None;
        self.emit_app_update();
        thread::spawn(|| {
            let result = update::check_latest();
            post(move |host| host.finish_app_update_check(result));
        });
    }

    fn finish_app_update_check(&mut self, result: Result<Option<AvailableUpdate>, String>) {
        self.app_update.checking = false;
        self.app_update.persisted.checked_at = Some(crate::state::now_ms());
        let notice = match result {
            Ok(Some(available)) => {
                self.clear_broken_staged();
                let version = available.manifest.version.clone();
                self.app_update.available = Some(available);
                self.app_update.persisted.error = None;
                Some(("available", version))
            }
            Ok(None) => {
                self.clear_broken_staged();
                self.app_update.available = None;
                self.app_update.persisted.error = None;
                None
            }
            Err(error) => {
                self.app_update.persisted.error = Some(error);
                None
            }
        };
        if let Err(error) = update::save_state(&self.app_update.persisted) {
            self.app_update.persisted.error = Some(error);
        }
        self.emit_app_update();
        if let Some((phase, version)) = notice {
            self.send_to(
                self.state.focused_window,
                json!({ "kind": "appUpdateNotice", "version": version, "phase": phase }),
            );
        }
    }

    fn clear_broken_staged(&mut self) {
        if self.app_update.has_ready_update() {
            return;
        }
        let newer_staged = self
            .app_update
            .persisted
            .staged
            .as_deref()
            .is_some_and(|version| {
                crate::ext::update::version_newer(version, env!("CARGO_PKG_VERSION"))
            });
        if newer_staged
            || (self.app_update.persisted.staged.is_none()
                && self.app_update.persisted.dir.is_some())
        {
            self.app_update.persisted.staged = None;
            self.app_update.persisted.dir = None;
        }
    }

    pub fn download_app_update(&mut self) {
        if !self.app_update.installed
            || !self.app_update.configured
            || self.app_update.checking
            || self.app_update.downloading
            || self.app_update.status() == "ready"
        {
            self.emit_app_update();
            return;
        }
        let Some(available) = self.app_update.available.clone() else {
            self.emit_app_update();
            return;
        };
        self.app_update.downloading = true;
        self.app_update.progress = Some((0, Some(available.manifest.size)));
        self.app_update.persisted.error = None;
        self.emit_app_update();
        thread::spawn(move || {
            let mut last_progress_post = None;
            let mut latest_progress = None;
            let result = update::download_and_stage(&available, &mut |downloaded, total| {
                let progress = (downloaded, total);
                latest_progress = Some(progress);
                if last_progress_post.as_ref().map_or(true, |posted: &Instant| {
                    posted.elapsed() >= Duration::from_millis(500)
                }) {
                    last_progress_post = Some(Instant::now());
                    Self::post_app_update_progress(progress);
                }
            });
            if let Some(progress) = latest_progress {
                Self::post_app_update_progress(progress);
            }
            post(move |host| host.finish_app_update_download(result));
        });
    }

    fn post_app_update_progress(progress: (u64, Option<u64>)) {
        post(move |host| {
            if host.app_update.downloading {
                host.app_update.progress = Some(progress);
                host.emit_app_update();
            }
        });
    }

    fn finish_app_update_download(
        &mut self,
        result: Result<(String, std::path::PathBuf), String>,
    ) {
        self.app_update.downloading = false;
        self.app_update.progress = None;
        let notice = match result {
            Ok((version, dir)) => {
                self.app_update.available = None;
                self.app_update.persisted.staged = Some(version.clone());
                self.app_update.persisted.dir = Some(dir);
                self.app_update.persisted.error = None;
                Some(version)
            }
            Err(error) => {
                self.app_update.persisted.error = Some(error);
                None
            }
        };
        if let Err(error) = update::save_state(&self.app_update.persisted) {
            self.app_update.persisted.error = Some(error);
        }
        self.emit_app_update();
        if let Some(version) = notice {
            self.send_to(
                self.state.focused_window,
                json!({ "kind": "appUpdateNotice", "version": version, "phase": "ready" }),
            );
        }
    }

    pub fn on_app_update_message(&mut self, message: &Value) {
        match message["op"].as_str() {
            Some("check") => self.check_app_update(),
            Some("download") => self.download_app_update(),
            Some("restart") if !self.warn_before_close(self.state.focused_window, super::close_guard::Request::Restart) => self.restart_for_app_update(),
            _ => {}
        }
    }

    pub(super) fn restart_for_app_update(&mut self) {
        let Some(install_dir) = update::installed_dir() else {
            return;
        };
        let Some(staged_dir) = self.app_update.persisted.dir.as_ref() else {
            return;
        };
        let Some(version) = self.app_update.persisted.staged.as_deref() else {
            return;
        };
        let staged_exe = staged_dir.join("Mirage.exe");
        if !update::is_installed()
            || !crate::ext::update::version_newer(version, env!("CARGO_PKG_VERSION"))
            || !update::staged_update_matches(&install_dir, staged_dir, version)
            || !staged_exe.is_file()
        {
            self.set_app_update_error("The staged update is unavailable.");
            return;
        }
        let result = Command::new(staged_exe)
            .arg("--apply-update")
            .arg(install_dir)
            .arg("--wait-pid")
            .arg(std::process::id().to_string())
            .spawn();
        if let Err(error) = result {
            self.set_app_update_error(&format!("Could not start the update: {error}"));
            return;
        }
        self.quit();
    }

    fn set_app_update_error(&mut self, error: &str) {
        self.app_update.persisted.error = Some(error.to_string());
        self.app_update.persisted.checked_at = Some(crate::state::now_ms());
        if let Err(save_error) = update::save_state(&self.app_update.persisted) {
            self.app_update.persisted.error = Some(save_error);
        }
        self.emit_app_update();
    }

    pub fn schedule_update_cleanup(&mut self) {
        if self.app_update.cleanup_scheduled
            || !self.app_update.installed
            || self.app_update.persisted.staged.as_deref() != Some(env!("CARGO_PKG_VERSION"))
        {
            return;
        }
        let Some(install_dir) = update::installed_dir() else {
            return;
        };
        if !install_dir.join("Mirage.old.exe").is_file() {
            return;
        }
        self.app_update.cleanup_scheduled = true;
        let epoch = super::recover::restart_epoch();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(30));
            if super::recover::restart_epoch() == epoch {
                post(move |host| host.complete_app_update_cleanup(epoch));
            }
        });
    }

    fn complete_app_update_cleanup(&mut self, epoch: u64) {
        if super::recover::restart_epoch() != epoch {
            return;
        }
        match update::complete_after_stable_startup() {
            Ok(true) => {
                self.app_update.persisted = update::load_state();
                self.emit_app_update();
            }
            Ok(false) => {}
            Err(error) => self.set_app_update_error(&error),
        }
    }
}
