#!/usr/bin/env node
// mirage-browser — agent CLI for the Mirage browser.
//
// Subcommands:
//   nodejs [--sdk-path <index.js>] [--agent <name>] [-e '<code>']   run a script
//   skill                                                          print the usage guide
//   help                                                           usage
//
// `nodejs` connects to the running Mirage instance over its agent named pipe,
// installs `globalThis.ego` (the native-bindings contract documented in
// ego-lite's docs/native-bindings-api.md), loads the vendored ego SDK, and
// executes the script exactly like `ego-browser nodejs` does.

import net from "node:net";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { pathToFileURL, fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const VERSION = "0.1.0";

if (Number(process.versions.node.split(".")[0]) < 22) {
  process.stderr.write("mirage-browser could not find its bundled Node runtime (agent\\runtime\\node.exe). Reinstall Mirage, or install Node.js 22+ from https://nodejs.org\n");
  process.exit(2);
}

// ---------------------------------------------------------------------------
// small utilities
// ---------------------------------------------------------------------------

function usage(out = process.stdout) {
  out.write(`mirage-browser ${VERSION} — drive the Mirage browser from an agent script.

Usage:
  mirage-browser nodejs [--sdk-path <index.js>] [--agent <name>] [-e '<code>']
  mirage-browser skill
  mirage-browser help

nodejs options:
  --sdk-path <path>   Path to the ego SDK bundle (default: agent/sdk/index.js)
  --agent <name>      Agent display name (default: $MIRAGE_AGENT, else detected)
  -e, --eval <code>   Execute <code> instead of reading the script from stdin

The script runs with the ego SDK helpers injected (taskSpace, page, snapshot,
cdp, js, ...) exactly like \`ego-browser nodejs\`. Mirage must be running.
`);
}

function fail(message, code = 1) {
  process.stderr.write(`mirage-browser: ${message}\n`);
  process.exit(code);
}

// ---------------------------------------------------------------------------
// agent identity
// ---------------------------------------------------------------------------

function detectAgentName(argv = process.argv) {
  const flag = argv.indexOf("--agent");
  if (flag >= 0 && argv[flag + 1]) return argv[flag + 1];
  if (process.env.MIRAGE_AGENT) return process.env.MIRAGE_AGENT;
  if (process.env.CLAUDECODE) return "Claude Code";
  if (process.env.CODEX_HOME || process.env.CODEX_SANDBOX) return "Codex";
  return "Agent";
}

// ---------------------------------------------------------------------------
// pipe path resolution
// ---------------------------------------------------------------------------

function defaultDataDir() {
  if (process.env.MIRAGE_DATA) return process.env.MIRAGE_DATA;
  const local = process.env.LOCALAPPDATA;
  return local ? path.join(local, "Mirage") : path.join(os.tmpdir(), "Mirage");
}

function resolvePipePath() {
  if (process.env.MIRAGE_PIPE) return process.env.MIRAGE_PIPE;
  const candidates = [path.join(defaultDataDir(), "agent-pipe")];
  if (process.env.LOCALAPPDATA) {
    candidates.push(path.join(process.env.LOCALAPPDATA, "Mirage", "agent-pipe"));
  }
  for (const file of candidates) {
    try {
      const name = fs.readFileSync(file, "utf8").trim();
      if (name) return name;
    } catch {
      /* try next */
    }
  }
  return null;
}

// ---------------------------------------------------------------------------
// named-pipe transport: newline-delimited JSON
// ---------------------------------------------------------------------------

class Pipe {
  constructor(pipePath) {
    this.path = pipePath;
    this.socket = null;
    this.buffer = "";
    this.nextId = 1;
    this.pending = new Map(); // id -> {resolve, timer}
    this.onPush = null; // (msg: object) => void — {cdp}/{cdpError} pushes
    this.alive = true;
  }

  connect(timeoutMs = 5000) {
    return new Promise((resolve, reject) => {
      const socket = net.connect(this.path);
      const timer = setTimeout(() => {
        socket.destroy();
        reject(new Error("connect timeout"));
      }, timeoutMs);
      socket.once("connect", () => {
        clearTimeout(timer);
        this.socket = socket;
        socket.setNoDelay(true);
        socket.on("data", (chunk) => this.#onData(chunk));
        socket.on("error", () => this.#onClose());
        socket.on("close", () => this.#onClose());
        resolve();
      });
      socket.once("error", (err) => {
        clearTimeout(timer);
        reject(err);
      });
    });
  }

  #onData(chunk) {
    this.buffer += chunk.toString("utf8");
    let pos;
    while ((pos = this.buffer.indexOf("\n")) >= 0) {
      const line = this.buffer.slice(0, pos).trim();
      this.buffer = this.buffer.slice(pos + 1);
      if (line) this.#onLine(line);
    }
  }

  #onLine(line) {
    let msg;
    try {
      msg = JSON.parse(line);
    } catch {
      return;
    }
    if (msg && typeof msg === "object" && ("cdp" in msg || "cdpError" in msg)) {
      if (this.onPush) this.onPush(msg);
      return;
    }
    const id = msg && msg.id;
    if (id === undefined || id === null) return;
    const p = this.pending.get(id);
    if (!p) return;
    this.pending.delete(id);
    clearTimeout(p.timer);
    if ("error" in msg) {
      p.resolve({ error: msg.error, error_code: msg.error_code });
    } else {
      p.resolve(msg.result);
    }
  }

  #onClose() {
    if (!this.alive) return;
    this.alive = false;
    const err = { error: "Mirage is not running", error_code: "EGO_BROWSER_UNAVAILABLE" };
    for (const [, p] of this.pending) {
      clearTimeout(p.timer);
      p.resolve(err);
    }
    this.pending.clear();
  }

  send(obj) {
    if (!this.socket || this.socket.destroyed) return false;
    this.socket.write(JSON.stringify(obj) + "\n");
    return true;
  }

  /** Fire-and-forget envelope (used for op:"cdp"). */
  notify(op, task, extra = {}) {
    return this.send({ op, task: task ?? null, ...extra });
  }

  /**
   * Request/response op. Resolves with the result payload; failures resolve
   * as {error, error_code} objects (the native-bindings error contract).
   */
  request(op, args = [], task = null, timeoutMs = 30000, extra = {}) {
    if (!this.alive) {
      return Promise.resolve({ error: "Mirage is not running", error_code: "EGO_BROWSER_UNAVAILABLE" });
    }
    const id = this.nextId++;
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        resolve({ error: `mirage-browser: timeout on ${op}`, error_code: "EGO_OPERATION_FAILED" });
      }, timeoutMs);
      this.pending.set(id, { resolve, timer });
      const ok = this.send({ id, op, task: task ?? null, args, ...extra });
      if (!ok) {
        this.pending.delete(id);
        clearTimeout(timer);
        resolve({ error: "Mirage is not running", error_code: "EGO_BROWSER_UNAVAILABLE" });
      }
    });
  }

  close() {
    try {
      this.socket?.destroy();
    } catch {
      /* ignore */
    }
    this.alive = false;
  }
}

// ---------------------------------------------------------------------------
// ego object — the native-bindings contract
// ---------------------------------------------------------------------------

const INVALID = "EGO_INVALID_ARGUMENT";

function invalidArg(message) {
  const e = new TypeError(message);
  e.error_code = INVALID;
  return e;
}

function snapError(message, code = "EGO_SNAPSHOT_FAILED") {
  const e = new Error(message);
  e.error_code = code;
  return e;
}

function isErrorResult(v) {
  return v != null && typeof v === "object" && typeof v.error === "string";
}

function makeEgo(pipe, currentTask, snapCdp) {
  const ego = {
    onCDPMessage: undefined,
    onSendCDPMessageError: undefined,
  };

  const call = (op, args = [], task = currentTask.value) => pipe.request(op, args, task);

  ego.getBrowserVersion = async (...args) => {
    if (args.length) throw invalidArg("getBrowserVersion takes no arguments");
    return call("getBrowserVersion", [], null);
  };

  ego.listProfiles = async (...args) => {
    if (args.length) throw invalidArg("listProfiles takes no arguments");
    return call("listProfiles", [], null);
  };

  ego.listTaskSpaces = async (...args) => {
    if (args.length) throw invalidArg("listTaskSpaces takes no arguments");
    return call("listTaskSpaces", [], null);
  };

  ego.createTaskSpace = async (...args) => {
    if (args.length < 1 || args.length > 2) {
      throw invalidArg("createTaskSpace(name, profileId?) takes 1-2 arguments");
    }
    const [name, profileId] = args;
    if (typeof name !== "string" || !name.trim()) {
      throw invalidArg("createTaskSpace name must be a non-empty string");
    }
    if (profileId !== undefined && typeof profileId !== "string") {
      throw invalidArg("createTaskSpace profileId must be a string");
    }
    return call("createTaskSpace", [name, profileId ?? ""], null);
  };

  ego.claimTaskSpace = async (...args) => {
    if (args.length < 1 || args.length > 2) {
      throw invalidArg("claimTaskSpace(id, name?) takes 1-2 arguments");
    }
    const [id, name] = args;
    if (typeof id !== "number" || !Number.isFinite(id)) {
      throw invalidArg("claimTaskSpace id must be a number");
    }
    if (name !== undefined && typeof name !== "string") {
      throw invalidArg("claimTaskSpace name must be a string");
    }
    const callArgs = name === undefined ? [id] : [id, name];
    return call("claimTaskSpace", callArgs, null);
  };

  ego.useTaskSpace = (...args) => {
    if (args.length !== 1 || typeof args[0] !== "number" || !Number.isFinite(args[0])) {
      throw invalidArg("useTaskSpace(id) takes exactly one numeric id");
    }
    currentTask.value = args[0];
    return args[0];
  };

  ego.createTab = async (...args) => {
    if (args.length !== 1 || typeof args[0] !== "string") {
      throw invalidArg("createTab(url) takes exactly one string url");
    }
    return call("createTab", [args[0]]);
  };

  ego.listTabs = async (...args) => {
    if (args.length) throw invalidArg("listTabs takes no arguments");
    return call("listTabs");
  };

  for (const op of ["closeTaskSpace", "completeTaskSpace", "handOffTaskSpace", "takeOverTaskSpace"]) {
    ego[op] = async (...args) => {
      if (args.length) throw invalidArg(`${op} takes no arguments`);
      return call(op);
    };
  }

  ego.setAgentTaskState = async (...args) => {
    if (args.length !== 1 || typeof args[0] !== "string") {
      throw invalidArg("setAgentTaskState(state) takes exactly one string");
    }
    return call("setAgentTaskState", [args[0]]);
  };

  ego.animationHighlightMouseToPosition = async (...args) => {
    if (args.length !== 2 || typeof args[0] !== "number" || typeof args[1] !== "number"
        || !Number.isFinite(args[0]) || !Number.isFinite(args[1])) {
      throw invalidArg("animationHighlightMouseToPosition(x, y) takes two numbers");
    }
    return call("animationHighlightMouseToPosition", [args[0], args[1]]);
  };

  ego.sendCDPMessage = (message) => {
    if (typeof message !== "string") {
      throw invalidArg("sendCDPMessage(message) takes a JSON string");
    }
    if (!pipe.alive) {
      const e = new TypeError("CDP channel unavailable");
      e.error_code = "EGO_CDP_CHANNEL_UNAVAILABLE";
      throw e;
    }
    if (currentTask.value == null) {
      queueMicrotask(() => {
        if (typeof ego.onSendCDPMessageError === "function") {
          ego.onSendCDPMessageError("Task space not selected", "EGO_TASK_SPACE_NOT_SELECTED");
        }
      });
      return;
    }
    let outgoing = message;
    try {
      const cdp = JSON.parse(message);
      const decoded = decodeSnapshotBackendNodeId(cdp?.params?.backendNodeId);
      if (decoded) {
        cdp.params.backendNodeId = decoded.backendNodeId;
        outgoing = JSON.stringify(cdp);
      }
    } catch {}
    pipe.notify("cdp", currentTask.value, { msg: outgoing });
  };

  ego.snapshot = (options) => snapshotImpl(pipe, currentTask, snapCdp, options);

  return ego;
}

// ---------------------------------------------------------------------------
// snapshot — JS implementation over internal CDP calls
// ---------------------------------------------------------------------------

const SNAP_ID_BASE = 0x40000000;

/** Internal CDP client on the same pipe; ids live in a private space. */
function makeSnapCdp(pipe, currentTask) {
  let seq = 0;
  const pending = new Map(); // snapId -> {resolve, reject, timer}

  return {
    /** Route one {cdp}/{cdpError} push; returns true when consumed. */
    onPush(msg) {
      if ("cdpError" in msg) {
        // No id on send failures: attribute to the oldest outstanding call.
        const first = pending.keys().next();
        if (!first.done) {
          const p = pending.get(first.value);
          pending.delete(first.value);
          clearTimeout(p.timer);
          p.reject(snapError(String(msg.cdpError ?? "CDP send failed"), msg.code || "EGO_CDP_SEND_FAILED"));
          return true;
        }
        return false;
      }
      let inner;
      try {
        inner = JSON.parse(msg.cdp);
      } catch {
        return false;
      }
      if (inner && typeof inner === "object" && inner.id !== undefined && pending.has(inner.id)) {
        const p = pending.get(inner.id);
        pending.delete(inner.id);
        clearTimeout(p.timer);
        if (inner.error) {
          const em = inner.error?.message ?? JSON.stringify(inner.error);
          p.reject(snapError(String(em), "EGO_SNAPSHOT_FAILED"));
        } else {
          p.resolve(inner.result ?? {});
        }
        return true;
      }
      return false;
    },
    send(method, params = {}, sessionId, timeoutMs = 20000) {
      const task = currentTask.value;
      if (task == null) {
        return Promise.reject(snapError("Task space not selected", "EGO_TASK_SPACE_NOT_SELECTED"));
      }
      const id = SNAP_ID_BASE + (++seq);
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          pending.delete(id);
          reject(snapError(`CDP timeout: ${method}`, "EGO_SNAPSHOT_FAILED"));
        }, timeoutMs);
        pending.set(id, { resolve, reject, timer });
        const msg = { id, method, params };
        if (sessionId) msg.sessionId = sessionId;
        const ok = pipe.notify("cdp", task, { msg: JSON.stringify(msg) });
        if (!ok) {
          pending.delete(id);
          clearTimeout(timer);
          reject(snapError("CDP channel unavailable", "EGO_CDP_CHANNEL_UNAVAILABLE"));
        }
      });
    },
    failAll(err) {
      for (const [, p] of pending) {
        clearTimeout(p.timer);
        p.reject(err);
      }
      pending.clear();
    },
  };
}

// ----- AX role -> snapshot role ---------------------------------------------

function snapshotRole(axRole, ctx) {
  const v = String(axRole?.value ?? axRole ?? "");
  if (!v) return "container";
  if (/svg/i.test(v)) return "svg_root";
  if (/^iframe/i.test(v) || /^internalframe/i.test(v)) return "iframe";
  if (/^video/i.test(v)) return "video";
  if (/^audio/i.test(v)) return "audio";
  if (/^canvas/i.test(v)) return "canvas";
  if (v === "image" || v === "img" || /^image/i.test(v)) return "image";
  switch (v) {
    case "RootWebArea": return "root";
    case "button": return "button";
    case "link": return "anchor";
    case "textbox": return "textbox";
    case "searchbox": return "searchbox";
    case "combobox": return "combobox";
    case "listbox": return "combobox";
    case "checkbox": return "checkbox";
    case "radio": return "radio";
    case "slider": return "slider";
    case "spinbutton": return "spinbutton";
    case "switch": return "switch";
    case "tab": return "tab";
    case "menuitem": return "menuitem";
    case "option": return "option";
    case "treeitem": return "treeitem";
    case "DisclosureTriangle": return "container";
    case "paragraph": return "paragraph";
    case "heading": return "heading";
    case "StaticText": return "text";
    case "LabelText": return "text";
    case "list": {
      const tag = ctx?.nodeName?.toLowerCase();
      if (tag === "ol") return "ordered_list";
      if (tag === "dl") return "description_list";
      return "unordered_list";
    }
    case "listitem": return "list_item";
    case "table":
    case "LayoutTable": return tagIsTable(ctx) ? "table" : "container";
    case "row":
    case "LayoutTableRow": return tagIsRow(ctx) ? "table_row" : "container";
    case "cell":
    case "gridcell":
    case "LayoutTableCell": return tagIsCell(ctx) ? "table_cell" : "container";
    case "columnheader": return "table_columnheader";
    case "rowheader": return "table_rowheader";
    case "code": case "emphasis": case "strong": case "blockquote":
    case "caption": case "deletion": case "insertion": case "subscript":
    case "superscript": case "time": case "mark": case "suggestion":
    case "comment": return "text";
    case "InlineTextBox": case "LineBreak": case "ListMarker":
    case "MenuListPopup": case "Separator": case "Splitter":
      return "skip";
    case "generic": case "none": case "group": case "form":
      return "container";
    default:
      return "container";
  }
}

function tagIsTable(ctx) {
  const t = ctx?.nodeName?.toLowerCase();
  return t === "table";
}
function tagIsRow(ctx) {
  const t = ctx?.nodeName?.toLowerCase();
  return t === "tr" || t === "thead" || t === "tbody" || t === "tfoot";
}
function tagIsCell(ctx) {
  const t = ctx?.nodeName?.toLowerCase();
  return t === "td" || t === "th";
}

// ----- helpers ----------------------------------------------------------------

function normText(s) {
  return String(s ?? "").replace(/\s+/g, " ").trim();
}

function truthy(v) {
  return v === true || (typeof v === "string" && v !== "" && v !== "false");
}

function axProps(node) {
  const out = {};
  for (const p of node.properties ?? []) {
    const v = p.value;
    out[p.name] = v && typeof v === "object" && "value" in v ? v.value : v;
  }
  return out;
}

/**
 * Whether the AX name prints on the snapshot line. The winning name source is
 * the first non-superseded entry carrying a value; when it is `contents` the
 * name comes from rendered text that already appears as child `text` nodes,
 * so the line stays bare (matches ego's snapshot format).
 */
function printableName(ax, nameRaw) {
  const name = normText(nameRaw);
  if (!name) return "";
  const sources = ax.name?.sources ?? [];
  for (const s of sources) {
    if (s.superseded) continue;
    if (s.value == null && s.attributeValue == null) continue;
    if (s.type === "contents") return "";
    return name;
  }
  return name;
}

/** Display text synthesized for form controls (ego prints it as `text`). */
function controlDisplayText(ax, role, attrs, inputValue) {
  const v = ax.value?.value;
  if (typeof v === "string" && v.trim()) return v;
  if (typeof v === "number" && Number.isFinite(v) && role === "spinbutton") return String(v);
  if (role === "combobox") {
    if (typeof v === "string" && v.trim()) return v;
    return null;
  }
  if ((role === "textbox" || role === "searchbox")) {
    if (typeof inputValue === "string" && inputValue.trim()) return inputValue;
    const ph = attrs?.placeholder;
    if (typeof ph === "string" && ph.trim()) return ph;
  }
  if (role === "spinbutton") {
    if (typeof inputValue === "string" && inputValue.trim()) return inputValue;
  }
  return null;
}

// ----- DOMSnapshot indexing ----------------------------------------------------

function indexDomSnapshot(ds) {
  const map = new Map(); // backendNodeId -> info
  const strings = ds.strings ?? [];
  for (const doc of ds.documents ?? []) {
    const N = doc.nodes ?? {};
    const L = doc.layout ?? {};
    const boundsByIdx = new Map();
    const ni = L.nodeIndex ?? [];
    const bb = L.bounds ?? [];
    for (let i = 0; i < ni.length; i++) boundsByIdx.set(ni[i], bb[i]);

    const attrPairs = N.attributes ?? [];
    const inputIdx = N.inputValue?.index ?? [];
    const inputVal = N.inputValue?.value ?? [];
    const inputVals = new Map();
    inputIdx.forEach((nodeIdx, k) => inputVals.set(nodeIdx, strings[inputVal[k]]));
    const optSel = new Set(N.optionSelected?.index ?? []);
    const clickable = new Set(N.isClickable?.index ?? []);
    const editable = new Set(N.editable?.index ?? []);
    const count = N.backendNodeId?.length ?? 0;

    for (let i = 0; i < count; i++) {
      const bid = N.backendNodeId[i];
      if (bid == null) continue;
      const attrs = {};
      const ap = attrPairs[i];
      if (Array.isArray(ap)) {
        for (let k = 0; k + 1 < ap.length; k += 2) {
          const key = strings[ap[k]];
          if (key != null) attrs[key.toLowerCase()] = strings[ap[k + 1]] ?? "";
        }
      }
      map.set(bid, {
        bounds: boundsByIdx.get(i) ?? null,
        attrs,
        nodeName: (strings[N.nodeName?.[i]] ?? "").toLowerCase(),
        inputValue: inputVals.get(i),
        optionSelected: optSel.has(i),
        clickable: clickable.has(i),
        editable: editable.has(i),
        frameId: doc.frameId ?? null,
      });
    }
  }
  return map;
}

// ----- frame discovery ---------------------------------------------------------

async function discoverFrames(cdp, pageSession, pageTargetId) {
  const frames = new Map(); // frameId -> frame
  const [treeRes, targetsRes] = await Promise.all([
    cdp.send("Page.getFrameTree", {}, pageSession).catch(() => null),
    cdp.send("Target.getTargets", {}).catch(() => ({ targetInfos: [] })),
  ]);

  const rootFrameId = treeRes?.frameTree?.frame?.id ?? pageTargetId;
  const walk = (node, parentId) => {
    const f = node.frame;
    if (!f?.id) return;
    frames.set(f.id, {
      frameId: f.id,
      parentFrameId: parentId ?? null,
      url: f.url ?? "",
      kind: parentId == null ? "page" : "child",
      ownSession: null,
      isRoot: parentId == null,
      order: frames.size,
    });
    for (const c of node.childFrames ?? []) walk(c, f.id);
  };
  if (treeRes?.frameTree) walk(treeRes.frameTree, null);
  if (rootFrameId && !frames.has(rootFrameId)) {
    frames.set(rootFrameId, {
      frameId: rootFrameId, parentFrameId: null, url: "", kind: "page",
      ownSession: null, isRoot: true, order: 0,
    });
  }

  // Upgrade frame-tree entries to OOPIF when a matching iframe target exists.
  // Target.getTargets is space-wide, so iframe infos that do not match this
  // page's frame tree may belong to other tabs — ignore them entirely.
  // WebView2 omits cross-site (OOPIF) frames from Page.getFrameTree, so an
  // iframe target with no tree match is still this page's child when its
  // parentFrameId chains up to this page's root frame.
  const rootId = rootFrameId;
  const infos = targetsRes?.targetInfos ?? [];
  const chainToRoot = (fid, depth = 0) => {
    if (depth > 8 || !fid) return false;
    if (fid === rootId) return true;
    const f = frames.get(fid);
    return f ? chainToRoot(f.parentFrameId, depth + 1) : false;
  };
  const pendingInfos = infos.filter((i) => i.type === "iframe" && typeof i.targetId === "string");
  for (let pass = 0; pass < 8 && pendingInfos.length; pass++) {
    for (let k = pendingInfos.length - 1; k >= 0; k--) {
      const info = pendingInfos[k];
      const existing = frames.get(info.targetId);
      if (existing) {
        existing.kind = "oopif";
        existing.targetId = info.targetId;
        if (info.url) existing.url = info.url;
        pendingInfos.splice(k, 1);
        continue;
      }
      if (!chainToRoot(info.parentFrameId)) continue; // parent OOPIF not synthesized yet
      frames.set(info.targetId, {
        frameId: info.targetId,
        parentFrameId: info.parentFrameId ?? rootId,
        url: info.url ?? "",
        kind: "oopif",
        ownSession: null,
        isRoot: false,
        order: frames.size,
        targetId: info.targetId,
      });
      pendingInfos.splice(k, 1);
    }
  }

  // Attach OOPIF targets for their own sessions. attachedToTarget events (and
  // therefore the host's iframe->session map) arrive asynchronously after
  // setAutoAttach, so retry briefly before giving up.
  for (const f of frames.values()) {
    if (f.kind !== "oopif") continue;
    for (let attempt = 0; attempt < 4 && !f.ownSession; attempt++) {
      if (attempt) await new Promise((r) => setTimeout(r, 250));
      try {
        const att = await cdp.send("Target.attachToTarget", { targetId: f.targetId ?? f.frameId, flatten: true });
        f.ownSession = att?.sessionId ?? null;
      } catch {
        f.ownSession = null;
      }
    }
  }

  // Session inheritance: oopif -> own; others -> parent's session (root -> page).
  const sessionOf = (f) => {
    if (f.kind === "oopif") return f.ownSession;
    if (f.isRoot || f.kind === "page") return pageSession;
    const p = frames.get(f.parentFrameId);
    return p ? sessionOf(p) : pageSession;
  };
  for (const f of frames.values()) f.sessionId = sessionOf(f);
  return { frames, rootFrameId };
}

// ----- node building ------------------------------------------------------------

/**
 * Convert one frame's AX nodes into snapshot node objects.
 * ctx = {frame, sessionId, domMap, url}
 */
function buildFrameNodes(axNodes, ctx) {
  const byId = new Map();
  for (const n of axNodes ?? []) byId.set(n.nodeId, n);
  const memo = new Map();

  const attrsFor = (bid) => (bid != null ? ctx.domMap.get(bid)?.attrs ?? {} : {});
  const nodeNameFor = (bid) => (bid != null ? ctx.domMap.get(bid)?.nodeName ?? "" : "");

  function convert(nodeId) {
    if (memo.has(nodeId)) return memo.get(nodeId);
    const ax = byId.get(nodeId);
    if (!ax) return null;
    memo.set(nodeId, null);
    const result = convertInner(ax);
    memo.set(nodeId, result);
    return result;
  }

  function convertInner(ax) {
    const roleRaw = String(ax.role?.value ?? "");
    if (roleRaw === "InlineTextBox" || roleRaw === "LineBreak" || roleRaw === "ListMarker" || roleRaw === "MenuListPopup") {
      return null;
    }
    const tmpCtx = { nodeName: nodeNameFor(ax.backendDOMNodeId) };
    const role = snapshotRole(ax.role, tmpCtx);
    if (role === "skip") return null;

    // Presentational nodes: promote children (returns an array).
    if ((ax.ignored === true && role !== "root")
      || (roleRaw === "LabelText" && (ax.childIds?.length ?? 0) > 0)) {
      const kids = [];
      for (const cid of ax.childIds ?? []) {
        const c = convert(cid);
        if (c) (Array.isArray(c) ? kids.push(...c) : kids.push(c));
      }
      return kids;
    }

    const props = axProps(ax);
    const nameRaw = ax.name?.value ?? "";
    const attrs = attrsFor(ax.backendDOMNodeId);
    const children = [];
    for (const cid of ax.childIds ?? []) {
      const c = convert(cid);
      if (!c) continue;
      if (Array.isArray(c)) children.push(...c);
      else children.push(c);
    }

    const node = {
      role,
      axRole: roleRaw,
      axName: normText(nameRaw),
      // `text` names come from node.text; `image` names print as a sibling
      // text line via imageName — neither belongs on the role line.
      printableName: role === "text" || role === "image" ? "" : printableName(ax, nameRaw),
      props,
      children,
      backendNodeId: ax.backendDOMNodeId ?? null,
      frame: ctx,
      ref: null,
      loc: null,
      url: null,
      valueText: null,
      imageName: null,
      iframeRoots: null,
      _ax: ax,
      _attrs: attrs,
    };

    if (role === "text") {
      node.text = normText(nameRaw);
      if (!node.text) return null; // whitespace-only text dropped
      node.printableName = node.text;
    }

    if (["textbox", "searchbox", "spinbutton", "combobox"].includes(role)) {
      node.valueText = controlDisplayText(ax, role, attrs, ctx.domMap.get(ax.backendDOMNodeId)?.inputValue);
    }

    if (role === "image") {
      node.imageName = normText(nameRaw) || null;
    }

    if (role === "anchor") {
      // resolved URL for url= metadata (hierarchical schemes only)
      const href = attrs.href;
      if (typeof href === "string" && href) {
        try {
          const u = new URL(href, ctx.url || "about:blank").href;
          if (u.includes("://")) node.url = u;
        } catch {
          node.url = null;
        }
      }
      if (!node.url && ax.properties) {
        const up = ax.properties.find((p) => p.name === "url");
        const uv = up?.value?.value ?? up?.value;
        if (typeof uv === "string" && uv.includes("://")) node.url = uv;
      }
    }

    return node;
  }

  const roots = [];
  const referenced = new Set();
  for (const n of axNodes ?? []) for (const c of n.childIds ?? []) referenced.add(c);
  for (const n of axNodes ?? []) {
    if (referenced.has(n.nodeId)) continue;
    const c = convert(n.nodeId);
    if (!c) continue;
    if (Array.isArray(c)) roots.push(...c);
    else roots.push(c);
  }
  return { roots };
}

// ----- iframe grafting ----------------------------------------------------------

/**
 * Link each non-root frame to the iframe element node in its parent's tree.
 * Uses DOM.getFrameOwner; falls back to pairing iframe nodes and child frames
 * in document order.
 */
async function graftIframes(frameCtxs, cdp, frameOffsets) {
  // frameCtxs: Map<frameId, {frame, roots, sessionId, domMap, url}>
  const byParent = new Map(); // parentFrameId -> [childCtx]
  for (const ctx of frameCtxs.values()) {
    if (ctx.frame.isRoot) continue;
    const pf = ctx.frame.parentFrameId;
    if (!byParent.has(pf)) byParent.set(pf, []);
    byParent.get(pf).push(ctx);
  }

  for (const [pf, children] of byParent) {
    const parentCtx = frameCtxs.get(pf);
    if (!parentCtx) continue;

    // iframe element nodes in parent tree (document order)
    const iframeNodes = [];
    (function collect(nodes) {
      for (const n of nodes) {
        if (n.role === "iframe") iframeNodes.push(n);
        collect(n.children);
      }
    })(parentCtx.roots);

    // Try DOM.getFrameOwner per child frame -> backendNodeId of iframe element.
    const ownerBid = new Map(); // childCtx -> backendNodeId
    for (const child of children) {
      try {
        const res = await cdp.send("DOM.getFrameOwner", { frameId: child.frame.frameId }, parentCtx.sessionId);
        const bid = res?.backendNodeId;
        if (typeof bid === "number") ownerBid.set(child, bid);
      } catch {
        /* fallback below */
      }
    }

    const used = new Set();
    for (const child of children) {
      let node = null;
      const bid = ownerBid.get(child);
      if (bid != null) {
        node = iframeNodes.find((n) => n.backendNodeId === bid && !used.has(n)) ?? null;
      }
      if (!node) {
        // fallback: pair remaining iframe nodes and children in order
        node = iframeNodes.find((n) => !used.has(n)) ?? null;
      }
      if (!node) continue;
      used.add(node);
      if (child.roots.length === 0) continue; // unloaded/empty frame: bare iframe line
      // graft: iframe node's serialized child = child frame's roots under `root`
      node.iframeRoots = child.roots;
      node.iframeCtx = child;

      const b = parentCtx.domMap.get(node.backendNodeId)?.bounds;
      const poff = frameOffsets.get(parentCtx.frame.frameId) ?? { x: 0, y: 0 };
      if (b) frameOffsets.set(child.frame.frameId, { x: b[0] + poff.x, y: b[1] + poff.y });
    }
  }
}

// ----- filters -------------------------------------------------------------------

function compactNodes(nodes) {
  const out = [];
  for (const node of nodes) {
    if (node.iframeRoots) {
      node.iframeRoots = compactNodes(node.iframeRoots);
    }
    node.children = compactNodes(node.children);
    // Unnamed, non-actionable containers with a single child collapse into
    // that child; empty ones drop entirely. Actionable containers (they will
    // receive refs) and named ones are preserved.
    if (node.role === "container" && !isActionable(node) && !node.printableName) {
      if (node.children.length === 0 && !node.iframeRoots) continue;
      if (node.children.length === 1 && !node.iframeRoots) {
        out.push(node.children[0]);
        continue;
      }
    }
    out.push(node);
  }
  return out;
}

function isActionable(node) {
  const interactiveRoles = new Set([
    "button", "anchor", "textbox", "searchbox", "combobox", "checkbox", "radio",
    "slider", "spinbutton", "switch", "tab", "menuitem", "option", "treeitem",
    "iframe", "video", "audio",
  ]);
  if (interactiveRoles.has(node.role)) return true;
  const p = node.props ?? {};
  if (truthy(p.focusable) || truthy(p.editable) || truthy(p.clickable) || truthy(p.settable)) return true;
  if (node.role === "container" && (truthy(p.scrollable) || truthy(p.focusable))) return true;
  return false;
}

/** interactiveOnly: keep actionable nodes (+ root/iframe wrappers). */
function filterInteractive(nodes, isTop = false) {
  const out = [];
  for (const node of nodes) {
    const keepWrapper = isTop || node.role === "iframe";
    const kids = filterInteractive(node.children);
    let iframeKids = null;
    if (node.iframeRoots) {
      iframeKids = [];
      for (const r of node.iframeRoots) {
        iframeKids.push(...filterInteractive(r.children ?? [r], false));
      }
    }
    if (isActionable(node) || (keepWrapper && (node.role === "root" || node.role === "iframe"))) {
      node.children = kids;
      if (iframeKids) node.iframeKidsFiltered = iframeKids;
      out.push(node);
    } else {
      out.push(...kids);
      if (iframeKids) out.push(...iframeKids);
    }
  }
  return out;
}

function collectByBackend(node, bid, out) {
  if (node.backendNodeId === bid) out.push(node);
  for (const c of node.children) collectByBackend(c, bid, out);
}

// ----- refs & locators -------------------------------------------------------------

const BACKEND_NODE_ID_RANGE = 0x80000000;
const BACKEND_NODE_FRAME_MASK = 0x3fffff;

function snapshotFrameKey(frameId) {
  let hash = 0x811c9dc5;
  for (let i = 0; i < frameId.length; i++) {
    hash = Math.imul(hash ^ frameId.charCodeAt(i), 0x01000193);
  }
  return ((hash >>> 0) % BACKEND_NODE_FRAME_MASK) + 1;
}

function encodeSnapshotBackendNodeId(frameId, backendNodeId) {
  if (
    typeof frameId !== "string" ||
    !Number.isSafeInteger(backendNodeId) ||
    backendNodeId <= 0 ||
    backendNodeId >= BACKEND_NODE_ID_RANGE
  ) {
    return backendNodeId;
  }
  return snapshotFrameKey(frameId) * BACKEND_NODE_ID_RANGE + backendNodeId;
}

function decodeSnapshotBackendNodeId(value) {
  if (!Number.isSafeInteger(value) || value < BACKEND_NODE_ID_RANGE) return null;
  const frameKey = Math.floor(value / BACKEND_NODE_ID_RANGE);
  const backendNodeId = value % BACKEND_NODE_ID_RANGE;
  if (frameKey <= 0 || frameKey > BACKEND_NODE_FRAME_MASK || backendNodeId <= 0) return null;
  return { frameKey, backendNodeId };
}

function assignRefs(nodes, includeStableLocator) {
  const refs = [];
  let nextRef = 1;
  const locNodes = [];
  const backendFrames = new Map();

  function collectBackendFrames(node) {
    if (node.backendNodeId != null) {
      const frameId = node.frame?.frame?.frameId ?? "";
      let frameIds = backendFrames.get(node.backendNodeId);
      if (!frameIds) backendFrames.set(node.backendNodeId, frameIds = new Set());
      frameIds.add(frameId);
    }
    for (const c of node.children) collectBackendFrames(c);
    for (const c of iframeKids(node)) collectBackendFrames(c);
  }
  for (const n of nodes) collectBackendFrames(n);

  function visit(node) {
    if (isActionable(node) && node.backendNodeId != null) {
      node.ref = nextRef++;
      const frame = node.frame?.frame;
      const frameCollision = (backendFrames.get(node.backendNodeId)?.size ?? 0) > 1;
      const ref = {
        refId: node.ref,
        backendNodeId: frameCollision
          ? encodeSnapshotBackendNodeId(frame?.frameId, node.backendNodeId)
          : node.backendNodeId,
        role: node.role,
        name: node.axName || "",
      };
      if (frame && !frame.isRoot) ref.frameId = frame.frameId;
      node._refObj = ref;
      refs.push(ref);
      if (includeStableLocator) locNodes.push({ node, ref, frameCollision });
    }
    for (const c of node.children) visit(c);
    for (const c of iframeKids(node)) visit(c);
  }
  for (const n of nodes) visit(n);

  if (includeStableLocator && locNodes.length) {
    assignLocators(locNodes);
    for (const { node, ref, frameCollision } of locNodes) {
      if (frameCollision && ref.loc) {
        delete ref.loc;
        node.loc = null;
      }
    }
  }
  return refs;
}

// Roles whose AX role is too generic to be a useful `loc=role:` target.
const ROLE_LOC_DENY = new Set([
  "generic", "none", "group", "form", "rootwebarea", "statictext",
  "labeltext", "inlinetextbox", "listmarker", "menulistpopup", "ignored",
  "inlinebox", "linebreak", "separator", "splitter", "image map",
]);

function normalizeAxRole(axRole) {
  const r = String(axRole ?? "").toLowerCase();
  return { textfield: "textbox", listboxoption: "option" }[r] ?? r;
}

/**
 * Ordered locator candidates for a ref'd node. The first candidate that is
 * unique within the snapshot wins; the SDK re-validates each `loc` per frame
 * and strips ones that do not resolve to the same backend node.
 */
function locatorCandidates(node) {
  const out = [];
  const name = node.printableName;
  const axNorm = normalizeAxRole(node.axRole);
  if (name && axNorm && !ROLE_LOC_DENY.has(axNorm)) {
    out.push(`role:${axNorm}[name=${JSON.stringify(name)}]`);
  }
  const attrs = node._attrs ?? {};
  if (node.role === "anchor") {
    const href = attrs.href;
    if (typeof href === "string" && href.trim()) out.push(`href:${href.trim()}`);
  }
  const nodeName = node.frame?.domMap?.get(node.backendNodeId)?.nodeName;
  if (nodeName) {
    for (const attr of ["placeholder", "aria-label", "name", "title", "alt", "id"]) {
      const v = attrs[attr];
      if (typeof v === "string" && v.trim()) {
        out.push(`css:${nodeName}[${attr}=${JSON.stringify(v.trim())}]`);
      }
    }
  }
  return out;
}

/** Pick the first unique candidate per node and stamp it on node + ref. */
function assignLocators(entries) {
  const candLists = entries.map((e) => locatorCandidates(e.node));
  const counts = new Map();
  for (const cands of candLists) {
    for (const c of cands) counts.set(c, (counts.get(c) ?? 0) + 1);
  }
  entries.forEach((e, i) => {
    const pick = candLists[i].find((c) => counts.get(c) === 1);
    if (pick) {
      e.node.loc = pick;
      e.ref.loc = pick;
    }
  });
}

// ----- serialization ----------------------------------------------------------------

function escapeText(s) {
  return JSON.stringify(String(s ?? ""));
}

function lineFor(node, depth) {
  const pad = "  ".repeat(depth);
  const parts = [node.role];
  const name = node.role === "text" ? node.text : node.printableName;
  if (name) parts.push(escapeText(name));
  const meta = [];
  if (node.ref) meta.push(`ref=${node.ref}`);
  if (node.loc) meta.push(`loc=${node.loc}`);
  if (node.url) meta.push(`url=${node.url}`);
  if (meta.length) parts.push(`[${meta.join(", ")}]`);
  return pad + parts.join(" ");
}

/**
 * Nodes serialized inside an iframe's nested `root`: the frame's top-level
 * nodes (the RootWebArea wrapper contributes its children). In interactiveOnly
 * mode this is the pre-filtered actionable list.
 */
function iframeKids(node) {
  if (node.iframeKidsFiltered) return node.iframeKidsFiltered;
  const flat = [];
  for (const r of node.iframeRoots ?? []) {
    if (r.role === "root") flat.push(...(r.children ?? []));
    else flat.push(r);
  }
  return flat;
}

function serializeChildren(nodes, depth, lines, interactiveOnly) {
  for (const node of nodes) {
    serializeNode(node, depth, lines, interactiveOnly);
    // Image alt text prints as a sibling `text` line (ego snapshot format).
    if (!interactiveOnly && node.role === "image" && node.imageName) {
      lines.push(`${"  ".repeat(depth)}text ${escapeText(node.imageName)}`);
    }
  }
}

function serializeNode(node, depth, lines, interactiveOnly) {
  lines.push(lineFor(node, depth));
  if (node.valueText && !interactiveOnly) {
    lines.push(`${"  ".repeat(depth + 1)}text ${escapeText(node.valueText)}`);
  }
  serializeChildren(node.children, depth + 1, lines, interactiveOnly);
  if (node.iframeRoots || node.iframeKidsFiltered) {
    // The nested `root` line is required: the SDK detects iframe-descendant
    // refs by this indentation structure for frame provenance.
    lines.push(`${"  ".repeat(depth + 1)}root`);
    if (interactiveOnly) {
      for (const c of node.iframeKidsFiltered ?? []) {
        serializeNode(c, depth + 2, lines, true);
      }
    } else {
      serializeChildren(iframeKids(node), depth + 2, lines, false);
    }
  }
}

function serializeRoots(nodes, interactiveOnly) {
  const lines = [];
  serializeChildren(nodes, 0, lines, interactiveOnly);
  return lines.join("\n") + "\n";
}

// ----- viewport filtering -------------------------------------------------------------

function filterViewport(nodes, viewport, frameOffsets) {
  const { x, y, w, h } = viewport;
  const vx2 = x + w;
  const vy2 = y + h;

  function absBounds(node) {
    const b = node.backendNodeId != null ? node.frame?.domMap?.get(node.backendNodeId)?.bounds : null;
    if (!b) return null;
    const off = frameOffsets.get(node.frame?.frame?.frameId) ?? { x: 0, y: 0 };
    return [b[0] + off.x, b[1] + off.y, b[2], b[3]];
  }
  function visible(node) {
    const b = absBounds(node);
    if (!b) return true;
    return b[0] < vx2 && b[1] < vy2 && b[0] + b[2] > x && b[1] + b[3] > y;
  }
  // Keep a node iff it is visible or has a kept descendant; prune the rest.
  function keep(node) {
    const nodeVisible = visible(node);
    if (node.iframeRoots) {
      node.iframeRoots = nodeVisible ? node.iframeRoots.filter(keep) : [];
    }
    node.children = node.children.filter(keep);
    if (nodeVisible) return true;
    return node.children.length > 0 || (node.iframeRoots && node.iframeRoots.length > 0);
  }
  return nodes.filter(keep);
}

// ----- top-level snapshot --------------------------------------------------------------

async function snapshotImpl(pipe, currentTask, cdp, options = {}) {
  const opts = options && typeof options === "object" ? options : {};
  // Matches the SDK default (page.snapshot uses only_within_viewport).
  const scope = opts.scope ?? "only_within_viewport";
  if (!["full_page", "only_within_viewport", "subtree"].includes(scope)) {
    throw snapError(`invalid snapshot scope: ${scope}`, "EGO_INVALID_ARGUMENT");
  }
  const includeStableLocator = opts.includeStableLocator === true;
  const interactiveOnly = opts.interactiveOnly === true;
  const task = currentTask.value;
  if (task == null) throw snapError("Task space not selected", "EGO_TASK_SPACE_NOT_SELECTED");

  // Control gate: listTabs fails with USER_IN_CONTROL when delegated.
  const tabsRes = await pipe.request("listTabs", [], task);
  if (isErrorResult(tabsRes)) {
    throw snapError(String(tabsRes.error), tabsRes.error_code || "EGO_SNAPSHOT_FAILED");
  }
  const tabs = tabsRes?.tabs ?? [];
  const tab = tabs.find((t) => t.active) ?? tabs[0];
  if (!tab || !tab.targetId) {
    throw snapError("Web contents unavailable", "EGO_WEB_CONTENTS_UNAVAILABLE");
  }

  let pageSession = null;
  try {
    const att = await cdp.send("Target.attachToTarget", { targetId: tab.targetId, flatten: true });
    pageSession = att?.sessionId;
    if (!pageSession) throw snapError("could not attach to page", "EGO_WEB_CONTENTS_UNAVAILABLE");

    await Promise.all([
      cdp.send("Page.enable", {}, pageSession).catch(() => {}),
      cdp.send("DOM.enable", {}, pageSession).catch(() => {}),
      cdp.send("Accessibility.enable", {}, pageSession).catch(() => {}),
    ]);

    // Ask WV2 to auto-attach OOPIFs so Target.getTargets reports them.
    await cdp.send("Target.setAutoAttach", {
      autoAttach: true,
      waitForDebuggerOnStart: false,
      flatten: true,
    }, pageSession).catch(() => {});
    await new Promise((r) => setTimeout(r, 350));

    const { frames, rootFrameId } = await discoverFrames(cdp, pageSession, tab.targetId);

    // DOMSnapshot per session.
    const sessions = new Set([pageSession]);
    for (const f of frames.values()) if (f.sessionId) sessions.add(f.sessionId);
    const domBySession = new Map();
    await Promise.all([...sessions].map(async (sess) => {
      try {
        const ds = await cdp.send("DOMSnapshot.captureSnapshot", {
          computedStyles: [],
          includeDOMRects: true,
          includePaintOrder: false,
          pierce: true,
        }, sess);
        domBySession.set(sess, indexDomSnapshot(ds));
      } catch {
        domBySession.set(sess, new Map());
      }
    }));

    // AX tree per frame. Scope by frameId where supported; OOPIF sessions
    // return their own tree with no params.
    const frameCtxs = new Map();
    const axJobs = [];
    for (const f of frames.values()) {
      if (!f.sessionId) continue;
      const sess = f.sessionId;
      const isOopifSession = f.kind === "oopif";
      const domMap = domBySession.get(sess) ?? new Map();
      const ctx = {
        frame: f,
        sessionId: sess,
        domMap,
        url: f.url,
        roots: null,
      };
      frameCtxs.set(f.frameId, ctx);
      const call = (params) =>
        cdp.send("Accessibility.getFullAXTree", params, sess)
          .then((res) => ({ ctx, res }))
          .catch(() => ({ ctx, res: null }));
      if (isOopifSession) {
        axJobs.push(call({}));
      } else if (f.isRoot || f.kind === "page") {
        // Root: prefer scoped, fall back to unscoped (same tree).
        axJobs.push(
          call({ frameId: f.frameId }).then((r) =>
            r.res ? r : call({}).then((r2) => (r2.res ? r2 : r)),
          ),
        );
      } else {
        // Child frame: scoped only — an unscoped call would return the
        // parent's tree and duplicate content.
        axJobs.push(call({ frameId: f.frameId }));
      }
    }
    const axResults = await Promise.all(axJobs);
    for (const { ctx, res } of axResults) {
      if (res?.nodes) {
        const { roots } = buildFrameNodes(res.nodes, ctx);
        ctx.roots = roots;
      } else {
        ctx.roots = [];
      }
    }

    // Viewport metrics.
    let viewport = null;
    const frameOffsets = new Map([[rootFrameId, { x: 0, y: 0 }]]);
    if (scope === "only_within_viewport") {
      try {
        const lm = await cdp.send("Page.getLayoutMetrics", {}, pageSession);
        const vv = lm?.cssVisualViewport ?? lm?.visualViewport ?? lm?.layoutViewport;
        if (vv) {
          viewport = {
            x: vv.pageX ?? 0, y: vv.pageY ?? 0,
            w: vv.clientWidth ?? vv.width ?? 0, h: vv.clientHeight ?? vv.height ?? 0,
          };
        }
      } catch { /* ignore */ }
    }

    await graftIframes(frameCtxs, cdp, frameOffsets);

    // Top-level forest = root frame's roots.
    const rootCtx = frameCtxs.get(rootFrameId) ?? [...frameCtxs.values()].find((c) => c.frame.isRoot);
    let forest = rootCtx?.roots ?? [];

    // Subtree scope: find node by backendNodeId across all frames.
    if (scope === "subtree") {
      const rootBid = opts.root;
      if (typeof rootBid !== "number") {
        throw snapError("subtree scope requires a numeric root backendNodeId", "EGO_INVALID_ARGUMENT");
      }
      const rootIdentity = decodeSnapshotBackendNodeId(rootBid);
      const backendNodeId = rootIdentity?.backendNodeId ?? rootBid;
      const matches = [];
      const rootContexts = rootIdentity
        ? [...frameCtxs.values()].filter((ctx) => snapshotFrameKey(ctx.frame.frameId) === rootIdentity.frameKey)
        : [...frameCtxs.values()];
      if (rootIdentity && rootContexts.length === 0) {
        throw snapError(`subtree root frame not found: ${rootBid}`, "EGO_SNAPSHOT_FAILED");
      }
      for (const ctx of rootContexts) {
        for (const r of ctx.roots ?? []) collectByBackend(r, backendNodeId, matches);
      }
      if (matches.length === 0) throw snapError(`subtree root not found: ${rootBid}`, "EGO_SNAPSHOT_FAILED");
      if (matches.length > 1) throw snapError(`subtree root is ambiguous across frames: ${rootBid}`, "EGO_SNAPSHOT_FAILED");
      const target = matches[0];
      const subRefs = assignRefs([target], includeStableLocator);
      const content = serializeRoots([target], interactiveOnly);
      return { content, refs: subRefs };
    }

    // full_page / viewport
    if (scope === "only_within_viewport" && viewport) {
      forest = filterViewport(forest, viewport, frameOffsets);
    }
    forest = compactNodes(forest);
    let emitForest = forest;
    if (interactiveOnly) {
      emitForest = filterInteractive(forest, true);
    }
    const refs = assignRefs(emitForest, includeStableLocator);
    const content = serializeRoots(emitForest, interactiveOnly);
    return { content, refs };
  } finally {
    // Release the synthetic page session so it does not linger in the
    // connection's session map (main-session event routing picks among
    // Page bindings for a tab).
    if (pageSession) {
      cdp.send("Target.detachFromTarget", { sessionId: pageSession }).catch(() => {});
    }
    cdp.failAll(snapError("snapshot aborted", "EGO_SNAPSHOT_FAILED"));
  }
}

// ---------------------------------------------------------------------------
// skill subcommand
// ---------------------------------------------------------------------------

function cmdSkill(args) {
  if (args.length) {
    process.stderr.write("usage: mirage-browser skill\n");
    process.exit(2);
  }
  const skillDir = path.join(HERE, "sdk", "ego-browser");
  let file = path.join(skillDir, "SKILL.windows.md");
  if (!fs.existsSync(file)) file = path.join(skillDir, "SKILL.md");
  if (!fs.existsSync(file)) fail("SDK skill file not found — run agent/vendor-sdk.mjs first");
  let text = fs.readFileSync(file, "utf8");

  text = text.replace(/\[ego-browser:skill\]/g, "[mirage-browser:skill]");
  text = text.replace(/ego-browser/g, "mirage-browser");
  text = text.replace(/Ego Lite/g, "Mirage");
  text = text.replace(/ego lite/g, "Mirage");
  text = text.replace(/ego-lite/g, "Mirage");

  const prefacePath = path.join(HERE, "skill", "preface.md");
  if (fs.existsSync(prefacePath)) {
    const preface = fs.readFileSync(prefacePath, "utf8").trimEnd();
    const idx = text.search(/\n##\s/);
    if (idx >= 0) {
      text = text.slice(0, idx).replace(/\s+$/, "") + "\n\n" + preface + "\n" + text.slice(idx);
    } else {
      text = text.trimEnd() + "\n\n" + preface + "\n";
    }
  }
  process.stdout.write(text.endsWith("\n") ? text : text + "\n");
}

// ---------------------------------------------------------------------------
// nodejs subcommand
// ---------------------------------------------------------------------------

async function readStdin() {
  const chunks = [];
  for await (const c of process.stdin) chunks.push(c);
  return Buffer.concat(chunks).toString("utf8");
}

async function cmdNodejs(args) {
  let sdkPath = path.join(HERE, "sdk", "index.js");
  let script = null;
  const rest = [];
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === "--sdk-path") {
      sdkPath = args[++i];
    } else if (a === "-e" || a === "--eval") {
      script = args[++i];
    } else if (a === "--agent") {
      i++; // consumed via MIRAGE_AGENT fallback below — value ignored here
    } else if (a === "--help" || a === "-h") {
      usage();
      return;
    } else {
      rest.push(a);
    }
  }
  if (rest.length) {
    process.stderr.write(`mirage-browser: unexpected arguments: ${rest.join(" ")}\n`);
    process.exit(2);
  }
  if (!sdkPath || !path.isAbsolute(sdkPath)) sdkPath = path.resolve(sdkPath);
  if (!fs.existsSync(sdkPath)) {
    fail(`SDK not found at ${sdkPath} — run agent/vendor-sdk.mjs first`);
  }
  if (script == null) {
    if (process.stdin.isTTY) {
      fail("no script given (pipe JavaScript on stdin or use -e)");
    }
    script = await readStdin();
  }

  const pipePath = resolvePipePath();
  if (!pipePath) {
    fail("Mirage is not running (no agent pipe found). Start Mirage first.");
  }
  // Fallback ledger instance id (overridden by the host's hello reply below):
  // the pipe name already encodes a hash of the data dir.
  if (!process.env.MIRAGE_EGO_INSTANCE_ID) {
    const m = /mirage-agent-([0-9a-f]+)/.exec(pipePath);
    if (m) process.env.MIRAGE_EGO_INSTANCE_ID = `mirage-${m[1]}`;
  }
  const pipe = new Pipe(pipePath);
  try {
    await pipe.connect();
  } catch (err) {
    fail(`Mirage is not running (${err.message}). Start Mirage first.`);
  }

  const agentName = detectAgentName();
  const currentTask = { value: null };

  // Route pushes: snapshot-internal CDP first, then the ego callback.
  const snapCdp = makeSnapCdp(pipe, currentTask);
  const ego = makeEgo(pipe, currentTask, snapCdp);
  pipe.onPush = (msg) => {
    if (snapCdp.onPush(msg)) return;
    if ("cdp" in msg && typeof ego.onCDPMessage === "function") {
      ego.onCDPMessage(msg.cdp);
    } else if ("cdpError" in msg && typeof ego.onSendCDPMessageError === "function") {
      ego.onSendCDPMessageError(String(msg.cdpError ?? ""), String(msg.code ?? "EGO_CDP_SEND_FAILED"));
    }
  };

  // hello -> agent identity + profile (agent name travels at top level).
  const helloId = pipe.nextId++;
  const helloResult = await new Promise((resolve) => {
    const timer = setTimeout(() => resolve({ error: "hello timeout", error_code: "EGO_BROWSER_UNAVAILABLE" }), 10000);
    pipe.pending.set(helloId, { resolve: (r) => { clearTimeout(timer); resolve(r); }, timer });
    pipe.send({ id: helloId, op: "hello", agent: agentName });
  });
  if (isErrorResult(helloResult)) {
    pipe.close();
    fail(`Mirage rejected the agent connection: ${helloResult.error}`);
  }
  // Host-issued instance id scopes the SDK's page ledger to this Mirage run.
  if (typeof helloResult.instanceId === "string" && helloResult.instanceId) {
    process.env.MIRAGE_EGO_INSTANCE_ID = helloResult.instanceId;
  }

  globalThis.ego = ego;
  let sdk;
  try {
    sdk = await import(pathToFileURL(sdkPath).href);
  } catch (err) {
    pipe.close();
    fail(`failed to load SDK at ${sdkPath}: ${err.message}`);
  }

  const { runMain, disposeEgoSdk } = sdk;
  if (typeof runMain !== "function") {
    pipe.close();
    fail("SDK bundle does not export runMain()");
  }

  let exitCode = 0;
  try {
    exitCode = await runMain({
      argv: [],
      stdinText: script,
      stdout: process.stdout,
      stderr: process.stderr,
    });
  } catch (err) {
    pipe.close();
    const msg = err?.message ?? String(err);
    process.stderr.write(`mirage-browser: ${msg}\n`);
    if (err?.stack) process.stderr.write(`${err.stack}\n`);
    process.exit(1);
  } finally {
    try {
      if (typeof disposeEgoSdk === "function") await disposeEgoSdk();
    } catch {
      /* ignore */
    }
    pipe.close();
  }
  process.exitCode = exitCode ?? 0;
}

// ---------------------------------------------------------------------------
// entry
// ---------------------------------------------------------------------------

const [,, sub, ...rest] = process.argv;

if (!sub || sub === "help" || sub === "--help" || sub === "-h") {
  usage(sub ? process.stdout : process.stderr);
  process.exit(sub ? 0 : 2);
}

if (sub === "skill") {
  cmdSkill(rest);
} else if (sub === "nodejs") {
  cmdNodejs(rest).catch((err) => fail(err?.message ?? String(err)));
} else {
  process.stderr.write(`mirage-browser: unknown subcommand "${sub}"\n`);
  usage(process.stderr);
  process.exit(2);
}
