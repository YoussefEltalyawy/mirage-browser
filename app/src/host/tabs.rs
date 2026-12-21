//! Tab webviews: creation, settings and WebView2 event wiring.

use std::cell::Cell;
use std::rc::Rc;

use base64::Engine;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, BOOL, HSTRING, PWSTR};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT};

use super::view::{self, View};
use super::{defer, Host, Target};
use crate::state::{Action, TabId};

const MAX_FAVICON: usize = 64 * 1024;
const STORE_HOST: &str = "chromewebstore.google.com";
const THEME_COLOR_SCRIPT: &str = include_str!("theme_color.js");
const FIND_FALLBACK_SCRIPT: &str = r#"(() => {
  if (typeof window.__mirageFind !== "function") {
    Object.defineProperty(window, "__mirageFind", {
      enumerable: false,
      configurable: true,
      value: (() => {
        let matches = [];
        let index = -1;
        const clear = () => {
          window.CSS?.highlights?.delete("mirage-find");
          window.CSS?.highlights?.delete("mirage-find-active");
        };
        const installStyle = () => {
          if (document.getElementById("__mirage-find-style")) return;
          const style = document.createElement("style");
          style.id = "__mirage-find-style";
          style.textContent = "::highlight(mirage-find){background:#fde047;color:inherit}::highlight(mirage-find-active){background:#fb923c}";
          (document.head || document.documentElement).append(style);
        };
        const paint = () => {
          clear();
          installStyle();
          if (!matches.length) return;
          const highlights = window.CSS?.highlights;
          const Highlight = window.Highlight;
          if (!highlights || !Highlight) return;
          highlights.set("mirage-find", new Highlight(...matches.map(match => match.range)));
          if (index >= 0) highlights.set("mirage-find-active", new Highlight(matches[index].range));
        };
        const collect = query => {
          matches = [];
          if (!query || !document.body) return;
          const needle = query.toLowerCase();
          const scan = root => {
            const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
            let node;
            while ((node = walker.nextNode())) {
              const parent = node.parentElement;
              if (!parent || !parent.checkVisibility() || parent.closest("script,style,noscript,input,textarea")) continue;
              const text = node.nodeValue || "";
              const lower = text.toLowerCase();
              let from = 0;
              while (matches.length < 1000) {
                const at = lower.indexOf(needle, from);
                if (at < 0) break;
                const range = document.createRange();
                range.setStart(node, at);
                range.setEnd(node, at + needle.length);
                matches.push({ range, element: parent });
                from = at + Math.max(1, needle.length);
              }
            }
            for (const element of root.querySelectorAll("*")) {
              if (element.shadowRoot) scan(element.shadowRoot);
            }
          };
          scan(document.body);
        };
        return (op, text) => {
          if (op === "stop") {
            matches = [];
            index = -1;
            clear();
            return { count: 0, index: -1 };
          }
          if (op === "start") {
            clear();
            collect(String(text || ""));
            index = matches.length ? matches.findIndex(match => match.range.getBoundingClientRect().top >= 0) : -1;
            if (index < 0 && matches.length) index = 0;
            paint();
            return { count: matches.length, index };
          }
          if (matches.length) {
            index = op === "prev"
              ? (index <= 0 ? matches.length - 1 : index - 1)
              : (index + 1) % matches.length;
            paint();
            matches[index].element.scrollIntoView({ block: "center" });
          }
          return { count: matches.length, index };
        };
      })()
    });
  }
  return window.__mirageFind(__MIRAGE_OP__, __MIRAGE_TEXT__);
})()"#;

#[derive(serde::Deserialize)]
struct FindFallbackState {
    count: i32,
    index: i32,
}

fn execute_find_fallback(core: &ICoreWebView2, id: TabId, op: &str, text: &str) {
    let op = serde_json::to_string(op).unwrap_or_else(|_| "\"stop\"".into());
    let text = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    let script = FIND_FALLBACK_SCRIPT
        .replace("__MIRAGE_OP__", &op)
        .replace("__MIRAGE_TEXT__", &text);
    unsafe {
        let _ = core.ExecuteScript(
            &HSTRING::from(script),
            &ExecuteScriptCompletedHandler::create(Box::new(move |hr, json| {
                if hr.is_ok() {
                    if let Ok(result) = serde_json::from_str::<FindFallbackState>(&json) {
                        defer(move |h| h.emit_find_state(id, result.count, result.index));
                    }
                }
                Ok(())
            })),
        );
    }
}

fn take(p: PWSTR) -> String {
    webview2_com::take_pwstr(p)
}

fn pressed(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url).ok()?.host_str().map(str::to_owned)
}

fn is_edge_url(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("edge"))
}

fn find_values(find: &ICoreWebView2Find) -> (i32, i32) {
    let (mut count, mut index) = (0, -1);
    unsafe {
        let _ = find.MatchCount(&mut count);
        let _ = find.ActiveMatchIndex(&mut index);
    }
    (count, index)
}

fn attach_find(core: &ICoreWebView2, id: TabId) -> Option<ICoreWebView2Find> {
    let find = unsafe { core.cast::<ICoreWebView2_28>().ok()?.Find().ok()? };
    let count_handler = FindMatchCountChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(find) = sender {
            let (count, index) = find_values(&find);
            defer(move |h| h.emit_find_state(id, count, index));
        }
        Ok(())
    }));
    let index_handler = FindActiveMatchIndexChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(find) = sender {
            let (count, index) = find_values(&find);
            defer(move |h| h.emit_find_state(id, count, index));
        }
        Ok(())
    }));
    let mut count_token = 0i64;
    if unsafe { find.add_MatchCountChanged(&count_handler, &mut count_token) }.is_err() {
        return None;
    }
    let mut index_token = 0i64;
    if unsafe { find.add_ActiveMatchIndexChanged(&index_handler, &mut index_token) }.is_err() {
        unsafe {
            let _ = find.remove_MatchCountChanged(count_token);
        }
        return None;
    }
    Some(find)
}

fn find_options_supported(env: &ICoreWebView2Environment) -> bool {
    unsafe {
        env.cast::<ICoreWebView2Environment15>()
            .ok()
            .and_then(|env| env.CreateFindOptions().ok())
            .is_some()
    }
}

impl Host {
    pub fn create_tab(&mut self, id: TabId, url: String) {
        // Internal mirage:// pages render in the chrome UI, never in a webview.
        if crate::state::is_internal_url(&url) {
            return;
        }
        let Some(env) = self.env.clone() else {
            // Environment not ready yet (very early restore): retry shortly.
            self.after(50, move |h| {
                if h.state.tab(id).is_some() && !h.views.contains_key(&id) {
                    h.create_tab(id, url);
                }
            });
            return;
        };
        let w = self.win_of_tab(id);
        let hwnd = self.win(w).expect("tab window exists").hwnd;
        self.creating.insert(id, (url, w));
        // Tabs live in their effective profile: essentials carry their own.
        let profile = self.state.tab(id).and_then(|t| self.state.tab_profile(t));
        let private = self.is_private_tab(id);
        let res = view::create(&env, hwnd, profile.as_deref(), private, move |res| {
            defer(move |h| match res {
                Ok(comp) => h.tab_created(id, comp),
                Err(e) => {
                    eprintln!("[mirage] tab {id} failed: {e}");
                    h.creating.remove(&id);
                    if let Some(t) = h.state.tab_mut(id) {
                        t.life = crate::state::Life::Discarded;
                        t.loading = false;
                    }
                    h.emit_state();
                }
            })
        });
        if let Err(e) = res {
            eprintln!("[mirage] tab {id} failed: {e}");
        }
    }

    fn tab_created(&mut self, id: TabId, comp: ICoreWebView2CompositionController) {
        let Some((url, w)) = self.creating.remove(&id) else {
            // Closed while being created.
            unsafe {
                if let Ok(ctl) = comp.cast::<ICoreWebView2Controller>() {
                    let _ = ctl.Close();
                }
            }
            return;
        };
        let site_url = url.clone();
        let Some(tabs_layer) = self.win(w).map(|win| win.tabs_layer.clone()) else { return };
        let mut v = match View::new(comp, w, &self.dcomp, &tabs_layer, false) {
            Ok(v) => v,
            Err(e) => return eprintln!("[mirage] tab {id} setup failed: {e}"),
        };
        let agent_tab = self
            .state
            .tab(id)
            .and_then(|t| self.state.space(t.space))
            .is_some_and(|s| s.is_agent());
        if let Err(e) = configure(&v, id, agent_tab) {
            eprintln!("[mirage] tab {id} configure failed: {e}");
        }
        if self.env.as_ref().is_some_and(find_options_supported) {
            if let Some(find) = attach_find(&v.core, id) {
                self.finds.insert(id, find);
            }
        }
        // Agent-profile tabs: emulate JS dialogs and downloads over CDP.
        let private_tab = self.is_private_tab(id);
        let visible = self.state.window_of_tab(id) == Some(w);
        v.set_rect(self.tab_view_rect(w, id), self.radius(w));
        if !visible && self.bg_render(id) {
            // Off-screen agent tab: keep the WebView2 visible so the page keeps
            // running; only detach the DComp visual.
            v.set_visible(true);
            v.set_gpu_hidden(&tabs_layer, true);
        } else {
            v.set_visible(visible);
        }
        if visible {
            v.fade_in(&self.dcomp, super::FADE_MS);
        }
        unsafe {
            if let Some((args, deferral)) = self.adopt.remove(&id) {
                // window.open / tabs.create: this webview *is* the new window (keeps window.opener).
                let _ = args.SetNewWindow(&v.core);
                let _ = args.SetHandled(true);
                let _ = deferral.Complete();
            } else {
                let target = if !agent_tab && super::pdf::should_open_in_editor(&url) {
                    super::pdf::editor_url(&url)
                } else {
                    url
                };
                let _ = v.core.Navigate(&HSTRING::from(target));
            }
        }
        if self.state.tab(id).is_some_and(|t| t.muted) {
            set_muted(&v, true);
        }
        let first = self.views.is_empty();
        self.views.insert(id, v);
        if !private_tab {
            self.apply_stored_site_zoom(id, &site_url);
        }
        if !agent_tab && !private_tab {
            self.ensure_profile_extensions(id);
        }
        if first {
            self.apply_theme(); // the page profile's colour scheme
        }
        if visible && self.state.active_in(self.state.space_of(w)) == Some(id) {
            self.focus(w, Target::Tab(id));
        }
        crate::agent::cdp::tab_created(self, id);
        self.commit();
    }

    /// A page or extension asked for a new window (already approved by policy).
    pub fn adopt_new_window(
        &mut self,
        opener: Option<TabId>,
        uri: String,
        args: ICoreWebView2NewWindowRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    ) {
        if let Some(tab) = opener {
            self.focus_from_window(self.win_of_tab(tab));
        }
        let (id, fx) = self.state.open_popup(opener, &uri);
        self.adopt.insert(id, (args, deferral));
        self.apply_all(fx);
        self.emit_state();
        self.writer.save(&self.state.persistable());
    }

    pub fn update_tab(&mut self, id: TabId, f: impl FnOnce(&mut crate::state::Tab) -> bool) {
        let changed = self.state.tab_mut(id).is_some_and(f);
        if changed {
            crate::agent::cdp::tab_changed(self, id);
            self.emit_tab(id);
            self.writer.save(&self.state.persistable());
        }
    }

    pub fn on_find_message(&mut self, w: crate::state::WindowId, msg: &serde_json::Value) {
        self.focus_from_window(w);
        let Some(id) = self.visible_tab(w) else { return };
        let op = msg["op"].as_str().unwrap_or_default();
        let text = msg["text"].as_str().unwrap_or_default();
        if !matches!(op, "start" | "next" | "prev" | "stop") {
            return;
        }
        let Some(find) = self.finds.get(&id).cloned() else {
            if let Some(view) = self.views.get(&id) {
                execute_find_fallback(&view.core, id, op, text);
            }
            return;
        };
        match op {
            "start" => {
                if text.is_empty() {
                    unsafe {
                        let _ = find.Stop();
                    }
                    self.emit_find_state(id, 0, -1);
                    return;
                }
                let Some(options) = self
                    .env
                    .as_ref()
                    .and_then(|env| env.cast::<ICoreWebView2Environment15>().ok())
                    .and_then(|env| unsafe { env.CreateFindOptions().ok() })
                else {
                    return;
                };
                let term = HSTRING::from(text);
                let handler = FindStartCompletedHandler::create(Box::new(|_| Ok(())));
                unsafe {
                    if options.SetFindTerm(&term).is_err()
                        || options.SetShouldHighlightAllMatches(true).is_err()
                        || options.SetSuppressDefaultFindDialog(true).is_err()
                    {
                        return;
                    }
                    let _ = find.Start(&options, &handler);
                }
            }
            "next" => unsafe {
                let _ = find.FindNext();
            },
            "prev" => unsafe {
                let _ = find.FindPrevious();
            },
            "stop" => self.stop_find(id),
            _ => {}
        }
    }

    pub fn stop_find(&mut self, id: TabId) {
        if let Some(find) = self.finds.get(&id) {
            unsafe {
                let _ = find.Stop();
            }
            self.emit_find_state(id, 0, -1);
        } else if let Some(view) = self.views.get(&id) {
            execute_find_fallback(&view.core, id, "stop", "");
            self.emit_find_state(id, 0, -1);
        } else {
            self.emit_find_state(id, 0, -1);
        }
    }

    fn emit_find_state(&self, id: TabId, count: i32, index: i32) {
        if self.visible_tab(self.state.focused_window) == Some(id) {
            self.send_for_tab(id, serde_json::json!({ "kind": "findState", "tab": id, "count": count, "index": index }));
        }
    }

    pub fn set_fullscreen_from(&mut self, id: TabId, on: bool) {
        let w = self.win_of_tab(id);
        if on && self.state.window_of_tab(id) == Some(w) {
            if self.state.active_in(self.state.space_of(w)) != Some(id) {
                self.focus_from_window(w);
                self.dispatch(Action::Activate { id });
            }
            // Hide the split partner while fullscreen covers the whole window.
            if let Some(sp) = self.state.active_split_in(self.state.space_of(w)).cloned() {
                let partner = if sp.left == id { sp.right } else { sp.left };
                if let Some(v) = self.views.get_mut(&partner) {
                    v.set_visible(false);
                }
            }
            self.enter_fullscreen(w, Some(id));
        } else if !on {
            // Only the owning tab ends window fullscreen (partner restoration is
            // handled centrally in exit_fullscreen).
            if self.win(w).is_some_and(|win| win.fullscreen.as_ref().is_some_and(|f| f.tab == Some(id))) {
                self.exit_fullscreen(w);
            }
        }
    }

    /// Samples the active header / theme colour of tab `id` for Aside-style top bar matching.
    pub fn sample_theme_color(&self, id: TabId) {
        let Some(v) = self.views.get(&id) else { return };
        sample_core(&v.core, id);
    }
}

fn sample_core(core: &ICoreWebView2, id: TabId) {
    unsafe {
        let _ = core.ExecuteScript(
            &HSTRING::from(THEME_COLOR_SCRIPT),
            &ExecuteScriptCompletedHandler::create(Box::new(move |hr, json| {
                if hr.is_ok() {
                    if let Ok(rgb) = serde_json::from_str::<[u8; 3]>(&json) {
                        defer(move |h| h.update_tab(id, |t| t.theme_color != Some(rgb) && { t.theme_color = Some(rgb); true }));
                    }
                }
                Ok(())
            })),
        );
    }
}

pub fn set_muted(v: &View, muted: bool) {
    unsafe {
        if let Ok(core8) = v.core.cast::<ICoreWebView2_8>() {
            let _ = core8.SetIsMuted(muted);
        }
    }
}

pub fn set_background(v: &View, background: bool) {
    unsafe {
        if let Ok(core19) = v.core.cast::<ICoreWebView2_19>() {
            let level = if background {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            let _ = core19.SetMemoryUsageTargetLevel(level);
        }
    }
}

/// Freezes a hidden page; WebView2 resumes it automatically when shown again.
pub fn try_suspend(v: &View) {
    unsafe {
        if let Ok(core3) = v.core.cast::<ICoreWebView2_3>() {
            let _ = core3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
        }
    }
}

/// Settings and event handlers for a tab. Handlers only extract data and `defer`.
fn configure(v: &View, id: TabId, agent_tab: bool) -> windows::core::Result<()> {
    unsafe {
        let core = &v.core;
        let settings = core.Settings()?;
        settings.SetIsStatusBarEnabled(false)?; // hovered links are shown by our UI instead
        settings.SetIsZoomControlEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?; // enabled per-navigation for the extension store only
        settings.SetAreDevToolsEnabled(true)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        // Mirage renders its own error pages (no Edge branding).
        let _ = settings.SetIsBuiltInErrorPageEnabled(false);
        if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
            // Mirage provides its own password manager UI instead of WebView2's built-in autofill.
            let _ = s4.SetIsPasswordAutosaveEnabled(false);
            let _ = s4.SetIsGeneralAutofillEnabled(false);
        }
        core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(crate::ext::STORE_SCRIPT), None)?;
        core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(super::passwords_host::AUTOFILL_SCRIPT), None)?;
        super::pdf::attach(core, id)?;

        let mut script_dialog_token = 0i64;
        core.add_ScriptDialogOpening(
            &ScriptDialogOpeningEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let deferral = args.GetDeferral().ok();
                defer(move |h| {
                    if h.is_agent_profile_tab(id) {
                        crate::agent::cdp::script_dialog_opened(h, id, args, deferral);
                    } else {
                        if crate::agent::activity::tab_space(h, id).is_some() {
                            let mut dialog_kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND::default();
                            let _ = args.Kind(&mut dialog_kind);
                            let kind = match dialog_kind {
                                COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM => "confirm",
                                COREWEBVIEW2_SCRIPT_DIALOG_KIND_PROMPT => "prompt",
                                COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD => "beforeunload",
                                _ => "alert",
                            };
                            let mut message = PWSTR::null();
                            let message = args.Message(&mut message).map(|_| take(message)).unwrap_or_default();
                            crate::agent::activity::dialog_opened(h, id, kind, &message);
                        }
                        h.prompt_script_dialog(id, args, deferral);
                    }
                });
                Ok(())
            })),
            &mut script_dialog_token,
        )?;

        if let Ok(core10) = core.cast::<ICoreWebView2_10>() {
            let mut auth_token = 0i64;
            core10.add_BasicAuthenticationRequested(
                &BasicAuthenticationRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let Some(deferral) = args.GetDeferral().ok() else {
                        let _ = args.SetCancel(true);
                        return Ok(());
                    };
                    defer(move |h| h.prompt_basic_auth(id, args, deferral));
                    Ok(())
                })),
                &mut auth_token,
            )?;
        }

        let mut permission_token = 0i64;
        core.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let deferral = args.GetDeferral().ok();
                let mut permission = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                let _ = args.PermissionKind(&mut permission);
                if permission == COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY {
                    if let Some(deferral) = deferral {
                        let _ = deferral.Complete();
                    }
                    return Ok(());
                }
                if let Some(deferral) = deferral {
                    defer(move |h| h.prompt_permission(id, args, deferral, permission));
                } else {
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                }
                Ok(())
            })),
            &mut permission_token,
        )?;

        if let Ok(core14) = core.cast::<ICoreWebView2_14>() {
            let mut cert_token = 0i64;
            core14.add_ServerCertificateErrorDetected(
                &ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let deferral = args.GetDeferral().ok();
                    let mut p = PWSTR::null();
                    let _ = args.RequestUri(&mut p);
                    let request_uri = take(p);
                    defer(move |h| {
                        if let Some(deferral) = deferral {
                            let allowed = super::prompts::certificate_host_port(&request_uri)
                                .is_some_and(|host| h.cert_allow.contains(&host));
                            if allowed {
                                let _ = args.SetAction(
                                    COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW,
                                );
                            }
                            let _ = deferral.Complete();
                        }
                    });
                    Ok(())
                })),
                &mut cert_token,
            )?;
        }

        if let Ok(core18) = core.cast::<ICoreWebView2_18>() {
            let mut external_token = 0i64;
            core18.add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let _ = args.SetCancel(true);
                    let mut uri = PWSTR::null();
                    let _ = args.Uri(&mut uri);
                    let uri = take(uri);
                    let mut origin = PWSTR::null();
                    let _ = args.InitiatingOrigin(&mut origin);
                    let origin = take(origin);
                    defer(move |h| h.prompt_external_uri(id, uri, origin));
                    Ok(())
                })),
                &mut external_token,
            )?;
        }

        // Download manager: every tab webview. Agent-profile tabs with an
        // active setDownloadBehavior are re-routed to the CDP emulation path
        // inside Host::download_starting.
        if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
            let mut dl_token = 0i64;
            core4.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    // Suppress WebView2's built-in download UI synchronously:
                    // both the manager and the agent CDP path require it, and a
                    // late SetHandled can race the default dialog open.
                    let _ = args.SetHandled(true);
                    // GetDeferral must be taken during the event callback.
                    let deferral = args.GetDeferral().ok();
                    defer(move |h| h.download_starting(id, args, deferral));
                    Ok(())
                })),
                &mut dl_token,
            )?;
        }

        let mut token = 0i64;
        v.ctl.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |ctl, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                    return Ok(());
                }
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                let ctrl = pressed(VK_CONTROL);
                let shift = pressed(VK_SHIFT);
                let alt = pressed(VK_MENU);
                let bare = !ctrl && !shift && !alt;
                // Escape exits window fullscreen only when the page is not in DOM fullscreen.
                if bare && vk == 0x1B {
                    let dom_fs = ctl
                        .as_ref()
                        .and_then(|c| c.CoreWebView2().ok())
                        .and_then(|core| {
                            let mut on = BOOL(0);
                            core.ContainsFullScreenElement(&mut on).ok().map(|_| on.as_bool())
                        })
                        .unwrap_or(false);
                    if !dom_fs {
                        let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                        args.PhysicalKeyStatus(&mut status)?;
                        if !status.WasKeyDown.as_bool() {
                            defer(move |h| {
                                let w = h.win_of_tab(id);
                                if h.win(w).is_some_and(|win| win.fullscreen.is_some()) {
                                    h.exit_fullscreen(w);
                                }
                            });
                        }
                    }
                }
                let Some(action) = crate::shortcuts::shortcut(vk, ctrl, shift, alt) else {
                    return Ok(());
                };
                // Inside the PDF editor, Ctrl+S saves the annotated PDF rather than toggling the sidebar.
                if matches!(action, Action::ToggleSidebar) {
                    if let Some(core) = ctl.and_then(|c| c.CoreWebView2().ok()) {
                        let mut p = PWSTR::null();
                        if core.Source(&mut p).is_ok() && super::pdf::is_pdf_editor_url(&take(p)) {
                            return Ok(());
                        }
                    }
                }
                args.SetHandled(true)?;
                let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                args.PhysicalKeyStatus(&mut status)?;
                if !status.WasKeyDown.as_bool() || matches!(action, Action::NextTab | Action::PrevTab) {
                    defer(move |h| {
                        let w = h.win_of_tab(id);
                        h.focus_from_window(w);
                        h.dispatch(action);
                    });
                }
                Ok(())
            })),
            &mut token,
        )?;

        let latest_nav = Rc::new(Cell::new(0u64));
        let starting_nav = Rc::clone(&latest_nav);
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |wv, args| {
                let (Some(wv), Some(args)) = (wv, args) else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Uri(&mut p)?;
                let uri = take(p);
                defer(move |h| h.dismiss_page_prompts_for_tab(id));
                defer(move |h| h.dismiss_autofill_for_tab(id));
                if uri == "mirage://cert-proceed" {
                    args.SetCancel(true)?;
                    defer(move |h| {
                        if h.state.tab(id).is_none() {
                            return;
                        }
                        let Some((failed_url, status)) = h.tab_errors.get(&id).cloned() else {
                            return;
                        };
                        if !super::errorpage::is_certificate_error(status) {
                            return;
                        }
                        let Some(host) = super::prompts::certificate_host_port(&failed_url) else {
                            return;
                        };
                        h.cert_allow.insert(host);
                        if let Some(v) = h.views.get(&id) {
                            let _ = v.core.Navigate(&HSTRING::from(failed_url));
                        }
                    });
                    return Ok(());
                }
                if uri.starts_with("http://") || uri.starts_with("https://") {
                    defer(move |h| {
                        h.tab_errors.remove(&id);
                    });
                }
                if super::ui::is_app_url(&uri) {
                    // Tabs must never load the chrome UI (it has privileged messaging).
                    args.SetCancel(true)?;
                    return Ok(());
                }
                if is_edge_url(&uri) {
                    args.SetCancel(true)?;
                    return Ok(());
                }
                if !agent_tab && super::pdf::should_open_in_editor(&uri) {
                    args.SetCancel(true)?;
                    let editor = super::pdf::editor_url(&uri);
                    defer(move |h| {
                        h.pdf_nav.insert(id, crate::state::now_ms());
                        if let Some(v) = h.views.get(&id) {
                            let _ = v.core.Navigate(&HSTRING::from(editor));
                        }
                    });
                    return Ok(());
                }
                let mut nav_id = 0u64;
                args.NavigationId(&mut nav_id)?;
                starting_nav.set(nav_id);
                // Enable web messaging on http(s) pages for login form detection; every incoming
                // message is strictly origin-checked via args.Source() in WebMessageReceived.
                let web_origin = uri.starts_with("https://") || uri.starts_with("http://");
                wv.Settings()?.SetIsWebMessageEnabled(web_origin)?;
                defer(move |h| {
                    h.stop_find(id);
                    h.update_tab(id, |t| !t.loading && { t.loading = true; true });
                });
                Ok(())
            })),
            &mut token,
        )?;

        // Strip Edge-branded entries from the right-click menu.
        if let Ok(core11) = core.cast::<ICoreWebView2_11>() {
            core11.add_ContextMenuRequested(
                &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let items = args.MenuItems()?;
                    let mut count = 0u32;
                    items.Count(&mut count)?;
                    const EDGE: &[&str] = &[
                        "share", "webCapture", "webSelect", "readAloud", "openLinkInSidePane",
                        "searchInSidePane", "sidebarSearch", "collections", "sendTabToSelf",
                        "translate", "createQrCode", "smartActions", "moreActions", "edge",
                        "edgeSelection", "miniMenu", "sidebar",
                    ];
                    // Pass 1: mark Edge entries for removal.
                    let mut remove = vec![false; count as usize];
                    for i in 0..count {
                        if let Ok(item) = items.GetValueAtIndex(i) {
                            let mut p = PWSTR::null();
                            if item.Name(&mut p).is_ok() {
                                let name = take(p);
                                if EDGE.iter().any(|e| name.eq_ignore_ascii_case(e)) {
                                    remove[i as usize] = true;
                                }
                            }
                        }
                    }
                    // Pass 2: separators left leading, trailing, or doubled.
                    let kind_of = |i: u32| -> i32 {
                        items
                            .GetValueAtIndex(i)
                            .ok()
                            .and_then(|it| {
                                let mut k = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND(0);
                                it.Kind(&mut k).ok().map(|_| k.0)
                            })
                            .unwrap_or(-1)
                    };
                    let sep = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR.0;
                    let visible: Vec<u32> = (0..count).filter(|i| !remove[*i as usize]).collect();
                    let mut sep_run = true; // leading position counts as a run start
                    for (vi, &i) in visible.iter().enumerate() {
                        if kind_of(i) == sep {
                            let last = vi == visible.len() - 1;
                            if sep_run || last {
                                remove[i as usize] = true;
                            }
                            sep_run = true;
                        } else {
                            sep_run = false;
                        }
                    }
                    // Remove in reverse so indices stay valid.
                    for i in (0..count).rev() {
                        if remove[i as usize] {
                            let _ = items.RemoveValueAtIndex(i);
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        v.comp.add_CursorChanged(
            &CursorChangedEventHandler::create(Box::new(move |_, _| {
                defer(move |h| h.cursor_changed(h.win_of_tab(id), Target::Tab(id)));
                Ok(())
            })),
            &mut token,
        )?;

        // Frames can't embed the chrome UI either.
        core.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Uri(&mut p)?;
                if super::ui::is_app_url(&take(p)) {
                    args.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;

        let completed_nav = Rc::clone(&latest_nav);
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |wv, args| {
                let (Some(wv), Some(args)) = (wv, args) else { return Ok(()) };
                let mut nav_id = 0u64;
                args.NavigationId(&mut nav_id)?;
                if nav_id != completed_nav.get() {
                    return Ok(());
                }
                let mut success = BOOL(0);
                args.IsSuccess(&mut success)?;
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS(0);
                let _ = args.WebErrorStatus(&mut status);
                if success.as_bool() {
                    sample_core(&wv, id);
                    let mut sp = PWSTR::null();
                    let mut ok_src = String::new();
                    if wv.Source(&mut sp).is_ok() {
                        ok_src = take(sp);
                    }
                    defer(move |h| {
                        // NavigateToString (the error page) completes successfully on
                        // about:blank; the failed URL must survive that. Only a real
                        // page load clears it.
                        if !ok_src.is_empty() && ok_src != "about:blank" {
                            h.tab_errors.remove(&id);
                            h.record_history_visit(id, &ok_src);
                            crate::agent::activity::page_opened(h, id, &ok_src);
                        }
                        h.update_tab(id, |t| t.loading && { t.loading = false; true });
                        h.after(450, move |h| h.sample_theme_color(id));
                        h.after(1500, move |h| h.sample_theme_color(id));
                        h.after(3200, move |h| h.sample_theme_color(id));
                    });
                    return Ok(());
                }
                let mut http_status = 0i32;
                if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    let _ = args2.HttpStatusCode(&mut http_status);
                }
                let error = if http_status > 0 { None } else { super::errorpage::describe(status) };
                if let Some((title, msg)) = error {
                    // Main-frame failure: keep the failed URL in the tab and show
                    // Mirage's own error page instead of Edge's. Delayed slightly:
                    // a navigation that turns into a download also fails here, and
                    // DownloadStarting only fires afterwards — that case must keep
                    // the original page untouched.
                    let mut p = PWSTR::null();
                    let mut src = String::new();
                    if wv.Source(&mut p).is_ok() {
                        src = take(p);
                    }
                    let latest_nav = Rc::clone(&completed_nav);
                    defer(move |h| {
                        h.after(200, move |h| {
                            if nav_id != latest_nav.get() {
                                return;
                            }
                            let recent = |map: &std::collections::HashMap<TabId, u64>| {
                                map.get(&id).is_some_and(|ts| crate::state::now_ms().saturating_sub(*ts) < 3000)
                            };
                            if recent(&h.download_nav) || recent(&h.pdf_nav) {
                                h.download_nav.remove(&id);
                                h.pdf_nav.remove(&id);
                                h.update_tab(id, |t| t.loading && { t.loading = false; true });
                                return;
                            }
                            let failed = if src.is_empty() || src == "about:blank" {
                                h.state.tab(id).map(|t| t.url.clone()).unwrap_or_default()
                            } else {
                                src.clone()
                            };
                            let setting = h.state.settings.theme.clone();
                            let theme = if setting == "dark" { "dark" } else if setting == "light" { "light" } else { "system" };
                            h.tab_errors.insert(id, (failed.clone(), status));
                            if let Some(v) = h.views.get(&id) {
                                let hue = h
                                    .state
                                    .tab(id)
                                    .and_then(|tb| h.state.space(tb.space))
                                    .map(|s| s.hue)
                                    .unwrap_or(262);
                                let html = super::errorpage::render(&failed, status, title, msg, theme, hue);
                                let _ = v.core.NavigateToString(&HSTRING::from(html));
                            }
                            h.update_tab(id, |t| t.loading && { t.loading = false; true });
                        });
                    });
                    return Ok(());
                }
                defer(move |h| {
                    h.update_tab(id, |t| t.loading && { t.loading = false; true });
                });
                Ok(())
            })),
            &mut token,
        )?;

        core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |wv, args| {
                let Some(wv) = wv else { return Ok(()) };
                let same_document = args.is_some_and(|args| {
                    let mut is_new_document = BOOL(0);
                    args.IsNewDocument(&mut is_new_document).is_ok() && !is_new_document.as_bool()
                });
                defer(move |h| h.dismiss_autofill_for_tab(id));
                let mut p = PWSTR::null();
                wv.Source(&mut p)?;
                let url = take(p);
                if !url.is_empty() {
                    if !same_document {
                        defer(move |h| { h.dirty_pdfs.remove(&id); });
                    }
                    sample_core(&wv, id);
                    defer(move |h| {
                        // While the error page is up the webview sits on about:blank;
                        // the failed URL must stay in the tab so reload/omnibox keep it.
                        if h.tab_errors.contains_key(&id) && (url == "about:blank" || url.is_empty()) {
                            return;
                        }
                        if same_document {
                            h.record_history_visit(id, &url);
                            crate::agent::activity::page_opened(h, id, &url);
                        }
                        let old_url = h.state.tab(id).map(|tab| tab.url.clone());
                        let host_changed = old_url.as_deref().is_some_and(|old| host_of(old) != host_of(&url));
                        let site_host_changed = old_url
                            .as_deref()
                            .is_some_and(|old| super::site_zoom::host_for_url(old) != super::site_zoom::host_for_url(&url));
                        let url_for_update = url.clone();
                        h.update_tab(id, |t| {
                            if host_changed {
                                t.theme_color = None;
                            }
                            t.url != url_for_update && { t.url = url_for_update; true }
                        });
                        if host_changed {
                            h.after(250, move |h| h.sample_theme_color(id));
                        }
                        if site_host_changed {
                            h.apply_stored_site_zoom(id, &url);
                        }
                    });
                }
                Ok(())
            })),
            &mut token,
        )?;

        core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else { return Ok(()) };
                let (mut back, mut fwd) = (BOOL(0), BOOL(0));
                wv.CanGoBack(&mut back)?;
                wv.CanGoForward(&mut fwd)?;
                let (back, fwd) = (back.as_bool(), fwd.as_bool());
                sample_core(&wv, id);
                defer(move |h| {
                    h.update_tab(id, |t| {
                        let changed = t.can_go_back != back || t.can_go_forward != fwd;
                        t.can_go_back = back;
                        t.can_go_forward = fwd;
                        changed
                    })
                });
                Ok(())
            })),
            &mut token,
        )?;

        core.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else { return Ok(()) };
                let mut p = PWSTR::null();
                wv.DocumentTitle(&mut p)?;
                let title = take(p);
                let mut source_ptr = PWSTR::null();
                let source = if wv.Source(&mut source_ptr).is_ok() { take(source_ptr) } else { String::new() };
                sample_core(&wv, id);
                defer(move |h| {
                    h.record_history_title(id, &source, &title);
                    crate::agent::activity::page_title(h, id, &source, &title);
                    h.update_tab(id, |t| t.title != title && { t.title = title; true });
                });
                Ok(())
            })),
            &mut token,
        )?;

        if let Ok(core15) = core.cast::<ICoreWebView2_15>() {
            core15.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |wv, _| {
                    let Some(wv) = wv.and_then(|w| w.cast::<ICoreWebView2_15>().ok()) else { return Ok(()) };
                    let mut p = PWSTR::null();
                    wv.FaviconUri(&mut p)?;
                    if take(p).is_empty() {
                        defer(move |h| h.update_tab(id, |t| t.favicon.take().is_some()));
                        return Ok(());
                    }
                    wv.GetFavicon(
                        COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
                        &GetFaviconCompletedHandler::create(Box::new(move |hr, stream| {
                            hr?;
                            let data = stream.map(|s| read_stream(&s, MAX_FAVICON)).unwrap_or_default();
                            let icon = (!data.is_empty())
                                .then(|| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(data)));
                            defer(move |h| h.update_tab(id, |t| t.favicon != icon && { t.favicon = icon; true }));
                            Ok(())
                        })),
                    )
                })),
                &mut token,
            )?;
        }

        if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
            core8.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |wv, _| {
                    let Some(wv) = wv.and_then(|w| w.cast::<ICoreWebView2_8>().ok()) else { return Ok(()) };
                    let mut playing = BOOL(0);
                    wv.IsDocumentPlayingAudio(&mut playing)?;
                    let playing = playing.as_bool();
                    // Restart the idle clock either way, so a tab that just stopped playing
                    // isn't discarded immediately for time it spent exempt.
                    defer(move |h| {
                        h.update_tab(id, |t| {
                            t.audible != playing && {
                                t.audible = playing;
                                t.last_active = crate::state::now_ms();
                                true
                            }
                        })
                    });
                    Ok(())
                })),
                &mut token,
            )?;
        }

        if let Ok(core12) = core.cast::<ICoreWebView2_12>() {
            core12.add_StatusBarTextChanged(
                &StatusBarTextChangedEventHandler::create(Box::new(move |wv, _| {
                    let Some(wv) = wv.and_then(|w| w.cast::<ICoreWebView2_12>().ok()) else { return Ok(()) };
                    let mut p = PWSTR::null();
                    wv.StatusBarText(&mut p)?;
                    let text = take(p);
                    defer(move |h| {
                        if h.state.is_visible_anywhere(id) {
                            h.send_for_tab(id, serde_json::json!({ "kind": "link", "url": text }));
                        }
                    });
                    Ok(())
                })),
                &mut token,
            )?;
        }

        core.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else { return Ok(()) };
                let mut on = BOOL(0);
                wv.ContainsFullScreenElement(&mut on)?;
                let on = on.as_bool();
                defer(move |h| h.set_fullscreen_from(id, on));
                Ok(())
            })),
            &mut token,
        )?;

        core.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                defer(move |h| {
                    h.focus_from_window(h.win_of_tab(id));
                    h.dispatch(Action::CloseTab { id: Some(id) });
                });
                Ok(())
            })),
            &mut token,
        )?;

        {
            // Reload an unresponsive renderer only if it stays unresponsive
            // (~10s of repeat events); WV2 re-fires the event while it hangs.
            let unresponsive_since = std::rc::Rc::new(std::cell::Cell::new(0u64));
            core.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |wv, args| {
                let (Some(wv), Some(args)) = (wv, args) else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                args.ProcessFailedKind(&mut kind)?;
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                    // A crashed renderer leaves a blank page: reload it (Chrome shows a "sad tab").
                    let _ = wv.Reload();
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    // The whole WebView2 runtime died: every webview blanks out and the
                    // window degrades to a blurred shell. Nothing in-process can recover.
                    defer(|_| {
                        super::recover::restart("webview2 browser process exited");
                    });
                } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE {
                    let now = crate::state::now_ms() / 1000;
                    let since = unresponsive_since.get();
                    if since == 0 {
                        unresponsive_since.set(now);
                    } else if now.saturating_sub(since) >= 10 {
                        unresponsive_since.set(0);
                        let _ = wv.Reload();
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        }

        core.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Uri(&mut p)?;
                let uri = take(p);
                if is_edge_url(&uri) {
                    args.SetHandled(true)?;
                    return Ok(());
                }
                let mut user = BOOL(0);
                args.IsUserInitiated(&mut user)?;
                let from_extension = args
                    .cast::<ICoreWebView2NewWindowRequestedEventArgs3>()
                    .and_then(|a| a.OriginalSourceFrameInfo())
                    .and_then(|f| {
                        let mut p = PWSTR::null();
                        f.Source(&mut p)?;
                        Ok(take(p))
                    })
                    .is_ok_and(|s| s.starts_with("chrome-extension://"));
                let web = uri.starts_with("https://") || uri.starts_with("http://") || uri.starts_with("about:blank")
                    || uri.starts_with("chrome-extension://");
                // Popup blocker: only user gestures (and extensions) may open windows.
                if !web || !(user.as_bool() || from_extension) || super::ui::is_app_url(&uri) {
                    args.SetHandled(true)?;
                    return Ok(());
                }
                let deferral = args.GetDeferral()?;
                defer(move |h| h.adopt_new_window(Some(id), uri, args, deferral));
                Ok(())
            })),
            &mut token,
        )?;

        core.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Source(&mut p)?;
                let source = take(p);
                let host = host_of(&source);
                let mut p = PWSTR::null();
                args.WebMessageAsJson(&mut p)?;
                let json = take(p);
                match host.as_deref() {
                    Some(STORE_HOST) if crate::ext::store_origin(&source) => defer(move |h| h.on_store_message(id, &json)),
                    Some(super::pdf::PDF_HOST) if super::pdf::is_pdf_editor_url(&source) => defer(move |h| h.on_pdf_message(id, &source, &json)),
                    _ if !super::ui::is_app_url(&source) => {
                        defer(move |h| h.on_page_password_event(id, &source, &json))
                    }
                    _ => {}
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

pub fn read_stream(stream: &IStream, max: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    unsafe {
        let _ = stream.Seek(0, STREAM_SEEK_SET, None);
    }
    loop {
        let mut read = 0u32;
        let hr = unsafe { stream.Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut read)) };
        if hr.is_err() || read == 0 {
            break;
        }
        if out.len() + read as usize > max {
            return Vec::new();
        }
        out.extend_from_slice(&chunk[..read as usize]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::is_edge_url;

    #[test]
    fn edge_scheme_detection_is_case_insensitive() {
        assert!(is_edge_url("edge://settings"));
        assert!(is_edge_url("EDGE://settings"));
        assert!(!is_edge_url("https://edge.example"));
        assert!(!is_edge_url("notedge://settings"));
    }
}
