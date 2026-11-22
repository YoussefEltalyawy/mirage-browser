import { createSignal, For, Show } from "solid-js";
import { act, type Space } from "../ipc";
import { currentSpace, state } from "../store";
import { IconPlus } from "./icons";
import { openMenu, closeMenu, type MenuItem } from "./Menu";

const HUES = [262, 200, 152, 24, 340, 46, 0, 180];

const [renaming, setRenaming] = createSignal<number | null>(null);

function spaceMenu(s: Space): MenuItem[] {
  return [
    { label: "Rename", onSelect: () => setRenaming(s.id) },
    {
      custom: () => (
        <div class="swatches">
          <For each={HUES}>
            {(hue) => (
              <button
                class="swatch"
                classList={{ selected: hue === s.hue }}
                style={{ "--h": hue }}
                title="Space colour"
                onClick={() => {
                  closeMenu();
                  act({ type: "updateSpace", id: s.id, hue });
                }}
              />
            )}
          </For>
        </div>
      ),
    },
    { separator: true },
    {
      label: "Delete space",
      danger: true,
      disabled: state.spaces.length < 2,
      onSelect: () => act({ type: "deleteSpace", id: s.id }),
    },
  ];
}

/** Current space name above the tab list; double-click or "Rename" edits it inline. */
export function SpaceHeader() {
  const commit = (s: Space, value: string) => {
    setRenaming(null);
    if (value.trim() && value.trim() !== s.name) act({ type: "updateSpace", id: s.id, name: value });
  };
  return (
    <Show when={currentSpace()}>
      {(s) => (
        <div class="space-header" onContextMenu={(e) => openMenu(e, spaceMenu(s()))}>
          <Show
            when={renaming() === s().id}
            fallback={<span class="space-name" onDblClick={() => setRenaming(s().id)}>{s().name}</span>}
          >
            <input
              class="space-input"
              value={s().name}
              maxLength={40}
              ref={(el) => requestAnimationFrame(() => (el.focus(), el.select()))}
              onBlur={(e) => commit(s(), e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
                if (e.key === "Escape") setRenaming(null);
              }}
            />
          </Show>
        </div>
      )}
    </Show>
  );
}

/** Space switcher at the bottom of the sidebar. */
export function SpaceBar() {
  return (
    <div class="spacebar">
      <For each={state.spaces}>
        {(s, i) => (
          <button
            class="space-dot"
            classList={{ active: s.id === state.currentSpace }}
            style={{ "--h": s.hue }}
            title={`${s.name}  (Ctrl+Shift+${i() + 1})`}
            onClick={() => act({ type: "switchSpace", id: s.id })}
            onContextMenu={(e) => openMenu(e, spaceMenu(s))}
          >
            {s.name.trim().charAt(0).toUpperCase()}
          </button>
        )}
      </For>
      <button class="space-add" title="New space" onClick={() => act({ type: "newSpace" })}>
        <IconPlus />
      </button>
    </div>
  );
}
