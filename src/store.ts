import { createStore, reconcile } from "solid-js/store";
import { backend, type Snapshot, type Tab } from "./ipc";

const [state, setState] = createStore<Snapshot>({
  tabs: [],
  active: null,
  sidebarCollapsed: false,
  peek: false,
});

export { state };

export const activeTab = (): Tab | undefined => state.tabs.find((t) => t.id === state.active);

export async function initStore() {
  await Promise.all([
    backend.onState((s) => setState(reconcile(s, { key: "id" }))),
    backend.onTab((tab) => setState("tabs", (t) => t.id === tab.id, reconcile(tab))),
  ]);
  setState(reconcile(await backend.getState(), { key: "id" }));
}
