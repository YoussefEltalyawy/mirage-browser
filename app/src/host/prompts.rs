use serde_json::{json, Value};
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{w, HSTRING, Interface, PCWSTR, PWSTR};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::Host;
use crate::state::{TabId, WindowId};

pub struct PendingPagePrompt {
    pub tab: TabId,
    kind: PendingPagePromptKind,
    message: Value,
}

enum PendingPagePromptKind {
    ScriptDialog {
        args: ICoreWebView2ScriptDialogOpeningEventArgs,
        deferral: ICoreWebView2Deferral,
        kind: COREWEBVIEW2_SCRIPT_DIALOG_KIND,
    },
    BasicAuthentication {
        args: ICoreWebView2BasicAuthenticationRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    },
    ExternalUri {
        uri: String,
    },
    Permission {
        args: ICoreWebView2PermissionRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
        profile: String,
        origin: Option<String>,
        permission: String,
    },
}

fn read_string(f: impl FnOnce(&mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    f(&mut p)
        .ok()
        .map(|_| webview2_com::take_pwstr(p))
        .unwrap_or_default()
}

fn host_of(uri: &str) -> String {
    Url::parse(uri)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

pub fn certificate_host_port(uri: &str) -> Option<String> {
    let url = Url::parse(uri).ok()?;
    let host = url.host_str()?;
    let port = url.port_or_known_default()?;
    Some(format!("{host}:{port}"))
}

const PERMISSION_KINDS: &[(&str, COREWEBVIEW2_PERMISSION_KIND)] = &[
    ("camera", COREWEBVIEW2_PERMISSION_KIND_CAMERA),
    ("microphone", COREWEBVIEW2_PERMISSION_KIND_MICROPHONE),
    ("geolocation", COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION),
    ("notifications", COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS),
    ("otherSensors", COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS),
    ("clipboardRead", COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ),
    (
        "multipleDownloads",
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS,
    ),
    ("fileReadWrite", COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE),
    ("autoplay", COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY),
    ("localFonts", COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS),
    (
        "midiSysex",
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES,
    ),
    (
        "windowManagement",
        COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT,
    ),
    ("unknown", COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION),
];

pub fn permission_name_if_known(
    permission: COREWEBVIEW2_PERMISSION_KIND,
) -> Option<&'static str> {
    PERMISSION_KINDS
        .iter()
        .find_map(|(name, kind)| (*kind == permission).then_some(*name))
}

pub fn permission_name(permission: COREWEBVIEW2_PERMISSION_KIND) -> &'static str {
    permission_name_if_known(permission).unwrap_or("unknown")
}

pub fn permission_kind(name: &str) -> Option<COREWEBVIEW2_PERMISSION_KIND> {
    PERMISSION_KINDS
        .iter()
        .find_map(|(kind_name, kind)| (*kind_name == name).then_some(*kind))
}

impl Host {
    fn take_page_prompt(
        &mut self,
        id: u64,
        matches: impl FnOnce(&PendingPagePromptKind) -> bool,
    ) -> Option<PendingPagePrompt> {
        if !self
            .page_prompts
            .get(&id)
            .is_some_and(|prompt| matches(&prompt.kind))
        {
            return None;
        }
        self.page_prompts.remove(&id)
    }

    fn insert_page_prompt(
        &mut self,
        tab: TabId,
        kind: PendingPagePromptKind,
        mut message: Value,
    ) {
        self.next_page_prompt_id = self.next_page_prompt_id.wrapping_add(1).max(1);
        let id = self.next_page_prompt_id;
        message["id"] = json!(id);
        let prompt = PendingPagePrompt {
            tab,
            kind,
            message,
        };
        let message = prompt.message.clone();
        self.page_prompts.insert(id, prompt);
        self.send_for_tab(tab, message);
    }

    pub fn replay_page_prompts(&self, w: WindowId) {
        for prompt in self.page_prompts.values() {
            if self.win_of_tab(prompt.tab) == w {
                self.send_to(w, prompt.message.clone());
            }
        }
    }

    pub fn is_agent_profile_tab(&self, tab: TabId) -> bool {
        let Some(t) = self.state.tab(tab) else {
            return false;
        };
        !t.essential
            && self
                .state
                .space(t.space)
                .is_some_and(|s| crate::state::is_agent_profile(&s.profile))
    }

    pub fn prompt_script_dialog(
        &mut self,
        tab: TabId,
        args: ICoreWebView2ScriptDialogOpeningEventArgs,
        deferral: Option<ICoreWebView2Deferral>,
    ) {
        let Some(deferral) = deferral else {
            return;
        };
        if self.state.tab(tab).is_none() {
            unsafe {
                let _ = deferral.Complete();
            }
            return;
        }

        let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND::default();
        let _ = unsafe { args.Kind(&mut kind) };
        let kind_name = match kind {
            COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT => "alert",
            COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM => "confirm",
            COREWEBVIEW2_SCRIPT_DIALOG_KIND_PROMPT => "prompt",
            COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD => "beforeunload",
            _ => "alert",
        };
        let origin = read_string(|p| unsafe { args.Uri(p) });
        let message = read_string(|p| unsafe { args.Message(p) });
        let default_text = read_string(|p| unsafe { args.DefaultText(p) });
        self.insert_page_prompt(
            tab,
            PendingPagePromptKind::ScriptDialog {
                args,
                deferral,
                kind,
            },
            json!({
                "kind": "pageDialog",
                "tab": tab,
                "type": kind_name,
                "message": message,
                "defaultText": default_text,
                "origin": host_of(&origin),
            }),
        );
    }

    pub fn prompt_basic_auth(
        &mut self,
        tab: TabId,
        args: ICoreWebView2BasicAuthenticationRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    ) {
        if self.state.tab(tab).is_none() {
            unsafe {
                let _ = args.SetCancel(true);
                let _ = deferral.Complete();
            }
            return;
        }
        let uri = read_string(|p| unsafe { args.Uri(p) });
        let challenge = read_string(|p| unsafe { args.Challenge(p) });
        self.insert_page_prompt(
            tab,
            PendingPagePromptKind::BasicAuthentication { args, deferral },
            json!({
                "kind": "authPrompt",
                "tab": tab,
                "host": host_of(&uri),
                "realm": challenge,
            }),
        );
    }

    pub fn prompt_external_uri(&mut self, tab: TabId, uri: String, initiator: String) {
        if self.state.tab(tab).is_none() || uri.is_empty() {
            return;
        }
        let scheme = Url::parse(&uri)
            .ok()
            .map(|url| url.scheme().to_owned())
            .unwrap_or_default();
        self.insert_page_prompt(
            tab,
            PendingPagePromptKind::ExternalUri { uri: uri.clone() },
            json!({
                "kind": "externalPrompt",
                "tab": tab,
                "scheme": scheme,
                "uri": uri,
                "initiator": host_of(&initiator),
            }),
        );
    }

    pub fn prompt_permission(
        &mut self,
        tab: TabId,
        args: ICoreWebView2PermissionRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
        permission: COREWEBVIEW2_PERMISSION_KIND,
    ) {
        if self.state.tab(tab).is_none() {
            unsafe {
                let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                let _ = deferral.Complete();
            }
            return;
        }
        let origin = read_string(|p| unsafe { args.Uri(p) });
        let profile = self.pw_key_tab(tab);
        let origin_key = super::site_permissions::origin_key(&origin);
        let permission_name = permission_name(permission);
        if !self.is_private_tab(tab) {
            if let Some(allow) = origin_key
                .as_deref()
                .and_then(|origin| self.site_permissions.get(&profile, origin, permission_name))
            {
                unsafe {
                    let state = if allow {
                        COREWEBVIEW2_PERMISSION_STATE_ALLOW
                    } else {
                        COREWEBVIEW2_PERMISSION_STATE_DENY
                    };
                    let _ = args.SetState(state);
                    let _ = deferral.Complete();
                }
                return;
            }
        }
        let mut user_initiated = windows::core::BOOL(0);
        let _ = unsafe { args.IsUserInitiated(&mut user_initiated) };
        self.insert_page_prompt(
            tab,
            PendingPagePromptKind::Permission {
                args,
                deferral,
                profile,
                origin: origin_key,
                permission: permission_name.to_owned(),
            },
            json!({
                "kind": "permissionPrompt",
                "tab": tab,
                "origin": host_of(&origin),
                "permission": permission_name,
                "userInitiated": user_initiated.as_bool(),
            }),
        );
    }

    pub fn page_dialog_result(&mut self, id: u64, accept: bool, text: &str) {
        let Some(prompt) = self.take_page_prompt(id, |kind| {
            matches!(kind, PendingPagePromptKind::ScriptDialog { .. })
        }) else {
            return;
        };
        let tab = prompt.tab;
        let (args, deferral, kind) = match prompt.kind {
            PendingPagePromptKind::ScriptDialog {
                args,
                deferral,
                kind,
            } => (args, deferral, kind),
            _ => unreachable!(),
        };
        crate::agent::activity::dialog_result(self, tab, accept);
        unsafe {
            if accept {
                if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_PROMPT {
                    let _ = args.SetResultText(&HSTRING::from(text));
                }
                let _ = args.Accept();
            }
            let _ = deferral.Complete();
        }
        self.send_for_tab(tab, json!({"kind": "pagePromptClosed", "id": id}));
    }

    pub fn agent_script_dialog_result(&mut self, tab: TabId, accept: bool, text: &str) -> bool {
        let id = self.page_prompts.iter().find_map(|(id, prompt)| {
            (prompt.tab == tab && matches!(&prompt.kind, PendingPagePromptKind::ScriptDialog { .. }))
                .then_some(*id)
        });
        let Some(id) = id else { return false };
        self.page_dialog_result(id, accept, text);
        true
    }

    pub fn auth_prompt_result(
        &mut self,
        id: u64,
        cancel: bool,
        username: &str,
        password: &str,
    ) {
        let Some(prompt) = self.take_page_prompt(id, |kind| {
            matches!(kind, PendingPagePromptKind::BasicAuthentication { .. })
        }) else {
            return;
        };
        let tab = prompt.tab;
        let (args, deferral) = match prompt.kind {
            PendingPagePromptKind::BasicAuthentication { args, deferral } => (args, deferral),
            _ => unreachable!(),
        };
        unsafe {
            if cancel {
                let _ = args.SetCancel(true);
            } else if let Ok(response) = args.Response() {
                let _ = response.SetUserName(&HSTRING::from(username));
                let _ = response.SetPassword(&HSTRING::from(password));
            } else {
                let _ = args.SetCancel(true);
            }
            let _ = deferral.Complete();
        }
        self.send_for_tab(tab, json!({"kind": "pagePromptClosed", "id": id}));
    }

    pub fn external_prompt_result(&mut self, id: u64, open: bool) {
        let Some(prompt) = self.take_page_prompt(id, |kind| {
            matches!(kind, PendingPagePromptKind::ExternalUri { .. })
        }) else {
            return;
        };
        let tab = prompt.tab;
        let uri = match prompt.kind {
            PendingPagePromptKind::ExternalUri { uri } => uri,
            _ => unreachable!(),
        };
        if open {
            unsafe {
                let uri = HSTRING::from(uri.as_str());
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    &uri,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
            }
        }
        self.send_for_tab(tab, json!({"kind": "pagePromptClosed", "id": id}));
    }

    pub fn permission_prompt_result(&mut self, id: u64, allow: bool) {
        let Some(prompt) = self.take_page_prompt(id, |kind| {
            matches!(kind, PendingPagePromptKind::Permission { .. })
        }) else {
            return;
        };
        let tab = prompt.tab;
        let (args, deferral, profile, origin, permission) = match prompt.kind {
            PendingPagePromptKind::Permission {
                args,
                deferral,
                profile,
                origin,
                permission,
            } => (args, deferral, profile, origin, permission),
            _ => unreachable!(),
        };
        let private = self.is_private_tab(tab);
        let refresh_sites = if !private {
            if let Some(origin) = origin {
                self.site_permissions.set(&profile, &origin, &permission, allow);
                self.site_permissions.save();
                true
            } else {
                false
            }
        } else {
            false
        };
        unsafe {
            let state = if allow {
                COREWEBVIEW2_PERMISSION_STATE_ALLOW
            } else {
                COREWEBVIEW2_PERMISSION_STATE_DENY
            };
            let _ = args.SetState(state);
            if let Ok(args3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                let _ = args3.SetSavesInProfile(true);
            }
            let _ = deferral.Complete();
        }
        if refresh_sites {
            self.emit_sites_for_profile(&profile);
        }
        self.send_for_tab(tab, json!({"kind": "pagePromptClosed", "id": id}));
    }

    pub fn dismiss_page_prompt(&mut self, id: u64) {
        let Some(prompt) = self.page_prompts.remove(&id) else {
            return;
        };
        let tab = prompt.tab;
        if matches!(&prompt.kind, PendingPagePromptKind::ScriptDialog { .. }) {
            crate::agent::activity::dialog_result(self, tab, false);
        }
        unsafe {
            match prompt.kind {
                PendingPagePromptKind::ScriptDialog { deferral, .. } => {
                    let _ = deferral.Complete();
                }
                PendingPagePromptKind::BasicAuthentication { args, deferral } => {
                    let _ = args.SetCancel(true);
                    let _ = deferral.Complete();
                }
                PendingPagePromptKind::ExternalUri { .. } => {}
                PendingPagePromptKind::Permission { args, deferral, .. } => {
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                    let _ = deferral.Complete();
                }
            }
        }
        self.send_for_tab(tab, json!({"kind": "pagePromptClosed", "id": id}));
    }

    pub fn dismiss_page_prompts_for_tab(&mut self, tab: TabId) {
        let ids = self
            .page_prompts
            .iter()
            .filter_map(|(id, prompt)| (prompt.tab == tab).then_some(*id))
            .collect::<Vec<_>>();
        for id in ids {
            self.dismiss_page_prompt(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_all_permission_kinds() {
        assert_eq!(permission_name(COREWEBVIEW2_PERMISSION_KIND_CAMERA), "camera");
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_MICROPHONE),
            "microphone"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION),
            "geolocation"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS),
            "notifications"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS),
            "otherSensors"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ),
            "clipboardRead"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS),
            "multipleDownloads"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE),
            "fileReadWrite"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY),
            "autoplay"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS),
            "localFonts"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES),
            "midiSysex"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT),
            "windowManagement"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION),
            "unknown"
        );
        assert_eq!(
            permission_name(COREWEBVIEW2_PERMISSION_KIND(999)),
            "unknown"
        );
    }

    #[test]
    fn permission_kinds_round_trip_through_the_shared_mapping() {
        for (name, kind) in PERMISSION_KINDS.iter().copied() {
            assert_eq!(permission_name(kind), name);
            assert_eq!(permission_kind(name), Some(kind));
        }
        assert_eq!(permission_kind("not-a-permission"), None);
    }

    #[test]
    fn certificate_host_port_uses_effective_port() {
        assert_eq!(
            certificate_host_port("https://example.test/path"),
            Some("example.test:443".to_owned())
        );
        assert_eq!(
            certificate_host_port("https://example.test:8443/path"),
            Some("example.test:8443".to_owned())
        );
        assert_eq!(certificate_host_port("about:blank"), None);
    }
}
