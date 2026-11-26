// Agent task-space chrome: personal-profile approval prompts, the takeover overlay,
// the hand-off banner, and the animated mouse highlight. All coordinates for the
// highlight are page CSS px, which map 1:1 onto .content (same window DPI).
import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, on, send } from "../ipc";
import { currentSpace, state } from "../store";
import { showToast } from "../toast";

interface AgentPrompt {
  id: number;
  agent: string;
  task: string;
}

const [prompts, setPrompts] = createSignal<AgentPrompt[]>([]);
const [highlight, setHighlight] = createSignal<{ space: number; x: number; y: number } | null>(null);

const answer = (id: number, allow: boolean) => {
  setPrompts((ps) => ps.filter((p) => p.id !== id));
  send({ kind: "agentPromptResult", id, allow });
};

let hlTimer: number | undefined;

/** Registers the host->UI agent message handlers; call once from App. */
export function useAgentEvents() {
  const offs = [
    on("agentPrompt", (m) => setPrompts((ps) => (ps.some((p) => p.id === m.id) ? ps : [...ps, m]))),
    on("agentHighlight", (m) => {
      setHighlight({ space: m.space, x: m.x, y: m.y });
      clearTimeout(hlTimer);
      hlTimer = window.setTimeout(() => setHighlight(null), 1700);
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

/** Rendered inside .content so it lines up with the page viewport exactly. */
export function AgentSurface() {
  const agent = () => currentSpace()?.agent;
  const delegated = () => agent()?.ownership === "agentDelegatedToUser";
  const working = () => agent()?.ownership === "agent";
  const hl = () => (highlight() && highlight()!.space === state.currentSpace ? highlight()! : null);
  return (
    <>
      <Show when={delegated() && agent()}>
        <div class="agent-banner" data-overlay>
          <span class="agent-banner-text">{agent()!.agent} needs you in this Space</span>
          <button
            class="btn primary"
            onClick={() => currentSpace() && act({ type: "agentTakeOver", id: currentSpace()!.id })}
          >
            Give back to {agent()!.agent}
          </button>
        </div>
      </Show>
      <Show when={working() && !delegated()}>
        <div class="agent-overlay" data-overlay>
          <div class="agent-overlay-card">
            <span class="agent-overlay-agent">{agent()!.agent}</span>
            <span class="agent-overlay-status">{agent()!.status || "is working"}</span>
            <button
              class="btn"
              onClick={() => currentSpace() && act({ type: "agentHandOff", id: currentSpace()!.id, reason: "manual_takeover" })}
            >
              Take over
            </button>
          </div>
        </div>
      </Show>
      <Show when={hl()}>
        {(h) => <div class="agent-hl" style={{ left: `${h().x}px`, top: `${h().y}px` }} />}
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
            <div class="agent-prompt" data-overlay>
              <div class="agent-prompt-text">
                <strong>{p.agent}</strong> wants to use your Personal profile (your logins) for “{p.task}”
              </div>
              <div class="agent-prompt-actions">
                <button class="btn" onClick={() => answer(p.id, false)}>
                  Deny
                </button>
                <button class="btn primary" ref={(el) => requestAnimationFrame(() => el.focus())} onClick={() => answer(p.id, true)}>
                  Allow
                </button>
              </div>
            </div>
          )}
        </For>
      </div>
    </Show>
  );
}
