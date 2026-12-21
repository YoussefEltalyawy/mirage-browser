// Agent task-space chrome: personal-profile approval prompts, the live
// "agent in control" surface (edge glow, agent cursor, bottom control pill),
// and hand-off toasts. Cursor coordinates are page CSS px, mapping 1:1 onto
// .content (same window DPI).
import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, agentSettingsOp, on, send } from "../ipc";
import { agentActivity, currentSpace, state } from "../store";
import { showToast } from "../toast";
import { AgentActivity } from "./AgentActivity";
import { IconBot, IconList, IconUser } from "./icons";
import { IconButton } from "./ui";

interface AgentPrompt {
  id: number;
  agent: string;
  task: string;
}

interface CursorPos {
  space: number;
  tab: number | null;
  x: number;
  y: number;
  ts: number;
}
interface Ripple {
  id: number;
  x: number;
  y: number;
}

const [prompts, setPrompts] = createSignal<AgentPrompt[]>([]);
const [ripples, setRipples] = createSignal<Ripple[]>([]);
/** Last known cursor position per space (kept so switching back shows it at once). */
const cursors = new Map<number, CursorPos>();
const [cursorTick, setCursorTick] = createSignal(0);
let rippleSeq = 0;

const answer = (id: number, allow: boolean) => {
  setPrompts((ps) => ps.filter((p) => p.id !== id));
  send({ kind: "agentPromptResult", id, allow });
};

/** Registers the host->UI agent message handlers; call once from App. */
export function useAgentEvents() {
  const offs = [
    on("agentPrompt", (m) => setPrompts((ps) => (ps.some((p) => p.id === m.id) ? ps : [...ps, m]))),
    on("agentCursor", (m) => {
      cursors.set(m.space, { space: m.space, tab: m.tab, x: m.x, y: m.y, ts: Date.now() });
      if (m.click) {
        const id = ++rippleSeq;
        setRipples((rs) => [...rs, { id, x: m.x, y: m.y }]);
        setTimeout(() => setRipples((rs) => rs.filter((r) => r.id !== id)), 700);
      }
      setCursorTick((t) => t + 1);
    }),
  ];
  onCleanup(() => offs.forEach((off) => off()));
}

/** Watches ownership transitions and toasts when an agent hands a space to the user
 *  while the user is looking at a different space. */
export function useAgentToasts() {
  const seen = new Map<number, string>();
  createEffect(() => {
    for (const s of state.spaces) {
      const a = s.agent;
      if (!a) {
        seen.delete(s.id);
        continue;
      }
      const prev = seen.get(s.id);
      seen.set(s.id, a.ownership);
      if (prev === "agent" && a.ownership === "agentDelegatedToUser" && s.id !== state.currentSpace) {
        showToast(
          {
            text: `${a.agent} needs you in “${s.name}”`,
            action: { label: "Open", run: () => act({ type: "switchSpace", id: s.id }) },
          },
          8000,
        );
      }
    }
  });
}

/** Window-wide edge glow while the current Space is agent-controlled.
 *  Rendered at .app level so it reaches the whole window edge. */
export function AgentGlow() {
  const on = () => {
    const a = currentSpace()?.agent;
    return !!a && a.ownership === "agent";
  };
  // Always mounted so ownership changes fade via opacity instead of unmounting.
  return <div class="agent-glow" classList={{ on: on() }} />;
}

/** Rendered inside .content so it lines up with the page viewport exactly. */
export function AgentSurface() {
  const agent = () => currentSpace()?.agent;
  const [activityOpen, setActivityOpen] = createSignal(false);
  const [activitySpace, setActivitySpace] = createSignal<number | null>(null);
  createEffect(() => {
    const id = state.currentSpace;
    if (!agent() || (activityOpen() && activitySpace() !== id)) setActivityOpen(false);
  });
  createEffect(() => {
    if (!activityOpen()) return;
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setActivityOpen(false);
      }
    };
    window.addEventListener("keydown", closeOnEscape);
    onCleanup(() => window.removeEventListener("keydown", closeOnEscape));
  });
  const toggleActivity = () => {
    const id = state.currentSpace;
    if (activityOpen() && activitySpace() === id) {
      setActivityOpen(false);
      return;
    }
    setActivitySpace(id);
    setActivityOpen(true);
    agentSettingsOp("activity", { id });
  };
  // Re-check cursor freshness ~1/s so an idle cursor fades out.
  createEffect(() => {
    if (!agent()) return;
    const t = window.setInterval(() => setCursorTick((n) => n + 1), 1000);
    onCleanup(() => clearInterval(t));
  });
  const working = () => agent()?.ownership === "agent";
  const delegated = () => agent()?.ownership === "agentDelegatedToUser";
  const spaceId = () => state.currentSpace;
  const cur = () => {
    cursorTick(); // subscribe: new cursor positions re-evaluate this
    const c = cursors.get(spaceId());
    if (!c || !working()) return null;
    const s = currentSpace();
    // Hide when the pointer's tab isn't the Space's active tab.
    if (c.tab != null && s?.active != null && c.tab !== s.active) return null;
    return c;
  };
  // ~8s without events fades the cursor out (element stays mounted for the transition).
  const cursorFresh = () => !!cur() && Date.now() - cursors.get(spaceId())!.ts <= 8000;
  const status = () => agent()?.status || "Browsing the web";
  return (
    <>
      {/* Transparent block: the agent owns the page while in control. */}
      <Show when={working()}>
        <div class="agent-block" data-overlay />
      </Show>
      <Show when={cur()}>
        {(c) => (
          <div class="agent-cursor" style={{ transform: `translate(${c().x}px, ${c().y}px)`, opacity: cursorFresh() ? 1 : 0 }}>
            <svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true">
              <path d="M2 1.5 13.5 8.2 8.1 9.4 5.9 14.2Z" fill="#fff" stroke="#111" stroke-width="1.4" stroke-linejoin="round" />
            </svg>
            <span class="agent-cursor-tag">{status()}</span>
          </div>
        )}
      </Show>
      <For each={ripples()}>
        {(r) => <div class="agent-cursor-ripple" style={{ left: `${r.x}px`, top: `${r.y}px` }} />}
      </For>
      <Show when={agent()}>
        {(a) => (
          <div class="agent-pill" data-overlay classList={{ delegated: delegated() }}>
            <Show
              when={delegated()}
              fallback={
                <>
                  <span class="agent-pill-spin" />
                  <div class="agent-pill-text">
                    <span class="agent-pill-title">{currentSpace()?.name}</span>
                    <span class="agent-pill-sub">{a().agent} is in control</span>
                  </div>
                  <IconButton title="Activity" active={activityOpen()} onClick={(event) => { event.stopPropagation(); toggleActivity(); }}>
                    <IconList />
                  </IconButton>
                  <button class="btn" onClick={() => currentSpace() && act({ type: "agentHandOff", id: currentSpace()!.id, reason: "manual_takeover" })}>
                    Take over
                  </button>
                  <button class="btn agent-pill-stop" onClick={() => currentSpace() && act({ type: "agentCompleteSpace", id: currentSpace()!.id })}>
                    Stop
                  </button>
                </>
              }
            >
              <span class="agent-pill-dot" />
              <div class="agent-pill-text">
                <span class="agent-pill-title">{currentSpace()?.name}</span>
                <span class="agent-pill-sub">
                  {a().reason === "manual_takeover" ? "You're in control" : `${a().agent} is waiting for you`}
                </span>
              </div>
              <IconButton title="Activity" active={activityOpen()} onClick={(event) => { event.stopPropagation(); toggleActivity(); }}>
                <IconList />
              </IconButton>
              <button class="btn primary" onClick={() => currentSpace() && act({ type: "agentTakeOver", id: currentSpace()!.id })}>
                Give back to {a().agent}
              </button>
              <button class="btn agent-pill-stop" onClick={() => currentSpace() && act({ type: "agentCompleteSpace", id: currentSpace()!.id })}>
                Stop
              </button>
            </Show>
            <Show when={activityOpen() && activitySpace() === state.currentSpace}>
              <div class="agent-activity-panel" data-overlay onClick={(event) => event.stopPropagation()}>
                <h3 class="agent-activity-panel-title">Activity</h3>
                <AgentActivity entries={agentActivity[state.currentSpace] ?? []} />
              </div>
            </Show>
          </div>
        )}
      </Show>
    </>
  );
}

/** Personal-profile approval cards; fixed-position like the password prompt. */
export function AgentPrompts() {
  return (
    <Show when={prompts().length > 0}>
      <div class="agent-prompts">
        <For each={prompts()}>
          {(p) => (
            <div class="agent-prompt" data-overlay role="dialog" aria-label="Personal profile access"
              onKeyDown={(e) => {
                if (e.key !== "Escape") return;
                e.stopPropagation();
                answer(p.id, false);
              }}>
              <div class="prompt-context"><IconBot /> Approval needed</div>
              <strong class="page-prompt-title">Let <bdi>{p.agent}</bdi> use your Personal profile?</strong>
              <div class="agent-prompt-text">
                <span><IconUser /> Personal</span>
                <bdi>{p.task}</bdi>
              </div>
              <div class="page-prompt-subtitle">This task can use sites where you’re already signed in.</div>
              <div class="agent-prompt-actions">
                <button class="btn" onClick={() => answer(p.id, false)}>
                  Deny
                </button>
                <button class="btn primary" onClick={() => answer(p.id, true)}>
                  Allow this task
                </button>
              </div>
            </div>
          )}
        </For>
      </div>
    </Show>
  );
}
