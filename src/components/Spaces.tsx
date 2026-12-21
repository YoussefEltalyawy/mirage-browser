import { spaceTarget } from "./TabDrop";
import { firstGlyph, homePreferences } from "../spaceHome";
import { createEffect, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { act, type Space } from "../ipc";
import { currentSpace, moveSpaceToProfile, state } from "../store";
import { IconBot, IconMask, IconPlus } from "./icons";
import { showToast } from "../toast";
import { openMenu, closeMenu, reopenMenu, type MenuItem } from "./Menu";

const HUES = [262, 200, 152, 24, 340, 46, 0, 180];

const [renaming, setRenaming] = createSignal<number | null>(null);

function startRename(s: Space) {
  if (s.private) return;
  if (s.id !== state.currentSpace) act({ type: "switchSpace", id: s.id });
  setRenaming(s.id);
}

/** Toast for the inline "New profile from this Space" flow (the profile is created and the Space moved in one action). */
function moveToast(spaceName: string, profileName: string) {
  showToast(`Moved “${spaceName}” to ${profileName} — its tabs reloaded in that profile`, 3400);
}

function spaceMenu(s: Space): MenuItem[] {
  if (s.private) return [];
  const count = state.tabs.filter((t) => t.space === s.id).length;
  const agentSpace = !!s.agent || (s.profile ?? "").startsWith("agent-");
  const profiles = state.profiles ?? [];
  const currentProfileName = !s.profile ? "Personal" : profiles.find((p) => p.id === s.profile)?.name ?? "Personal";
  const newProfileInline = (): MenuItem[] => [
    { heading: `New profile from “${s.name}”` },
    {
      custom: () => (
        <div class="menu-input-row">
          <input
            class="m-input menu-profile-input"
            placeholder="Profile name"
            maxLength={40}
            ref={(el) => requestAnimationFrame(() => el.focus())}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === "Enter") {
                const name = e.currentTarget.value.trim();
                if (name) {
                  act({ type: "createProfile", name, moveSpace: s.id });
                  closeMenu();
                  moveToast(s.name, name);
                }
              }
              if (e.key === "Escape") closeMenu();
            }}
            onClick={(e) => e.stopPropagation()}
          />
        </div>
      ),
    },
    { label: "Cancel", onSelect: () => reopenMenu(spaceMenu(s)) },
  ];
  const profileItems: MenuItem[] = agentSpace
    ? []
    : [
        { separator: true },
        { heading: `Profile · ${currentProfileName}` },
        ...(s.profile
          ? ([{ label: "Move to Personal", onSelect: () => moveSpaceToProfile(s.id, null) }] as MenuItem[])
          : []),
        ...profiles
          .filter((p) => p.id !== s.profile)
          .map(
            (p): MenuItem => ({
              label: `Move to ${p.name}`,
              onSelect: () => moveSpaceToProfile(s.id, p.id),
            }),
          ),
        {
          label: "New profile from this Space…",
          onSelect: () => reopenMenu(newProfileInline()),
        },
      ];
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
    ...profileItems,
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
      disabled: state.spaces.filter((sp) => !sp.private).length < 2,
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
        <div class="space-header" onContextMenu={(e) => !s().private && openMenu(e, spaceMenu(s()))}>
          <Show
            when={renaming() === s().id}
            fallback={
              <>
                <span class="space-name" onDblClick={() => !s().private && setRenaming(s().id)}>{s().name}</span>
                <Show when={s().agent || (s().profile ?? "").startsWith("agent-")}>
                  <button
                    class="space-back-personal"
                    title="Back to Personal"
                    onClick={() => {
                      const personal = state.spaces.find((sp) => !sp.private && !sp.agent && !sp.profile);
                      if (personal) act({ type: "switchSpace", id: personal.id });
                    }}
                  >
                    ← Personal
                  </button>
                </Show>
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
                <Show when={s().private}>
                  <span class="private-space-label"><IconMask /> Private</span>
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

/** Space switcher at the bottom of the sidebar: dots scroll horizontally when
 *  they don't fit (wheel scrolls sideways, edge fades mark the clipped sides,
 *  the current dot auto-scrolls into view); "+" stays pinned outside the scroller. */
export function SpaceBar() {
  let dots: HTMLDivElement | undefined;
  const [edges, setEdges] = createSignal({ l: false, r: false });
  const privateWindow = () => currentSpace()?.private ?? false;
  const visibleSpaces = () =>
    state.spaces.filter((sp) =>
      !sp.agent &&
      !(sp.profile ?? "").startsWith("agent-") &&
      (privateWindow() ? sp.id === state.currentSpace : !sp.private),
    );
  const measure = () => {
    const el = dots;
    if (!el) return;
    setEdges({ l: el.scrollLeft > 1, r: el.scrollLeft + el.clientWidth < el.scrollWidth - 1 });
  };
  createEffect(() => {
    visibleSpaces().length;
    state.currentSpace;
    requestAnimationFrame(() => {
      measure();
      dots?.querySelector<HTMLElement>(".space-dot.active")?.scrollIntoView({ block: "nearest", inline: "nearest" });
    });
  });
  onMount(() => {
    if (dots) new ResizeObserver(measure).observe(dots);
    window.addEventListener("resize", measure);
    dots?.addEventListener("wheel", (e) => {
      const el = e.currentTarget as HTMLDivElement;
      if (el.scrollWidth <= el.clientWidth) return;
      el.scrollLeft += e.deltaY;
      e.preventDefault();
    }, { passive: false });
  });
  onCleanup(() => window.removeEventListener("resize", measure));
  return (
    <div class="spacebar">
      <div class="space-dots" classList={{ clipL: edges().l, clipR: edges().r }} ref={dots}>
        <For each={visibleSpaces()}>
          {(s, i) => (
            <button
              class="space-dot"
              data-space-id={s.id}
              aria-label={s.name}
              data-drop={spaceTarget()?.space.id === s.id ? (spaceTarget()?.blocked ? "blocked" : "move") : undefined}
              classList={{ active: s.id === state.currentSpace, agent: !!s.agent, private: !!s.private, "other-window": state.otherWindowSpaces.includes(s.id) }}
              style={{ "--h": s.hue }}
              title={state.otherWindowSpaces.includes(s.id) ? "Open in another window" : (() => {
                const prof = s.profile ? (state.profiles ?? []).find((p) => p.id === s.profile)?.name : null;
                const base = prof ? `${s.name} · ${prof}` : s.name;
                return s.agent
                  ? `${s.name} — ${s.agent.agent}${s.agent.status ? ` · ${s.agent.status}` : ""}${i() < 9 ? `  (Ctrl+Shift+${i() + 1})` : ""}`
                  : i() < 9
                    ? `${base}${s.private ? "" : `  (Ctrl+Shift+${i() + 1})`}`
                    : base;
              })()}
              onClick={() => act({ type: "switchSpace", id: s.id })}
              onDblClick={() => startRename(s)}
              onContextMenu={(e) => !s.private && openMenu(e, spaceMenu(s))}
            >
              {homePreferences(s).icon || firstGlyph(s.name).toUpperCase()}
              <Show when={s.agent}>
                <span class="space-dot-bot"><IconBot /></span>
              </Show>
            </button>
          )}
        </For>
      </div>
      <Show when={!privateWindow()}>
        <button
          class="space-add"
          title="New space"
          onClick={() => act({ type: "newSpace" })}
          onContextMenu={(e) =>
            openMenu(e, [
              { heading: "New space in…" },
              { label: "Personal", onSelect: () => act({ type: "newSpace", profile: "" }) },
              ...(state.profiles ?? []).map(
                (p): MenuItem => ({ label: p.name, onSelect: () => act({ type: "newSpace", profile: p.id }) }),
              ),
            ])
          }
        >
          <IconPlus />
        </button>
      </Show>
    </div>
  );
}
