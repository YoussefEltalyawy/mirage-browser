import { createSignal, onCleanup, Show } from "solid-js";
import { act, on } from "../ipc";
import { activeTab, peek, setPeek, state } from "../store";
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

export default function Omnibox(p: { aside?: boolean }) {
  let input!: HTMLInputElement;
  const [focused, setFocused] = createSignal(false);
  const [newTab, setNewTab] = createSignal(false);
  const [value, setValue] = createSignal("");

  const open = (asNewTab: boolean) => {
    setNewTab(asNewTab);
    setValue(asNewTab ? "" : activeTab()?.url ?? "");
    setFocused(true);
    queueMicrotask(() => {
      input?.focus();
      input?.select();
    });
  };

  onCleanup(
    on("ui-action", (m) => {
      if (m.name !== "focus-omnibox") return;
      if (!state.settings.navInPage && state.sidebarCollapsed) setPeek(true);
      requestAnimationFrame(() => open(!activeTab()));
    }),
  );

  const submit = (e: Event) => {
    e.preventDefault();
    const text = value().trim();
    if (!text) return;
    setFocused(false);
    act(newTab() || !activeTab() ? { type: "newTab", url: text } : { type: "navigate", input: text });
  };

  const secure = () => activeTab()?.url.startsWith("https://") ?? false;
  const host = () => displayHost(activeTab()?.url ?? "");
  const title = () => {
    const t = activeTab();
    if (!t?.title) return "";
    const h = host();
    return t.title === h || t.title === t.url ? "" : t.title;
  };

  return (
    <Show
      when={!p.aside || focused() || !activeTab()}
      fallback={
        <button
          type="button"
          class="aside-url"
          classList={{ loading: !!activeTab()?.loading }}
          title={activeTab()?.url ?? ""}
          onClick={() => open(false)}
        >
          <span class="aside-host">{host()}</span>
          <Show when={title()}>
            <span class="aside-title">{title()}</span>
          </Show>
          <span class="omni-progress" />
        </button>
      }
    >
      <form class="omnibox" classList={{ focused: focused(), loading: !!activeTab()?.loading, aside: !!p.aside }} onSubmit={submit}>
        <span class="omni-icon">
          <Show when={!focused() && secure()} fallback={<IconSearch />}><IconLock /></Show>
        </span>
        <input
          ref={input}
          spellcheck={false}
          autocomplete="off"
          placeholder={newTab() ? "Open a new tab…" : "Search or enter URL"}
          value={focused() ? value() : host()}
          onInput={(e) => setValue(e.currentTarget.value)}
          onFocus={() => {
            setFocused(true);
            if (!newTab()) setValue(activeTab()?.url ?? "");
            queueMicrotask(() => input?.select());
          }}
          onBlur={() => {
            setFocused(false);
            setNewTab(false);
            if (peek() && !document.querySelector(".sidebar-wrap:hover")) setPeek(false);
          }}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            e.preventDefault();
            input.blur();
            act({ type: "focusContent" });
          }}
        />
        <Show when={focused() && newTab()}>
          <span class="omni-chip">New tab</span>
        </Show>
        <span class="omni-progress" />
      </form>
    </Show>
  );
}
