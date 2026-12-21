import { createSignal, For, onCleanup, Show } from "solid-js";
import { on, send, type HostMessages } from "../ipc";
import { activeSplit, activeTab, state } from "../store";
import { Button, TextInput } from "./ui";
import { IconGlobe, IconKey, IconLock, IconNewWindow } from "./icons";

type Prompt =
  | ({ view: "dialog" } & HostMessages["pageDialog"])
  | ({ view: "auth" } & HostMessages["authPrompt"])
  | ({ view: "external" } & HostMessages["externalPrompt"])
  | ({ view: "permission" } & HostMessages["permissionPrompt"]);

const [pending, setPending] = createSignal<Prompt[]>([]);

const upsert = (prompt: Prompt) =>
  setPending((items) => [...items.filter((item) => item.id !== prompt.id), prompt]);

const remove = (id: number) => setPending((items) => items.filter((item) => item.id !== id));

const tabVisible = (id: number) => {
  const active = activeTab();
  if (!active) return false;
  if (active.id === id) return true;
  const split = activeSplit();
  return (
    !!split &&
    (split.left === id || split.right === id) &&
    state.tabs.some((tab) => tab.id === id && tab.space === state.currentSpace)
  );
};

const visiblePrompts = () => pending().filter((prompt) => tabVisible(prompt.tab));

export const pagePromptsOpen = () => visiblePrompts().length > 0;

export function usePagePromptEvents() {
  const cleanups = [
    on("pageDialog", (message) => upsert({ view: "dialog", ...message })),
    on("authPrompt", (message) => upsert({ view: "auth", ...message })),
    on("externalPrompt", (message) => upsert({ view: "external", ...message })),
    on("permissionPrompt", (message) => upsert({ view: "permission", ...message })),
    on("pagePromptClosed", (message) => remove(message.id)),
  ];
  onCleanup(() => cleanups.forEach((cleanup) => cleanup()));
}

function permissionAction(permission: string) {
  switch (permission) {
    case "camera":
      return "use your camera";
    case "microphone":
      return "use your microphone";
    case "geolocation":
      return "know your location";
    case "notifications":
      return "show notifications";
    case "otherSensors":
      return "use other sensors";
    case "clipboardRead":
      return "read your clipboard";
    case "multipleDownloads":
      return "download multiple files";
    case "fileReadWrite":
      return "read and write files";
    case "localFonts":
      return "use local fonts";
    case "midiSysex":
      return "send and receive MIDI messages";
    case "windowManagement":
      return "manage windows";
    default:
      return "use this feature";
  }
}

function PromptCard(p: { prompt: Prompt }) {
  const [dialogText, setDialogText] = createSignal(
    p.prompt.view === "dialog" ? p.prompt.defaultText : "",
  );
  const [username, setUsername] = createSignal("");
  const [password, setPassword] = createSignal("");

  const answerDialog = (accept: boolean) => {
    if (p.prompt.view !== "dialog") return;
    send({ kind: "pageDialogResult", id: p.prompt.id, accept, text: dialogText() });
    remove(p.prompt.id);
  };

  const answerAuth = (cancel: boolean) => {
    if (p.prompt.view !== "auth") return;
    send({
      kind: "authPromptResult",
      id: p.prompt.id,
      cancel,
      username: username(),
      password: password(),
    });
    remove(p.prompt.id);
  };

  const answerExternal = (open: boolean) => {
    if (p.prompt.view !== "external") return;
    send({ kind: "externalPromptResult", id: p.prompt.id, open });
    remove(p.prompt.id);
  };

  const answerPermission = (allow: boolean) => {
    if (p.prompt.view !== "permission") return;
    send({ kind: "permissionPromptResult", id: p.prompt.id, allow });
    remove(p.prompt.id);
  };

  const cancel = () => {
    switch (p.prompt.view) {
      case "dialog":
        answerDialog(false);
        break;
      case "auth":
        answerAuth(true);
        break;
      case "external":
        answerExternal(false);
        break;
      case "permission":
        answerPermission(false);
        break;
    }
  };

  const primary = () => {
    switch (p.prompt.view) {
      case "dialog":
        answerDialog(true);
        break;
      case "auth":
        answerAuth(false);
        break;
      case "external":
        answerExternal(true);
        break;
      case "permission":
        answerPermission(true);
        break;
    }
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      cancel();
    } else if (event.key === "Enter" && event.target instanceof HTMLInputElement && !event.isComposing) {
      event.preventDefault();
      event.stopPropagation();
      primary();
    }
  };

  const dialog = () => (p.prompt.view === "dialog" ? p.prompt : null);
  const auth = () => (p.prompt.view === "auth" ? p.prompt : null);
  const external = () => (p.prompt.view === "external" ? p.prompt : null);
  const permission = () => (p.prompt.view === "permission" ? p.prompt : null);

  return (
    <div
      class="page-prompt-card"
      data-overlay
      role="dialog"
      aria-modal="true"
      onKeyDown={onKeyDown}
      ref={(el) => {
        requestAnimationFrame(() => {
          const focus =
            el.querySelector<HTMLInputElement>("input") ??
            el.querySelector<HTMLButtonElement>("button");
          focus?.focus();
        });
      }}
    >
      <div class="prompt-context">
        {auth() ? <><IconKey /> Site sign-in</>
          : permission() ? <><IconLock /> Site permission</>
          : external() ? <><IconNewWindow /> External link</>
          : <><IconGlobe /> Website message</>}
      </div>
      <Show when={dialog()}>
        {(message) => (
          <>
            <div class="page-prompt-title">
              {message().type === "beforeunload"
                ? "Leave site?"
                : `${message().origin || "This page"} says`}
            </div>
            <div class="page-prompt-message">
              {message().type === "beforeunload"
                ? "Changes you made may not be saved."
                : message().message}
            </div>
            <Show when={message().type === "prompt"}>
              <TextInput
                value={dialogText()}
                onInput={setDialogText}
                autofocus
              />
            </Show>
            <div class="page-prompt-actions">
              <Show
                when={message().type === "alert"}
                fallback={
                  <Show
                    when={message().type === "beforeunload"}
                    fallback={
                      <>
                        <Button onClick={() => answerDialog(false)}>Cancel</Button>
                        <Button variant="primary" onClick={() => answerDialog(true)}>
                          OK
                        </Button>
                      </>
                    }
                  >
                    <Button onClick={() => answerDialog(false)}>Stay</Button>
                    <Button variant="primary" onClick={() => answerDialog(true)}>
                      Leave
                    </Button>
                  </Show>
                }
              >
                <Button variant="primary" onClick={() => answerDialog(true)}>
                  OK
                </Button>
              </Show>
            </div>
          </>
        )}
      </Show>

      <Show when={auth()}>
        {(message) => (
          <>
            <div class="page-prompt-title">Sign in to {message().host || "this site"}</div>
            <Show when={message().realm}>
              <div class="page-prompt-subtitle">{message().realm}</div>
            </Show>
            <div class="page-prompt-fields">
              <TextInput value={username()} onInput={setUsername} placeholder="Username" autofocus />
              <TextInput
                value={password()}
                onInput={setPassword}
                placeholder="Password"
                type="password"
              />
            </div>
            <div class="page-prompt-actions">
              <Button onClick={() => answerAuth(true)}>Cancel</Button>
              <Button variant="primary" onClick={() => answerAuth(false)}>
                Sign in
              </Button>
            </div>
          </>
        )}
      </Show>

      <Show when={external()}>
        {(message) => (
          <>
            <div class="page-prompt-title">Open {message().scheme} link?</div>
            <div class="page-prompt-subtitle">
              Requested by {message().initiator || "this page"}
            </div>
            <div class="page-prompt-uri" title={message().uri}>
              {message().uri}
            </div>
            <div class="page-prompt-actions">
              <Button onClick={() => answerExternal(false)}>Cancel</Button>
              <Button variant="primary" onClick={() => answerExternal(true)}>
                Open
              </Button>
            </div>
          </>
        )}
      </Show>

      <Show when={permission()}>
        {(message) => (
          <>
            <div class="page-prompt-title">
              {message().origin || "This site"} wants to {permissionAction(message().permission)}
            </div>
            <div class="page-prompt-actions">
              <Button onClick={() => answerPermission(false)}>Block</Button>
              <Button variant="primary" onClick={() => answerPermission(true)}>
                Allow
              </Button>
            </div>
          </>
        )}
      </Show>
    </div>
  );
}

export default function PagePrompts() {
  return (
    <Show when={visiblePrompts().length > 0}>
      <div class="page-prompts">
        <For each={visiblePrompts()}>{(prompt) => <PromptCard prompt={prompt} />}</For>
      </div>
    </Show>
  );
}
