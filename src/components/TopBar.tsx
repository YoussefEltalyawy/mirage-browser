import { createMemo, Show, type JSX } from "solid-js";
import { act, type ScreenshotAction } from "../ipc";
import { activeTab, dark, downloads, downloadsUnseen, isAdaptive, openSettings, overviewOpen, setDownloadsPanelOpen, setDownloadsUnseen, setOverviewOpen, settingsOpen, state } from "../store";
import { aggregateProgress, DownloadsPanel } from "./Downloads";
import { IconCamera, IconDownload, IconGrid, IconSidebar } from "./icons";
import { openMenuAt } from "./Menu";
import ExtensionsButton from "./Extensions";
import NavButtons from "./NavButtons";
import Omnibox from "./Omnibox";
import WindowControls from "./WindowControls";

export function screenshotMenu(e: MouseEvent) {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  const cur = state.settings.screenshotAction || "both";
  const opt = (id: ScreenshotAction, label: string) => ({
    label: `${cur === id ? "✓ " : "    "}${label}`,
    onSelect: () => act({ type: "updateSettings", patch: { screenshotAction: id } }),
  });
  openMenuAt(r.right - 220, r.bottom + 6, [
    { heading: "Capture" },
    { label: "Select area", hint: "Ctrl+Shift+S", onSelect: () => act({ type: "screenshot", mode: "region" }) },
    { label: "Visible page", onSelect: () => act({ type: "screenshot", mode: "visible" }) },
    { label: "Full page", onSelect: () => act({ type: "screenshot", mode: "full" }) },
    { separator: true },
    { heading: "Default behavior" },
    opt("both", "Copy & save file"),
    opt("copy", "Copy to clipboard only"),
    opt("save", "Save file only"),
    { separator: true },
    { label: "Screenshot settings…", onSelect: () => openSettings("screenshots") },
  ]);
}

function adaptiveVars(rgb: [number, number, number] | null | undefined, isDark: boolean): JSX.CSSProperties {
  const [r, g, b] = rgb ?? (isDark ? [15, 15, 17] : [255, 255, 255]);
  const lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
  const lightBg = lum >= 0.54;
  return {
    "--tb-bg": `rgb(${r}, ${g}, ${b})`,
    "--tb-fg": lightBg ? "#18181b" : "#f4f4f6",
    "--tb-fg-2": lightBg ? "rgba(24, 24, 27, 0.74)" : "rgba(244, 244, 246, 0.78)",
    "--tb-fg-3": lightBg ? "rgba(24, 24, 27, 0.48)" : "rgba(244, 244, 246, 0.52)",
    "--tb-hover": lightBg ? "rgba(0, 0, 0, 0.065)" : "rgba(255, 255, 255, 0.12)",
    "--tb-press": lightBg ? "rgba(0, 0, 0, 0.10)" : "rgba(255, 255, 255, 0.17)",
    "--tb-field": lightBg ? "rgba(0, 0, 0, 0.06)" : "rgba(255, 255, 255, 0.13)",
  };
}

/**
 * The strip above the page: window controls in their usual top-right place, and (optionally)
 * the navigation bar in either Framed or Adaptive (seamless site-matched) style.
 */
export default function TopBar() {
  const agentSpaces = () => state.spaces.filter((s) => s.agent);
  const agentCount = () => agentSpaces().length;
  const delegatedSpace = () => agentSpaces().find((s) => s.agent?.ownership === "agentDelegatedToUser");
  const adaptiveOn = () => isAdaptive() && !settingsOpen();
  const style = createMemo<JSX.CSSProperties | undefined>(() =>
    adaptiveOn() ? adaptiveVars(activeTab()?.themeColor, dark()) : undefined,
  );

  return (
    <header class="topbar" classList={{ adaptive: adaptiveOn() }} style={style()}>
      <Show when={state.sidebarCollapsed}>
        <button class="icon-btn" title="Show sidebar (Ctrl+S)" onClick={() => act({ type: "toggleSidebar" })}>
          <IconSidebar />
        </button>
      </Show>
      <Show when={state.settings.navInPage}>
        <div class="topbar-nav" classList={{ adaptive: adaptiveOn() }}>
          <NavButtons />
          <Omnibox adaptive={adaptiveOn()} />
          <Show when={!adaptiveOn()}>
            <ExtensionsButton />
          </Show>
        </div>
      </Show>
      <div class="drag-fill" data-drag />
      <Show when={adaptiveOn()}>
        <ExtensionsButton />
      </Show>
      <Show when={downloads().length > 0}>
        <div class="dl-wrap">
          <button
            class="icon-btn dl-btn"
            title="Downloads (Ctrl+J)"
            classList={{ on: downloadsUnseen() }}
            onClick={() => {
              setDownloadsPanelOpen((o) => !o);
              setDownloadsUnseen(false);
            }}
          >
            <Show when={aggregateProgress() != null}>
              <svg class="dl-ring" viewBox="0 0 20 20">
                <circle class="dl-ring-bg" cx="10" cy="10" r="8.25" />
                <Show
                  when={(aggregateProgress() ?? 0) >= 0}
                  fallback={<circle class="dl-ring-fg indeterminate" cx="10" cy="10" r="8.25" />}
                >
                  <circle
                    class="dl-ring-fg"
                    cx="10"
                    cy="10"
                    r="8.25"
                    stroke-dasharray={`${((aggregateProgress() ?? 0) * 51.8).toFixed(1)} 51.8`}
                  />
                </Show>
              </svg>
            </Show>
            <IconDownload />
            <Show when={downloadsUnseen()}>
              <span class="dl-badge" />
            </Show>
          </button>
          <DownloadsPanel />
        </div>
      </Show>
      <button
        class="icon-btn ov-btn"
        title="Spaces overview (Ctrl+Shift+O)"
        classList={{ on: overviewOpen() }}
        onClick={() => setOverviewOpen((o) => !o)}
      >
        <IconGrid />
        <Show when={agentCount() > 0}>
          <span class="ov-badge" classList={{ delegated: delegatedSpace() != null }} style={delegatedSpace() ? { "--hue": delegatedSpace()!.hue } : undefined}>
            {agentCount()}
          </span>
        </Show>
      </button>
      <button class="icon-btn" title="Screenshot" onClick={screenshotMenu}>
        <IconCamera />
      </button>
      <WindowControls />
    </header>
  );
}
