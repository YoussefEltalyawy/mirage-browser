// Spaces overview: a full-window grid of every Space's live thumbnail so the
// user can watch all agents at once. Thumbnails come from the host
// (CapturePreview); agent-controlled Spaces refresh about once a second.
import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, on, send } from "../ipc";
import { overviewOpen, setOverviewOpen, state } from "../store";
import { IconPlus } from "./icons";

const [thumbs, setThumbs] = createSignal<Record<string, string>>({});
let refreshTimer: number | undefined;

function requestThumbs() {
  const ids = state.spaces.map((s) => s.id);
  if (ids.length) send({ kind: "thumbnails", spaces: ids });
}

/** Registers host thumbnail pushes; call once from App. */
export function useThumbEvents() {
  const offs = [
    on("thumbs", (m) => setThumbs((t) => ({ ...t, ...m.thumbs }))),
    on("thumb", (m) => setThumbs((t) => ({ ...t, [String(m.space)]: m.url }))),
    on("ui-action", (m) => {
      if (m.name !== "spaces-overview") return;
      setOverviewOpen((o) => !o);
    }),
  ];
  onCleanup(() => offs.forEach((off) => off()));
}

/** Esc closes the overview while it is open. */
export function useOverviewKeys() {
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && overviewOpen()) {
      e.preventDefault();
      e.stopPropagation();
      setOverviewOpen(false);
    }
  };
  window.addEventListener("keydown", onKey, true);
  onCleanup(() => window.removeEventListener("keydown", onKey, true));
}

function SpaceCard(p: { id: number }) {
  const s = () => state.spaces.find((x) => x.id === p.id);
  const thumb = () => thumbs()[String(p.id)];
  const agent = () => s()?.agent;
  const profileName = () => {
    const sp = s();
    if (!sp) return "";
    if (!sp.profile) return "Personal";
    // Profile id is agent-<slug>; the display name lives in the agents registry,
    // which the host reports through the space's agent name for agent spaces.
    return agent()?.agent ?? sp.profile.replace(/^agent-/, "");
  };
  const open = () => {
    act({ type: "switchSpace", id: p.id });
    setOverviewOpen(false);
  };
  return (
    <button class="ov-card" classList={{ current: s()?.id === state.currentSpace, agent: !!agent() }} style={{ "--hue": s()?.hue ?? 262 }} onClick={open}>
      <span class="ov-thumb" style={{ "aspect-ratio": "16 / 10" }}>
        <Show
          when={thumb()}
          fallback={
            <span class="ov-thumb-fallback">
              <span class="ov-thumb-letter">{s()?.name.trim().charAt(0).toUpperCase()}</span>
            </span>
          }
        >
          <img src={thumb()} alt="" draggable={false} />
        </Show>
        <Show when={agent()}>
          {(a) => (
            <span class="ov-agent-pill" classList={{ delegated: a().ownership === "agentDelegatedToUser" }}>
              {a().agent}
              <Show when={a().status}> · {a().status}</Show>
            </span>
          )}
        </Show>
      </span>
      <span class="ov-meta">
        <span class="ov-name">{s()?.name}</span>
        <span class="ov-profile">{profileName()}</span>
      </span>
    </button>
  );
}

export default function SpacesOverview() {
  createEffect(() => {
    if (!overviewOpen()) {
      clearInterval(refreshTimer);
      refreshTimer = undefined;
      return;
    }
    requestThumbs();
    // Agent Spaces keep rendering in the background; refresh them ~1/s.
    refreshTimer = window.setInterval(() => {
      const agentIds = state.spaces.filter((s) => s.agent).map((s) => s.id);
      if (agentIds.length) send({ kind: "thumbnails", spaces: agentIds });
    }, 1000);
    onCleanup(() => clearInterval(refreshTimer));
  });

  return (
    <Show when={overviewOpen()}>
      <div class="spaces-overview" data-overlay>
        <div class="ov-head">{state.spaces.length} Space{state.spaces.length === 1 ? "" : "s"}</div>
        <div class="ov-grid">
          <For each={state.spaces}>{(s) => <SpaceCard id={s.id} />}</For>
          <button
            class="ov-card ov-new"
            title="New space"
            onClick={() => {
              act({ type: "newSpace" });
              setOverviewOpen(false);
            }}
          >
            <span class="ov-thumb ov-thumb-new">
              <IconPlus />
            </span>
            <span class="ov-meta">
              <span class="ov-name">New space</span>
            </span>
          </button>
        </div>
      </div>
    </Show>
  );
}
