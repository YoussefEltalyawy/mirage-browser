import { onCleanup, onMount, Show } from "solid-js";
import { act } from "./ipc";
import { shortcut } from "./shortcuts";
import { activeTab, state } from "./store";
import Sidebar from "./components/Sidebar";

export default function App() {
  const hidden = () => state.sidebarCollapsed && !state.peek;

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      const a = shortcut(e);
      if (!a) return;
      e.preventDefault();
      act(a);
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  return (
    <div class="app" classList={{ collapsed: hidden() }}>
      <Show
        when={!hidden()}
        fallback={<div class="edge" onMouseEnter={() => act({ type: "peek", on: true })} />}
      >
        <div class="sidebar-wrap" onMouseLeave={() => state.peek && act({ type: "peek", on: false })}>
          <Sidebar />
        </div>
      </Show>
      <main class="content">
        <Show when={!activeTab()}>
          <div class="empty">
            <div class="empty-mark" />
            <p class="empty-title">Mirage</p>
            <p class="empty-hint">
              <kbd>Ctrl</kbd> <kbd>T</kbd> to open a tab
            </p>
          </div>
        </Show>
      </main>
    </div>
  );
}
