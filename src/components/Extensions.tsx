import { Show } from "solid-js";
import { act, extensionOp, type Extension } from "../ipc";
import { currentSpace, extensions, openSettings } from "../store";
import { IconMore, IconPuzzle } from "./icons";
import { closeMenu, openMenuAt, reopenMenu, type MenuItem } from "./Menu";
import { startDrawing } from "./PageInk";

const STORE = "https://chromewebstore.google.com/category/extensions";

function manage(e: Extension): MenuItem[] {
  return [
    { heading: e.name },
    ...(e.enabled && e.options ? [{ label: "Options", onSelect: () => extensionOp("options", { id: e.id }) }] : []),
    { label: e.enabled ? "Turn off" : "Turn on", onSelect: () => extensionOp("toggle", { id: e.id }) },
    { separator: true },
    { label: "Remove from Mirage…", danger: true, onSelect: () => reopenMenu([
      { heading: `Remove ${e.name}?` },
      { label: "Cancel", onSelect: () => reopenMenu(manage(e)) },
      { label: "Remove", danger: true, onSelect: () => extensionOp("remove", { id: e.id }) },
    ]) },
  ];
}

export default function ExtensionsButton() {
  let btn!: HTMLButtonElement;

  const open = () => {
    const r = btn.getBoundingClientRect();
    // Popups open just below the button, over the page (the chrome is composited above it).
    const anchor = { x: r.left, y: r.bottom + 6 };
    const row = (e: Extension): MenuItem => {
      const mode = !e.enabled ? "Off" : e.popup ? "Open popup" : e.panel ? "Open side panel" : e.action ? "Run on this page" : "Manage";
      return {
        custom: () => (
          <div class="ext-row" classList={{ off: !e.enabled }}>
            <button
              class="ext-main"
              title={`${e.name} · ${mode}`}
              onClick={() => {
                if (!e.enabled || !(e.popup || e.panel || e.action)) return reopenMenu(manage(e));
                closeMenu();
                extensionOp("open", { id: e.id, ...anchor });
              }}
            >
              <Show when={e.icon} fallback={<span class="ext-icon placeholder" />}>
                <img class="ext-icon" src={e.icon!} alt="" />
              </Show>
              <span class="ext-name">{e.name}<small>{mode}</small></span>
            </button>
            <button class="ext-more" title={`Manage ${e.name}`} onClick={() => reopenMenu(manage(e))}>
              <IconMore />
            </button>
          </div>
        ),
      };
    };
    openMenuAt(r.left, r.bottom + 6, [
      ...(extensions().length ? extensions().map(row) : [{ heading: "No extensions yet" } as MenuItem]),
      { separator: true },
      { label: "Draw with Mirage", onSelect: () => startDrawing() },
      { label: "Manage extensions", onSelect: () => openSettings("extensions") },
      { label: "Get extensions…", onSelect: () => act({ type: "newTab", url: STORE }) },
    ]);
  };

  return (
    <Show when={!currentSpace()?.private}>
      <button ref={btn} class="icon-btn ext-btn" title="Extensions" onClick={open}>
        <IconPuzzle />
      </button>
    </Show>
  );
}
