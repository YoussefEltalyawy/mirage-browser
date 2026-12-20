import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import { act, on, send } from "./ipc";
import { shortcut } from "./shortcuts";
import {
  activeSplit,
  activeTab,
  commandOpen,
  currentSpace,
  dark,
  fullscreen,
  hoverLink,
  isAdaptive,
  overviewOpen,
  peek,
  regionPicking,
  state,
  windowActive,
  isInternalTab,
  isSettingsTab,
  isDownloadsTab,
  isBookmarksTab,
  isHistoryTab,
} from "./store";
import SplitView, { splitHasWebview } from "./components/SplitView";
import { TearOffGhost } from "./components/TabList";
import { trackRegions } from "./regions";
import Sidebar from "./components/Sidebar";
import CloseWarning, { closeWarningOpen } from "./components/CloseWarning";
import { MenuHost } from "./components/Menu";
import CommandBar from "./components/CommandBar";
import InstallDialog, { installOpen } from "./components/InstallDialog";
import PageInk from "./components/PageInk";
import TopBar from "./components/TopBar";
import SettingsPage, { bindSettingsKeys } from "./components/Settings";
import { AutofillPopover, PasswordPrompt, usePasswordEvents } from "./components/Passwords";
import { RegionPicker, ToastHost, useBrowserActions } from "./components/Screenshot";
import { AgentGlow, AgentPrompts, AgentSurface, useAgentEvents, useAgentToasts } from "./components/AgentUi";
import SpacesOverview, { useOverviewKeys, useThumbEvents } from "./components/SpacesOverview";
import FindBar from "./components/FindBar";
import ZoomPill from "./components/ZoomPill";
import { Kbd } from "./components/ui";
import { IconMirage } from "./components/icons";
import { DownloadsPage, useDownloadEvents } from "./components/Downloads";
import HistoryPage from "./components/History";
import { BookmarksPage } from "./components/Bookmarks";
import PagePrompts, { pagePromptsOpen, usePagePromptEvents } from "./components/PagePrompts";

const cssFontFamily = (name: string) => `"${name.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;

export default function App() {
  const collapsed = () => state.sidebarCollapsed;
  const [popupRect, setPopupRect] = createSignal<[number, number, number, number] | null>(null);
  const [findOpen, setFindOpen] = createSignal(false);
  let findTarget = "";

  createEffect(() => {
    const tab = activeTab();
    const target = tab ? `${tab.id}:${tab.url}:${tab.loading}` : "";
    if (findTarget && target !== findTarget) setFindOpen(false);
    findTarget = target;
  });
  onCleanup(on("ui-action", (m) => {
    if (m.name === "find" && activeTab() && !isInternalTab()) setFindOpen(true);
  }));

  const onKey = (e: KeyboardEvent) => {
    if (closeWarningOpen()) return;
    // Fullscreen escape hatch: when the fullscreen tab is gone or we switched away,
    // the page can't exit fullscreen itself — ask the host to.
    if (fullscreen() && !regionPicking() && !commandOpen() && !installOpen() && !overviewOpen() && e.key === "Escape") {
      e.preventDefault();
      send({ kind: "window", op: "exitFullscreen" });
      return;
    }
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
  trackRegions(() => closeWarningOpen() || commandOpen() || installOpen() || regionPicking() || overviewOpen() || pagePromptsOpen());
  useBrowserActions();
  usePasswordEvents();
  useAgentEvents();
  usePagePromptEvents();
  useAgentToasts();
  useThumbEvents();
  useDownloadEvents();
  useOverviewKeys();
  bindSettingsKeys();

  createEffect(() => {
    document.documentElement.dataset.theme = dark() ? "dark" : "light";
    document.documentElement.dataset.material = state.settings.material || "mica";
    document.documentElement.classList.toggle("reduce-motion", !!state.settings.reduceMotion);
    const font = state.settings.uiFont.trim();
    if (font) {
      const family = `${cssFontFamily(font)}, "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif`;
      document.documentElement.style.setProperty("--font-ui", family);
      document.documentElement.style.setProperty("--font-display", family);
    } else {
      document.documentElement.style.removeProperty("--font-ui");
      document.documentElement.style.removeProperty("--font-display");
    }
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
      <main
        class="content"
        classList={{ live: (!!activeTab() && !isInternalTab()) || (activeSplit() != null && splitHasWebview()) }}
      >
        <Show when={activeSplit() && !fullscreen()}>
          <SplitView />
        </Show>
        <Show when={!activeSplit() && isSettingsTab()}>
          <SettingsPage />
        </Show>
        <Show when={!activeSplit() && isDownloadsTab()}>
          <DownloadsPage />
        </Show>
        <Show when={!activeSplit() && isBookmarksTab()}>
          <BookmarksPage />
        </Show>
        <Show when={!activeSplit() && isHistoryTab()}>
          <HistoryPage />
        </Show>
        <Show when={!activeTab()}>
          <div class="empty">
            <span class="empty-mark"><IconMirage /></span>
            <p class="empty-title">Mirage</p>
            <p class="empty-hint">
              <Kbd>Ctrl</Kbd> <Kbd>T</Kbd> to open a tab
            </p>
          </div>
        </Show>
        <AgentGlow />
        <AgentSurface />
        <Show when={findOpen() && activeTab() && !activeTab()!.loading && !isInternalTab()}>
          <FindBar tab={activeTab()!.id} onClose={() => setFindOpen(false)} />
        </Show>
        <ZoomPill />
        <PageInk />
      </main>
      <TopBar />
      <div class="sidebar-wrap" data-overlay={peeking() ? "" : undefined}>
        <Sidebar />
      </div>
      <Show when={collapsed() && !peek() && !fullscreen()}>
        <div class="drag-top" data-drag />
      </Show>
      <Show when={hoverLink() && activeTab() && !commandOpen() && !isInternalTab() && !fullscreen()}>
        <div class="link-pill">{hoverLink()}</div>
      </Show>
      <Show when={popupRect()}>
        {(r) => <div class="popup-shadow" style={{ left: `${r()[0]}px`, top: `${r()[1]}px`, width: `${r()[2]}px`, height: `${r()[3]}px` }} />}
      </Show>
      <AutofillPopover />
      <PasswordPrompt />
      <AgentPrompts />
      <PagePrompts />
      <SpacesOverview />
      <CommandBar />
      <InstallDialog />
      <RegionPicker />
      <ToastHost />
      <MenuHost />
      <TearOffGhost />
      <CloseWarning />
    </div>
  );
}
