import { createMemo, createSignal } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import {
  on,
  send,
  type AutofillState,
  type Extension,
  type PasswordVaultState,
  type PwPromptState,
  type SavedCredential,
  type Snapshot,
  type Space,
  type Tab,
} from "./ipc";

export type SettingsSection = "appearance" | "layout" | "screenshots" | "downloads" | "passwords" | "agents" | "search" | "extensions" | "shortcuts";

const [state, setState] = createStore<Snapshot>({
  spaces: [],
  currentSpace: 0,
  tabs: [],
  sidebarCollapsed: false,
  closed: [],
  settings: { theme: "system", material: "mica", navInPage: false, navStyle: "framed", tint: 0.5, search: "google", savePasswords: true, screenshotAction: "both", screenshotDir: "", agentsEnabled: true, downloadDir: "", downloadAsk: false, downloadOpenPanel: true },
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
export const [vault, setVault] = createSignal<PasswordVaultState>({ items: [], neverSave: [] });
export const [autofill, setAutofill] = createSignal<AutofillState | null>(null);
export const [pwPrompt, setPwPrompt] = createSignal<PwPromptState | null>(null);
export interface AgentsInfo {
  enabled: boolean;
  profiles: { id: string; name: string; createdBy: string; createdAt: number; spaces: number }[];
  spaces: { id: number; name: string; agent: string; status: string; ownership: string }[];
  cliInstalled: boolean;
  skillInstalled: boolean;
}

export const [agentsInfo, setAgentsInfo] = createSignal<AgentsInfo | null>(null);
export const [defaultScreenshotDir, setDefaultScreenshotDir] = createSignal("Pictures\\Mirage");

export const currentSpace = (): Space | undefined => state.spaces.find((s) => s.id === state.currentSpace);

/** UI-only: settings panel / screenshot region picker. */
export const [settingsOpen, setSettingsOpen] = createSignal(false);
export const [settingsSection, setSettingsSection] = createSignal<SettingsSection>("appearance");
export const openSettings = (sec: SettingsSection = "appearance") => {
  setSettingsSection(sec);
  setSettingsOpen(true);
};
/** UI-only: the spaces overview overlay (Ctrl+Shift+O). */
export const [overviewOpen, setOverviewOpen] = createSignal(false);

// ---------- Downloads ----------
export const [downloads, setDownloads] = createSignal<import("./ipc").DownloadEntry[]>([]);
export const [downloadsDir, setDownloadsDir] = createSignal("");
export const [downloadsPanelOpen, setDownloadsPanelOpen] = createSignal(false);
export const [downloadsPageOpen, setDownloadsPageOpen] = createSignal(false);
/** A download finished while the panel was closed (dot badge until opened). */
export const [downloadsUnseen, setDownloadsUnseen] = createSignal(false);
export const openDownloadsPage = () => {
  setDownloadsPageOpen(true);
  setDownloadsPanelOpen(false);
  setDownloadsUnseen(false);
};
export const toggleDownloadsPage = () => {
  if (downloadsPageOpen()) setDownloadsPageOpen(false);
  else openDownloadsPage();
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
export const essentialTabs = () => state.tabs.filter((t) => t.essential);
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
  on("active", (m) => setWindowActive(m.on));
  on("peek", (m) => setPeek(m.on));
  on("link", (m) => setHoverLink(m.url));
  on("extensions", (m) => setExtensions(m.list));
  on("passwords", (m) => setVault(m.vault));
  on("autofill", (m) => setAutofill(m.open ? m : null));
  on("pwPrompt", (m) => setPwPrompt(m.open ? m : null));
  on("screenshotInfo", (m) => setDefaultScreenshotDir(m.defaultDir));
  on("agents", (m) => setAgentsInfo(m));
  on("downloads", (m) => {
    setDownloads(m.list);
    setDownloadsDir(m.dir);
  });
}
