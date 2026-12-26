// Bridge to the native host over WebView2 web messages (window.chrome.webview).
// In a normal browser (npm run dev) a small mock stands in so the chrome can be developed.

export type Life = "live" | "suspended" | "discarded";

export interface Tab {
  id: number;
  space: number;
  essential: boolean;
  pinned: boolean;
  pinnedUrl: string | null;
  url: string;
  title: string;
  favicon: string | null;
  themeColor: [number, number, number] | null;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  audible: boolean;
  muted: boolean;
  life: Life;
  lastActive: number;
  keepAwake?: boolean;
  essentialProfile?: string | null;
}

export interface AgentSpace {
  /** Agent display name from the connection hello. */
  agent: string;
  /** "agent" | "agentDelegatedToUser" */
  ownership: string;
  reason: string | null;
  /** setAgentTaskState progress text. */
  status: string;
}

export interface Space {
  id: number;
  name: string;
  hue: number;
  active: number | null;
  /** WebView2 profile for this space's tabs; absent/null = personal. */
  profile?: string | null;
  private?: boolean;
  /** Set while an agent owns this space as a task space. */
  agent?: AgentSpace | null;
}

export type AgentSkillState = "installed" | "outdated" | "missing" | "userOwned" | "appAbsent";

export interface AgentSetupStatus {
  cli: { ok: boolean; detail: string };
  onPath: { ok: boolean; detail: string };
  runtime: { ok: boolean; detail: string };
  skills: { app: string; dir: string; state: AgentSkillState }[];
}

export interface UserProfile {
  id: string;
  name: string;
}

export interface Closed {
  url: string;
  title: string;
  space: number;
}

export interface Split {
  left: number;
  right: number;
  ratio: number;
}

export interface SavedSplit {
  id: number;
  name: string;
  left: string;
  right: string;
  ratio: number;
}

export type ScreenshotAction = "both" | "copy" | "save";

export interface Settings {
  theme: "system" | "light" | "dark";
  material: "solid" | "mica" | "acrylic";
  navInPage: boolean;
  navStyle: "framed" | "adaptive";
  commandPalette: "drift" | "classic" | "afterglow";
  tint: number;
  uiFont: string;
  search: "google" | "bing" | "duckduckgo" | "brave";
  searchSuggestions: boolean;
  savePasswords: boolean;
  screenshotAction: ScreenshotAction;
  screenshotDir: string;
  agentsEnabled: boolean;
  downloadDir: string;
  downloadAsk: boolean;
  downloadOpenPanel: boolean;
  reduceMotion: boolean;
  externalLinkProfile: string;
}

export type DownloadState = "inProgress" | "paused" | "completed" | "canceled" | "failed" | "interrupted";

export interface DownloadEntry {
  id: number;
  url: string;
  name: string;
  path: string;
  mime: string;
  total: number;
  received: number;
  state: DownloadState;
  reason: string;
  started: number;
  estEnd: string;
  tab: number;
  space: number;
  profile?: string | null;
  deleted: boolean;
}

export type AgentActivityKind = "open" | "click" | "type" | "key" | "download" | "dialog" | "task";

export interface AgentActivityEntry {
  t: number;
  kind: AgentActivityKind;
  text: string;
  url?: string;
}

export interface SavedCredential {
  id: number;
  origin: string;
  host: string;
  username: string;
  updatedAt: number;
  lastUsed: number;
}

export interface PasswordVaultState {
  items: SavedCredential[];
  neverSave: string[];
}

export interface HistoryHit {
  url: string;
  title: string;
}

export interface HistoryVisit {
  url: string;
  title: string;
  time: number;
}

export interface Bookmark {
  id: number;
  title: string;
  url: string;
  createdAt: number;
  updatedAt: number;
  bookmarklet: boolean;
}

export interface AutofillState {
  open: boolean;
  tab?: number;
  x?: number;
  y?: number;
  inputTop?: number;
  width?: number;
  field?: string;
  items?: { id: number; username: string; host: string }[];
  suggest?: boolean;
}

export interface PwPromptState {
  open: boolean;
  update?: boolean;
  host?: string;
  origin?: string;
  username?: string;
  password?: string;
}

export interface Snapshot {
  spaces: Space[];
  currentSpace: number;
  windowId: number;
  focused: boolean;
  otherWindowSpaces: number[];
  tabs: Tab[];
  sidebarCollapsed: boolean;
  closed: Closed[];
  tabUndo?: { token: number; cleared: number } | null;
  homeTask?: Closed | null;
  settings: Settings;
  profiles?: UserProfile[];
  splits?: Split[];
}

export interface Extension {
  id: string;
  name: string;
  version?: string;
  icon: string | null;
  enabled: boolean;
  popup: boolean;
  panel: boolean;
  action: boolean;
  options: boolean;
  pendingUpdate?: { version: string; newPermissions: string[] } | null;
  updatedVersion?: string | null;
  lastError?: string | null;
}

export type ExtensionUpdateStatus = "idle" | "checking" | "upToDate" | "updated" | "error";
export interface ExtensionUpdateState {
  updateRunning: boolean;
  updateStatus: ExtensionUpdateStatus;
  updateCount: number;
  updateError: string | null;
  lastUpdateCheck: number | null;
}

export type AppUpdateStatus = "idle" | "notInstalled" | "unconfigured" | "checking" | "available" | "downloading" | "upToDate" | "ready" | "error";
export interface AppUpdateState {
  status: AppUpdateStatus;
  version: string;
  available?: string | null;
  availableSize?: number | null;
  staged: string | null;
  error: string | null;
  checkedAt: number | null;
  installed: boolean;
  configured: boolean;
  downloaded?: number | null;
  total?: number | null;
}

export interface ImportSource {
  id: string;
  browser: string;
  profileName: string;
}

export interface ImportPasswordResult {
  added: number;
  existing: number;
  skipped: number;
}

export interface ImportResult {
  history: number | null;
  passwords: ImportPasswordResult | null;
  bookmarks: number | null;
  errors: string[];
}

export type Action =
  | { type: "newTab"; url?: string | null }
  | { type: "navigate"; input: string }
  | { type: "activate"; id: number }
  | { type: "closeTab"; id?: number | null }
  | { type: "selectIndex"; index: number }
  | { type: "selectLast" }
  | { type: "nextTab" }
  | { type: "prevTab" }
  | { type: "back" }
  | { type: "forward" }
  | { type: "reload" }
  | { type: "stop" }
  | { type: "find" }
  | { type: "findNext" }
  | { type: "findPrev" }
  | { type: "print" }
  | { type: "toggleFullscreen" }
  | { type: "zoomIn" }
  | { type: "zoomOut" }
  | { type: "zoomReset" }
  | { type: "togglePin"; id?: number | null }
  | { type: "toggleEssential"; id?: number | null }
  | { type: "forceCloseTab"; id: number }
  | { type: "move"; id: number; before: number | null; pinned: boolean; essential?: boolean }
  | { type: "duplicate"; id: number }
  | { type: "resetPinned"; id: number }
  | { type: "moveToSpace"; id: number; space: number }
  | { type: "reopenClosed" }
  | { type: "clearToday" }
  | { type: "dropOnSpace"; id: number; space: number }
  | { type: "splitAtEdge"; id: number; active: number; left: boolean }
  | { type: "undoTabChange" | "dismissTabUndo"; token: number }
  | { type: "newSpace"; name?: string | null; profile?: string | null }
  | { type: "switchSpace"; id: number }
  | { type: "switchSpaceIndex"; index: number }
  | { type: "updateSpace"; id: number; name?: string | null; hue?: number | null }
  | { type: "deleteSpace"; id: number }
  | { type: "toggleSidebar" }
  | { type: "focusOmnibox" }
  | { type: "focusContent" }
  | { type: "commandBar" }
  | { type: "updateSettings"; patch: Partial<Settings> }
  | { type: "toggleMute"; id?: number | null }
  | { type: "copyUrl" }
  | { type: "openPdf" }
  | { type: "screenshot"; mode: "visible" | "full" | "region" }
  | { type: "agentTakeOver"; id: number }
  | { type: "agentHandOff"; id: number; reason: string }
  | { type: "agentCompleteSpace"; id: number }
  | { type: "agentCloseSpace"; id: number }
  | { type: "spacesOverview" }
  | { type: "downloadsPage" }
  | { type: "openInternal"; url: string }
  | { type: "toggleKeepAwake"; id?: number | null }
  | { type: "createProfile"; name: string; moveSpace?: number | null }
  | { type: "renameProfile"; id: string; name: string }
  | { type: "deleteProfile"; id: string }
  | { type: "setSpaceProfile"; space: number; profile: string | null }
  | { type: "splitView" }
  | { type: "splitWith"; id: number }
  | { type: "splitReplace"; replace: number; with: number }
  | { type: "unsplit"; id?: number | null }
  | { type: "swapSplit"; id?: number | null }
  | { type: "setSplitRatio"; ratio: number }
  | { type: "newWindow" }
  | { type: "newPrivateWindow" }
  | { type: "quit" }
  | { type: "detachTab"; id: number };

/** Messages from the host, keyed by `kind`. */
export interface HostMessages {
  closeWarning: { token: number; title: string; confirm: string; downloads: number; documents: number };
  state: { state: Snapshot };
  tab: { tab: Tab };
  "ui-action": { name: "command-bar" | "focus-omnibox" | "copy-url" | "screenshot-region" | "toggle-settings" | "spaces-overview" | "downloads-page" | "downloads-panel" | "find" | "find-next" | "find-prev" };
  findState: { tab: number; count: number; index: number };
  zoom: { tab: number; percent: number };
  sites: {
    zoom: { host: string; percent: number }[];
    permissions: { origin: string; kind: string; allow: boolean }[];
  };
  toast: { text: string };
  actionUnavailable: { tab: number; id: string };
  downloads: { list: DownloadEntry[]; dir: string };
  suggest: { reqId: number; history?: HistoryHit[]; inline?: string | null; search?: string[] };
  historyList: { reqId: number; items: HistoryVisit[]; more: boolean };
  fonts: { items: string[] };
  bookmarks: { items: Bookmark[]; profile?: string; splits?: SavedSplit[] };
  screenshot: { path?: string | null; copied?: boolean; thumb?: string; error?: string };
  screenshotInfo: { defaultDir: string };
  pdfSaved: { path?: string; name?: string; error?: string };
  window: { maximized: boolean; fullscreen: boolean };
  maxHover: { on: boolean };
  active: { on: boolean };
  covered: { on: boolean };
  peek: { on: boolean };
  link: { url: string };
  extensions: {
    list: Extension[];
    updateRunning?: boolean;
    updateStatus?: ExtensionUpdateStatus;
    updateCount?: number;
    updateError?: string | null;
    lastUpdateCheck?: number | null;
  };
  appUpdate: AppUpdateState;
  appUpdateNotice: { version: string; phase?: "available" | "ready" };
  importSources: { sources: ImportSource[] };
  importResult: ImportResult;
  install: { phase: "loading" | "confirm" | "installing" | "done" | "error" | "cancelled"; id?: string; name?: string; icon?: string | null; permissions?: string[]; update?: boolean; error?: string };
  popup: { rect: [number, number, number, number] | null };
  passwords: { vault: PasswordVaultState; profile?: string; profileName?: string };
  autofill: AutofillState;
  pwPrompt: PwPromptState;
  pwRevealed: { id: number; purpose: string; password: string };
  pwGenerated: { password: string };
  pwImported: { count: number };
  pwExported: { path: string };
  pageDialog: {
    id: number;
    tab: number;
    type: "alert" | "confirm" | "prompt" | "beforeunload";
    message: string;
    defaultText: string;
    origin: string;
  };
  authPrompt: { id: number; tab: number; host: string; realm: string };
  externalPrompt: { id: number; tab: number; scheme: string; uri: string; initiator: string };
  permissionPrompt: {
    id: number;
    tab: number;
    origin: string;
    permission: string;
    userInitiated: boolean;
  };
  pagePromptClosed: { id: number };
  agentPrompt: { id: number; agent: string; task: string };
  agentCursor: { space: number; tab: number | null; x: number; y: number; click?: boolean };
  thumbs: { thumbs: Record<string, string> };
  thumb: { space: number; tab: number; url: string };
  agents: {
    enabled: boolean;
    profiles: { id: string; name: string; createdBy: string; createdAt: number; spaces: number }[];
    spaces: { id: number; name: string; agent: string; status: string; ownership: string; activityCount: number }[];
    past: { id: number; name: string; profile: string; profileName: string; tabs: number; finishedAt: number; activityCount: number }[];
    setup: AgentSetupStatus | null;
  };
  agentActivity: { space: number; entries: AgentActivityEntry[] };
}

type Kind = keyof HostMessages;
type Handler<K extends Kind> = (msg: HostMessages[K]) => void;

const webview = (window as unknown as { chrome?: { webview?: { postMessage(m: unknown): void; addEventListener(t: "message", f: (e: { data: unknown }) => void): void } } }).chrome?.webview;
export const isNative = !!webview;

const handlers = new Map<string, Set<(m: never) => void>>();

export function on<K extends Kind>(kind: K, f: Handler<K>): () => void {
  let set = handlers.get(kind);
  if (!set) handlers.set(kind, (set = new Set()));
  set.add(f as (m: never) => void);
  return () => set!.delete(f as (m: never) => void);
}

function dispatch(msg: { kind: string }) {
  handlers.get(msg.kind)?.forEach((f) => (f as (m: unknown) => void)(msg));
}

webview?.addEventListener("message", (e) => dispatch(e.data as { kind: string }));

export function send(msg: { kind: string; [k: string]: unknown }) {
  if (webview) webview.postMessage(msg);
  else mock(msg);
}

export const act = (action: Action) => send({ kind: "action", action });
export const actTyped = (action: Action) => send({ kind: "action", action, typed: true });
export const windowOp = (op: "minimize" | "toggleMaximize" | "close") => send({ kind: "window", op });
export const extensionOp = (op: string, extra: Record<string, unknown> = {}) => send({ kind: "extension", op, ...extra });
export const appUpdateOp = (op: "check" | "download" | "restart") => send({ kind: "appUpdate", op });
export const importOp = (op: "detect" | "run", extra: Record<string, unknown> = {}) => send({ kind: "import", op, ...extra });
export const passwordOp = (op: string, extra: Record<string, unknown> = {}) => send({ kind: "password", op, ...extra });
export const screenshotOp = (op: "pickDir" | "openDir") => send({ kind: "screenshot", op });
export const agentSettingsOp = (op: string, extra: Record<string, unknown> = {}) => send({ kind: "agentSettings", op, ...extra });
export const sitesOp = (op: string, extra: Record<string, unknown> = {}) => send({ kind: "sites", op, ...extra });
export const downloadOp = (op: "pause" | "resume" | "cancel" | "retry" | "open" | "showInFolder" | "remove" | "clearCompleted" | "clearAll" | "pickDir" | "openDir" | "list", id?: number) =>
  send({ kind: "download", op, ...(id != null ? { id } : {}) });

let nextHistoryRequest = 0;
export const nextHistoryRequestId = () => ++nextHistoryRequest;
export const historyOp = (op: string, extra: Record<string, unknown> = {}) => send({ kind: "history", op, ...extra });
export const fontsOp = (op: string) => send({ kind: "fonts", op });
export const bookmarkOp = (op: string, extra: Record<string, unknown> = {}) => send({ kind: "bookmark", op, ...extra });

// ---------------------------------------------------------------- in-browser mock

const demo = new URLSearchParams(location.search).has("demo");
let nextId = 3;
const mk = (url: string, title: string, pinned = false, space = 1, essential = false): Tab => ({
  id: nextId++, space, essential, pinned, pinnedUrl: pinned || essential ? url : null, url, title, favicon: null, themeColor: null,
  loading: false, canGoBack: true, canGoForward: false, audible: false, muted: false, life: "live", lastActive: Date.now() - nextId * 1000,
});
const tabs = demo
  ? [mk("https://github.com/", "GitHub", false, 1, true), mk("https://mail.google.com/", "Inbox", false, 1, true), mk("https://calendar.google.com/", "Calendar", false, 1, true),
     mk("https://ankhbytalyawy.vercel.app/", "Stopwatch", true),
     mk("https://news.ycombinator.com/", "Hacker News"), mk("https://developer.mozilla.org/en-US/docs/Web", "Web technology for developers | MDN")]
  : [];
const mockState: Snapshot = {
  spaces: [{ id: 1, name: "Personal", hue: 262, active: tabs[4]?.id ?? null }, ...(demo ? [{ id: 2, name: "Work", hue: 200, active: null }] : [])],
  currentSpace: 1, windowId: 1, focused: true, otherWindowSpaces: [], tabs, sidebarCollapsed: false, closed: [],
  settings: { theme: "system", material: "mica", navInPage: false, navStyle: "framed", commandPalette: "drift", tint: 0.5, uiFont: "", search: "google", searchSuggestions: true, savePasswords: true, screenshotAction: "both", screenshotDir: "", agentsEnabled: true, downloadDir: "", downloadAsk: false, downloadOpenPanel: true, reduceMotion: false, externalLinkProfile: "current" },
};

function mock(msg: { kind: string; [k: string]: unknown }) {
  const emit = () => dispatch({ kind: "state", state: structuredClone(mockState) } as never);
  const space = () => mockState.spaces.find((s) => s.id === mockState.currentSpace)!;
  if (msg.kind === "ready") {
    emit();
    dispatch({ kind: "window", maximized: false, fullscreen: false } as never);
    dispatch({ kind: "extensions", list: demo ? [{ id: "ddkjiahejlhfcafbddmgiahcphecmpfh", name: "uBlock Origin Lite", icon: null, enabled: true, popup: true, options: true }] : [] } as never);
    dispatch({ kind: "agents", enabled: true, profiles: [], spaces: [], past: [], setup: null } as never);
    dispatch({
      kind: "bookmarks",
      profile: "",
      items: demo
        ? [
            { id: 1, title: "GitHub", url: "https://github.com/", createdAt: Date.now(), updatedAt: Date.now(), bookmarklet: false },
            { id: 2, title: "Dark mode toggle", url: "javascript:document.documentElement.dataset.theme=document.documentElement.dataset.theme==='dark'?'light':'dark'", createdAt: Date.now(), updatedAt: Date.now(), bookmarklet: true },
          ]
        : [],
    } as never);
    dispatch({
      kind: "appUpdate",
      status: "unconfigured",
      version: "",
      available: null,
      availableSize: null,
      staged: null,
      error: null,
      checkedAt: null,
      installed: false,
      configured: false,
      downloaded: null,
      total: null,
    } as never);
    return;
  }
  if (msg.kind === "fonts") {
    dispatch({
      kind: "fonts",
      items: ["Arial", "Bahnschrift", "Calibri", "Cascadia Mono", "Consolas", "Georgia", "Segoe UI", "Segoe UI Variable Text", "Tahoma", "Times New Roman", "Trebuchet MS", "Verdana"],
    } as never);
    return;
  }
  if (msg.kind === "agentSettings" && (msg.op === "recheck" || msg.op === "refresh")) {
    dispatch({
      kind: "agents",
      enabled: true,
      profiles: [],
      spaces: [],
      past: [],
      setup: {
        cli: { ok: false, detail: "Agent CLI not found" },
        onPath: { ok: false, detail: "Agent directory is not in the user PATH" },
        runtime: { ok: false, detail: "Bundled Node runtime not found" },
        skills: [
          { app: "Codex, Cursor, Gemini CLI, Copilot", dir: "~/.agents/skills/mirage-browser", state: "missing" },
          { app: "Claude Code", dir: "~/.claude/skills/mirage-browser", state: "appAbsent" },
        ],
      },
    } as never);
    return;
  }
  if (msg.kind !== "action") return;
  const a = msg.action as Action;
  switch (a.type) {
    case "newTab":
      if (!a.url) return dispatch({ kind: "ui-action", name: "command-bar" } as never);
      mockState.tabs.splice(mockState.tabs.findIndex((t) => !t.pinned) + 0, 0, mk(a.url, a.url, false, mockState.currentSpace));
      space().active = nextId - 1;
      break;
    case "commandBar": return dispatch({ kind: "ui-action", name: "command-bar" } as never);
    case "focusOmnibox": return dispatch({ kind: "ui-action", name: "focus-omnibox" } as never);
    case "find": return dispatch({ kind: "ui-action", name: "find" } as never);
    case "findNext": return dispatch({ kind: "ui-action", name: "find-next" } as never);
    case "findPrev": return dispatch({ kind: "ui-action", name: "find-prev" } as never);
    case "activate": space().active = a.id; break;
    case "openInternal": {
      const t = mockState.tabs.find((t) => t.id === space().active) ?? mockState.tabs[0];
      if (t) {
        t.url = a.url;
        t.title = a.url.startsWith("mirage://bookmarks") ? "Bookmarks" : a.url.startsWith("mirage://downloads") ? "Downloads" : a.url.startsWith("mirage://history") ? "History" : "Settings";
        t.pinned = false;
        t.essential = false;
        space().active = t.id;
      }
      break;
    }
    case "closeTab": mockState.tabs = mockState.tabs.filter((t) => t.id !== (a.id ?? space().active)); break;
    case "forceCloseTab": mockState.tabs = mockState.tabs.filter((t) => t.id !== a.id); break;
    case "togglePin": { const t = mockState.tabs.find((t) => t.id === (a.id ?? space().active)); if (t) { t.essential = false; t.pinned = !t.pinned; } break; }
    case "toggleEssential": { const t = mockState.tabs.find((t) => t.id === (a.id ?? space().active)); if (t) { t.essential = !t.essential; if (t.essential) t.pinned = false; } break; }
    case "move": {
      const i = mockState.tabs.findIndex((t) => t.id === a.id);
      const [t] = mockState.tabs.splice(i, 1);
      t.essential = !!a.essential;
      t.pinned = t.essential ? false : a.pinned;
      const j = a.before == null ? mockState.tabs.length : mockState.tabs.findIndex((x) => x.id === a.before);
      mockState.tabs.splice(j < 0 ? mockState.tabs.length : j, 0, t);
      break;
    }
    case "switchSpace": mockState.currentSpace = a.id; break;
    case "newSpace": mockState.spaces.push({ id: nextId++, name: a.name ?? "Space", hue: 152, active: null, profile: a.profile || null }); break;
    case "updateSpace": Object.assign(mockState.spaces.find((x) => x.id === a.id)!, a.name ? { name: a.name } : {}, a.hue != null ? { hue: a.hue } : {}); break;
    case "toggleSidebar": mockState.sidebarCollapsed = !mockState.sidebarCollapsed; break;
    case "updateSettings": Object.assign(mockState.settings, a.patch); break;
    default: return;
  }
  emit();
}
