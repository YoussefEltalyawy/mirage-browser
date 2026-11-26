import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import { act, agentSettingsOp } from "../ipc";
import { agentsInfo, state } from "../store";
import { showToast } from "../toast";
import { IconCheck, IconClose, IconCopy, IconEdit, IconPlus, IconTrash } from "./icons";

const HINT = "Tell your agent to use the mirage-browser skill. Set MIRAGE_AGENT=<name> to give it its own profile.";

/** Two-step destructive action: first click arms, second click within the window fires. */
function useConfirm() {
  const [armed, setArmed] = createSignal<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const arm = (key: string, fn: () => void) => {
    if (armed() === key) {
      setArmed(null);
      clearTimeout(timer);
      fn();
    } else {
      setArmed(key);
      clearTimeout(timer);
      timer = setTimeout(() => setArmed(null), 3000);
    }
  };
  onCleanup(() => clearTimeout(timer));
  return { armed, arm };
}

export function AgentsSettings(p: { onClose: () => void }) {
  const info = () => agentsInfo();
  const [newName, setNewName] = createSignal("");
  const [renaming, setRenaming] = createSignal<string | null>(null);
  const [renameVal, setRenameVal] = createSignal("");
  const clearCf = useConfirm();
  const delCf = useConfirm();

  onMount(() => agentSettingsOp("refresh"));

  const createProfile = () => {
    const name = newName().trim();
    if (!name) return;
    agentSettingsOp("create", { name });
    setNewName("");
  };

  return (
    <>
      <div class="st-header">
        <div>
          <h1 class="st-title">AI Agents</h1>
          <p class="st-desc">Let AI coding agents drive Mirage in their own isolated browser profiles.</p>
        </div>
        <Show when={state.tabs.length > 0}>
          <button class="icon-btn" title="Close settings (Esc)" onClick={p.onClose}><IconClose /></button>
        </Show>
      </div>

      <section class="st-card">
        <div class="st-row-between">
          <div>
            <h2>Allow AI agents to connect</h2>
            <p class="st-sub">Agents connect over a local named pipe using the mirage-browser CLI. Turn this off to refuse all agent connections.</p>
          </div>
          <button
            type="button"
            class="pw-switch"
            role="switch"
            aria-checked={state.settings.agentsEnabled}
            classList={{ on: state.settings.agentsEnabled }}
            onClick={() => act({ type: "updateSettings", patch: { agentsEnabled: !state.settings.agentsEnabled } })}
          >
            <span class="pw-switch-knob" />
          </button>
        </div>
      </section>

      <section class="st-card">
        <div class="st-card-head">
          <h2>Setup</h2>
          <p>What agents need on this machine to drive Mirage.</p>
        </div>
        <div class="st-list">
          <div class="st-list-row" style={{ cursor: "default" }}>
            <div>
              <strong>mirage-browser CLI</strong>
              <span>{info()?.cliInstalled ? "Installed next to Mirage" : "Not found — reinstall Mirage to get it"}</span>
            </div>
            <span class="st-radio" classList={{ on: info()?.cliInstalled ?? false }} />
          </div>
          <div class="st-list-row" style={{ cursor: "default" }}>
            <div>
              <strong>Agent skill</strong>
              <span>{info()?.skillInstalled ? "Installed in ~/.agents/skills/mirage-browser" : "Not installed for your agents yet"}</span>
            </div>
            <Show
              when={info()?.skillInstalled}
              fallback={
                <button type="button" class="btn" onClick={() => agentSettingsOp("installSkill")}>
                  <IconPlus /> Install skill
                </button>
              }
            >
              <span class="st-radio on" />
            </Show>
          </div>
        </div>
        <div class="shot-dir-row" style={{ "margin-top": "10px" }}>
          <code class="shot-dir-path" title={HINT}>{HINT}</code>
          <button
            type="button"
            class="btn"
            onClick={() => navigator.clipboard.writeText(HINT).then(() => showToast("Hint copied"))}
          >
            <IconCopy /> Copy
          </button>
        </div>
      </section>

      <section class="st-card">
        <div class="st-card-head">
          <h2>Agent profiles</h2>
          <p>Each agent gets its own cookies, logins, and storage. Spaces an agent creates live in its profile.</p>
        </div>
        <Show
          when={(info()?.profiles.length ?? 0) > 0}
          fallback={<p class="st-sub" style={{ "margin": "4px 0 10px" }}>No agent profiles yet — one is created automatically the first time an agent connects.</p>}
        >
          <div class="st-list">
            <For each={info()?.profiles ?? []}>
              {(pr) => (
                <div class="st-list-row" style={{ cursor: "default" }}>
                  <Show
                    when={renaming() === pr.id}
                    fallback={
                      <div>
                        <strong>{pr.name}</strong>
                        <span>
                          {pr.id} · {pr.createdBy === "user" ? "created by you" : "created by agent"} · {pr.spaces} space{pr.spaces === 1 ? "" : "s"}
                        </span>
                      </div>
                    }
                  >
                    <input
                      value={renameVal()}
                      style={{ flex: "1", height: "28px", padding: "0 10px", "border-radius": "8px", border: "1px solid var(--card-edge)", background: "var(--field)", color: "var(--fg)", "font-size": "12.5px", outline: "none" }}
                      onInput={(e) => setRenameVal(e.currentTarget.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          agentSettingsOp("rename", { id: pr.id, name: renameVal().trim() });
                          setRenaming(null);
                        } else if (e.key === "Escape") setRenaming(null);
                      }}
                    />
                  </Show>
                  <div style={{ display: "flex", gap: "4px", "align-items": "center" }}>
                    <Show
                      when={renaming() === pr.id}
                      fallback={
                        <>
                          <button
                            type="button"
                            class="icon-btn sm"
                            title="Rename"
                            onClick={() => {
                              setRenaming(pr.id);
                              setRenameVal(pr.name);
                            }}
                          >
                            <IconEdit />
                          </button>
                          <button
                            type="button"
                            class="btn"
                            title="Clear cookies and site data for this profile"
                            classList={{ primary: clearCf.armed() === `clear-${pr.id}` }}
                            onClick={() => clearCf.arm(`clear-${pr.id}`, () => agentSettingsOp("clearData", { id: pr.id }))}
                          >
                            {clearCf.armed() === `clear-${pr.id}` ? "Confirm clear?" : "Clear data"}
                          </button>
                          <button
                            type="button"
                            class="icon-btn sm danger-icon"
                            title="Delete profile and its Spaces"
                            onClick={() => delCf.arm(`del-${pr.id}`, () => agentSettingsOp("delete", { id: pr.id }))}
                          >
                            <Show when={delCf.armed() === `del-${pr.id}`} fallback={<IconTrash />}><IconCheck /></Show>
                          </button>
                        </>
                      }
                    >
                      <button
                        type="button"
                        class="btn primary"
                        onClick={() => {
                          agentSettingsOp("rename", { id: pr.id, name: renameVal().trim() });
                          setRenaming(null);
                        }}
                      >
                        Save
                      </button>
                      <button type="button" class="icon-btn sm" onClick={() => setRenaming(null)}><IconClose /></button>
                    </Show>
                  </div>
                </div>
              )}
            </For>
          </div>
        </Show>
        <form
          class="pw-form-grid"
          style={{ "margin-top": "10px" }}
          onSubmit={(e) => {
            e.preventDefault();
            createProfile();
          }}
        >
          <label class="pw-field">
            <span>New agent profile name</span>
            <input
              type="text"
              placeholder="e.g. Claude Code"
              value={newName()}
              onInput={(e) => setNewName(e.currentTarget.value)}
            />
          </label>
          <div class="pw-form-foot" style={{ "justify-content": "flex-end" }}>
            <button type="submit" class="btn primary" disabled={!newName().trim()}>
              <IconPlus /> Create profile
            </button>
          </div>
        </form>
      </section>

      <section class="st-card">
        <div class="st-card-head">
          <h2>Active agent Spaces</h2>
          <p>Spaces an agent currently owns. Stopping returns the Space to you without closing it.</p>
        </div>
        <Show
          when={(info()?.spaces.length ?? 0) > 0}
          fallback={<p class="st-sub" style={{ "margin": "4px 0" }}>No agent Spaces right now.</p>}
        >
          <div class="st-list">
            <For each={info()?.spaces ?? []}>
              {(s) => (
                <div class="st-list-row" style={{ cursor: "default" }}>
                  <div>
                    <strong>{s.name}</strong>
                    <span>
                      {s.agent} · {s.status || "working"} · {s.ownership === "agentDelegatedToUser" ? "needs you" : "agent"}
                    </span>
                  </div>
                  <div style={{ display: "flex", gap: "4px", "align-items": "center" }}>
                    <button type="button" class="btn" onClick={() => act({ type: "switchSpace", id: s.id })}>
                      Show
                    </button>
                    <button
                      type="button"
                      class="btn"
                      title="Stop the agent; the Space stays open"
                      onClick={() => act({ type: "agentCompleteSpace", id: s.id })}
                    >
                      Stop
                    </button>
                  </div>
                </div>
              )}
            </For>
          </div>
        </Show>
      </section>
    </>
  );
}
