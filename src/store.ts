import { showToast } from "./toast";
import { createMemo, createSignal } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import {
  act,
  type AgentActivityEntry,
  type AgentSetupStatus,
  on,
  send,
  type AutofillState,
  type AppUpdateState,
  type Bookmark,
  type DownloadEntry,
  type Extension,
  type ExtensionUpdateState,
  type ImportResult,
  type ImportSource,
  type PasswordVaultState,
  type PwPromptState,
  type SavedCredential,
  type Snapshot,
  type Space,
  type Tab,
} from "./ipc";

export type SettingsSection = "general" | "profiles" | "appearance" | "layout" | "screenshots" | "downloads" | "passwords" | "sites" | "agents" | "extensions" | "shortcuts";

const [state, setState] = createStore<Snapshot>({
  spaces: [],
  currentSpace: 0,
  windowId: 0,
  focused: true,
  otherWindowSpaces: [],
  tabs: [],
  sidebarCollapsed: false,
  closed: [],
  settings: { theme: "system", material: "mica", navInPage: false, navStyle: "framed", commandPalette: "drift", tint: 0.5, uiFont: "", search: "google", searchSuggestions: true, savePasswords: true, screenshotAction: "both", screenshotDir: "", agentsEnabled: true, downloadDir: "", downloadAsk: false, downloadOpenPanel: true, reduceMotion: false, externalLinkProfile: "current" },
});

export { state };

/** UI-only: the collapsed sidebar is temporarily shown over the page (driven by native host hover). */
export const [peek, setPeek] = createSignal(false);
export const requestPeek = (on: boolean) => {
  setPeek(on);
  send({ kind: "setPeek", on });
};
/** UI-only: the command bar covers the page. */
export const [commandOpen, setCommandOpen] = createSignal(false);
export const [maximized, setMaximized] = createSignal(false);
export const [fullscreen, setFullscreen] = createSignal(false);
export const [maxHover, setMaxHover] = createSignal(false);
export const [windowActive, setWindowActive] = createSignal(true);
export const [hoverLink, setHoverLink] = createSignal("");
export const [extensions, setExtensions] = createSignal<Extension[]>([]);
export const [extensionUpdate, setExtensionUpdate] = createSignal<ExtensionUpdateState>({
  updateRunning: false,
  updateStatus: "idle",
  updateCount: 0,
  updateError: null,
  lastUpdateCheck: null,
});
export const [appUpdate, setAppUpdate] = createSignal<AppUpdateState>({
  status: "idle",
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
});
const [bookmarkList, setBookmarkList] = createSignal<{ profile?: string; items: Bookmark[] }>({ items: [] });
export const bookmarks = () => bookmarkList().items;
export const bookmarkProfile = () => bookmarkList().profile;
export const [bookmarksPanelOpen, setBookmarksPanelOpen] = createSignal(false);
let appUpdateNoticeKey = "";
export const [vault, setVault] = createSignal<PasswordVaultState>({ items: [], neverSave: [] });
export const [vaultProfileName, setVaultProfileName] = createSignal<string>("Personal");
export const [autofill, setAutofill] = createSignal<AutofillState | null>(null);
export const [pwPrompt, setPwPrompt] = createSignal<PwPromptState | null>(null);
export interface AgentsInfo {
  enabled: boolean;
  profiles: { id: string; name: string; createdBy: string; createdAt: number; spaces: number }[];
  spaces: { id: number; name: string; agent: string; status: string; ownership: string; activityCount: number }[];
  past: { id: number; name: string; profile: string; profileName: string; tabs: number; finishedAt: number; activityCount: number }[];
  setup: AgentSetupStatus | null;
}

export const [agentsInfo, setAgentsInfo] = createSignal<AgentsInfo | null>(null);
export const [agentActivity, setAgentActivity] = createStore<Record<number, AgentActivityEntry[]>>({});
export const [defaultScreenshotDir, setDefaultScreenshotDir] = createSignal("Pictures\\Mirage");
export const [importSources, setImportSources] = createSignal<ImportSource[]>([]);
export const [importSourcesReady, setImportSourcesReady] = createSignal(false);
export const [importRunning, setImportRunning] = createSignal(false);
export const [importResult, setImportResult] = createSignal<ImportResult | null>(null);
export const [siteSettings, setSiteSettings] = createSignal<{
  zoom: { host: string; percent: number }[];
  permissions: { origin: string; kind: string; allow: boolean }[];
}>({ zoom: [], permissions: [] });
export const [localFonts, setLocalFonts] = createSignal<string[]>([]);

export const currentSpace = (): Space | undefined => state.spaces.find((s) => s.id === state.currentSpace);
export const isAgentSpace = (space = currentSpace()) => !!(space?.agent || space?.profile?.startsWith("agent-"));
export const historyAvailable = () => {
  const space = currentSpace();
  return !!space && !space.private && !isAgentSpace(space);
};
export const historyScope = createMemo(() => {
  const space = currentSpace();
  return JSON.stringify([space?.id, space?.profile, !!space?.private, isAgentSpace(space)]);
});

/** Settings, Downloads, Bookmarks, and History are real internal tabs (mirage://...) — derived, not overlays. */
export const isSettingsTab = () => (activeTab()?.url ?? "").startsWith("mirage://settings");
export const isDownloadsTab = () => (activeTab()?.url ?? "").startsWith("mirage://downloads");
export const isBookmarksTab = () => (activeTab()?.url ?? "").startsWith("mirage://bookmarks");
export const isHistoryTab = () => (activeTab()?.url ?? "").startsWith("mirage://history");
export const isInternalTab = () => (activeTab()?.url ?? "").startsWith("mirage://");
const SECTIONS: SettingsSection[] = ["general", "profiles", "appearance", "layout", "screenshots", "downloads", "passwords", "sites", "agents", "extensions", "shortcuts"];
export const settingsSection = (): SettingsSection => {
  const m = (activeTab()?.url ?? "").match(/^mirage:\/\/settings\/([a-z]+)/);
  if (m && m[1] === "search") return "general";
  return m && (SECTIONS as string[]).includes(m[1]) ? (m[1] as SettingsSection) : "appearance";
};
export const setSettingsSection = (sec: SettingsSection) => {
  act({ type: "openInternal", url: sec === "appearance" ? "mirage://settings" : "mirage://settings/" + sec });
};
export const settingsOpen = isSettingsTab;
export const setSettingsOpen = (on: boolean) => {
  if (on) openSettings(settingsSection());
  else if (isSettingsTab()) {
    const id = activeTab()?.id;
    if (id != null) act({ type: "closeTab", id });
  }
};
export const openSettings = (sec: SettingsSection = "appearance") => {
  act({ type: "openInternal", url: sec === "appearance" ? "mirage://settings" : "mirage://settings/" + sec });
};
/** UI-only: the spaces overview overlay (Ctrl+Shift+O). */
export const [overviewOpen, setOverviewOpen] = createSignal(false);

// ---------- Downloads ----------
const [dlStore, setDlStore] = createStore<{ list: DownloadEntry[] }>({ list: [] });
export const downloads = () => dlStore.list;
export const [downloadsDir, setDownloadsDir] = createSignal("");
export const [downloadsPanelOpen, setDownloadsPanelOpen] = createSignal(false);
/** A download finished while the panel was closed (dot badge until opened). */
export const [downloadsUnseen, setDownloadsUnseen] = createSignal(false);
export const downloadsPageOpen = isDownloadsTab;
export const setDownloadsPageOpen = (on: boolean) => {
  if (on) openDownloadsPage();
  else if (isDownloadsTab()) {
    const id = activeTab()?.id;
    if (id != null) act({ type: "closeTab", id });
  }
};
export const openDownloadsPage = () => {
  act({ type: "openInternal", url: "mirage://downloads" });
  setDownloadsPanelOpen(false);
  setDownloadsUnseen(false);
};
export const toggleDownloadsPage = () => {
  if (isDownloadsTab()) {
    const id = activeTab()?.id;
    if (id != null) act({ type: "closeTab", id });
  } else openDownloadsPage();
};
export const openBookmarksPage = () => {
  act({ type: "openInternal", url: "mirage://bookmarks" });
  setBookmarksPanelOpen(false);
};
export const [regionPicking, setRegionPicking] = createSignal(false);

const systemDark = matchMedia("(prefers-color-scheme: dark)");
const [systemIsDark, setSystemIsDark] = createSignal(systemDark.matches);
systemDark.addEventListener("change", (e) => setSystemIsDark(e.matches));
/** The effective theme, resolving "system". */
export const dark = () => (state.settings.theme === "system" ? systemIsDark() : state.settings.theme === "dark");

export const activeTab = (): Tab | undefined => {
  const id = currentSpace()?.active;
  return id == null ? undefined : state.tabs.find((t) => t.id === id);
};

/** Saved credentials matching the active tab's URL (https creds never match http). */
export const siteLogins = createMemo<SavedCredential[]>(() => {
  const raw = activeTab()?.url;
  if (!raw) return [];
  try {
    const page = new URL(raw);
    if (page.protocol !== "https:" && page.protocol !== "http:") return [];
    const pageHost = page.hostname.toLowerCase().replace(/^www\./, "");
    return vault().items.filter((c) => {
      try {
        const saved = new URL(c.origin);
        if (saved.protocol === "https:" && page.protocol !== "https:") return false;
        if (saved.port !== page.port) return false;
        return c.host === pageHost;
      } catch {
        return false;
      }
    });
  } catch {
    return [];
  }
});

export const isAdaptive = () => state.settings.navInPage && state.settings.navStyle === "adaptive";

// ---------- Split view ----------
export const tabById = (id: number): Tab | undefined => state.tabs.find((t) => t.id === id);
export const splitOf = (id: number): import("./ipc").Split | undefined =>
  (state.splits ?? []).find((s) => s.left === id || s.right === id);
/** The split on screen, if the active tab is one of its panes. */
export const activeSplit = (): import("./ipc").Split | undefined => {
  const a = activeTab();
  return a ? splitOf(a.id) : undefined;
};
export const isSplitPickerTab = (t?: Tab): boolean => t?.url === "mirage://split";
export const currentProfileKey = () => state.spaces.find((s) => s.id === state.currentSpace)?.profile ?? null;
export const essentialTabs = () => {
  const cur = currentProfileKey();
  return state.tabs.filter((t) => t.essential && (t.essentialProfile ?? null) === cur);
};
export const pinnedTabs = () => state.tabs.filter((t) => !t.essential && t.space === state.currentSpace && t.pinned);
export const todayTabs = () => state.tabs.filter((t) => !t.essential && t.space === state.currentSpace && !t.pinned);

type Hook = { before: () => void; after: () => void };
const hooks = new Set<Hook>();
/** Lets views measure the DOM before a state update and animate after it (FLIP). */
export const stateHooks = {
  add(h: Hook) {
    hooks.add(h);
    return () => hooks.delete(h);
  },
};

export function initStore() {
  on("state", (m) => {
    hooks.forEach((h) => h.before());
    setState(reconcile(m.state, { key: "id" }));
    hooks.forEach((h) => h.after());
  });
  on("tab", (m) => setState("tabs", (t) => t.id === m.tab.id, reconcile(m.tab)));
  on("window", (m) => {
    setMaximized(m.maximized);
    setFullscreen(m.fullscreen);
  });
  on("maxHover", (m) => setMaxHover(m.on));
  on("active", (m) => {
    setWindowActive(m.on);
    document.documentElement.classList.toggle("inactive", !m.on);
  });
  on("covered", (m) => document.documentElement.classList.toggle("covered", m.on));
  on("peek", (m) => setPeek(m.on));
  on("link", (m) => setHoverLink(m.url));
  on("extensions", (m) => {
    setExtensions(m.list);
    setExtensionUpdate({
      updateRunning: m.updateRunning ?? false,
      updateStatus: m.updateStatus ?? "idle",
      updateCount: m.updateCount ?? 0,
      updateError: m.updateError ?? null,
      lastUpdateCheck: m.lastUpdateCheck ?? null,
    });
  });
  on("appUpdate", (m) => setAppUpdate(m));
  on("bookmarks", (m) => setBookmarkList(m));
  on("sites", (m) => setSiteSettings({ zoom: m.zoom, permissions: m.permissions }));
  on("fonts", (m) => setLocalFonts(m.items));
  on("toast", (m) => {
    if (m.text) showToast(m.text);
  });
  on("appUpdateNotice", (m) => {
    const phase = m.phase ?? "ready";
    const key = `${phase}:${m.version}`;
    if (!m.version || appUpdateNoticeKey === key) return;
    appUpdateNoticeKey = key;
    if (phase === "available") {
      showToast(`Mirage ${m.version} is available — open Settings to update`, 6000);
    } else {
      showToast(`Mirage ${m.version} is ready — Restart to update`, 6000);
    }
  });
  on("passwords", (m) => {
    setVault(m.vault);
    if (m.profileName) setVaultProfileName(m.profileName);
  });
  on("importSources", (m) => {
    setImportSources(m.sources);
    setImportSourcesReady(true);
  });
  on("importResult", (m) => {
    setImportRunning(false);
    setImportResult(m);
  });
  on("autofill", (m) => setAutofill(m.open ? m : null));
  on("pwPrompt", (m) => setPwPrompt(m.open ? m : null));
  on("screenshotInfo", (m) => setDefaultScreenshotDir(m.defaultDir));
  on("agents", (m) => setAgentsInfo(m));
  on("agentActivity", (m) => setAgentActivity(m.space, m.entries));
  on("downloads", (m) => {
    setDlStore("list", reconcile(m.list, { key: "id" }));
    setDownloadsDir(m.dir);
  });
}

/** Moves a Space into a profile and tells the user its tabs reload there. */
export function moveSpaceToProfile(spaceId: number, profile: string | null) {
  const s = state.spaces.find((x) => x.id === spaceId);
  if (!s) return;
  const name = profile ? (state.profiles ?? []).find((p) => p.id === profile)?.name ?? "profile" : "Personal";
  act({ type: "setSpaceProfile", space: spaceId, profile });
  showToast(`Moved “${s.name}” to ${name} — its tabs reloaded in that profile`, 3400);
}
