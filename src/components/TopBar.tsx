import { createMemo, Show, type JSX } from "solid-js";
import { act } from "../ipc";
import { activeTab, dark, isAdaptive, state } from "../store";
import { IconCamera, IconMoon, IconSidebar, IconSun } from "./icons";
import { openMenuAt } from "./Menu";
import ExtensionsButton from "./Extensions";
import NavButtons from "./NavButtons";
import Omnibox from "./Omnibox";
import WindowControls from "./WindowControls";

export function toggleTheme() {
  act({ type: "updateSettings", patch: { theme: dark() ? "light" : "dark" } });
}

export function screenshotMenu(e: MouseEvent) {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  openMenuAt(r.right - 208, r.bottom + 6, [
    { heading: "Screenshot" },
    { label: "Select area", hint: "Ctrl+Shift+S", onSelect: () => act({ type: "screenshot", mode: "region" }) },
    { label: "Visible page", onSelect: () => act({ type: "screenshot", mode: "visible" }) },
    { label: "Full page", onSelect: () => act({ type: "screenshot", mode: "full" }) },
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
  const style = createMemo<JSX.CSSProperties | undefined>(() =>
    isAdaptive() ? adaptiveVars(activeTab()?.themeColor, dark()) : undefined,
  );

  return (
    <header class="topbar" classList={{ adaptive: isAdaptive() }} style={style()}>
      <Show when={state.sidebarCollapsed}>
        <button class="icon-btn" title="Show sidebar (Ctrl+S)" onClick={() => act({ type: "toggleSidebar" })}>
          <IconSidebar />
        </button>
      </Show>
      <Show when={state.settings.navInPage}>
        <div class="topbar-nav" classList={{ adaptive: isAdaptive() }}>
          <NavButtons />
          <Omnibox adaptive={isAdaptive()} />
          <Show when={!isAdaptive()}>
            <ExtensionsButton />
          </Show>
        </div>
      </Show>
      <div class="drag-fill" data-drag />
      <Show when={isAdaptive()}>
        <ExtensionsButton />
      </Show>
      <button class="icon-btn" title="Screenshot" onClick={screenshotMenu}>
        <IconCamera />
      </button>
      <button class="icon-btn theme-btn" title={dark() ? "Light mode" : "Dark mode"} onClick={toggleTheme}>
        <span class="theme-icon" classList={{ dark: dark() }}>
          <Show when={dark()} fallback={<IconMoon />}><IconSun /></Show>
        </span>
      </button>
      <WindowControls />
    </header>
  );
}
