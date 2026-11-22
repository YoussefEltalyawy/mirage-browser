import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Life = "live" | "suspended" | "discarded";

export interface Tab {
  id: number;
  space: number;
  pinned: boolean;
  pinnedUrl: string | null;
  url: string;
  title: string;
  favicon: string | null;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  audible: boolean;
  life: Life;
  lastActive: number;
}

export interface Space {
  id: number;
  name: string;
  hue: number;
  active: number | null;
}

export interface Closed {
  url: string;
  title: string;
  favicon: string | null;
  space: number;
}

export interface Snapshot {
  spaces: Space[];
  currentSpace: number;
  tabs: Tab[];
  nextId: number;
  sidebarCollapsed: boolean;
  peek: boolean;
  overlay: boolean;
  closed: Closed[];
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
  | { type: "togglePin"; id?: number | null }
  | { type: "move"; id: number; before: number | null; pinned: boolean }
  | { type: "duplicate"; id: number }
  | { type: "resetPinned"; id: number }
  | { type: "moveToSpace"; id: number; space: number }
  | { type: "reopenClosed" }
  | { type: "clearToday" }
  | { type: "newSpace"; name?: string | null }
  | { type: "switchSpace"; id: number }
  | { type: "switchSpaceIndex"; index: number }
  | { type: "updateSpace"; id: number; name?: string | null; hue?: number | null }
  | { type: "deleteSpace"; id: number }
  | { type: "toggleSidebar" }
  | { type: "peek"; on: boolean }
  | { type: "focusOmnibox" }
  | { type: "focusContent" }
  | { type: "commandBar" }
  | { type: "closeOverlay" };

export type UiAction = "command-bar" | "focus-omnibox";

export const isTauri = "__TAURI_INTERNALS__" in window;

interface Backend {
  getState(): Promise<Snapshot>;
  act(action: Action): Promise<void>;
  ready(): void;
  onState(cb: (s: Snapshot) => void): Promise<UnlistenFn>;
  onTab(cb: (t: Tab) => void): Promise<UnlistenFn>;
  onUiAction(cb: (a: UiAction) => void): Promise<UnlistenFn>;
}

const tauriBackend: Backend = {
  getState: () => invoke<Snapshot>("get_state"),
  act: (action) => invoke("action", { action }),
  ready: () => void invoke("ui_ready"),
  onState: (cb) => listen<Snapshot>("state", (e) => cb(e.payload)),
  onTab: (cb) => listen<Tab>("tab", (e) => cb(e.payload)),
  onUiAction: (cb) => listen<UiAction>("ui-action", (e) => cb(e.payload)),
};

/**
 * In-browser stand-in so the chrome can be developed and screenshotted with `npm run dev`
 * (`?demo` seeds sample tabs). Implements only what's needed to render; Rust is the real logic.
 */
function mockBackend(): Backend {
  const demo = new URLSearchParams(location.search).has("demo");
  let next = 3;
  const mk = (url: string, title: string, pinned = false, space = 1): Tab => ({
    id: next++, space, pinned, pinnedUrl: pinned ? url : null, url, title, favicon: null,
    loading: false, canGoBack: true, canGoForward: false, audible: false, life: "live", lastActive: 0,
  });
  const tabs = demo
    ? [mk("https://mail.google.com/", "Inbox", true), mk("https://calendar.google.com/", "Calendar", true),
       mk("https://github.com/tauri-apps/tauri", "tauri-apps/tauri: Build smaller, faster apps"),
       mk("https://news.ycombinator.com/", "Hacker News"),
       mk("https://developer.mozilla.org/en-US/docs/Web", "Web technology for developers | MDN")]
    : [];
  const s: Snapshot = {
    spaces: [{ id: 1, name: "Personal", hue: 262, active: tabs[2]?.id ?? null }, ...(demo ? [{ id: 2, name: "Work", hue: 200, active: null }] : [])],
    currentSpace: 1, tabs, nextId: next, sidebarCollapsed: false, peek: false, overlay: false, closed: [],
  };
  const subs = new Set<(s: Snapshot) => void>();
  const ui = new Set<(a: UiAction) => void>();
  const emit = () => subs.forEach((cb) => cb(structuredClone(s)));
  const space = () => s.spaces.find((x) => x.id === s.currentSpace)!;
  const self: Backend = {
    getState: async () => structuredClone(s),
    ready: () => {},
    onState: async (cb) => (subs.add(cb), () => subs.delete(cb)),
    onTab: async () => () => {},
    onUiAction: async (cb) => (ui.add(cb), () => ui.delete(cb)),
    act: async (a) => {
      switch (a.type) {
        case "newTab":
          if (!a.url) { s.overlay = true; emit(); return ui.forEach((cb) => cb("command-bar")); }
          s.overlay = false;
          s.tabs.unshift(mk(a.url, a.url, false, s.currentSpace));
          space().active = next - 1;
          break;
        case "activate": space().active = a.id; s.overlay = false; break;
        case "closeTab": s.tabs = s.tabs.filter((t) => t.id !== (a.id ?? space().active)); break;
        case "togglePin": { const t = s.tabs.find((t) => t.id === (a.id ?? space().active)); if (t) t.pinned = !t.pinned; break; }
        case "switchSpace": s.currentSpace = a.id; break;
        case "newSpace": s.spaces.push({ id: next++, name: a.name ?? "Space", hue: 152, active: null }); break;
        case "updateSpace": Object.assign(s.spaces.find((x) => x.id === a.id)!, a.name ? { name: a.name } : {}, a.hue != null ? { hue: a.hue } : {}); break;
        case "toggleSidebar": s.sidebarCollapsed = !s.sidebarCollapsed; s.peek = false; break;
        case "peek": if (s.sidebarCollapsed) s.peek = a.on; break;
        case "focusOmnibox": return ui.forEach((cb) => cb("focus-omnibox"));
        case "commandBar": s.overlay = true; emit(); return ui.forEach((cb) => cb("command-bar"));
        case "closeOverlay": s.overlay = false; break;
        default: return;
      }
      emit();
    },
  };
  return self;
}

export const backend: Backend = isTauri ? tauriBackend : mockBackend();
export const act = (action: Action) => backend.act(action);
