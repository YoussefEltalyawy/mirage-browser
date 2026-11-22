import { onCleanup, Show } from "solid-js";
import { act } from "./ipc";
import { shortcut } from "./shortcuts";
import { activeTab, currentSpace, state } from "./store";
import Sidebar from "./components/Sidebar";
import { MenuHost } from "./components/Menu";
import CommandBar from "./components/CommandBar";

/** Hover dwell before the collapsed sidebar peeks, so window-edge resizing doesn't trigger it. */
const PEEK_DWELL_MS = 220;

export default function App() {
  const hidden = () => state.sidebarCollapsed && !state.peek;
  let dwell: number | undefined;

  const onKey = (e: KeyboardEvent) => {
    const a = shortcut(e);
    if (!a) return;
    e.preventDefault();
    act(a);
  };
  window.addEventListener("keydown", onKey);
  onCleanup(() => {
    window.removeEventListener("keydown", onKey);
    clearTimeout(dwell);
  });

  const unpeek = (e: MouseEvent) => {
    if (!state.peek) return;
    // Keep the sidebar while the user is typing in it.
    if ((e.currentTarget as HTMLElement).contains(document.activeElement)) return;
    act({ type: "peek", on: false });
  };

  return (
    <div class="app" classList={{ collapsed: hidden() }} style={{ "--hue": currentSpace()?.hue ?? 262 }}>
      <div class="sidebar-wrap" onMouseLeave={unpeek}>
        <Sidebar />
      </div>
      <Show when={hidden()}>
        <div class="drag-top" data-tauri-drag-region />
        <div
          class="edge"
          onMouseEnter={() => (dwell = window.setTimeout(() => act({ type: "peek", on: true }), PEEK_DWELL_MS))}
          onMouseLeave={() => clearTimeout(dwell)}
        />
      </Show>
      <main class="content" classList={{ live: !!activeTab() }}>
        <Show when={!activeTab() && !state.overlay}>
          <div class="empty">
            <div class="empty-mark" />
            <p class="empty-title">Mirage</p>
            <p class="empty-hint">
              <kbd>Ctrl</kbd> <kbd>T</kbd> to open a tab
            </p>
          </div>
        </Show>
        <CommandBar />
      </main>
      <MenuHost />
    </div>
  );
}
