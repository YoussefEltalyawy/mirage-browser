// Spaces overview: a full-window grid of every Space's live thumbnail so the
// user can watch all agents at once. Thumbnails come from the host
// (CapturePreview); agent-controlled Spaces refresh about once a second.
import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, on, send } from "../ipc";
import { overviewOpen, setOverviewOpen, state } from "../store";
import { IconClose, IconPlus } from "./icons";
import { Button, IconButton } from "./ui";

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

function SpaceCard(p: { id: number; index: number }) {
  const s = () => state.spaces.find((x) => x.id === p.id);
  const thumb = () => thumbs()[String(p.id)];
  const agent = () => s()?.agent;
  const waiting = () => agent()?.ownership === "agentDelegatedToUser";
  const tabCount = () => {
    const n = state.tabs.filter((t) => t.space === p.id).length;
    return `${n} tab${n === 1 ? "" : "s"}`;
  };
  const meta = () => {
    const a = agent();
    return a ? `${tabCount()} · ${a.agent}` : tabCount();
  };
  const open = () => {
    act({ type: "switchSpace", id: p.id });
    setOverviewOpen(false);
  };
  return (
    <button type="button" class="ov-card" classList={{ current: s()?.id === state.currentSpace }} style={{ "animation-delay": `${p.index * 16}ms`, "--hue": s()?.hue ?? 262 }} onClick={open}>
      <span class="ov-thumb">
        <Show when={thumb()} fallback={<span class="ov-initial">{s()?.name.trim().charAt(0).toUpperCase()}</span>}>
          <img src={thumb()} alt="" draggable={false} />
        </Show>
        <Show when={agent()}>
          <span class="ov-agent-pill" classList={{ waiting: waiting() }}>
            <span class="ov-agent-dot" />
            {waiting() ? "needs you" : "working"}
          </span>
        </Show>
      </span>
      <span class="ov-meta">
        <div class="ov-name">{s()?.name}</div>
        <div class="ov-sub">{meta()}</div>
      </span>
    </button>
  );
}

export default function SpacesOverview() {
  const userSpace = (s: { agent?: unknown; profile?: string | null }) => !s.agent && !(s.profile ?? "").startsWith("agent-");
  const personal = () => state.spaces.filter((s) => userSpace(s) && !s.profile);
  const profileGroups = () =>
    (state.profiles ?? [])
      .map((p) => ({ profile: p, spaces: state.spaces.filter((s) => userSpace(s) && s.profile === p.id) }))
      .filter((g) => g.spaces.length > 0);
  const agentSpaces = () => state.spaces.filter((s) => !userSpace(s));

  // keep mounted through the 120ms exit fade
  const [closing, setClosing] = createSignal(false);
  const [render, setRender] = createSignal(false);
  createEffect(() => {
    if (overviewOpen()) {
      setRender(true);
      setClosing(false);
    } else if (render()) {
      setClosing(true);
      const t = setTimeout(() => {
        setRender(false);
        setClosing(false);
      }, 130);
      onCleanup(() => clearTimeout(t));
    }
  });

  // Refresh thumbnails periodically while open — agent spaces update live.
  createEffect(() => {
    if (!overviewOpen()) return;
    requestThumbs();
    refreshTimer = window.setInterval(requestThumbs, 1000);
    onCleanup(() => clearInterval(refreshTimer));
  });

  return (
    <Show when={render()}>
      <div class="spaces-overview" classList={{ closing: closing() }} data-overlay>
        <div class="ov-col">
          <div class="ov-head">
            <h1 class="ov-title">Spaces</h1>
            <Button
              icon={<IconPlus />}
              onClick={() => {
                act({ type: "newSpace" });
                setOverviewOpen(false);
              }}
            >
              New space
            </Button>
            <IconButton title="Close (Esc)" onClick={() => setOverviewOpen(false)}>
              <IconClose />
            </IconButton>
          </div>

          <div class="ov-group-label">Personal</div>
          <div class="ov-grid">
            <For each={personal()}>{(sp, i) => <SpaceCard id={sp.id} index={i()} />}</For>
          </div>

          <For each={profileGroups()}>
            {(g) => (
              <>
                <div class="ov-group-label">{g.profile.name}</div>
                <div class="ov-grid">
                  <For each={g.spaces}>{(sp, i) => <SpaceCard id={sp.id} index={i()} />}</For>
                </div>
              </>
            )}
          </For>

          <Show when={agentSpaces().length > 0}>
            <div class="ov-group-label">Agents</div>
            <div class="ov-grid">
              <For each={agentSpaces()}>{(sp, i) => <SpaceCard id={sp.id} index={i() + personal().length} />}</For>
            </div>
          </Show>
        </div>
      </div>
    </Show>
  );
}
