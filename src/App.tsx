import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import { act, on } from "./ipc";
import { shortcut } from "./shortcuts";
import { activeTab, commandOpen, currentSpace, dark, fullscreen, hoverLink, isAdaptive, peek, regionPicking, setPeek, settingsOpen, state, windowActive } from "./store";
import { trackRegions } from "./regions";
import Sidebar from "./components/Sidebar";
import { MenuHost, menuOpen } from "./components/Menu";
import CommandBar from "./components/CommandBar";
import InstallDialog, { installOpen } from "./components/InstallDialog";
import TopBar from "./components/TopBar";
import SettingsPanel from "./components/Settings";
import { RegionPicker, ToastHost, useBrowserActions } from "./components/Screenshot";

/** Hover dwell before the collapsed sidebar peeks, so window-edge resizing doesn't trigger it. */
const PEEK_DWELL_MS = 160;

export default function App() {
  const collapsed = () => state.sidebarCollapsed;
  const [popupRect, setPopupRect] = createSignal<[number, number, number, number] | null>(null);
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
  onCleanup(on("popup", (m) => setPopupRect(m.rect)));

  trackRegions(() => commandOpen() || installOpen() || settingsOpen() || regionPicking());
  useBrowserActions();
  createEffect(() => {
    document.documentElement.dataset.theme = dark() ? "dark" : "light";
  });

  const unpeek = () => {
    clearTimeout(dwell);
    if (!peek() || menuOpen()) return;
    if (document.querySelector(".sidebar-wrap")?.contains(document.activeElement)) return;
    setPeek(false);
  };

  // Leaving collapsed mode ends any peek.
  const peeking = () => collapsed() && peek();

  return (
    <div
      class="app"
      classList={{ collapsed: collapsed(), peeking: peeking(), adaptive: isAdaptive(), inactive: !windowActive(), fullscreen: fullscreen() }}
      style={{ "--hue": currentSpace()?.hue ?? 262, "--tint-k": state.settings.tint }}
    >
      <main class="content" classList={{ live: !!activeTab() }}>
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
      <TopBar />
      <div
        class="sidebar-wrap"
        data-overlay={peeking() ? "" : undefined}
        onMouseLeave={unpeek}
      >
        <Sidebar />
      </div>
      <Show when={collapsed() && !peek()}>
        <div class="drag-top" data-drag />
        <div
          class="edge"
          data-overlay
          onMouseEnter={() => (dwell = window.setTimeout(() => setPeek(true), PEEK_DWELL_MS))}
          onMouseLeave={() => clearTimeout(dwell)}
        />
      </Show>
      <Show when={hoverLink() && activeTab() && !commandOpen()}>
        <div class="link-pill">{hoverLink()}</div>
      </Show>
      <Show when={popupRect()}>
        {(r) => <div class="popup-shadow" style={{ left: `${r()[0]}px`, top: `${r()[1]}px`, width: `${r()[2]}px`, height: `${r()[3]}px` }} />}
      </Show>
      <CommandBar />
      <InstallDialog />
      <SettingsPanel />
      <RegionPicker />
      <ToastHost />
      <MenuHost />
    </div>
  );
}
