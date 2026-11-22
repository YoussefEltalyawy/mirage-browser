import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Life = "live" | "suspended" | "discarded";

export interface Tab {
  id: number;
  url: string;
  title: string;
  favicon: string | null;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  audible: boolean;
  life: Life;
}

export interface Snapshot {
  tabs: Tab[];
  active: number | null;
  sidebarCollapsed: boolean;
  peek: boolean;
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
  | { type: "toggleSidebar" }
  | { type: "peek"; on: boolean }
  | { type: "focusOmnibox" }
  | { type: "focusContent" }
  | { type: "commandBar" };

export type UiAction = "new-tab" | "focus-omnibox";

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

/** In-browser stand-in so the chrome can be developed and screenshotted with `npm run dev`. */
function mockBackend(): Backend {
  const demo = new URLSearchParams(location.search).has("demo");
  let next = 1;
  const mk = (url: string, title: string): Tab => ({
    id: next++, url, title, favicon: null, loading: false, canGoBack: true,
    canGoForward: false, audible: false, life: "live",
  });
  const s: Snapshot = {
    tabs: demo
      ? [mk("https://github.com/tauri-apps/tauri", "tauri-apps/tauri: Build smaller, faster apps"),
         mk("https://news.ycombinator.com/", "Hacker News"),
         mk("https://developer.mozilla.org/en-US/docs/Web", "Web technology for developers | MDN")]
      : [],
    active: demo ? 1 : null,
    sidebarCollapsed: false,
    peek: false,
  };
  const subs = new Set<(s: Snapshot) => void>();
  const ui = new Set<(a: UiAction) => void>();
  const emit = () => subs.forEach((cb) => cb(structuredClone(s)));
  const idx = () => s.tabs.findIndex((t) => t.id === s.active);
  const self: Backend = {
    getState: async () => structuredClone(s),
    ready: () => {},
    onState: async (cb) => (subs.add(cb), () => subs.delete(cb)),
    onTab: async () => () => {},
    onUiAction: async (cb) => (ui.add(cb), () => ui.delete(cb)),
    act: async (a) => {
      switch (a.type) {
        case "newTab":
          if (!a.url) return ui.forEach((cb) => cb("new-tab"));
          s.tabs.splice(idx() + 1, 0, mk(a.url, a.url));
          s.active = next - 1;
          break;
        case "navigate": {
          const t = s.tabs[idx()];
          if (t) t.url = t.title = a.input;
          else return self.act({ type: "newTab", url: a.input });
          break;
        }
        case "activate": s.active = a.id; break;
        case "closeTab": {
          const i = s.tabs.findIndex((t) => t.id === (a.id ?? s.active));
          if (i < 0) return;
          s.tabs.splice(i, 1);
          s.active = (s.tabs[i] ?? s.tabs[i - 1])?.id ?? null;
          break;
        }
        case "toggleSidebar": s.sidebarCollapsed = !s.sidebarCollapsed; s.peek = false; break;
        case "peek": if (s.sidebarCollapsed) s.peek = a.on; break;
        case "focusOmnibox": return ui.forEach((cb) => cb("focus-omnibox"));
        case "commandBar": return ui.forEach((cb) => cb("new-tab"));
        default: return;
      }
      emit();
    },
  };
  return self;
}

export const backend: Backend = isTauri ? tauriBackend : mockBackend();
export const act = (action: Action) => backend.act(action);
