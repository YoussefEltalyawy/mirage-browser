import { createSignal, onCleanup, Show } from "solid-js";
import { act, on } from "../ipc";
import { activeTab, openSettings, peek, requestPeek, state } from "../store";
import { IconLock, IconSearch } from "./icons";
import { OmniboxKeyButton } from "./Passwords";

export function realTabUrl(url: string): string {
  if (url.startsWith("https://mirage.pdf/")) {
    try {
      const src = new URL(url).searchParams.get("src");
      if (src) return src;
    } catch {
      /* ignore */
    }
  }
  return url;
}

function displayHost(rawUrl: string): string {
  const url = realTabUrl(rawUrl);
  try {
    const u = new URL(url);
    if (u.protocol === "http:" || u.protocol === "https:") return u.host.replace(/^www\./, "");
    if (u.protocol === "file:") {
      const name = decodeURIComponent(u.pathname.split("/").pop() || "");
      return name || "Local file";
    }
    return url;
  } catch {
    return url;
  }
}

export default function Omnibox(p: { adaptive?: boolean }) {
  let input!: HTMLInputElement;
  const [focused, setFocused] = createSignal(false);
  const [newTab, setNewTab] = createSignal(false);
  const [value, setValue] = createSignal("");

  const currentUrl = () => realTabUrl(activeTab()?.url ?? "");

  const open = (asNewTab: boolean) => {
    setNewTab(asNewTab);
    setValue(asNewTab ? "" : currentUrl());
    setFocused(true);
    queueMicrotask(() => {
      input?.focus();
      input?.select();
    });
  };

  onCleanup(
    on("ui-action", (m) => {
      if (m.name !== "focus-omnibox") return;
      if (!state.settings.navInPage && state.sidebarCollapsed) requestPeek(true);
      requestAnimationFrame(() => open(!activeTab()));
    }),
  );

  const submit = (e: Event) => {
    e.preventDefault();
    const text = value().trim();
    if (!text) return;
    setFocused(false);
    if (/^(mirage:\/\/settings|about:settings)$/i.test(text)) {
      openSettings("appearance");
      return;
    }
    if (/^(mirage:\/\/passwords|about:passwords)$/i.test(text)) {
      openSettings("passwords");
      return;
    }
    if (/^(mirage:\/\/agents|about:agents)$/i.test(text)) {
      openSettings("agents");
      return;
    }
    if (/^(mirage:\/\/screenshots|about:screenshots)$/i.test(text)) {
      openSettings("screenshots");
      return;
    }
    if (/^(mirage:\/\/downloads|about:downloads)$/i.test(text)) {
      act({ type: "openInternal", url: "mirage://downloads" });
      return;
    }
    act(newTab() || !activeTab() ? { type: "newTab", url: text } : { type: "navigate", input: text });
  };

  const secure = () => currentUrl().startsWith("https://") || currentUrl().startsWith("file:");
  const host = () => {
    const u = activeTab()?.url ?? "";
    if (u.startsWith("mirage://")) return u.replace(/\/+$/, "");
    return displayHost(u);
  };
  const title = () => {
    const t = activeTab();
    if (!t?.title) return "";
    const h = host();
    return t.title === h || t.title === currentUrl() ? "" : t.title;
  };

  return (
    <Show
      when={!p.adaptive || focused() || !activeTab()}
      fallback={
        <div class="adaptive-url-wrap">
          <button
            type="button"
            class="adaptive-url"
            classList={{ loading: !!activeTab()?.loading }}
            title={currentUrl()}
            onClick={() => open(false)}
          >
            <span class="adaptive-host">{host()}</span>
            <Show when={title()}>
              <span class="adaptive-title">{title()}</span>
            </Show>
            <span class="omni-progress" />
          </button>
          <OmniboxKeyButton />
        </div>
      }
    >
      <form class="omnibox" classList={{ focused: focused(), loading: !!activeTab()?.loading, adaptive: !!p.adaptive }} onSubmit={submit}>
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
            if (!newTab()) setValue(currentUrl());
            queueMicrotask(() => input?.select());
          }}
          onBlur={() => {
            setFocused(false);
            setNewTab(false);
            if (peek() && !document.querySelector(".sidebar-wrap:hover")) requestPeek(false);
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
        <Show when={!focused()}>
          <OmniboxKeyButton />
        </Show>
        <span class="omni-progress" />
      </form>
    </Show>
  );
}
