import { createSignal, For, Show } from "solid-js";
import { act, type Space } from "../ipc";
import { currentSpace, state } from "../store";
import { IconBot, IconPlus } from "./icons";
import { openMenu, closeMenu, reopenMenu, type MenuItem } from "./Menu";

const HUES = [262, 200, 152, 24, 340, 46, 0, 180];

const [renaming, setRenaming] = createSignal<number | null>(null);

function startRename(s: Space) {
  if (s.id !== state.currentSpace) act({ type: "switchSpace", id: s.id });
  setRenaming(s.id);
}

function spaceMenu(s: Space): MenuItem[] {
  const count = state.tabs.filter((t) => t.space === s.id).length;
  return [
    { label: "Rename", onSelect: () => startRename(s) },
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
    ...(s.agent
      ? ([
          { label: "Stop agent", hint: "Agent keeps the Space", onSelect: () => act({ type: "agentCompleteSpace", id: s.id }) },
          { label: "Close space", danger: true, onSelect: () => act({ type: "agentCloseSpace", id: s.id }) },
          { separator: true },
        ] as MenuItem[])
      : []),
    {
      label: "Delete space…",
      danger: true,
      disabled: state.spaces.length < 2,
      onSelect: () =>
        reopenMenu([
          { heading: `Delete “${s.name}”${count ? ` and its ${count} tab${count > 1 ? "s" : ""}` : ""}?` },
          { label: "Delete", danger: true, onSelect: () => act({ type: "deleteSpace", id: s.id }) },
          { label: "Cancel", onSelect: () => {} },
        ]),
    },
  ];
}

function RenameInput(p: { space: Space }) {
  // Captured once: the current space may change while editing (e.g. Ctrl+Shift+2).
  const id = p.space.id;
  const original = p.space.name;
  let cancelled = false;
  const finish = (value: string) => {
    if (renaming() !== id) return;
    setRenaming(null);
    const name = value.trim();
    if (!cancelled && name && name !== original && state.spaces.some((s) => s.id === id)) {
      act({ type: "updateSpace", id, name });
    }
  };
  return (
    <input
      class="space-input"
      value={original}
      maxLength={40}
      ref={(el) => requestAnimationFrame(() => (el.focus(), el.select()))}
      onBlur={(e) => finish(e.currentTarget.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        if (e.key === "Escape") {
          cancelled = true;
          e.currentTarget.blur();
        }
      }}
    />
  );
}

/** Current space name above the tab list; double-click or "Rename" edits it inline. */
export function SpaceHeader() {
  return (
    <Show when={currentSpace()}>
      {(s) => (
        <div class="space-header" onContextMenu={(e) => openMenu(e, spaceMenu(s()))}>
          <Show
            when={renaming() === s().id}
            fallback={
              <>
                <span class="space-name" onDblClick={() => setRenaming(s().id)}>{s().name}</span>
                <Show when={s().agent}>
                  {(a) => (
                    <span
                      class="agent-badge"
                      classList={{ working: a().ownership === "agent", delegated: a().ownership === "agentDelegatedToUser" }}
                    >
                      <span class="agent-dot" />
                      {a().agent}
                      <Show when={a().status}> · {a().status}</Show>
                      <Show when={a().ownership === "agentDelegatedToUser"}> · needs you</Show>
                    </span>
                  )}
                </Show>
              </>
            }
          >
            <RenameInput space={s()} />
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
            classList={{ active: s.id === state.currentSpace, agent: !!s.agent }}
            style={{ "--h": s.hue }}
            title={s.agent ? `${s.name} — ${s.agent.agent}${s.agent.status ? ` · ${s.agent.status}` : ""}${i() < 9 ? `  (Ctrl+Shift+${i() + 1})` : ""}` : i() < 9 ? `${s.name}  (Ctrl+Shift+${i() + 1})` : s.name}
            onClick={() => act({ type: "switchSpace", id: s.id })}
            onDblClick={() => startRename(s)}
            onContextMenu={(e) => openMenu(e, spaceMenu(s))}
          >
            {s.name.trim().charAt(0).toUpperCase()}
            <Show when={s.agent}>
              <span class="space-dot-bot"><IconBot /></span>
            </Show>
          </button>
        )}
      </For>
      <button class="space-add" title="New space" onClick={() => act({ type: "newSpace" })}>
        <IconPlus />
      </button>
    </div>
  );
}
