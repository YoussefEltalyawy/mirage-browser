//! Agent bridge: named-pipe clients driving Mirage through the `globalThis.ego`
//! bindings contract (see docs/native-bindings-api.md in ego-lite).

pub mod cdp;
pub mod activity;
pub mod setup;
mod pipe;

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Deferral, ICoreWebView2DevToolsProtocolEventReceiver, ICoreWebView2DownloadOperation,
    ICoreWebView2ScriptDialogOpeningEventArgs,
};

use crate::agents::{self, AgentEntry};
use crate::host::Host;
use crate::state::{Action, SpaceId, TabId};

pub type Sink = Sender<String>;

#[derive(Default)]
pub struct AgentState {
    pub conns: HashMap<u64, Conn>,
    pub child_targets: HashMap<(TabId, String), cdp::Iframe>,
    pub metrics_override: HashMap<TabId, (u32, u32)>,
    /// Last request time for each task space.
    pub last_activity: HashMap<SpaceId, u64>,
    /// Personal-profile approval prompts: id -> pending request.
    pub prompts: HashMap<u64, Prompt>,
    pub next_prompt: u64,
    /// Lazily fetched devtools targetIds per tab.
    pub target_ids: HashMap<TabId, String>,
    /// Last agentCursor mouseMoved timestamp per tab (30/s throttle).
    pub cursor_moves: HashMap<TabId, u64>,
    /// Tabs with protocol-event receivers installed.
    pub subscribed: HashSet<TabId>,
    /// (tab,event) -> (registration token, receiver kept alive).
    pub event_tokens: HashMap<(TabId, &'static str), (i64, ICoreWebView2DevToolsProtocolEventReceiver)>,
    /// Async tab ops waiting on targetId fetches.
    pub pending_tabs: HashMap<u64, PendingTabs>,
    pub next_pending: u64,
    /// JS dialogs waiting for Page.handleJavaScriptDialog (agent-profile tabs).
    pub dialogs: HashMap<TabId, PendingDialog>,
    /// guid -> (tab, operation) for emulated CDP downloads.
    pub downloads: HashMap<String, (TabId, ICoreWebView2DownloadOperation)>,
    /// downloadPath from Browser/Page.setDownloadBehavior.
    pub download_dir: Option<String>,
    /// behavior "deny" from setDownloadBehavior: cancel new downloads.
    pub download_denied: bool,
    pub next_guid: u64,
}

impl AgentState {
    pub fn idle_release_candidates(&mut self, state: &crate::state::State, live_tasks: &HashSet<SpaceId>, now: u64, idle_ms: u64) -> Vec<SpaceId> {
        let existing: HashSet<SpaceId> = state.spaces.iter().map(|space| space.id).collect();
        self.last_activity.retain(|space, _| existing.contains(space));
        state
            .spaces
            .iter()
            .filter_map(|space| {
                let agent = space.agent.as_ref()?;
                let Some(last) = self.last_activity.get(&space.id).copied() else {
                    self.last_activity.insert(space.id, now);
                    return None;
                };
                if live_tasks.contains(&space.id) {
                    return None;
                }
                let timeout = if agent.ownership == "agentDelegatedToUser" { idle_ms.saturating_mul(6) } else { idle_ms };
                (now.saturating_sub(last) > timeout).then_some(space.id)
            })
            .collect()
    }
}

/// A WebView2 script dialog held open until the agent answers it over CDP.
pub struct PendingDialog {
    pub args: ICoreWebView2ScriptDialogOpeningEventArgs,
    pub deferral: ICoreWebView2Deferral,
}

pub struct Conn {
    /// Display name from the hello message.
    pub agent: String,
    /// The agent's own profile entry (auto-created on hello).
    pub profile: AgentEntry,
    /// Task space selected by the latest request (`task` field).
    pub task: Option<SpaceId>,
    pub sink: Sink,
    pub cdp: cdp::CdpState,
}

impl Conn {
    pub fn task_space(&self, _h: &Host) -> Option<SpaceId> {
        self.task
    }
}

/// A personal-profile approval waiting on the user.
pub struct Prompt {
    pub conn: u64,
    /// The original request, replayed with `approved` set when allowed.
    pub req: Value,
}

/// A listTabs/createTab reply waiting for devtools targetIds.
pub struct PendingTabs {
    pub conn: u64,
    pub req_id: Value,
    pub space: SpaceId,
    pub kind: TabsKind,
    pub tabs: Vec<TabId>,
    pub sink: Sink,
    /// Give up (reply with what we have) after this timestamp.
    pub deadline: u64,
}

pub enum TabsKind {
    List,
    Create { url: String },
}

// ---------- entry points ----------

/// Starts the named-pipe server (call once from main).
pub fn start() {
    pipe::start();
}

/// Removes a connection and its CDP state.
pub fn unregister(h: &mut Host, conn: u64) {
    h.agent.conns.remove(&conn);
    h.agent.prompts.retain(|_, p| p.conn != conn);
    h.agent.pending_tabs.retain(|_, p| p.conn != conn);
}

/// One newline-delimited JSON message from a pipe connection.
pub fn message(h: &mut Host, conn: u64, sink: Sink, line: &str) {
    let Ok(req) = serde_json::from_str::<Value>(line) else {
        reply(h, conn, &sink, Value::Null, json!({"error": "invalid JSON", "error_code": "EGO_INVALID_RESULT_PAYLOAD"}));
        return;
    };
    let is_hello = req["op"].as_str() == Some("hello") && !h.agent.conns.contains_key(&conn);
    if is_hello {
        let name = req["agent"].as_str().unwrap_or("Agent").to_string();
        let req_id = req["id"].clone();
        if !h.state.settings.agents_enabled {
            reply(h, conn, &sink, req_id, json!({
                "error": "Agent connections are turned off in Mirage settings",
                "error_code": "EGO_BROWSER_UNAVAILABLE",
            }));
            return;
        }
        let profile = agents::ensure(&name);
        let pid = profile.id.clone();
        h.agent.conns.insert(conn, Conn {
            agent: name.clone(),
            profile,
            task: None,
            sink: sink.clone(),
            cdp: cdp::CdpState::default(),
        });
        reply(h, conn, &sink, req_id, json!({
            "agent": name,
            "profile": pid,
            "instanceId": pipe::instance_id(),
        }));
        return;
    }
    // Existing connection: look it up (conn param is the registry id).
    let Some(c) = h.agent.conns.get(&conn) else {
        reply(h, conn, &sink, req["id"].clone(), json!({"error": "not connected", "error_code": "EGO_BROWSER_UNAVAILABLE"}));
        return;
    };
    let _ = c;
    // Track the selected task space from the request envelope.
    if req.get("task").is_some() {
        let task = req["task"].as_u64().map(|v| v as SpaceId);
        if let Some(c) = h.agent.conns.get_mut(&conn) {
            c.task = task;
        }
        if let Some(space) = task.filter(|id| h.state.space(*id).is_some()) {
            h.agent.last_activity.insert(space, crate::state::now_ms());
        }
    }
    // `approved` is internal-only: client JSON can never carry it (see dispatch).
    dispatch(h, conn, req, false);
}

fn reply(h: &Host, _conn: u64, sink: &Sink, id: Value, result: Value) {
    let msg = if id.is_null() {
        json!({"result": result})
    } else {
        json!({"id": id, "result": result})
    };
    let _ = sink.send(msg.to_string());
    let _ = h;
}

fn reply_err(h: &Host, conn: u64, id: Value, error: &str, code: &str) {
    let c = h.agent.conns.get(&conn);
    let sink = c.map(|c| c.sink.clone());
    if let Some(sink) = sink {
        let _ = sink.send(json!({"id": id, "error": error, "error_code": code}).to_string());
    }
}

// ---------- dispatch ----------

fn dispatch(h: &mut Host, conn: u64, req: Value, approved: bool) {
    let op = req["op"].as_str().unwrap_or("").to_owned();
    let id = req["id"].clone();
    let task = req["task"].as_u64().map(|v| v as SpaceId);
    let args = req["args"].as_array().cloned().unwrap_or_default();
    // NOTE: `approved` is a parameter, never read from req — a client-sent
    // "approved": true must not skip the Personal-profile prompt.

    // Personal-profile approval gate.
    if !approved && needs_approval(h, conn, &op, task, &args) {
        let prompt_id = h.agent.next_prompt;
        h.agent.next_prompt += 1;
        let prompt_space = if op == "claimTaskSpace" {
            args.get(0).and_then(|v| v.as_u64()).map(|v| v as SpaceId).or(task)
        } else { task };
        let task_name = if op == "createTaskSpace" {
            args.get(0).and_then(|v| v.as_str()).unwrap_or("").to_string()
        } else {
            prompt_space.and_then(|t| h.state.space(t)).map(|s| s.name.clone()).unwrap_or_default()
        };
        h.agent.prompts.insert(prompt_id, Prompt { conn, req: req.clone() });
        let agent = h.agent.conns.get(&conn).map(|c| c.agent.clone()).unwrap_or_default();
        h.broadcast(json!({
            "kind": "agentPrompt",
            "id": prompt_id,
            "agent": agent,
            "task": task_name,
        }));
        // 120s timeout -> deny.
        h.after(120_000, move |h| {
            if h.agent.prompts.remove(&prompt_id).is_some() {
                deny_prompt(h, conn, &req);
            }
        });
        return;
    }

    let result = match op.as_str() {
        "getBrowserVersion" => Ok(json!({
            "currentVersion": env!("CARGO_PKG_VERSION"),
            "updateAvailable": crate::update::load_state().staged.is_some(),
        })),
        "listProfiles" => Ok(list_profiles(h, conn)),
        "listTaskSpaces" => Ok(list_task_spaces(h)),
        "createTaskSpace" => create_task_space(h, conn, &args),
        "claimTaskSpace" => claim_task_space(h, conn, &args),
        "closeTaskSpace" => task_op(h, conn, task, |h, space| {
            h.dispatch(Action::AgentCloseSpace { id: space });
            h.agent.last_activity.remove(&space);
            json!(format!("{} task space closed.", space))
        }),
        "completeTaskSpace" => task_op(h, conn, task, |h, space| {
            h.dispatch(Action::AgentCompleteSpace { id: space });
            h.agent.last_activity.remove(&space);
            json!(format!("{} task space completed.", space))
        }),
        // Control-transfer ops stay reachable while the user has control.
        "handOffTaskSpace" => task_op_any(h, conn, task, |h, space| {
            // Distinct from the UI's "manual_takeover" so the delegated pill can
            // tell an agent hand-off ("waiting for you") from a user takeover.
            h.dispatch(Action::AgentHandOff { id: space, reason: "agent_hand_off".into() });
            json!(format!("{} has been handed off to the user.", space))
        }),
        "takeOverTaskSpace" => task_op_any(h, conn, task, |h, space| {
            h.dispatch(Action::AgentTakeOver { id: space });
            json!(format!("{} has been taken over by the agent.", space))
        }),
        "setAgentTaskState" => {
            let state = args.get(0).and_then(|v| v.as_str()).unwrap_or("").to_string();
            task_op(h, conn, task, move |h, space| {
                h.dispatch(Action::AgentSetStatus { id: space, status: state });
                json!(format!("{} state updated.", space))
            })
        }
        "createTab" => create_tab(h, conn, task, &args, id.clone()),
        "listTabs" => list_tabs(h, conn, task, id.clone()),
        "animationHighlightMouseToPosition" => highlight(h, conn, task, &args),
        "cdp" => {
            let msg = req["msg"].as_str().unwrap_or("").to_string();
            cdp::handle(h, conn, task, &msg);
            return; // responses are pushes, not replies
        }
        _ => Err(("unknown op".to_string(), "EGO_OPERATION_FAILED".to_string())),
    };

    match result {
        Ok(v) => {
            // Async tab ops reply later through pending_tabs.
            if v.get("__pending__").is_some() {
                return;
            }
            reply(h, conn, &sink_of(h, conn), id, v);
        }
        Err((e, c)) => reply_err(h, conn, id, &e, &c),
    }
}

fn sink_of(h: &Host, conn: u64) -> Sink {
    h.agent.conns.get(&conn).map(|c| c.sink.clone()).unwrap_or_else(|| { let (tx, _rx) = mpsc::channel(); tx })
}

// ---------- approval ----------

/// Whether this request needs the personal-profile prompt.
fn needs_approval(h: &Host, conn: u64, op: &str, task: Option<SpaceId>, args: &[Value]) -> bool {
    if auto_approve_enabled() {
        return false;
    }
    match op {
        "createTaskSpace" => {
            let pid = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            resolves_to_personal(h, conn, pid)
        }
        "claimTaskSpace" => {
            // The claimed space is args[0]; the envelope task (the agent's
            // currently selected space) is unrelated and must not win.
            let Some(space) = args.get(0).and_then(|v| v.as_u64()).map(|v| v as SpaceId)
                .or(task)
            else { return false };
            // Any Space on the personal profile needs approval — including one
            // another agent already claimed (profile, not ownership, is the risk).
            h.state
                .space(space)
                .is_some_and(|s| !s.is_private() && !crate::state::is_agent_profile(&s.profile))
        }
        _ => false,
    }
}

fn auto_approve(debug: bool, value: Option<&str>) -> bool {
    debug && value == Some("1")
}

fn auto_approve_enabled() -> bool {
    auto_approve(
        cfg!(debug_assertions),
        std::env::var("MIRAGE_AGENT_AUTO_APPROVE").ok().as_deref(),
    )
}

fn resolves_to_personal(_h: &Host, _conn: u64, profile_id: &str) -> bool {
    // Agent profile ids always start with "agent-", so only "personal" maps
    // to the user's own profile.
    profile_id == agents::PERSONAL_ID
}

/// UI answered an approval prompt.
pub fn approval_result(h: &mut Host, prompt_id: u64, allow: bool) {
    let Some(p) = h.agent.prompts.remove(&prompt_id) else { return };
    if allow {
        dispatch(h, p.conn, p.req, true);
    } else {
        deny_prompt(h, p.conn, &p.req);
    }
}

fn deny_prompt(h: &Host, conn: u64, req: &Value) {
    reply_err(h, conn, req["id"].clone(), "User denied access to the Personal profile", "EGO_OPERATION_FAILED");
}

// ---------- profile / space listing ----------

fn list_profiles(h: &Host, conn: u64) -> Value {
    let own = h.agent.conns.get(&conn).map(|c| c.profile.id.clone()).unwrap_or_default();
    let mut profiles = vec![json!({"id": agents::PERSONAL_ID, "name": agents::PERSONAL_NAME, "isDefault": false})];
    for e in agents::list() {
        profiles.push(json!({"id": e.id, "name": e.name, "isDefault": e.id == own}));
    }
    json!({"profiles": profiles})
}

fn space_entry(h: &Host, s: &crate::state::Space) -> Value {
    let tabs: Vec<&crate::state::Tab> = h.state.tabs.iter().filter(|t| t.space == s.id && !t.essential).collect();
    let recent: Vec<String> = tabs.iter().rev().filter_map(|t| {
        let title = if t.title.is_empty() { t.url.clone() } else { t.title.clone() };
        (!title.is_empty()).then_some(title)
    }).take(5).collect::<Vec<_>>().into_iter().rev().collect();
    let (ownership, created_by, profile_id, profile_name) = match &s.agent {
        Some(a) => (
            a.ownership.clone(),
            "agent".to_string(),
            s.profile.clone().unwrap_or_else(|| agents::PERSONAL_ID.into()),
            s.profile.clone().unwrap_or_else(|| agents::PERSONAL_NAME.into()),
        ),
        None => (
            "user".to_string(),
            "user".to_string(),
            s.profile.clone().unwrap_or_else(|| agents::PERSONAL_ID.into()),
            s.profile.clone().unwrap_or_else(|| agents::PERSONAL_NAME.into()),
        ),
    };
    json!({
        "taskId": s.name,
        "id": s.id,
        "name": s.name,
        "createdBy": created_by,
        "ownership": ownership,
        "profileId": profile_id,
        "profileName": profile_name,
        "recentTabTitles": recent,
    })
}

fn list_task_spaces(h: &Host) -> Value {
    json!({"taskSpaces": h.state.spaces.iter().filter(|space| !space.is_private()).map(|s| space_entry(h, s)).collect::<Vec<_>>()})
}

// ---------- task-space ops ----------

fn create_task_space(h: &mut Host, conn: u64, args: &[Value]) -> Result<Value, (String, String)> {
    let name = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
    if name.trim().is_empty() {
        return Err(("name must be a non-empty string".into(), "EGO_INVALID_ARGUMENT".into()));
    }
    let pid = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
    // Resolve profile: ""/"default"/omitted -> own; "personal" -> personal; else registry.
    let profile = if pid.is_empty() || pid == "default" {
        Some(h.agent.conns.get(&conn).map(|c| c.profile.id.clone()).unwrap_or_default())
    } else if pid == agents::PERSONAL_ID {
        None // personal profile
    } else if let Some(e) = agents::find(pid) {
        Some(e.id)
    } else {
        return Ok(json!({"error": "Profile not found", "error_code": "EGO_PROFILE_NOT_FOUND"}));
    };
    let agent_name = h.agent.conns.get(&conn).map(|c| c.agent.clone()).unwrap_or_else(|| "Agent".into());
    let creator = agent_name.clone();
    let before: HashSet<SpaceId> = h.state.spaces.iter().map(|s| s.id).collect();
    h.dispatch(Action::AgentNewSpace { agent: agent_name, name: name.to_string(), profile });
    let new_space = h.state.spaces.iter().find(|s| !before.contains(&s.id)).map(|s| s.id);
    match new_space {
        Some(id) => {
            crate::agent::activity::reset_task_space(h, id);
            crate::agent::activity::record_task(h, id, &format!("Started by {creator}"));
            h.agent.last_activity.insert(id, crate::state::now_ms());
            // ego semantics: a fresh task space comes with one default tab.
            h.dispatch(Action::AgentNewTab { space: id, url: "about:blank".into() });
            Ok(json!({"taskId": name, "id": id, "name": name}))
        }
        None => Ok(json!({"error": "No active browser", "error_code": "EGO_BROWSER_UNAVAILABLE"})),
    }
}

fn claim_task_space(h: &mut Host, conn: u64, args: &[Value]) -> Result<Value, (String, String)> {
    let id = args.get(0).and_then(|v| v.as_u64()).map(|v| v as SpaceId);
    let Some(id) = id else {
        return Err(("id must be a number".into(), "EGO_INVALID_ARGUMENT".into()));
    };
    let name = args.get(1).and_then(|v| v.as_str()).map(str::to_string);
    if h.state.space(id).is_none_or(|space| space.is_private()) {
        return Ok(json!({"error": format!("Task space not found: {id}"), "error_code": "EGO_TASK_SPACE_NOT_FOUND"}));
    }
    let agent_name = h.agent.conns.get(&conn).map(|c| c.agent.clone()).unwrap_or_else(|| "Agent".into());
    h.dispatch(Action::AgentClaimSpace { agent: agent_name.clone(), id, name: name.clone() });
    crate::agent::activity::record_task(h, id, &format!("Claimed by {agent_name}"));
    h.agent.last_activity.insert(id, crate::state::now_ms());
    let sname = h.state.space(id).map(|s| s.name.clone()).unwrap_or_default();
    Ok(json!({"taskId": sname, "id": id, "name": sname}))
}

/// task_op without the delegated-user gate: for the hand-off/take-over ops
/// themselves, which must work in either ownership state.
fn task_op_any(h: &mut Host, conn: u64, task: Option<SpaceId>, f: impl FnOnce(&mut Host, SpaceId) -> Value) -> Result<Value, (String, String)> {
    let Some(space) = task else {
        return Ok(json!({"error": "Task space not selected", "error_code": "EGO_TASK_SPACE_NOT_SELECTED"}));
    };
    let Some(s) = h.state.space(space) else {
        return Ok(json!({"error": format!("Task space not found: {space}"), "error_code": "EGO_TASK_SPACE_NOT_FOUND"}));
    };
    if s.agent.is_none() {
        return Ok(json!({"error": format!("Task space not found: {space}"), "error_code": "EGO_TASK_SPACE_NOT_FOUND"}));
    }
    let _ = conn;
    Ok(f(h, space))
}

/// Runs a task-scoped op on the selected space; validates selection + control.
fn task_op(h: &mut Host, conn: u64, task: Option<SpaceId>, f: impl FnOnce(&mut Host, SpaceId) -> Value) -> Result<Value, (String, String)> {
    let Some(space) = task else {
        return Ok(json!({"error": "Task space not selected", "error_code": "EGO_TASK_SPACE_NOT_SELECTED"}));
    };
    let Some(s) = h.state.space(space) else {
        return Ok(json!({"error": format!("Task space not found: {space}"), "error_code": "EGO_TASK_SPACE_NOT_FOUND"}));
    };
    if s.agent.is_none() {
        return Ok(json!({"error": format!("Task space not found: {space}"), "error_code": "EGO_TASK_SPACE_NOT_FOUND"}));
    }
    if let Some(a) = &s.agent {
        if a.ownership == "agentDelegatedToUser" {
            let reason = a.reason.clone().unwrap_or_else(|| "manual_takeover".into());
            return Ok(json!({"error": reason, "error_code": "EGO_TASK_SPACE_USER_IN_CONTROL"}));
        }
    }
    let _ = conn;
    Ok(f(h, space))
}

// ---------- tabs ----------

fn create_tab(h: &mut Host, conn: u64, task: Option<SpaceId>, args: &[Value], req_id: Value) -> Result<Value, (String, String)> {
    let url = args.get(0).and_then(|v| v.as_str()).unwrap_or("").to_string();
    if url.is_empty() {
        return Err(("url must be a string".into(), "EGO_INVALID_ARGUMENT".into()));
    }
    let space = checked_space(h, task)?;
    let before: HashSet<TabId> = h.state.tabs.iter().map(|t| t.id).collect();
    h.dispatch(Action::AgentNewTab { space, url: url.clone() });
    let new_tab = h.state.tabs.iter().find(|t| !before.contains(&t.id)).map(|t| t.id)
        .or_else(|| h.state.space(space).and_then(|s| s.active).filter(|id| !before.contains(id)));
    let Some(tab) = new_tab else {
        return Ok(json!({"error": "could not create tab", "error_code": "EGO_OPERATION_FAILED"}));
    };
    // Wait for the webview + targetId, then reply.
    let pid = h.agent.next_pending;
    h.agent.next_pending += 1;
    let sink = sink_of(h, conn);
    h.agent.pending_tabs.insert(pid, PendingTabs {
        conn,
        req_id,
        space,
        kind: TabsKind::Create { url: url.clone() },
        tabs: vec![tab],
        deadline: crate::state::now_ms() + 15_000,
        sink,
    });
    start_pending(h, pid);
    Ok(json!({"__pending__": pid}))
}

fn checked_space(h: &Host, task: Option<SpaceId>) -> Result<SpaceId, (String, String)> {
    let Some(space) = task else {
        return Err(("Task space not selected".into(), "EGO_TASK_SPACE_NOT_SELECTED".into()));
    };
    let Some(s) = h.state.space(space) else {
        return Err((format!("Task space not found: {space}"), "EGO_TASK_SPACE_NOT_FOUND".into()));
    };
    if s.agent.is_none() {
        return Err((format!("Task space not found: {space}"), "EGO_TASK_SPACE_NOT_FOUND".into()));
    }
    if let Some(a) = &s.agent {
        if a.ownership == "agentDelegatedToUser" {
            return Err((a.reason.clone().unwrap_or_else(|| "manual_takeover".into()), "EGO_TASK_SPACE_USER_IN_CONTROL".into()));
        }
    }
    Ok(space)
}

fn list_tabs(h: &mut Host, conn: u64, task: Option<SpaceId>, req_id: Value) -> Result<Value, (String, String)> {
    let space = checked_space(h, task)?;
    let tabs: Vec<TabId> = h.state.tabs.iter().filter(|t| t.space == space && !t.essential).map(|t| t.id).collect();
    let pid = h.agent.next_pending;
    h.agent.next_pending += 1;
    let sink = sink_of(h, conn);
    h.agent.pending_tabs.insert(pid, PendingTabs {
        conn,
        req_id,
        space,
        kind: TabsKind::List,
        tabs,
        deadline: crate::state::now_ms() + 15_000,
        sink,
    });
    start_pending(h, pid);
    Ok(json!({"__pending__": pid}))
}

/// Polls targetIds for a pending tab op on a timer; replies when all resolve
/// or the deadline passes. `fetch_target_id` populates `target_ids` itself.
fn start_pending(h: &mut Host, pid: u64) {
    let (deadline, tabs) = {
        let Some(p) = h.agent.pending_tabs.get(&pid) else { return };
        (p.deadline, p.tabs.clone())
    };
    let missing: Vec<TabId> = tabs
        .iter()
        .copied()
        .filter(|t| !h.agent.target_ids.contains_key(t))
        .collect();
    if missing.is_empty() || crate::state::now_ms() > deadline {
        finish_pending(h, pid);
        return;
    }
    for tab in missing {
        cdp::fetch_target_id(h, tab, move |_, _| {});
    }
    h.after(150, move |h| {
        if h.agent.pending_tabs.contains_key(&pid) {
            start_pending(h, pid);
        }
    });
}

fn finish_pending(h: &mut Host, pid: u64) {
    let Some(p) = h.agent.pending_tabs.remove(&pid) else { return };
    let result = match &p.kind {
        TabsKind::List => {
            let space = p.space;
            let mut out = Vec::new();
            let mut idx = 0;
            for t in h.state.tabs.iter().filter(|t| t.space == space && !t.essential) {
                let target = h.agent.target_ids.get(&t.id).cloned().unwrap_or_default();
                out.push(json!({
                    "index": idx,
                    "targetId": target,
                    "url": t.url,
                    "title": t.title,
                    "active": h.state.space(space).and_then(|s| s.active) == Some(t.id),
                }));
                idx += 1;
            }
            json!({"tabs": out})
        }
        TabsKind::Create { url } => {
            let tab = p.tabs.first().copied();
            match tab.and_then(|t| h.agent.target_ids.get(&t).cloned().map(|tid| (t, tid))) {
                Some((t, tid)) => {
                    let title = h.state.tab(t).map(|x| x.title.clone()).unwrap_or_default();
                    json!({"targetId": tid, "url": url, "title": title})
                }
                None => json!({"error": "could not create tab", "error_code": "EGO_OPERATION_FAILED"}),
            }
        }
    };
    let _ = p.sink.send(json!({"id": p.req_id, "result": result}).to_string());
}

// ---------- highlight ----------

fn highlight(h: &mut Host, _conn: u64, task: Option<SpaceId>, args: &[Value]) -> Result<Value, (String, String)> {
    let space = checked_space(h, task)?;
    let x = args.get(0).and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
    let y = args.get(1).and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
    if !x.is_finite() || !y.is_finite() {
        return Err(("coordinates must be numbers".into(), "EGO_INVALID_ARGUMENT".into()));
    }
    // Same surface as live pointer moves, tagged to the space's active tab.
    let tab = h.state.space(space).and_then(|s| s.active);
    let msg = json!({"kind": "agentCursor", "space": space, "tab": tab, "x": x, "y": y});
    if let Some(tab) = tab {
        h.send_for_tab(tab, msg);
    } else {
        h.broadcast(msg);
    }
    Ok(json!(format!("{} mouse highlight shown.", space)))
}

impl Host {
    /// WebView2 protocol event -> interested agent connections.
    pub fn agent_cdp_event(&mut self, tab: TabId, name: &'static str, params: String, sid: String) {
        cdp::event(self, tab, name, &params, sid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AgentSpace, State};

    #[test]
    fn auto_approval_requires_debug_build_and_exact_one() {
        assert!(auto_approve(true, Some("1")));
        assert!(!auto_approve(false, Some("1")));
        assert!(!auto_approve(true, Some("true")));
        assert!(!auto_approve(true, None));
    }

    #[test]
    fn idle_release_waits_for_first_sight_and_live_connections() {
        let mut state = State::default();
        let id = state.spaces[0].id;
        state.spaces[0].agent = Some(AgentSpace::default());
        let mut agent = AgentState::default();

        assert!(agent.idle_release_candidates(&state, &HashSet::new(), 100, 100).is_empty());
        assert_eq!(agent.last_activity.get(&id), Some(&100));
        assert!(agent.idle_release_candidates(&state, &HashSet::new(), 200, 100).is_empty());
        assert_eq!(agent.idle_release_candidates(&state, &HashSet::new(), 201, 100), vec![id]);

        agent.last_activity.insert(id, 0);
        assert!(agent.idle_release_candidates(&state, &HashSet::from([id]), 500, 100).is_empty());
    }

    #[test]
    fn delegated_spaces_get_six_times_the_idle_limit_and_stale_activity_is_removed() {
        let mut state = State::default();
        let id = state.spaces[0].id;
        state.spaces[0].agent = Some(AgentSpace { ownership: "agentDelegatedToUser".into(), ..Default::default() });
        let mut agent = AgentState::default();
        agent.last_activity.insert(id, 10);
        agent.last_activity.insert(999, 10);

        assert!(agent.idle_release_candidates(&state, &HashSet::new(), 610, 100).is_empty());
        assert_eq!(agent.idle_release_candidates(&state, &HashSet::new(), 611, 100), vec![id]);
        assert!(!agent.last_activity.contains_key(&999));
    }
}
