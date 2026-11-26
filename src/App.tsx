import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import { act, on } from "./ipc";
import { shortcut } from "./shortcuts";
import {
  activeTab,
  commandOpen,
  currentSpace,
  dark,
  downloadsPageOpen,
  fullscreen,
  hoverLink,
  isAdaptive,
  overviewOpen,
  peek,
  regionPicking,
  settingsOpen,
  state,
  windowActive,
} from "./store";
import { trackRegions } from "./regions";
import Sidebar from "./components/Sidebar";
import { MenuHost } from "./components/Menu";
import CommandBar from "./components/CommandBar";
import InstallDialog, { installOpen } from "./components/InstallDialog";
import TopBar from "./components/TopBar";
import SettingsPage, { bindSettingsKeys } from "./components/Settings";
import { AutofillPopover, PasswordPrompt, usePasswordEvents } from "./components/Passwords";
import { RegionPicker, ToastHost, useBrowserActions } from "./components/Screenshot";
import { AgentGlow, AgentPrompts, AgentSurface, useAgentEvents, useAgentToasts } from "./components/AgentUi";
import SpacesOverview, { useOverviewKeys, useThumbEvents } from "./components/SpacesOverview";
import { DownloadsPage, useDownloadEvents } from "./components/Downloads";

export default function App() {
  const collapsed = () => state.sidebarCollapsed;
  const [popupRect, setPopupRect] = createSignal<[number, number, number, number] | null>(null);

  const onKey = (e: KeyboardEvent) => {
    const a = shortcut(e);
    if (!a) return;
    e.preventDefault();
    act(a);
  };
  window.addEventListener("keydown", onKey);
  onCleanup(() => window.removeEventListener("keydown", onKey));
  onCleanup(on("popup", (m) => setPopupRect(m.rect)));

  // Note: settingsOpen uses [data-overlay] on .settings-page rather than global modal,
  // so the sidebar and window drag bar stay naturally interactive beside Settings!
  trackRegions(() => commandOpen() || installOpen() || regionPicking() || overviewOpen() || downloadsPageOpen());
  useBrowserActions();
  usePasswordEvents();
  useAgentEvents();
  useAgentToasts();
  useThumbEvents();
  useDownloadEvents();
  useOverviewKeys();
  bindSettingsKeys();

  createEffect(() => {
    document.documentElement.dataset.theme = dark() ? "dark" : "light";
    document.documentElement.dataset.material = state.settings.material || "mica";
  });

  const peeking = () => collapsed() && peek();

  return (
    <div
      class="app"
      classList={{
        collapsed: collapsed(),
        peeking: peeking(),
        adaptive: isAdaptive(),
        acrylic: state.settings.material === "acrylic",
        inactive: !windowActive(),
        fullscreen: fullscreen(),
      }}
      style={{ "--hue": currentSpace()?.hue ?? 262, "--tint-k": state.settings.tint }}
    >
      <main class="content" classList={{ live: !!activeTab() && !settingsOpen() }}>
        <Show
          when={settingsOpen()}
          fallback={
            <Show when={!activeTab()}>
              <div class="empty">
                <img class="empty-mark" src="/mirage-icon.png" alt="" draggable={false} />
                <p class="empty-title">Mirage</p>
                <p class="empty-hint">
                  <kbd>Ctrl</kbd> <kbd>T</kbd> to open a tab
                </p>
              </div>
            </Show>
          }
        >
          <SettingsPage />
        </Show>
        <DownloadsPage />
        <AgentGlow />
        <AgentSurface />
      </main>
      <TopBar />
      <div class="sidebar-wrap" data-overlay={peeking() ? "" : undefined}>
        <Sidebar />
      </div>
      <Show when={collapsed() && !peek()}>
        <div class="drag-top" data-drag />
      </Show>
      <Show when={hoverLink() && activeTab() && !commandOpen() && !settingsOpen()}>
        <div class="link-pill">{hoverLink()}</div>
      </Show>
      <Show when={popupRect()}>
        {(r) => <div class="popup-shadow" style={{ left: `${r()[0]}px`, top: `${r()[1]}px`, width: `${r()[2]}px`, height: `${r()[3]}px` }} />}
      </Show>
      <AutofillPopover />
      <PasswordPrompt />
      <AgentPrompts />
      <SpacesOverview />
      <CommandBar />
      <InstallDialog />
      <RegionPicker />
      <ToastHost />
      <MenuHost />
    </div>
  );
}
