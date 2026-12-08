//! Per-connection CDP routing with Target-domain emulation, scoped to one task space.
//! Page targets are the space's tabs (real WebView2 devtools targetIds); OOPIF
//! iframe targets arrive through WebView2's flatten auto-attach with real child
//! session ids. Everything is funnelled through `CallDevToolsProtocolMethod`
//! (page sessions) and `CallDevToolsProtocolMethodForSession` (child sessions).

use std::collections::HashMap;

use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{HSTRING, Interface};

use crate::host::{defer, Host};
use crate::state::{SpaceId, TabId};

/// CDP events forwarded to agent connections (one WebView2 receiver per name).
pub const EVENT_NAMES: &[&str] = &[
    "Target.attachedToTarget",
    "Target.detachedFromTarget",
    "Target.targetCreated",
    "Target.targetInfoChanged",
    "Target.targetDestroyed",
    "Page.frameNavigated",
    "Page.frameStartedLoading",
    "Page.frameStoppedLoading",
    "Page.domContentEventFired",
    "Page.loadEventFired",
    "Page.javascriptDialogOpening",
    "Page.javascriptDialogClosed",
    "Page.fileChooserOpened",
    // Page.downloadWillBegin/downloadProgress are synthesized in
    // download_starting (guid-matched to the ResultFilePath name); WebView2's
    // native events use unrelated guids and must not reach the SDK.
    "Page.interstitialShown",
    "Page.interstitialHidden",
    "Runtime.consoleAPICalled",
    "Runtime.exceptionThrown",
    "Console.messageAdded",
    "Runtime.executionContextCreated",
    "Runtime.executionContextDestroyed",
    "Runtime.executionContextsCleared",
    "DOM.documentUpdated",
    "DOM.setChildNodes",
    "DOM.attributeModified",
    "DOM.childNodeCountUpdated",
    "DOM.childNodeInserted",
    "DOM.childNodeRemoved",
    "Network.requestWillBeSent",
    "Network.responseReceived",
    "Network.loadingFinished",
    "Network.loadingFailed",
    "Network.eventSourceMessageReceived",
    "Network.webSocketCreated",
    "Network.webSocketWillSendHandshakeRequest",
    "Network.webSocketHandshakeResponseReceived",
    "Network.webSocketFrameSent",
    "Network.webSocketFrameReceived",
    "Network.webSocketClosed",
    "Network.webSocketFrameError",
    "Log.entryAdded",
];

#[derive(Clone, Debug)]
pub enum Binding {
    /// Synthetic page session -> the webview's main CDP session.
    Page(TabId),
    /// A real WebView2 child (OOPIF) session id.
    Child { tab: TabId, session: String },
}

impl Binding {
    pub fn tab(&self) -> TabId {
        match self {
            Binding::Page(t) | Binding::Child { tab: t, .. } => *t,
        }
    }

    pub fn space(&self, h: &Host) -> Option<SpaceId> {
        h.state.tab(self.tab()).map(|t| t.space)
    }
}

#[derive(Default)]
pub struct CdpState {
    pub seq: u64,
    /// SDK sessionId -> binding.
    pub sessions: HashMap<String, Binding>,
    /// Whether console events are hidden for each SDK session.
    pub hide_console: HashMap<String, bool>,
    /// OOPIF targetId -> recorded auto-attached iframe target.
    pub iframes: HashMap<String, Iframe>,
    /// Target.setDiscoverTargets was sent: emit lifecycle events for space tabs.
    pub discover: bool,
}

#[derive(Clone)]
pub struct Iframe {
    pub tab: TabId,
    /// Real WebView2 child session id (also the SDK-visible session id).
    pub session: String,
    pub target: Value,
}

impl CdpState {
    fn next_sid(&mut self) -> String {
        self.seq += 1;
        format!("{:016x}", self.seq)
    }
}

// ---------- WebView2 CDP transport ----------

/// Sends a CDP message to a tab's webview. `child` = real WV2 session id for
/// OOPIF commands; `None` = the page's main session. `done` runs on the UI
/// thread with the raw response JSON string (or an error string).
pub fn wv2_send(
    h: &Host,
    tab: TabId,
    child: Option<&str>,
    method: &str,
    params: &str,
    done: impl FnOnce(std::result::Result<String, String>) + 'static,
) {
    let Some(v) = h.views.get(&tab) else {
        defer(move |_| done(Err("web contents unavailable".to_string())));
        return;
    };
    let core = v.core.clone();
    let child = child.map(str::to_owned);
    let method = method.to_owned();
    let params = if params.is_empty() { "{}".to_owned() } else { params.to_owned() };
    let callback_method = method.clone();
    type Done = Box<dyn FnOnce(std::result::Result<String, String>)>;
    let done = std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(done) as Done)));
    let handler_for = |slot: &std::rc::Rc<std::cell::RefCell<Option<Done>>>| {
        let slot = slot.clone();
        let method = callback_method.clone();
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
            move |hr: windows_core::Result<()>, json: String| -> windows_core::Result<()> {
                let has_hresult_error = hr.is_err();
                let protocol_error = method == "Runtime.evaluate"
                    && serde_json::from_str::<Value>(&json)
                        .ok()
                        .is_some_and(|value| value.get("error").is_some());
                let out = if has_hresult_error && protocol_error {
                    Ok(json)
                } else {
                    hr.map(|_| json).map_err(|e| e.to_string())
                };
                if let Some(f) = slot.borrow_mut().take() {
                    defer(move |_| f(out));
                }
                Ok(())
            },
        ))
    };
    let res = unsafe {
        if let Some(sess) = child.as_deref() {
            match core.cast::<ICoreWebView2_11>() {
                Ok(c11) => c11.CallDevToolsProtocolMethodForSession(
                    &HSTRING::from(sess),
                    &HSTRING::from(&method),
                    &HSTRING::from(&params),
                    &handler_for(&done),
                ),
                Err(e) => Err(e),
            }
        } else {
            core.CallDevToolsProtocolMethod(
                &HSTRING::from(&method),
                &HSTRING::from(&params),
                &handler_for(&done),
            )
        }
    };
    if let Err(e) = res {
        if let Some(f) = done.borrow_mut().take() {
            defer(move |_| f(Err(e.to_string())));
        }
    }
}

/// Real devtools targetId for a tab: `Target.getTargetInfo`, falling back to
/// the main frame id from `Page.getFrameTree` (same value in Chromium).
pub fn fetch_target_id(h: &mut Host, tab: TabId, then: impl FnOnce(&mut Host, Option<String>) + 'static) {
    if let Some(id) = h.agent.target_ids.get(&tab) {
        let id = id.clone();
        h.after(0, move |h| then(h, Some(id)));
        return;
    }
    wv2_send(h, tab, None, "Target.getTargetInfo", "{}", move |res| {
        defer(move |h| {
            // WebView2 returns the bare result object (`{"targetInfo":{..}}`),
            // not a `{"result":..}` envelope.
            let id = res.ok().and_then(|j| {
                let v = serde_json::from_str::<Value>(&j).ok()?;
                let ti = &v["result"]["targetInfo"];
                let ti = if ti.is_object() { ti } else { &v["targetInfo"] };
                ti["targetId"].as_str().map(str::to_owned)
            });
            match id {
                Some(id) => {
                    h.agent.target_ids.insert(tab, id.clone());
                    then(h, Some(id));
                }
                None => fetch_target_id_fallback(h, tab, then),
            }
        });
    });
}

fn fetch_target_id_fallback(h: &mut Host, tab: TabId, then: impl FnOnce(&mut Host, Option<String>) + 'static) {
    wv2_send(h, tab, None, "Page.getFrameTree", "{}", move |res| {
        defer(move |h| {
            let id = res.ok().and_then(|j| {
                let v = serde_json::from_str::<Value>(&j).ok()?;
                let ft = &v["result"]["frameTree"];
                let ft = if ft.is_object() { ft } else { &v["frameTree"] };
                ft["frame"]["id"].as_str().map(str::to_owned)
            });
            if let Some(id) = &id {
                h.agent.target_ids.insert(tab, id.clone());
            }
            then(h, id);
        });
    });
}

// ---------- event subscriptions ----------

/// Ensures protocol-event receivers exist for `tab` (once per tab, shared by
/// all connections).
pub fn ensure_events(h: &mut Host, tab: TabId) {
    let first = h.agent.subscribed.insert(tab);
    if first {
        subscribe_tab(h, tab);
    }
}

fn subscribe_tab(h: &mut Host, tab: TabId) {
    let Some(v) = h.views.get(&tab) else { return };
    let core = v.core.clone();
    unsafe {
        for name in EVENT_NAMES {
            let Ok(receiver) = core.GetDevToolsProtocolEventReceiver(&HSTRING::from(*name)) else { continue };
            let tab_copy = tab;
            let name_static: &'static str = name;
            let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(
                move |_, args| {
                    let (params, sid) = args
                        .map(|a| {
                            let mut p = windows::core::PWSTR::null();
                            let params = a.ParameterObjectAsJson(&mut p).ok().map(|_| webview2_com::take_pwstr(p)).unwrap_or_else(|| "{}".into());
                            let sid = a
                                .cast::<ICoreWebView2DevToolsProtocolEventReceivedEventArgs2>()
                                .ok()
                                .and_then(|a2| {
                                    let mut s = windows::core::PWSTR::null();
                                    a2.SessionId(&mut s).ok().map(|_| webview2_com::take_pwstr(s))
                                })
                                .unwrap_or_default();
                            (params, sid)
                        })
                        .unwrap_or_else(|| ("{}".into(), String::new()));
                    defer(move |h| h.agent_cdp_event(tab_copy, name_static, params, sid));
                    Ok(())
                },
            ));
            let mut token = 0i64;
            if receiver.add_DevToolsProtocolEventReceived(&handler, &mut token).is_ok() {
                h.agent.event_tokens.insert((tab, name_static), (token, receiver));
            }
        }
    }
}

// ---------- Target emulation ----------

/// Space tabs as CDP targetInfos (real targetIds, lazily fetched).
fn page_targets(h: &mut Host, space: SpaceId) -> Vec<(TabId, Value)> {
    h.state
        .tabs
        .iter()
        .filter(|t| t.space == space && !t.essential)
        .map(|t| {
            let target = json!({
                "targetId": h.agent.target_ids.get(&t.id).cloned().unwrap_or_default(),
                "type": "page",
                "title": t.title,
                "url": t.url,
                "attached": false,
                "canAccessOpener": false,
                "browserContextId": "",
                "pid": 0,
            });
            (t.id, target)
        })
        .collect()
}

/// Handles one `{"op":"cdp"}` envelope on the UI thread.
pub fn handle(h: &mut Host, conn: u64, task: Option<SpaceId>, msg: &str) {
    let Ok(m) = serde_json::from_str::<Value>(msg) else {
        push(h, conn, json!({"cdpError": "invalid CDP message", "code": "EGO_CDP_SEND_FAILED"}));
        return;
    };
    let method = m["method"].as_str().unwrap_or("").to_owned();
    if method.is_empty() {
        push(h, conn, json!({"cdpError": "missing method", "code": "EGO_CDP_SEND_FAILED"}));
        return;
    }
    // Control check: delegated spaces reject every CDP send.
    if let Some(reason) = control_block(h, conn, task) {
        push(h, conn, json!({"cdpError": reason, "code": "EGO_TASK_SPACE_USER_IN_CONTROL"}));
        return;
    }
    let Some(space) = task.filter(|s| space_ok(h, *s)) else {
        push(h, conn, json!({"cdpError": "Task space not selected", "code": "EGO_TASK_SPACE_NOT_SELECTED"}));
        return;
    };
    let id = m["id"].clone();
    let params = m["params"].clone();
    let session = m["sessionId"].as_str().map(str::to_owned);

    if let Some(result) = ego_automated_response(&method) {
        let Some(sid) = session.clone() else {
            respond_err(h, conn, id, None, "egoAutomated method requires a sessionId");
            return;
        };
        let binding = h.agent.conns.get(&conn).and_then(|c| c.cdp.sessions.get(&sid));
        if !binding.is_some_and(|binding| binding.space(h) == Some(space)) {
            respond_err(h, conn, id, Some(sid), "Session with given id not found");
            return;
        }
        if method != "egoAutomated.ping" {
            if let Some(c) = h.agent.conns.get_mut(&conn) {
                c.cdp.hide_console.insert(sid.clone(), method == "egoAutomated.enable");
            }
        }
        respond(h, conn, id, Some(sid), result);
        return;
    }

    match method.as_str() {
        "Browser.getVersion" => respond(h, conn, id, session, json!({
            "protocolVersion": "1.3",
            "product": format!("Mirage/{}", env!("CARGO_PKG_VERSION")),
            "revision": "",
            "userAgent": "",
            "jsVersion": "",
        })),
        "Browser.getBrowserCommandLine" => respond(h, conn, id, session, json!({"arguments": []})),
        "Browser.setDownloadBehavior" | "Page.setDownloadBehavior" => {
            match params["behavior"].as_str().unwrap_or("default") {
                "allow" | "allowAndName" => {
                    if let Some(d) = params["downloadPath"].as_str() {
                        h.agent.download_dir = Some(d.to_owned());
                    }
                    h.agent.download_denied = false;
                }
                "deny" => h.agent.download_denied = true,
                _ => {
                    h.agent.download_dir = None;
                    h.agent.download_denied = false;
                }
            }
            respond(h, conn, id, session, json!({}));
        }
        "Browser.cancelDownload" => {
            let guid = params["guid"].as_str().unwrap_or("").to_owned();
            if let Some((_, op)) = h.agent.downloads.remove(&guid) {
                unsafe { let _ = op.Cancel(); }
            }
            respond(h, conn, id, session, json!({}));
        }
        "Page.handleJavaScriptDialog" => {
            let sid = session.clone().unwrap_or_default();
            let tab = h
                .agent
                .conns
                .get(&conn)
                .and_then(|c| c.cdp.sessions.get(&sid))
                .map(|b| b.tab())
                // Session-less or stale-session sends still resolve: a space
                // has at most one pending dialog per tab, and dialogs are
                // page-modal anyway.
                .or_else(|| {
                    h.agent
                        .dialogs
                        .keys()
                        .copied()
                        .find(|t| h.state.tab(*t).is_some_and(|x| x.space == space))
                });
            let accept = params["accept"].as_bool().unwrap_or(false);
            let prompt_text = params["promptText"].as_str().map(str::to_owned);
            if let Some(d) = tab.and_then(|t| h.agent.dialogs.remove(&t)) {
                unsafe {
                    if accept {
                        if let Some(pt) = prompt_text.as_deref() {
                            let _ = d.args.SetResultText(&HSTRING::from(pt));
                        }
                        let _ = d.args.Accept();
                    }
                    let _ = d.deferral.Complete();
                }
                if let Some(t) = tab {
                    crate::agent::activity::dialog_result(h, t, accept);
                    emit_page_event(h, t, "Page.javascriptDialogClosed", json!({
                        "result": accept,
                        "userInput": prompt_text.clone().unwrap_or_default(),
                    }));
                }
                respond(h, conn, id, session, json!({}));
            } else if let Some(t) = tab {
                let text = prompt_text.as_deref().unwrap_or("");
                if h.agent_script_dialog_result(t, accept, text) {
                    emit_page_event(h, t, "Page.javascriptDialogClosed", json!({
                        "result": accept,
                        "userInput": text,
                    }));
                    respond(h, conn, id, session, json!({}));
                } else {
                    respond_err(h, conn, id, session, "No dialog is showing");
                }
            } else {
                respond_err(h, conn, id, session, "No dialog is showing");
            }
        }
        "Target.getTargets" => {
            let mut infos = Vec::new();
            for (tab, mut t) in page_targets(h, space) {
                // Fill real targetIds lazily; emit what we have plus recorded iframes.
                if let Some(tid) = h.agent.target_ids.get(&tab) {
                    t["targetId"] = json!(tid);
                    t["attached"] = json!(h.agent.conns.get(&conn).is_some_and(|c| c.cdp.sessions.values().any(|b| matches!(b, crate::agent::cdp::Binding::Page(x) if *x == tab))));
                }
                infos.push(t);
            }
            for f in h.agent.child_targets.values().cloned().collect::<Vec<_>>() {
                if h.state.tab(f.tab).is_some_and(|t| t.space == space && !t.essential) {
                    infos.push(f.target.clone());
                }
            }
            respond(h, conn, id, session, json!({"targetInfos": infos}));
        }
        "Target.getTargetInfo" => {
            let tid = params["targetId"].as_str().unwrap_or("").to_owned();
            let info = find_target(h, conn, space, &tid);
            match info {
                Some(t) => respond(h, conn, id, session, json!({"targetInfo": t})),
                None => respond_err(h, conn, id, session, "No target with given id"),
            }
        }
        "Target.attachToTarget" => {
            let tid = params["targetId"].as_str().unwrap_or("").to_owned();
            let flatten = params["flatten"].as_bool().unwrap_or(false);
            attach(h, conn, space, &tid, flatten, id, session);
        }
        "Target.detachFromTarget" => {
            let sid = params["sessionId"].as_str().unwrap_or("").to_owned();
            if let Some(c) = h.agent.conns.get_mut(&conn) {
                c.cdp.sessions.remove(&sid);
                c.cdp.hide_console.remove(&sid);
            }
            respond(h, conn, id, session, json!({}));
        }
        "Target.setAutoAttach" => {
            // Forward to the owning session's webview; WV2 then emits
            // Target.attachedToTarget for OOPIFs with real child session ids.
            let Some(sid) = session.clone() else {
                respond_err(h, conn, id, None, "setAutoAttach requires a sessionId");
                return;
            };
            let binding = h.agent.conns.get(&conn).and_then(|c| c.cdp.sessions.get(&sid).cloned());
            let Some(binding) = binding else {
                respond_err(h, conn, id, Some(sid), "Session with given id not found");
                return;
            };
            if binding.space(h) != Some(space) {
                respond_err(h, conn, id, Some(sid), "Session belongs to another task space");
                return;
            }
            let tab = binding.tab();
            let child = match &binding {
                Binding::Page(_) => None,
                Binding::Child { session, .. } => Some(session.clone()),
            };
            let params_json = params.to_string();
            let conn2 = conn;
            wv2_send(h, tab, child.as_deref(), "Target.setAutoAttach", &params_json, move |res| {
                defer(move |h| match res {
                    Ok(j) => forward_response(h, conn2, id, Some(sid.clone()), j),
                    Err(e) => respond_err(h, conn2, id, Some(sid.clone()), &e.to_string()),
                });
            });
        }
        "Target.setDiscoverTargets" => {
            if let Some(c) = h.agent.conns.get_mut(&conn) {
                c.cdp.discover = params["discover"].as_bool().unwrap_or(false);
            }
            respond(h, conn, id, session, json!({}));
            if params["discover"].as_bool().unwrap_or(false) {
                emit_discover(h, conn, space);
            }
        }
        "Target.activateTarget" => {
            let tid = params["targetId"].as_str().unwrap_or("").to_owned();
            if let Some(tab) = tab_for_target(h, conn, space, &tid) {
                h.dispatch(crate::state::Action::AgentActivateTab { space, id: tab });
                respond(h, conn, id, session, json!({}));
            } else {
                respond_err(h, conn, id, session, "No target with given id");
            }
        }
        "Target.closeTarget" => {
            let tid = params["targetId"].as_str().unwrap_or("").to_owned();
            if let Some(tab) = tab_for_target(h, conn, space, &tid) {
                h.dispatch(crate::state::Action::AgentCloseTab { id: tab });
                respond(h, conn, id, session, json!({"success": true}));
            } else {
                respond_err(h, conn, id, session, "No target with given id");
            }
        }
        "Target.sendMessageToTarget" => {
            respond_err(h, conn, id, session, "sendMessageToTarget is not supported; use sessionId commands");
        }
        _ => {
            // Page/Runtime/DOM/Network/Input/Accessibility/... -> owning webview.
            let Some(sid) = session.clone() else {
                respond_err(h, conn, id, None, "Command requires a sessionId");
                return;
            };
            let binding = h.agent.conns.get(&conn).and_then(|c| c.cdp.sessions.get(&sid).cloned());
            let Some(binding) = binding else {
                respond_err(h, conn, id, Some(sid), "Session with given id not found");
                return;
            };
            if binding.space(h) != Some(space) {
                respond_err(h, conn, id, Some(sid), "Session belongs to another task space");
                return;
            }
            let tab = binding.tab();
            let child = match &binding {
                Binding::Page(_) => None,
                Binding::Child { session, .. } => Some(session.clone()),
            };
            let metrics_update = match (&binding, method.as_str()) {
                (Binding::Page(_), "Emulation.setDeviceMetricsOverride") => {
                    parse_metrics_override(&params).map(Some)
                }
                (Binding::Page(_), "Emulation.clearDeviceMetricsOverride") => Some(None),
                _ => None,
            };
            let click = if method == "Input.dispatchMouseEvent"
                && params["type"].as_str() == Some("mousePressed")
                && params["button"].as_str().unwrap_or("left") == "left"
                && params["clickCount"].as_f64().unwrap_or(1.0) <= 1.0
            {
                Some((params["x"].as_f64().unwrap_or(0.0), params["y"].as_f64().unwrap_or(0.0)))
            } else {
                None
            };
            let input_text = match method.as_str() {
                "Input.insertText" => params["text"]
                    .as_str()
                    .map(|text| (text.to_owned(), crate::agent::activity::TextOrigin::InsertText)),
                "Input.dispatchKeyEvent" => match params["type"].as_str() {
                    Some("keyDown") if params["modifiers"].as_u64().unwrap_or(0) & 7 != 0 => None,
                    Some("keyDown") => params["text"]
                        .as_str()
                        .filter(|text| crate::agent::activity::printable(text))
                        .map(|text| (text.to_owned(), crate::agent::activity::TextOrigin::KeyDown)),
                    Some("char") if params["modifiers"].as_u64().unwrap_or(0) & 7 == 0 => params["text"]
                        .as_str()
                        .filter(|text| crate::agent::activity::printable(text))
                        .map(|text| (text.to_owned(), crate::agent::activity::TextOrigin::Char)),
                    _ => None,
                },
                _ => None,
            };
            let key_down = (method == "Input.dispatchKeyEvent" && params["type"].as_str() == Some("keyDown"))
                .then(|| {
                    let text = params["text"].as_str().unwrap_or("");
                    let modifiers = params["modifiers"].as_u64().unwrap_or(0) as u32;
                    (text, modifiers)
                })
                .filter(|(text, modifiers)| !crate::agent::activity::printable(text) || modifiers & 7 != 0)
                .map(|_| {
                    (
                        params["key"].as_str().unwrap_or("").to_owned(),
                        params["modifiers"].as_u64().unwrap_or(0) as u32,
                    )
                });
            let direct_fill = (method == "Runtime.callFunctionOn")
                .then(|| crate::agent::activity::sdk_direct_fill(&params))
                .flatten();
            // Surface the agent's pointer to the UI: page-session mouse events
            // only (OOPIF child coords are frame-local). Moves are throttled.
            if method == "Input.dispatchMouseEvent" && matches!(binding, Binding::Page(_)) {
                let x = params["x"].as_f64().unwrap_or(f64::NAN);
                let y = params["y"].as_f64().unwrap_or(f64::NAN);
                let ty = params["type"].as_str().unwrap_or("");
                if x.is_finite() && y.is_finite() {
                    let now = crate::state::now_ms();
                    let fresh = ty != "mouseMoved"
                        || h.agent
                            .cursor_moves
                            .get(&tab)
                            .map_or(true, |last| now.saturating_sub(*last) >= 33);
                    if fresh {
                        h.agent.cursor_moves.insert(tab, now);
                        h.send_for_tab(tab, json!({
                            "kind": "agentCursor",
                            "space": space,
                            "tab": tab,
                            "x": x,
                            "y": y,
                            "click": ty == "mousePressed",
                        }));
                    }
                }
            }
            let child_for_activity = child.clone();
            let params_json = if params.is_null() { "{}".into() } else { params.to_string() };
            let conn2 = conn;
            let sid2 = sid.clone();
            let method2 = method.clone();
            wv2_send(h, tab, child.as_deref(), &method, &params_json, move |res| {
                defer(move |h| match res {
                    Ok(j) => {
                        let succeeded = serde_json::from_str::<Value>(&j)
                            .ok()
                            .is_some_and(|response| response.get("error").is_none());
                        if succeeded {
                            if let Some(size) = metrics_update {
                                h.set_agent_metrics_override(tab, size);
                            }
                            if let Some((text, origin)) = input_text {
                                crate::agent::activity::input_text(
                                    h,
                                    tab,
                                    child_for_activity.clone(),
                                    &text,
                                    origin,
                                    None,
                                );
                            } else if let Some(fill) = direct_fill
                                .filter(|_| crate::agent::activity::direct_fill_succeeded(&j))
                            {
                                let crate::agent::activity::DirectFill { text, object_id } = fill;
                                crate::agent::activity::input_text(
                                    h,
                                    tab,
                                    child_for_activity.clone(),
                                    &text,
                                    crate::agent::activity::TextOrigin::DirectFill,
                                    object_id,
                                );
                            }
                            if let Some((key, modifiers)) = key_down {
                                crate::agent::activity::key_down(h, tab, &key, modifiers);
                            }
                            if let Some((x, y)) = click {
                                crate::agent::activity::click(h, tab, child_for_activity.as_deref(), x, y);
                            }
                        }
                        forward_response(h, conn2, id, Some(sid2.clone()), j);
                    }
                    // Echo the method name: callers distinguish unsupported
                    // methods from transport failures by the message text.
                    Err(e) => respond_err(h, conn2, id, Some(sid2.clone()), &format!("{method2}: {e}")),
                });
            });
        }
    }
}

fn parse_metrics_override(params: &Value) -> Option<(u32, u32)> {
    let width = u32::try_from(params["width"].as_u64()?).ok()?;
    let height = u32::try_from(params["height"].as_u64()?).ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

fn ego_automated_response(method: &str) -> Option<Value> {
    match method {
        "egoAutomated.ping" => Some(json!({"result": "pong"})),
        "egoAutomated.enable" | "egoAutomated.disable" => Some(json!({})),
        _ => None,
    }
}

// ---------- helpers ----------

fn space_ok(h: &Host, space: SpaceId) -> bool {
    h.state.space(space).is_some_and(|s| s.agent.is_some())
}

/// Returns Some(reason) when the task space is under user control.
fn control_block(h: &Host, conn: u64, task: Option<SpaceId>) -> Option<String> {
    let space = task?;
    let s = h.state.space(space)?;
    let a = s.agent.as_ref()?;
    if a.ownership == "agentDelegatedToUser" {
        Some(a.reason.clone().unwrap_or_else(|| "manual_takeover".into()))
    } else {
        let _ = conn;
        None
    }
}

fn tab_for_target(h: &Host, conn: u64, space: SpaceId, tid: &str) -> Option<TabId> {
    // Page target?
    for t in h.state.tabs.iter().filter(|t| t.space == space && !t.essential) {
        if h.agent.target_ids.get(&t.id).map(String::as_str) == Some(tid) {
            return Some(t.id);
        }
    }
    // Iframe target -> its tab.
    h.agent.conns.get(&conn).and_then(|c| c.cdp.iframes.get(tid)).map(|f| f.tab)
        .or_else(|| h.agent.child_targets.iter().find_map(|((target_tab, target_id), f)| {
            (target_id == tid && h.state.tab(*target_tab).is_some_and(|t| t.space == space && !t.essential))
                .then_some(f.tab)
        }))
}

fn find_target(h: &Host, conn: u64, space: SpaceId, tid: &str) -> Option<Value> {
    for t in h.state.tabs.iter().filter(|t| t.space == space && !t.essential) {
        if h.agent.target_ids.get(&t.id).map(String::as_str) == Some(tid) {
            return Some(json!({
                "targetId": tid,
                "type": "page",
                "title": t.title,
                "url": t.url,
                "attached": h.agent.conns.get(&conn).is_some_and(|c| c.cdp.sessions.values().any(|b| matches!(b, Binding::Page(x) if *x == t.id))),
                "canAccessOpener": false,
                "browserContextId": "",
                "pid": 0,
            }));
        }
    }
    h.agent.conns.get(&conn).and_then(|c| c.cdp.iframes.get(tid)).cloned()
        .or_else(|| h.agent.child_targets.iter().find_map(|((target_tab, target_id), f)| {
            (target_id == tid && h.state.tab(*target_tab).is_some_and(|t| t.space == space && !t.essential))
                .then(|| f.clone())
        }))
        .map(|f| {
            let mut t = f.target;
            t["attached"] = json!(true);
            t
        })
}

fn attach(h: &mut Host, conn: u64, space: SpaceId, tid: &str, _flatten: bool, id: Value, session: Option<String>) {
    // Iframe target already auto-attached: return its real child session id.
    let child = h.agent.conns.get(&conn).and_then(|c| c.cdp.iframes.get(tid).cloned())
        .or_else(|| h.agent.child_targets.iter().find_map(|((target_tab, target_id), f)| {
            (target_id == tid && h.state.tab(*target_tab).is_some_and(|t| t.space == space && !t.essential))
                .then(|| f.clone())
        }));
    if let Some(f) = child {
        if let Some(c) = h.agent.conns.get_mut(&conn) {
            c.cdp.iframes.insert(tid.to_owned(), f.clone());
            c.cdp.sessions.insert(f.session.clone(), Binding::Child { tab: f.tab, session: f.session.clone() });
            c.cdp.hide_console.entry(f.session.clone()).or_insert(true);
        }
        respond(h, conn, id, session, json!({"sessionId": f.session}));
        return;
    }
    // Page target of this space.
    let Some(tab) = (|| {
        for t in h.state.tabs.iter().filter(|t| t.space == space && !t.essential) {
            if h.agent.target_ids.get(&t.id).map(String::as_str) == Some(tid) {
                return Some(t.id);
            }
        }
        None
    })() else {
        respond_err(h, conn, id, session, "No target with given id");
        return;
    };
    // Ensure the targetId is known (fetch async if needed, then attach).
    if !h.agent.target_ids.contains_key(&tab) {
        let conn2 = conn;
        let tid2 = tid.to_owned();
        let id2 = id.clone();
        let session2 = session.clone();
        fetch_target_id(h, tab, move |h, _| {
            // targetId now cached; verify it matches the requested one, then attach.
            let known = h.agent.target_ids.get(&tab).cloned();
            if known.as_deref() == Some(tid2.as_str()) || tid2.is_empty() {
                attach_page(h, conn2, tab, id2, session2);
            } else {
                respond_err(h, conn2, id2, session2, "No target with given id");
            }
        });
        return;
    }
    attach_page(h, conn, tab, id, session);
}

fn attach_page(h: &mut Host, conn: u64, tab: TabId, id: Value, session: Option<String>) {
    let sid = {
        let c = match h.agent.conns.get_mut(&conn) { Some(c) => c, None => return };
        let sid = c.cdp.next_sid();
        c.cdp.sessions.insert(sid.clone(), Binding::Page(tab));
        c.cdp.hide_console.insert(sid.clone(), true);
        sid
    };
    crate::agent::cdp::ensure_events(h, tab);
    respond(h, conn, id, session, json!({"sessionId": sid}));
}

fn emit_discover(h: &mut Host, conn: u64, space: SpaceId) {
    for (tab, mut t) in page_targets(h, space) {
        if let Some(tid) = h.agent.target_ids.get(&tab) {
            t["targetId"] = json!(tid);
        }
        if let Some(opener) = h.state.tab(tab).and_then(|t| t.opener) {
            t["openerId"] = json!(h.agent.target_ids.get(&opener).cloned().unwrap_or_default());
            t["canAccessOpener"] = json!(true);
        }
        push_event(h, conn, "Target.targetCreated", json!({"targetInfo": t}));
    }
}

/// A tab's webview finished initializing: announce it as a CDP page target to
/// connections discovering this space (popups the agent did not create itself).
pub fn tab_created(h: &mut Host, tab: TabId) {
    let Some(t) = h.state.tab(tab) else { return };
    if t.essential {
        return;
    }
    let space = t.space;
    let interested: Vec<u64> = h
        .agent
        .conns
        .iter()
        .filter(|(_, c)| c.cdp.discover && c.task == Some(space))
        .map(|(id, _)| *id)
        .collect();
    if interested.is_empty() {
        return;
    }
    let opener = t.opener;
    // Resolve the opener's targetId too so targetInfo.openerId is meaningful.
    let need_opener = opener.is_some_and(|o| !h.agent.target_ids.contains_key(&o));
    fetch_target_id(h, tab, move |h, tid| {
        let Some(tid) = tid else { return };
        if need_opener {
            if let Some(o) = opener {
                fetch_target_id(h, o, move |h, _| emit_created(h, interested, tab, tid));
                return;
            }
        }
        emit_created(h, interested, tab, tid);
    });
}

fn emit_created(h: &mut Host, interested: Vec<u64>, tab: TabId, tid: String) {
    let Some(t) = h.state.tab(tab) else { return };
    let opener_tid = t.opener.and_then(|o| h.agent.target_ids.get(&o).cloned()).unwrap_or_default();
    let info = json!({
        "targetId": tid,
        "type": "page",
        "title": t.title,
        "url": t.url,
        "attached": false,
        "canAccessOpener": t.opener.is_some(),
        "openerId": opener_tid,
        "browserContextId": "",
        "pid": 0,
    });
    for conn in &interested {
        push_event(h, *conn, "Target.targetCreated", json!({"targetInfo": info}));
    }
}

/// Called when a tab's url/title changes: emit targetInfoChanged to discovering conns.
pub fn tab_changed(h: &mut Host, tab: TabId) {
    let Some(t) = h.state.tab(tab) else { return };
    let space = t.space;
    let Some(real) = h.agent.target_ids.get(&tab).cloned() else { return };
    let info = json!({
        "targetId": real,
        "type": "page",
        "title": t.title,
        "url": t.url,
        "attached": false,
        "canAccessOpener": false,
        "browserContextId": "",
        "pid": 0,
    });
    let conns: Vec<u64> = h.agent.conns.iter()
        .filter(|(_, c)| c.cdp.discover && c.task_space(h) == Some(space))
        .map(|(id, _)| *id)
        .collect();
    for conn in conns {
        push_event(h, conn, "Target.targetInfoChanged", json!({"targetInfo": info}));
    }
}

/// Routes a WebView2 protocol event to interested connections.
pub fn event(h: &mut Host, tab: TabId, name: &str, params: &str, wv2_sid: String) {
    let Some(t) = h.state.tab(tab) else { return };
    let space = t.space;
    let params_v: Value = serde_json::from_str(params).unwrap_or(json!({}));
    // The child session id of an auto-attach event lives in params.sessionId;
    // wv2_sid (EventArgs2::SessionId) tags events delivered on a child session.
    let child_sid = params_v["sessionId"].as_str().map(str::to_owned).filter(|s| !s.is_empty());
    if name == "Target.attachedToTarget" {
        if let Some(ti) = params_v["targetInfo"].clone().as_object().cloned() {
            let ti = Value::Object(ti);
            let tid = ti["targetId"].as_str().map(str::to_owned);
            let ty = ti["type"].as_str().unwrap_or("");
            // Record every auto-attached non-page child (iframe/OOPIF, worker,
            // service_worker, worklet): the SDK releases or drives them through
            // the child session id, which must route via ForSession.
            if ty != "page" && ty != "browser" && !ty.is_empty() {
                if let (Some(tid), Some(child)) = (tid, child_sid.clone()) {
                    let frame = Iframe { tab, session: child.clone(), target: ti.clone() };
                    h.agent.child_targets.insert((tab, tid.clone()), frame.clone());
                    for c in h.agent.conns.values_mut() {
                        if c.task == Some(space) {
                            c.cdp.iframes.insert(tid.clone(), frame.clone());
                            // Auto-attached children are drivable immediately:
                            // commands with this session id route to the child session.
                            c.cdp.sessions.insert(child.clone(), Binding::Child { tab, session: child.clone() });
                            c.cdp.hide_console.entry(child.clone()).or_insert(true);
                        }
                    }
                }
            }
        }
    }
    if name == "Target.targetInfoChanged" {
        if let Some(ti) = params_v["targetInfo"].as_object().cloned() {
            let target = Value::Object(ti);
            if let Some(tid) = target["targetId"].as_str() {
                if let Some(frame) = h.agent.child_targets.get_mut(&(tab, tid.to_owned())) {
                    frame.target = target.clone();
                }
                for c in h.agent.conns.values_mut() {
                    if c.task == Some(space) {
                        if let Some(frame) = c.cdp.iframes.get_mut(tid) {
                            if frame.tab == tab {
                                frame.target = target.clone();
                            }
                        }
                    }
                }
            }
        }
    }
    if name == "Target.detachedFromTarget" || name == "Target.targetDestroyed" {
        let gone_sid = child_sid.clone().or_else(|| params_v["sessionId"].as_str().map(str::to_owned));
        let gone_tid = params_v["targetId"].as_str().map(str::to_owned)
            .or_else(|| params_v["targetInfo"]["targetId"].as_str().map(str::to_owned));
        h.agent.child_targets.retain(|(target_tab, target_id), frame| {
            *target_tab != tab
                || (gone_tid.as_deref() != Some(target_id.as_str())
                    && gone_sid.as_deref() != Some(frame.session.as_str()))
        });
        for c in h.agent.conns.values_mut() {
            if c.task != Some(space) { continue; }
            let dead: Vec<String> = c.cdp.iframes.iter()
                .filter(|(k, f)| {
                    f.tab == tab && (Some(*k) == gone_tid.as_ref() || Some(&f.session) == gone_sid.as_ref()
                        || gone_sid.as_deref() == Some(f.session.as_str()))
                })
                .map(|(k, _)| k.clone()).collect();
            for k in dead { c.cdp.iframes.remove(&k); }
            let dead_sessions: Vec<String> = c.cdp.sessions.iter()
                .filter(|(s, b)| {
                    gone_sid.as_deref() == Some(s.as_str())
                        || matches!(b, Binding::Child { tab: tb, session } if *tb == tab && Some(session) == gone_sid.as_ref())
                })
                .map(|(s, _)| s.clone()).collect();
            for s in dead_sessions {
                c.cdp.sessions.remove(&s);
                c.cdp.hide_console.remove(&s);
            }
        }
    }
    // Forward to interested conns.
    let conns = interested(h, tab, space, name, &wv2_sid);
    for (conn, sid) in conns {
        if matches!(name, "Runtime.consoleAPICalled" | "Console.messageAdded")
            && h.agent.conns
                .get(&conn)
                .and_then(|c| c.cdp.hide_console.get(&sid))
                .copied()
                .unwrap_or(true)
        {
            continue;
        }
        // attach/detach are session-scoped in flatten mode: tag them with the
        // conn's page session for this tab so the SDK can attribute the child.
        let sid = if sid.is_empty() && (name == "Target.attachedToTarget" || name == "Target.detachedFromTarget") {
            h.agent.conns.get(&conn)
                .and_then(|c| c.cdp.sessions.iter().find_map(|(s, b)| matches!(b, Binding::Page(t) if *t == tab).then(|| s.clone())))
                .unwrap_or(sid)
        } else {
            sid
        };
        let mut ev = json!({"method": name, "params": params_v});
        if !sid.is_empty() {
            ev["sessionId"] = json!(sid);
        }
        push(h, conn, json!({"cdp": ev.to_string()}));
    }
}

fn interested(h: &Host, tab: TabId, space: SpaceId, name: &str, wv2_sid: &str) -> Vec<(u64, String)> {
    let browser_level = name.starts_with("Target.") || name.starts_with("Browser.");
    h.agent.conns.iter().filter_map(|(id, c)| {
        // Browser-level events follow the conn's selected task space. Page-level
        // events are scoped by the session binding itself: one conn can hold
        // sessions in several spaces at once (concurrent TaskSpaces).
        if browser_level && c.task != Some(space) { return None; }
        let sid = if wv2_sid.is_empty() {
            // Main-session event: deliver with the conn's newest page session
            // for this tab (re-attach leaves stale bindings behind).
            c.cdp
                .sessions
                .iter()
                .filter(|(_, b)| matches!(b, Binding::Page(t) if *t == tab))
                .map(|(s, _)| s.clone())
                .max()
        } else {
            // Child-session event: deliver when the conn knows this child session
            // for this tab (attached or auto-attached iframe record).
            let bound = c.cdp.sessions.get(wv2_sid).map(|b| b.tab() == tab).unwrap_or(false);
            let known = c.cdp.iframes.values().any(|f| f.tab == tab && f.session == wv2_sid);
            (bound || known).then(|| wv2_sid.to_owned())
        };
        if browser_level {
            Some((*id, String::new()))
        } else {
            sid.map(|s| (*id, s))
        }
    }).collect()
}

// ---------- response helpers ----------

fn push(h: &Host, conn: u64, msg: Value) {
    if let Some(c) = h.agent.conns.get(&conn) {
        let _ = c.sink.send(msg.to_string());
    }
}

fn push_event(h: &Host, conn: u64, method: &str, params: Value) {
    push(h, conn, json!({"cdp": json!({"method": method, "params": params}).to_string()}));
}

/// Wraps a raw WV2 CDP response into the SDK's flat message shape.
/// WebView2 returns the bare result payload (no `{"id","result"}` envelope),
/// so a payload that itself contains "result"/"error" keys — e.g.
/// Runtime.evaluate's `{"result": {RemoteObject}}` — must be wrapped, not
/// mistaken for an envelope. Envelopes always carry "id".
pub fn forward_response(h: &mut Host, conn: u64, id: Value, session: Option<String>, raw: String) {
    let parsed: Value = serde_json::from_str(&raw).unwrap_or(json!({}));
    let is_envelope = parsed.get("id").is_some()
        && (parsed.get("result").is_some() || parsed.get("error").is_some());
    let bare_error = !is_envelope && parsed.get("error").is_some() && parsed.get("result").is_none();
    let mut out = if is_envelope {
        parsed
    } else if bare_error {
        json!({"id": id, "error": parsed["error"].clone()})
    } else {
        json!({"id": id, "result": parsed})
    };
    out["id"] = id.clone();
    if let Some(s) = session {
        out["sessionId"] = json!(s);
    }
    push(h, conn, json!({"cdp": out.to_string()}));
}

fn respond(h: &mut Host, conn: u64, id: Value, session: Option<String>, result: Value) {
    let mut out = json!({"id": id, "result": result});
    if let Some(s) = session {
        out["sessionId"] = json!(s);
    }
    push(h, conn, json!({"cdp": out.to_string()}));
}

fn respond_err(h: &mut Host, conn: u64, id: Value, session: Option<String>, message: &str) {
    let mut out = json!({"id": id, "error": {"code": -32000, "message": message}});
    if let Some(s) = session {
        out["sessionId"] = json!(s);
    }
    push(h, conn, json!({"cdp": out.to_string()}));
}

// ---------- script dialogs & downloads (agent-profile tabs) ----------

/// Emits a page-domain CDP event to every conn session bound to this tab.
fn emit_page_event(h: &mut Host, tab: TabId, method: &str, params: Value) {
    let Some(t) = h.state.tab(tab) else { return };
    let space = t.space;
    for (conn, sid) in interested(h, tab, space, method, "") {
        let mut ev = json!({"method": method, "params": params});
        if !sid.is_empty() {
            ev["sessionId"] = json!(sid);
        }
        push(h, conn, json!({"cdp": ev.to_string()}));
    }
}

fn pwstr_to_string(f: impl FnOnce(&mut windows::core::PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = windows::core::PWSTR::null();
    f(&mut p).ok().map(|_| webview2_com::take_pwstr(p)).unwrap_or_default()
}

/// WebView2 ScriptDialogOpening on an agent-profile tab: hold the dialog open
/// and surface it as Page.javascriptDialogOpening until the agent answers.
pub fn script_dialog_opened(h: &mut Host, tab: TabId, args: ICoreWebView2ScriptDialogOpeningEventArgs, deferral: Option<ICoreWebView2Deferral>) {
    let Some(t) = h.state.tab(tab) else { return };
    let agent = h.state.space(t.space).is_some_and(|s| crate::state::is_agent_profile(&s.profile));
    if t.essential || !agent {
        return;
    }
    unsafe {
        let Some(deferral) = deferral else { return };
        let url = pwstr_to_string(|p| args.Uri(p));
        let mut k = COREWEBVIEW2_SCRIPT_DIALOG_KIND::default();
        let _ = args.Kind(&mut k);
        let kind = match k {
            COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM => "confirm",
            COREWEBVIEW2_SCRIPT_DIALOG_KIND_PROMPT => "prompt",
            COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD => "beforeunload",
            _ => "alert",
        }
        .to_owned();
        let message = pwstr_to_string(|p| args.Message(p));
        let default_text = pwstr_to_string(|p| args.DefaultText(p));
        crate::agent::activity::dialog_opened(h, tab, &kind, &message);
        h.agent.dialogs.insert(
            tab,
            crate::agent::PendingDialog { args, deferral },
        );
        emit_page_event(h, tab, "Page.javascriptDialogOpening", json!({
            "url": url,
            "message": message,
            "type": kind,
            "defaultPrompt": default_text,
            "hasBrowserHandler": false,
        }));
    }
}

/// WebView2 DownloadStarting on an agent-profile tab: route through the
/// requested download dir and emit Page.downloadWillBegin / downloadProgress.
pub fn download_starting(h: &mut Host, tab: TabId, args: ICoreWebView2DownloadStartingEventArgs, deferral: Option<ICoreWebView2Deferral>) {
    let Some(t) = h.state.tab(tab) else { return };
    let agent = h.state.space(t.space).is_some_and(|s| crate::state::is_agent_profile(&s.profile));
    if t.essential || !agent {
        return;
    }
    let space = t.space;
    unsafe {
        let Some(deferral) = deferral else {
            return;
        };
        let op = match args.DownloadOperation() {
            Ok(o) => o,
            Err(_) => {
                let _ = deferral.Complete();
                return;
            }
        };
        let url = pwstr_to_string(|p| op.Uri(p));
        let cd = pwstr_to_string(|p| op.ContentDisposition(p));
        let filename = suggested_filename(&cd, &url);
        if h.agent.download_denied {
            crate::agent::activity::download(h, tab, &filename, true);
            let mut c = windows::core::BOOL(0);
            let _ = args.Cancel(&mut c);
            let _ = deferral.Complete();
            return;
        }
        crate::agent::activity::download(h, tab, &filename, false);
        h.agent.next_guid += 1;
        let guid = format!("{:08x}{:016x}{:016x}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u128).unwrap_or(0), h.agent.next_guid);
        let guid = guid[..32].to_owned();
        // Chromium's allowAndName names the file after the download guid; the
        // SDK locates its artifact at <downloadDir>/<guid>.
        let file_path = h.agent.download_dir.as_ref().map(|dir| {
            let _ = std::fs::create_dir_all(dir);
            std::path::Path::new(dir).join(&guid).to_string_lossy().into_owned()
        });
        if let Some(path) = file_path {
            let _ = args.SetResultFilePath(&HSTRING::from(path.as_str()));
        }
        h.agent.downloads.insert(guid.clone(), (tab, op.clone()));
        // Progress/state events -> Page.downloadProgress.
        {
            let op2 = op.clone();
            let guid1 = guid.clone();
            let mut token = 0i64;
            let _ = op.add_StateChanged(
                &StateChangedEventHandler::create(Box::new(move |_, _| {
                    let g = guid1.clone();
                    let o = op2.clone();
                    defer(move |h| download_progress(h, tab, &g, &o));
                    Ok(())
                })),
                &mut token,
            );
        }
        {
            let op2 = op.clone();
            let guid2 = guid.clone();
            let mut token = 0i64;
            let _ = op.add_BytesReceivedChanged(
                &BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
                    let g = guid2.clone();
                    let o = op2.clone();
                    defer(move |h| download_progress(h, tab, &g, &o));
                    Ok(())
                })),
                &mut token,
            );
        }
        let _ = deferral.Complete();
        fetch_target_id(h, tab, move |h, tid| {
            let frame_id = tid.unwrap_or_default();
            emit_page_event(h, tab, "Page.downloadWillBegin", json!({
                "frameId": frame_id,
                "guid": guid,
                "url": url,
                "suggestedFilename": filename,
            }));
        });
        let _ = space;
    }
}

pub(crate) fn suggested_filename(content_disposition: &str, url: &str) -> String {
    // filename*=UTF-8''... or filename="..."
    for part in content_disposition.split(';') {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("filename*=") {
            if let Some((_, name)) = v.rsplit_once("''") {
                return percent_decode(name);
            }
        }
    }
    for part in content_disposition.split(';') {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("filename=") {
            return v.trim_matches('"').to_owned();
        }
    }
    url.rsplit('/').next().filter(|s| !s.is_empty()).map(str::to_owned).unwrap_or_else(|| "download".into())
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn download_progress(h: &mut Host, tab: TabId, guid: &str, op: &ICoreWebView2DownloadOperation) {
    unsafe {
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
        let _ = op.State(&mut state);
        let mut received = 0i64;
        let _ = op.BytesReceived(&mut received);
        let mut total = 0i64;
        let _ = op.TotalBytesToReceive(&mut total);
        let state_str = match state {
            COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => "completed",
            COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => "canceled",
            _ => "inProgress",
        };
        emit_page_event(h, tab, "Page.downloadProgress", json!({
            "guid": guid,
            "state": state_str,
            "receivedBytes": received,
            "totalBytes": total,
        }));
        if state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
            h.agent.downloads.remove(guid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ego_automated_methods_have_expected_responses() {
        assert_eq!(ego_automated_response("egoAutomated.ping"), Some(json!({"result": "pong"})));
        assert_eq!(ego_automated_response("egoAutomated.enable"), Some(json!({})));
        assert_eq!(ego_automated_response("egoAutomated.disable"), Some(json!({})));
        assert_eq!(ego_automated_response("egoAutomated.unknown"), None);
    }
}
