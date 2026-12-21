import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, actTyped, historyOp, nextHistoryRequestId, on, type HistoryHit } from "../ipc";
import { activeTab, historyAvailable, historyScope, openSettings, peek, requestPeek, state } from "../store";
import { IconGlobe, IconLock, IconSearch } from "./icons";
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

function looksLikeIpv4Address(q: string): boolean {
  const parts = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?::(\d+))?([/?#]\S*)?$/.exec(q);
  return !!parts
    && parts.slice(1, 5).every((part) => Number(part) <= 255)
    && (!parts[5] || Number(parts[5]) <= 65535);
}

function looksLikeAddress(q: string): boolean {
  return /^[a-z][\w+.-]*:/i.test(q)
    || /^(localhost|\[[\da-f:]+\])(:\d+)?([/?#]|$)/i.test(q)
    || looksLikeIpv4Address(q)
    || /^[^\s/.]+\.[^\s/.]{2,}(:\d+)?([/?#]\S*)?$/.test(q);
}

export function searchName(engine: string): string {
  switch (engine) {
    case "bing": return "Bing";
    case "duckduckgo": return "DuckDuckGo";
    case "brave": return "Brave";
    default: return "Google";
  }
}

type Suggestion = {
  key: string;
  kind: "default" | "history" | "search";
  title: string;
  subtitle?: string;
  value?: string;
  url?: string;
};

export default function Omnibox(p: { adaptive?: boolean }) {
  let input!: HTMLInputElement;
  const [focused, setFocused] = createSignal(false);
  const [newTab, setNewTab] = createSignal(false);
  const [value, setValue] = createSignal("");
  const [historyHits, setHistoryHits] = createSignal<HistoryHit[]>([]);
  const [searchHits, setSearchHits] = createSignal<string[]>([]);
  const [selected, setSelected] = createSignal(0);
  const [dismissed, setDismissed] = createSignal(false);
  let requestId = 0;
  let lastInputType = "";
  let autoCompletedValue: string | null = null;
  let requestedQuery = "";

  const currentUrl = () => realTabUrl(activeTab()?.url ?? "");
  const dropdownOpen = () =>
    focused() && !dismissed() && !!value().trim() && value().trim() !== currentUrl().trim();

  const open = (asNewTab: boolean) => {
    setNewTab(asNewTab);
    setValue(asNewTab ? "" : currentUrl());
    setDismissed(false);
    setSelected(0);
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

  createEffect(() => {
    historyScope();
    requestId = 0;
    autoCompletedValue = null;
    setValue("");
    setSelected(0);
  });

  createEffect(() => {
    const isFocused = focused();
    const query = value().trim();
    const current = currentUrl().trim();
    if (!isFocused || !query || query === current || dismissed() || !historyAvailable()) {
      requestId = 0;
      setHistoryHits([]);
      setSearchHits([]);
      return;
    }
    if (autoCompletedValue && query.toLowerCase() === autoCompletedValue.toLowerCase()) {
      autoCompletedValue = null;
      return;
    }
    requestId = 0;
    setHistoryHits([]);
    setSearchHits([]);
    const timer = window.setTimeout(() => {
      requestId = nextHistoryRequestId();
      requestedQuery = query;
      historyOp("suggest", { q: query, reqId: requestId });
    }, 150);
    onCleanup(() => window.clearTimeout(timer));
  });

  onCleanup(
    on("suggest", (message) => {
      if (message.reqId !== requestId) return;
      if (message.history) setHistoryHits(message.history);
      if (message.search) setSearchHits(message.search);
      const completion = message.inline;
      const typed = value();
      if (
        completion
        && lastInputType === "insertText"
        && focused()
        && !/\s/.test(typed)
        && completion.toLowerCase().startsWith(typed.trim().toLowerCase())
        && completion.length > typed.trim().length
        && requestedQuery.toLowerCase() === typed.trim().toLowerCase()
      ) {
        const caret = typed.length;
        autoCompletedValue = completion;
        input.value = completion;
        setValue(completion);
        requestAnimationFrame(() => {
          if (focused() && input.value === completion) input.setSelectionRange(caret, completion.length);
        });
      }
    }),
  );

  const submitText = (rawText: string) => {
    const text = rawText.trim();
    if (!text) return;
    const openNewTab = newTab() || !activeTab();
    setFocused(false);
    setDismissed(false);
    input.blur();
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
    if (/^(mirage:\/\/bookmarks|about:bookmarks)$/i.test(text)) {
      act({ type: "openInternal", url: "mirage://bookmarks" });
      return;
    }
    if (/^(mirage:\/\/history|about:history)$/i.test(text)) {
      act({ type: "openInternal", url: "mirage://history" });
      return;
    }
    actTyped(openNewTab ? { type: "newTab", url: text } : { type: "navigate", input: text });
  };

  const submit = (e: Event) => {
    e.preventDefault();
    submitText(value());
  };

  const rows = (): Suggestion[] => {
    if (!dropdownOpen()) return [];
    const query = value().trim();
    const address = looksLikeAddress(query);
    const engine = searchName(state.settings.search);
    return [
      {
        key: "default",
        kind: "default",
        title: address ? query : `${query} — Search ${engine}`,
        subtitle: address ? "Open address" : engine,
        value: query,
      },
      ...historyHits().map((hit, index) => ({
        key: `history-${index}-${hit.url}`,
        kind: "history" as const,
        title: hit.title || displayHost(hit.url),
        subtitle: displayHost(hit.url),
        url: hit.url,
      })),
      ...searchHits().map((hit, index) => ({
        key: `search-${index}-${hit}`,
        kind: "search" as const,
        title: hit,
        subtitle: `${engine} suggestion`,
        value: hit,
      })),
    ];
  };

  const choose = (row: Suggestion) => {
    const openNewTab = newTab() || !activeTab();
    if (row.kind === "history" && row.url) {
      setFocused(false);
      setDismissed(false);
      input.blur();
      historyOp("open", { url: row.url, newTab: openNewTab });
    } else {
      submitText(row.value ?? row.title);
    }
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
      <div class="omnibox-shell">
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
            onInput={(e) => {
              lastInputType = (e as InputEvent).inputType;
              autoCompletedValue = null;
              requestId = 0;
              setDismissed(false);
              setSelected(0);
              setHistoryHits([]);
              setSearchHits([]);
              setValue(e.currentTarget.value);
            }}
            onFocus={() => {
              setFocused(true);
              if (!newTab()) setValue(currentUrl());
              queueMicrotask(() => input?.select());
            }}
            onBlur={() => {
              setFocused(false);
              setDismissed(false);
              setNewTab(false);
              if (peek() && !document.querySelector(".sidebar-wrap:hover")) requestPeek(false);
            }}
            onKeyDown={(e) => {
              if (e.isComposing) return;
              const suggestions = rows();
              if (e.key === "Escape") {
                if (dropdownOpen()) {
                  e.preventDefault();
                  setDismissed(true);
                  setSelected(0);
                  return;
                }
                e.preventDefault();
                input.blur();
                act({ type: "focusContent" });
              } else if (dropdownOpen() && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
                e.preventDefault();
                const delta = e.key === "ArrowDown" ? 1 : -1;
                setSelected((current) => (current + delta + suggestions.length) % suggestions.length);
              } else if (dropdownOpen() && e.key === "Enter") {
                e.preventDefault();
                const row = suggestions[selected()];
                if (row) choose(row);
              } else if (dropdownOpen() && e.shiftKey && e.key === "Delete") {
                const row = suggestions[selected()];
                if (row?.kind === "history" && row.url) {
                  e.preventDefault();
                  historyOp("delete", { url: row.url });
                  setHistoryHits((hits) => hits.filter((hit) => hit.url !== row.url));
                }
              }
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
        <Show when={dropdownOpen()}>
          <div class="omni-suggest" data-overlay role="listbox" aria-label="Address suggestions">
            <For each={rows()}>
              {(row, index) => (
                <button
                  type="button"
                  class="omni-suggest-row"
                  classList={{ selected: selected() === index() }}
                  role="option"
                  aria-selected={selected() === index()}
                  onPointerDown={(e) => e.preventDefault()}
                  onPointerMove={() => setSelected(index())}
                  onClick={() => choose(row)}
                >
                  <span class="omni-suggest-icon">
                    <Show when={row.kind === "default" || row.kind === "search"} fallback={<IconGlobe />}>
                      <IconSearch />
                    </Show>
                  </span>
                  <span class="omni-suggest-label">
                    <span class="omni-suggest-title">{row.title}</span>
                    <Show when={row.subtitle}><span class="omni-suggest-subtitle">{row.subtitle}</span></Show>
                  </span>
                </button>
              )}
            </For>
          </div>
        </Show>
      </div>
    </Show>
  );
}
