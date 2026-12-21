// Spaces overview: a full-window grid of every Space's live thumbnail so the
// user can watch all agents at once. Thumbnails come from the host
// (CapturePreview); agent-controlled Spaces refresh about once a second.
import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, on, send } from "../ipc";
import { firstGlyph, homeKey, homePreferences } from "../spaceHome";
import { HomeScene } from "./SpaceHome";
import { moveSpaceToProfile, overviewOpen, setOverviewOpen, state } from "../store";
import { IconClose, IconPlus } from "./icons";
import { openMenu, type MenuItem } from "./Menu";
import { Button, IconButton } from "./ui";

const [thumbs, setThumbs] = createSignal<Record<string, string>>({});
let refreshTimer: number | undefined;

/** Pointer-based card drag between profile groups. */
interface DragState {
  id: number;
  x: number;
  y: number;
  dx: number;
  dy: number;
  over: string | null | undefined; // profile key of the hovered group (null = Personal)
}
const [drag, setDrag] = createSignal<DragState | null>(null);
let lastDropAt = 0;

function moveMenuItems(s: { id: number; profile?: string | null; name: string }): MenuItem[] {
  const profiles = state.profiles ?? [];
  return [
    ...(s.profile ? ([{ label: "Move to Personal", onSelect: () => moveSpaceToProfile(s.id, null) }] as MenuItem[]) : []),
    ...profiles
      .filter((p) => p.id !== s.profile)
      .map((p): MenuItem => ({ label: `Move to ${p.name}`, onSelect: () => moveSpaceToProfile(s.id, p.id) })),
  ];
}

function requestThumbs() {
  const current = state.spaces.find((s) => s.id === state.currentSpace);
  const ids = current?.private ? [current.id] : state.spaces.filter((s) => !s.private).map((s) => s.id);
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
  const thumb = () => s()?.active != null && thumbs()[String(p.id)];
  const prefs = () => homePreferences(s());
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
    if (drag() || Date.now() - lastDropAt < 350) return;
    act({ type: "switchSpace", id: p.id });
    setOverviewOpen(false);
  };
  const draggable = () => {
    const sp = s();
    return !!sp && !sp.private && !sp.agent && !(sp.profile ?? "").startsWith("agent-");
  };
  const onPointerDown = (e: PointerEvent) => {
    if (!draggable() || e.button !== 0) return;
    const startX = e.clientX;
    const startY = e.clientY;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const dx = startX - rect.left;
    const dy = startY - rect.top;
    let active = false;
    const move = (ev: PointerEvent) => {
      if (!active && Math.hypot(ev.clientX - startX, ev.clientY - startY) < 7) return;
      if (!active) active = true;
      const el = document.elementFromPoint(ev.clientX, ev.clientY);
      const group = el?.closest<HTMLElement>("[data-ovgroup]");
      const over = group ? (group.dataset.ovgroup === "" ? null : group.dataset.ovgroup) : undefined;
      setDrag({ id: p.id, x: ev.clientX, y: ev.clientY, dx, dy, over });
    };
    const up = () => {
      window.removeEventListener("pointermove", move, true);
      window.removeEventListener("pointerup", up, true);
      const d = drag();
      setDrag(null);
      if (active) lastDropAt = Date.now();
      if (active && d && d.over !== undefined) {
        const sp = s();
        if (sp && (d.over ?? null) !== (sp.profile ?? null)) moveSpaceToProfile(p.id, d.over ?? null);
      }
    };
    window.addEventListener("pointermove", move, true);
    window.addEventListener("pointerup", up, true);
  };
  return (
    <button
      type="button"
      class="ov-card"
      classList={{ current: s()?.id === state.currentSpace, private: !!s()?.private, "drag-src": drag()?.id === p.id }}
      style={{ "animation-delay": `${Math.min(6, p.index) * 16}ms`, "--hue": s()?.hue ?? 262 }}
      onClick={open}
      onPointerDown={onPointerDown}
    >
      <span class="ov-thumb">
        <Show when={thumb()} fallback={
          <>
            <Show when={homeKey(s()) && !prefs().minimal && prefs().art !== "None"}>
              <HomeScene art={prefs().art} />
            </Show>
            <span class="ov-initial" aria-hidden="true">{prefs().icon || firstGlyph(s()?.name ?? "").toUpperCase()}</span>
          </>
        }>
          {(url) => <img src={url()} alt="" draggable={false} />}
        </Show>
        <Show when={agent()}>
          <span class="ov-agent-pill" classList={{ waiting: waiting() }}>
            <span class="ov-agent-dot" />
            {waiting() ? "needs you" : "working"}
          </span>
        </Show>
      </span>
      <span class="ov-meta">
        <div class="ov-name">
          <Show when={thumb() && prefs().icon}><span aria-hidden="true">{prefs().icon}</span></Show>
          <bdi>{s()?.name}</bdi>
        </div>
        <div class="ov-sub">{meta()}</div>
      </span>
      <Show when={draggable() && moveMenuItems(s()!).length > 0}>
        <span
          class="ov-card-menu"
          title="Move to profile"
          onClick={(e) => {
            e.stopPropagation();
            openMenu(e as unknown as MouseEvent, moveMenuItems(s()!));
          }}
          onPointerDown={(e) => e.stopPropagation()}
        >
          …
        </span>
      </Show>
    </button>
  );
}

/** Floating card clone that follows the cursor during a drag. */
function DragGhost() {
  const sp = () => state.spaces.find((x) => x.id === drag()?.id);
  return (
    <Show when={drag()}>
      {(d) => (
        <div class="ov-ghost" style={{ left: `${d().x - d().dx}px`, top: `${d().y - d().dy}px`, "--hue": sp()?.hue ?? 262 }}>
          <span class="ov-name">{sp()?.name}</span>
        </div>
      )}
    </Show>
  );
}

/** One profile group: header with + New space, grid or empty drop zone. */
function ProfileGroup(p: { label: string; profileKey: string | null; spaces: { id: number }[]; indexOffset: number }) {
  const key = () => p.profileKey ?? "";
  const highlighted = () => {
    const d = drag();
    if (!d || d.over === undefined) return false;
    return (d.over ?? null) === p.profileKey && (state.spaces.find((x) => x.id === d.id)?.profile ?? null) !== p.profileKey;
  };
  return (
    <>
      <div class="ov-group-label">
        <span>{p.label}</span>
        <button
          class="ov-newspace"
          onClick={() => {
            act({ type: "newSpace", profile: p.profileKey ?? "" });
            setOverviewOpen(false);
          }}
        >
          + New space
        </button>
      </div>
      <div class="ov-grid" classList={{ "ov-drop-empty": p.spaces.length === 0, "ov-drop-hot": highlighted() }} data-ovgroup={key()}>
        <For each={p.spaces}>{(sp, i) => <SpaceCard id={sp.id} index={i() + p.indexOffset} />}</For>
        <Show when={p.spaces.length === 0}>
          <div class="ov-drop-hint">{highlighted() ? `Move to ${p.label}` : "Drag a Space here"}</div>
        </Show>
        <Show when={p.spaces.length > 0 && highlighted()}>
          <div class="ov-drop-tag">{`Move to ${p.label}`}</div>
        </Show>
      </div>
    </>
  );
}

export default function SpacesOverview() {
  const privateWindow = () => !!state.spaces.find((s) => s.id === state.currentSpace)?.private;
  const privateSpaces = () => state.spaces.filter((s) => s.private && s.id === state.currentSpace);
  const userSpace = (s: { agent?: unknown; profile?: string | null; private?: boolean }) => !s.private && !s.agent && !(s.profile ?? "").startsWith("agent-");
  const personal = () => state.spaces.filter((s) => !privateWindow() && userSpace(s) && !s.profile);
  const profileGroups = () =>
    privateWindow() ? [] : (state.profiles ?? []).map((p) => ({ profile: p, spaces: state.spaces.filter((s) => userSpace(s) && s.profile === p.id) }));
  const agentSpaces = () => state.spaces.filter((s) => !s.private && !userSpace(s));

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
            <Show when={!privateWindow()}>
              <Button
                icon={<IconPlus />}
                onClick={() => {
                  act({ type: "newSpace" });
                  setOverviewOpen(false);
                }}
              >
                New space
              </Button>
            </Show>
            <IconButton title="Close (Esc)" onClick={() => setOverviewOpen(false)}>
              <IconClose />
            </IconButton>
          </div>

          <Show
            when={privateWindow()}
            fallback={
              <>
                <ProfileGroup label="Personal" profileKey={null} spaces={personal()} indexOffset={0} />

                <For each={profileGroups()}>
                  {(g) => <ProfileGroup label={g.profile.name} profileKey={g.profile.id} spaces={g.spaces} indexOffset={0} />}
                </For>

                <Show when={agentSpaces().length > 0}>
                  <div class="ov-group-label">Agents</div>
                  <div class="ov-grid">
                    <For each={agentSpaces()}>{(sp, i) => <SpaceCard id={sp.id} index={i() + personal().length} />}</For>
                  </div>
                </Show>
              </>
            }
          >
            <div class="ov-group-label">Private</div>
            <div class="ov-grid">
              <For each={privateSpaces()}>{(sp, i) => <SpaceCard id={sp.id} index={i()} />}</For>
            </div>
          </Show>
        </div>
        <DragGhost />
      </div>
    </Show>
  );
}
