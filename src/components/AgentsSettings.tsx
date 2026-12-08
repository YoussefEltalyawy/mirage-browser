import { createSignal, For, onMount, Show } from "solid-js";
import { act, agentSettingsOp } from "../ipc";
import { agentActivity, agentsInfo, state } from "../store";
import { showToast } from "../toast";
import { AgentActivity } from "./AgentActivity";
import { IconCopy } from "./icons";
import { Button, Group, IconButton, Row, StatusText, Switch, TextInput, useInlineConfirm } from "./ui";

const HINT = "Tell your agent to use the mirage-browser skill. Set MIRAGE_AGENT=<name> to give it its own profile.";

/** Deterministic hue for a profile slug's avatar tile. */
function slugHue(slug: string): number {
  let h = 0;
  for (let i = 0; i < slug.length; i++) h = (h * 31 + slug.charCodeAt(i)) >>> 0;
  return h % 360;
}

function relativeTime(timestamp: number): string {
  const format = new Intl.RelativeTimeFormat("en", { numeric: "auto" });
  const seconds = (timestamp - Date.now()) / 1000;
  if (Math.abs(seconds) < 60) return format.format(Math.round(seconds), "second");
  const minutes = seconds / 60;
  if (Math.abs(minutes) < 60) return format.format(Math.round(minutes), "minute");
  const hours = minutes / 60;
  if (Math.abs(hours) < 24) return format.format(Math.round(hours), "hour");
  const days = hours / 24;
  if (Math.abs(days) < 7) return format.format(Math.round(days), "day");
  const weeks = days / 7;
  if (Math.abs(weeks) < 4.35) return format.format(Math.round(weeks), "week");
  const months = days / 30.4375;
  if (Math.abs(months) < 12) return format.format(Math.round(months), "month");
  return format.format(Math.round(days / 365.25), "year");
}

export function AgentsSettings() {
  const info = () => agentsInfo();
  const [newName, setNewName] = createSignal("");
  const [renaming, setRenaming] = createSignal<string | null>(null);
  const [renameVal, setRenameVal] = createSignal("");
  const cf = useInlineConfirm();
  const pastClearKey = "clear-past-agent-tasks";
  const pastClearArmed = () => cf.armedKey() === pastClearKey;
  const [activitySpace, setActivitySpace] = createSignal<number | null>(null);

  onMount(() => agentSettingsOp("recheck"));

  const createProfile = () => {
    const name = newName().trim();
    if (!name) return;
    agentSettingsOp("create", { name });
    setNewName("");
  };

  const toggleActivity = (id: number) => {
    if (activitySpace() === id) {
      setActivitySpace(null);
      return;
    }
    setActivitySpace(id);
    agentSettingsOp("activity", { id });
  };

  return (
    <>
      <Group>
        <Row
          label="Allow AI agents to connect"
          desc="Agents connect over a local named pipe using the mirage-browser CLI. Turn this off to refuse all agent connections."
        >
          <Switch
            checked={state.settings.agentsEnabled}
            onChange={(v) => act({ type: "updateSettings", patch: { agentsEnabled: v } })}
            label="Allow AI agents"
          />
        </Row>
      </Group>

      <Group
        title="Setup"
        note="What agents need on this machine to drive Mirage."
        actions={<Button variant="ghost" onClick={() => agentSettingsOp("recheck")}>Recheck</Button>}
      >
        <Show when={info()?.setup} fallback={<Row label="Checking…" />}>
          {(setup) => (
            <>
              <Row
                label="mirage-browser CLI"
                desc={setup().cli.ok ? "Installed next to Mirage" : "Not found — reinstall Mirage to get it"}
              >
                <Show
                  when={setup().cli.ok}
                  fallback={
                    <>
                      <StatusText tone="warn">Missing</StatusText>
                      <Button variant="primary" onClick={() => agentSettingsOp("getLatestMirage")}>Reinstall Mirage</Button>
                    </>
                  }
                >
                  <StatusText tone="ok">Installed</StatusText>
                </Show>
              </Row>
              <Row
                label="On PATH"
                desc={setup().onPath.ok
                  ? "New terminals can find mirage-browser."
                  : setup().onPath.detail.startsWith("Could not read")
                    ? setup().onPath.detail
                    : "Agents can't find mirage-browser in new terminals."}
              >
                <Show
                  when={setup().onPath.ok}
                  fallback={
                    <>
                      <StatusText tone="warn">Missing</StatusText>
                      <Button variant="primary" onClick={() => agentSettingsOp("fixPath")}>Fix</Button>
                    </>
                  }
                >
                  <StatusText tone="ok">OK</StatusText>
                </Show>
              </Row>
              <Row
                label="Bundled Node runtime"
                desc={setup().runtime.ok ? `Node ${setup().runtime.detail}` : "Reinstall Mirage or wait for the next update"}
              >
                <Show
                  when={setup().runtime.ok}
                  fallback={
                    <>
                      <StatusText tone="warn">Broken</StatusText>
                      <Button variant="primary" onClick={() => agentSettingsOp("getLatestMirage")}>Get latest Mirage</Button>
                    </>
                  }
                >
                  <StatusText tone="ok">OK</StatusText>
                </Show>
              </Row>
              <For each={setup().skills}>
                {(skill) => (
                  <Row label={`Skill for ${skill.app}`} desc={skill.dir}>
                    <Show when={skill.state === "installed"}>
                      <StatusText tone="ok">Installed</StatusText>
                    </Show>
                    <Show when={skill.state === "outdated"}>
                      <StatusText tone="warn">Update available</StatusText>
                      <Button onClick={() => agentSettingsOp("installSkill", { target: skill.app === "Claude Code" ? "claude" : "agents" })}>Update</Button>
                    </Show>
                    <Show when={skill.state === "missing"}>
                      <StatusText tone="warn">Not installed</StatusText>
                      <Button variant="primary" onClick={() => agentSettingsOp("installSkill", { target: skill.app === "Claude Code" ? "claude" : "agents" })}>Install</Button>
                    </Show>
                    <Show when={skill.state === "userOwned"}>
                      <StatusText tone="dim">Your own copy, left as is</StatusText>
                    </Show>
                    <Show when={skill.state === "appAbsent"}>
                      <StatusText tone="dim">Claude Code not found</StatusText>
                      <Button onClick={() => agentSettingsOp("installSkill", { target: "claude" })}>Install anyway</Button>
                    </Show>
                  </Row>
                )}
              </For>
            </>
          )}
        </Show>
        <Row label="Connect an agent" desc={<code class="m-mono-val" style={{ "white-space": "normal" }}>{HINT}</code>}>
          <IconButton title="Copy hint" onClick={() => navigator.clipboard.writeText(HINT).then(() => showToast("Hint copied"))}>
            <IconCopy />
          </IconButton>
        </Row>
      </Group>

      <Group title="Profiles" note="Each agent gets its own cookies, logins, and storage. Spaces an agent creates live in its profile.">
        <Show when={(info()?.profiles.length ?? 0) === 0}>
          <Row label="No agent profiles yet" desc="One is created automatically the first time an agent connects." />
        </Show>
        <For each={info()?.profiles ?? []}>
          {(pr) => {
            const clearKey = `clear-${pr.id}`;
            const delKey = `del-${pr.id}`;
            const armed = () => (cf.armedKey() === clearKey ? "clear" : cf.armedKey() === delKey ? "del" : null);
            return (
              <Row
                icon={
                  <span
                    class="m-monogram"
                    style={{
                      background: `oklch(0.45 0.06 ${slugHue(pr.id)} / 0.5)`,
                      color: "var(--m-text)",
                    }}
                  >
                    {pr.name.trim().charAt(0).toUpperCase()}
                  </span>
                }
                label={
                  renaming() === pr.id ? (
                    <TextInput
                      value={renameVal()}
                      onInput={setRenameVal}
                      autofocus
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          agentSettingsOp("rename", { id: pr.id, name: renameVal().trim() });
                          setRenaming(null);
                        } else if (e.key === "Escape") setRenaming(null);
                      }}
                    />
                  ) : (
                    pr.name
                  )
                }
                desc={
                  armed() === "clear" ? (
                    <span class="m-confirm-text">Clear cookies and site data for {pr.name}?</span>
                  ) : armed() === "del" ? (
                    <span class="m-confirm-text">Delete {pr.name} and its Spaces?</span>
                  ) : (
                    `${pr.spaces} space${pr.spaces === 1 ? "" : "s"} · created by ${pr.createdBy === "user" ? "you" : "agent"}`
                  )
                }
              >
                <Show
                  when={armed() === null}
                  fallback={
                    <>
                      <Button variant="ghost" onClick={() => cf.cancel()}>Cancel</Button>
                      <Button
                        variant="danger"
                        onClick={() => {
                          const which = armed();
                          cf.cancel();
                          if (which === "clear") agentSettingsOp("clearData", { id: pr.id });
                          else agentSettingsOp("delete", { id: pr.id });
                        }}
                      >
                        {armed() === "clear" ? "Clear data" : "Delete"}
                      </Button>
                    </>
                  }
                >
                  <Show when={renaming() !== pr.id}>
                    <span class="m-row-actions">
                      <Button
                        variant="ghost"
                        onClick={() => {
                          setRenaming(pr.id);
                          setRenameVal(pr.name);
                        }}
                      >
                        Rename
                      </Button>
                      <Button variant="ghost" onClick={() => cf.arm(clearKey, () => {})}>Clear data…</Button>
                      <Button variant="ghost" onClick={() => cf.arm(delKey, () => {})}>Delete…</Button>
                    </span>
                  </Show>
                </Show>
              </Row>
            );
          }}
        </For>
        <Row label="New profile">
          <TextInput
            value={newName()}
            onInput={setNewName}
            placeholder="New profile name"
            onKeyDown={(e) => {
              if (e.key === "Enter") createProfile();
            }}
          />
          <Button variant="primary" disabled={!newName().trim()} onClick={createProfile}>Create</Button>
        </Row>
      </Group>

      <Show when={(info()?.spaces.length ?? 0) > 0}>
        <Group title="Active spaces" note="Spaces an agent currently owns. Stopping returns the Space to you without closing it.">
          <For each={info()?.spaces ?? []}>
            {(s) => (
              <div class="m-agent-activity-task">
                <Row
                  icon={
                    <span
                      class="m-status-dot"
                      classList={{ waiting: s.ownership === "agentDelegatedToUser" }}
                      style={{
                        width: "8px",
                        height: "8px",
                        "border-radius": "50%",
                        background: s.ownership === "agentDelegatedToUser" ? "var(--m-warn)" : "var(--m-accent)",
                        animation: s.ownership === "agentDelegatedToUser" ? "none" : "m-pulse 1.6s ease-in-out infinite",
                        "flex-shrink": "0",
                      }}
                    />
                  }
                  label={s.name}
                  desc={`${s.agent} · ${s.status || (s.ownership === "agentDelegatedToUser" ? "needs you" : "working")}`}
                >
                  <Button onClick={() => act({ type: "switchSpace", id: s.id })}>Show</Button>
                  <Show when={s.activityCount > 0}>
                    <Button variant={activitySpace() === s.id ? "primary" : "ghost"} onClick={() => toggleActivity(s.id)}>Activity</Button>
                  </Show>
                  <Button variant="ghost" onClick={() => act({ type: "agentCompleteSpace", id: s.id })}>Stop</Button>
                </Row>
                <Show when={activitySpace() === s.id}>
                  <div class="m-agent-activity-inline">
                    <AgentActivity entries={agentActivity[s.id] ?? []} />
                  </div>
                </Show>
              </div>
            )}
          </For>
        </Group>
      </Show>

      <Show when={(info()?.past.length ?? 0) > 0}>
        <Group
          title="Past agent tasks"
          note="Removed automatically after 7 days."
          actions={
            <Button
              variant={pastClearArmed() ? "danger" : "ghost"}
              onClick={() => cf.arm(pastClearKey, () => agentSettingsOp("clearPast"))}
            >
              {pastClearArmed() ? "Confirm clear all" : "Clear all"}
            </Button>
          }
        >
          <For each={info()?.past ?? []}>
            {(s) => (
              <div class="m-agent-activity-task">
                <Row label={s.name} desc={`${s.profileName} · ${s.tabs} tabs · finished ${relativeTime(s.finishedAt)}`}>
                  <Button onClick={() => act({ type: "switchSpace", id: s.id })}>Show</Button>
                  <Show when={s.activityCount > 0}>
                    <Button variant={activitySpace() === s.id ? "primary" : "ghost"} onClick={() => toggleActivity(s.id)}>Activity</Button>
                  </Show>
                  <Button variant="ghost" onClick={() => act({ type: "deleteSpace", id: s.id })}>Delete</Button>
                </Row>
                <Show when={activitySpace() === s.id}>
                  <div class="m-agent-activity-inline">
                    <AgentActivity entries={agentActivity[s.id] ?? []} />
                  </div>
                </Show>
              </div>
            )}
          </For>
        </Group>
      </Show>
    </>
  );
}
