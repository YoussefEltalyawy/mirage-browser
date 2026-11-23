import { Show } from "solid-js";
import { act } from "../ipc";
import { dark, state } from "../store";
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

/**
 * The strip above the page: window controls in their usual top-right place, and (optionally)
 * the navigation bar. Empty space is a native caption (drag, snap, double-click maximize).
 */
export default function TopBar() {
  return (
    <header class="topbar">
      <Show when={state.sidebarCollapsed}>
        <button class="icon-btn" title="Show sidebar (Ctrl+S)" onClick={() => act({ type: "toggleSidebar" })}>
          <IconSidebar />
        </button>
      </Show>
      <Show when={state.settings.navInPage}>
        <div class="topbar-nav">
          <NavButtons />
          <Omnibox />
          <ExtensionsButton />
        </div>
      </Show>
      <div class="drag-fill" data-drag />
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
