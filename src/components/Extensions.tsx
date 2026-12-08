import { Show } from "solid-js";
import { act, extensionOp, type Extension } from "../ipc";
import { currentSpace, extensions } from "../store";
import { IconMore, IconPuzzle } from "./icons";
import { closeMenu, openMenuAt, reopenMenu, type MenuItem } from "./Menu";

const STORE = "https://chromewebstore.google.com/category/extensions";

function manage(e: Extension): MenuItem[] {
  return [
    { heading: e.name },
    ...(e.options ? [{ label: "Options", onSelect: () => extensionOp("options", { id: e.id }) }] : []),
    { label: e.enabled ? "Turn off" : "Turn on", onSelect: () => extensionOp("toggle", { id: e.id }) },
    { separator: true },
    { label: "Remove from Mirage", danger: true, onSelect: () => extensionOp("remove", { id: e.id }) },
  ];
}

export default function ExtensionsButton() {
  let btn!: HTMLButtonElement;

  const open = () => {
    const r = btn.getBoundingClientRect();
    // Popups open just below the button, over the page (the chrome is composited above it).
    const anchor = { x: r.left, y: r.bottom + 6 };
    const row = (e: Extension): MenuItem => ({
      custom: () => (
        <div class="ext-row" classList={{ off: !e.enabled }}>
          <button
            class="ext-main"
            disabled={!e.enabled}
            title={e.popup ? e.name : `${e.name} has no popup`}
            onClick={() => {
              closeMenu();
              if (e.popup) extensionOp("open", { id: e.id, x: anchor.x, y: anchor.y });
              else if (e.options) extensionOp("options", { id: e.id });
            }}
          >
            <Show when={e.icon} fallback={<span class="ext-icon placeholder" />}>
              <img class="ext-icon" src={e.icon!} alt="" />
            </Show>
            <span class="ext-name">{e.name}</span>
          </button>
          <button class="ext-more" title="Manage" onClick={() => reopenMenu(manage(e))}>
            <IconMore />
          </button>
        </div>
      ),
    });
    openMenuAt(r.left, r.bottom + 6, [
      ...(extensions().length ? extensions().map(row) : [{ heading: "No extensions yet" } as MenuItem]),
      { separator: true },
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
