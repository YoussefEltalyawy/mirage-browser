import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { act, backend } from "../ipc";
import { activeTab } from "../store";
import { IconLock, IconSearch } from "./icons";

function displayHost(url: string): string {
  try {
    const u = new URL(url);
    if (u.protocol === "http:" || u.protocol === "https:") return u.host.replace(/^www\./, "");
    return url;
  } catch {
    return url;
  }
}

export default function Omnibox() {
  let input!: HTMLInputElement;
  const [focused, setFocused] = createSignal(false);
  const [newTab, setNewTab] = createSignal(false);
  const [value, setValue] = createSignal("");

  const open = (asNewTab: boolean) => {
    setNewTab(asNewTab);
    setValue(asNewTab ? "" : activeTab()?.url ?? "");
    input.focus();
    input.select();
  };

  onMount(async () => {
    const off = await backend.onUiAction((a) => open(a === "new-tab" || !activeTab()));
    onCleanup(off);
  });

  const submit = (e: Event) => {
    e.preventDefault();
    const text = value().trim();
    if (!text) return;
    act(newTab() || !activeTab() ? { type: "newTab", url: text } : { type: "navigate", input: text });
    input.blur();
  };

  const secure = () => activeTab()?.url.startsWith("https://") ?? false;

  return (
    <form class="omnibox" classList={{ focused: focused(), loading: !!activeTab()?.loading }} onSubmit={submit}>
      <span class="omni-icon">
        <Show when={!focused() && secure()} fallback={<IconSearch />}><IconLock /></Show>
      </span>
      <input
        ref={input}
        spellcheck={false}
        autocomplete="off"
        placeholder="Search or enter URL"
        value={focused() ? value() : displayHost(activeTab()?.url ?? "")}
        onInput={(e) => setValue(e.currentTarget.value)}
        onFocus={() => {
          setFocused(true);
          if (!newTab()) setValue(activeTab()?.url ?? "");
          queueMicrotask(() => input.select());
        }}
        onBlur={() => {
          setFocused(false);
          setNewTab(false);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") input.blur();
        }}
      />
      <span class="omni-progress" />
    </form>
  );
}
