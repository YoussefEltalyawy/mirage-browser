import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { historyOp, nextHistoryRequestId, on, type HistoryVisit } from "../ipc";
import { IconGlobe, IconTrash } from "./icons";
import { openMenu } from "./Menu";
import { Button, IconButton } from "./ui";
import { ManagerSearch } from "./ManagerSearch";
import { historyAvailable, historyScope, isHistoryTab } from "../store";
import "./manager-pages.css";

function hostOf(url: string): string {
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch {
    return url;
  }
}

function dayLabel(time: number): string {
  const date = new Date(time);
  const day = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  const now = new Date();
  const todayDate = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const today = todayDate.getTime();
  if (day === today) return "Today";
  todayDate.setDate(todayDate.getDate() - 1);
  if (day === todayDate.getTime()) return "Yesterday";
  return date.toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric" });
}

function timeLabel(time: number): string {
  return new Date(time).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

export default function HistoryPage() {
  const [query, setQuery] = createSignal("");
  const [items, setItems] = createSignal<HistoryVisit[]>([]);
  const [more, setMore] = createSignal(false);
  const [loading, setLoading] = createSignal(true);
  const [failed, setFailed] = createSignal(false);
  const [confirmAll, setConfirmAll] = createSignal(false);
  let search!: HTMLInputElement;
  let timeout: number;
  let debounce: number;
  let requestId = 0;
  let appendRequest = false;
  let scroller: HTMLDivElement | undefined;

  const load = (append: boolean) => {
    window.clearTimeout(debounce);
    window.clearTimeout(timeout);
    setFailed(false);
    const before = append ? items().at(-1)?.time ?? null : null;
    if (!append) {
      setItems([]);
      setMore(false);
    }
    requestId = nextHistoryRequestId();
    appendRequest = append;
    setLoading(true);
    timeout = window.setTimeout(() => {
      requestId = 0;
      setLoading(false);
      setFailed(true);
    }, 10000);
    historyOp("list", { q: query().trim(), before, reqId: requestId });
  };

  createEffect(() => {
    historyScope();
    setQuery("");
    setConfirmAll(false);
  });
  createEffect(() => {
    historyScope();
    const text = query();
    requestId = 0;
    setLoading(true);
    setFailed(false);
    setItems([]);
    setMore(false);
    if (scroller) scroller.scrollTop = 0;
    if (!historyAvailable()) {
      setLoading(false);
      return;
    }
    debounce = window.setTimeout(() => load(false), text.trim() ? 150 : 0);
    onCleanup(() => {
      window.clearTimeout(debounce);
      window.clearTimeout(timeout);
    });
  });

  onCleanup(
    on("historyList", (message) => {
      if (!requestId || message.reqId !== requestId) return;
      window.clearTimeout(timeout);
      requestId = 0;
      setLoading(false);
      setMore(message.more);
      if (appendRequest) {
        setItems((current) => {
          const seen = new Set(current.map((item) => `${item.time}\n${item.url}`));
          return [...current, ...message.items.filter((item) => !seen.has(`${item.time}\n${item.url}`))];
        });
      } else {
        setItems(message.items);
      }
    }),
  );

  const groups = createMemo(() => {
    const grouped: { label: string; items: HistoryVisit[] }[] = [];
    for (const item of items()) {
      const label = dayLabel(item.time);
      let group = grouped[grouped.length - 1];
      if (!group || group.label !== label) {
        group = { label, items: [] };
        grouped.push(group);
      }
      group.items.push(item);
    }
    return grouped;
  });

  const open = (url: string, newTab: boolean) => historyOp("open", { url, newTab });
  const remove = (url: string) => {
    historyOp("delete", { url });
    setItems((current) => current.filter((item) => item.url !== url));
    // Discard older page results that may still contain the deleted URL.
    if (loading() || failed() || (!items().length && more())) load(items().length > 0);
  };
  const clear = (range: "hour" | "day" | "week" | "all") => {
    historyOp("clear", { range });
    setConfirmAll(false);
    load(false);
  };
  const clearMenu = (event: MouseEvent) =>
    openMenu(event, [
      { label: "Last hour", onSelect: () => clear("hour") },
      { label: "Last 24 hours", onSelect: () => clear("day") },
      { label: "Last 7 days", onSelect: () => clear("week") },
      { separator: true },
      { label: "All time", danger: true, onSelect: () => setConfirmAll(true) },
    ]);

  const onScroll = () => {
    if (!scroller || !more() || loading() || failed()) return;
    if (scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 140) load(true);
  };

  return (
    <div class="history-page library-page" data-overlay ref={(el) => (scroller = el)} onScroll={onScroll}
      onKeyDown={(event) => { if (event.key === "Escape") setConfirmAll(false); }}>
      <div class="history-col">
        <header class="library-head">
          <span class="library-mark" aria-hidden="true">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <path d="M3 5v5h5M3.4 10a9 9 0 1 1 .7 6M12 7v5l3.5 2" />
            </svg>
          </span>
          <div class="library-heading">
            <h1>History</h1>
            <span role="status">
              <Show when={historyAvailable() && !loading() && !failed()} fallback={failed() || !historyAvailable() ? "History unavailable" : "Loading visits…"}>
                {items().length}{more() ? "+" : ""} {items().length === 1 && !more() ? "visit" : "visits"}
                {query().trim() ? " found" : " in this profile"}
              </Show>
            </span>
          </div>
          <Show when={historyAvailable()}><Button icon={<IconTrash />} onClick={clearMenu}>Clear history…</Button></Show>
        </header>
        <Show when={historyAvailable()}><div class="mgr-tools">
          <ManagerSearch primary={isHistoryTab} value={query()} onInput={setQuery}
            ref={(el) => (search = el)} placeholder="Search history" />
        </div></Show>
        <Show when={confirmAll()}>
          <div class="mgr-confirm">
            <span role="alert">Clear all browsing history in this profile?</span>
            <Button variant="ghost" onClick={() => setConfirmAll(false)}>Cancel</Button>
            <Button variant="danger" onClick={() => clear("all")}>Clear all history</Button>
          </div>
        </Show>
        <For each={groups()} fallback={
          <Show when={!loading() && !failed()}>
            <div class="library-empty" role="status">
              <svg class="library-art" viewBox="0 0 196 108" aria-hidden="true">
                <path class="art-trail" d="M12 60q5-10 21-5c13 4-3 17-2 3 1-22 77-49 125-29q24 10 26 24" />
                <circle class="art-shade" cx="102" cy="54" r="35" />
                <circle class="art-paper" cx="96" cy="52" r="34" />
                <path d="M96 24v4m28 24h-4m-24 28v-4M68 52h4" />
                <path class="art-accent" d="M96 34v18l13 8M149 50v10m-5-5h10M51 22v6m-3-3h6" />
                <circle class="art-accent" cx="96" cy="52" r="2.5" fill="currentColor" />
                <path d="M39 89h102m5 0h12M45 81h22m-9-7h7" opacity=".35" />
              </svg>
              <Show when={query().trim()} fallback={
                <>
                  <h2>{historyAvailable() ? "No history yet" : "History is off in this Space"}</h2>
                  <p>{historyAvailable() ? "Pages you visit in this profile will appear here, grouped by day." : "Switch to a regular Space to view saved visits."}</p>
                </>
              }>
                <h2>No matching visits</h2>
                <Button onClick={() => { setQuery(""); search.focus(); }}>Clear search</Button>
              </Show>
            </div>
          </Show>
        }>
          {(group) => (
            <section>
              <h2 class="library-day">{group.label}</h2>
              <For each={group.items}>
                {(item) => (
                  <div class="history-row">
                    <button type="button" class="history-open" title={item.url}
                      onClick={(event) => open(item.url, event.ctrlKey || event.metaKey)}
                      onAuxClick={(event) => {
                        if (event.button !== 1) return;
                        event.preventDefault();
                        open(item.url, true);
                      }}>
                      <span class="history-icon" aria-hidden="true">
                        <Show when={/^https?:/i.test(item.url)} fallback={<IconGlobe />}>
                          <span class="library-initial">{Array.from(hostOf(item.url))[0]?.toUpperCase()}</span>
                        </Show>
                      </span>
                      <span class="history-meta">
                        <span class="history-name">{item.title || hostOf(item.url)}</span>
                        <span class="history-url">{hostOf(item.url)}</span>
                      </span>
                      <span class="history-time">{timeLabel(item.time)}</span>
                    </button>
                    <IconButton title={"Remove all visits to " + (item.title || item.url)} onClick={() => remove(item.url)}>
                      <IconTrash />
                    </IconButton>
                  </div>
                )}
              </For>
            </section>
          )}
        </For>
        <Show when={loading()}>
          <div class="history-loading" aria-hidden="true">Loading history…</div>
        </Show>
        <Show when={failed()}>
          <div class="mgr-confirm">
            <span role="alert">History took too long to load.</span>
            <Button onClick={() => load(appendRequest)}>Try again</Button>
          </div>
        </Show>
        <Show when={more() && !loading() && !failed()}>
          <div class="history-loading"><Button onClick={() => load(true)}>Load older visits</Button></div>
        </Show>
      </div>
    </div>
  );
}
