import { createStore, reconcile } from "solid-js/store";
import { backend, type Snapshot, type Space, type Tab } from "./ipc";

const [state, setState] = createStore<Snapshot>({
  spaces: [],
  currentSpace: 0,
  tabs: [],
  nextId: 0,
  sidebarCollapsed: false,
  peek: false,
  overlay: false,
  closed: [],
});

export { state };

export const currentSpace = (): Space | undefined => state.spaces.find((s) => s.id === state.currentSpace);

export const activeTab = (): Tab | undefined => {
  const id = currentSpace()?.active;
  return id == null ? undefined : state.tabs.find((t) => t.id === id);
};

export const pinnedTabs = () => state.tabs.filter((t) => t.space === state.currentSpace && t.pinned);
export const todayTabs = () => state.tabs.filter((t) => t.space === state.currentSpace && !t.pinned);

export async function initStore() {
  await Promise.all([
    backend.onState((s) => setState(reconcile(s, { key: "id" }))),
    backend.onTab((tab) => setState("tabs", (t) => t.id === tab.id, reconcile(tab))),
  ]);
  setState(reconcile(await backend.getState(), { key: "id" }));
}
