import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { historyOp, nextHistoryRequestId, on, type HistoryVisit } from "../ipc";
import { IconGlobe, IconTrash } from "./icons";
import { openMenu } from "./Menu";
import { Button, IconButton, SearchField } from "./ui";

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
  const [loading, setLoading] = createSignal(false);
  let requestId = 0;
  let appendRequest = false;
  let scroller: HTMLDivElement | undefined;

  const load = (append: boolean) => {
    if (loading()) return;
    const before = append ? items().at(-1)?.time ?? null : null;
    if (!append) {
      setItems([]);
      setMore(false);
    }
    requestId = nextHistoryRequestId();
    appendRequest = append;
    setLoading(true);
    historyOp("list", { q: query().trim(), before, reqId: requestId });
  };

  createEffect(() => {
    query();
    requestId = 0;
    setLoading(false);
    setItems([]);
    setMore(false);
    const timer = window.setTimeout(() => load(false), 150);
    onCleanup(() => window.clearTimeout(timer));
  });

  onCleanup(
    on("historyList", (message) => {
      if (message.reqId !== requestId) return;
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
  };
  const clear = (range: "hour" | "day" | "week" | "all") => {
    historyOp("clear", { range });
    requestId = 0;
    setLoading(false);
    setItems([]);
    setMore(false);
    load(false);
  };
  const clearMenu = (event: MouseEvent) =>
    openMenu(event, [
      { label: "Last hour", onSelect: () => clear("hour") },
      { label: "Last 24 hours", onSelect: () => clear("day") },
      { label: "Last 7 days", onSelect: () => clear("week") },
      { separator: true },
      { label: "All time", danger: true, onSelect: () => clear("all") },
    ]);

  const onScroll = () => {
    if (!scroller || !more() || loading()) return;
    if (scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 140) load(true);
  };

  return (
    <div class="history-page" data-overlay ref={(el) => (scroller = el)} onScroll={onScroll}>
      <div class="history-col">
        <div class="history-head">
          <h1 class="history-title">History</h1>
          <SearchField pill width={260} value={query()} onInput={setQuery} placeholder="Search history" />
          <Button onClick={clearMenu}>Clear browsing history…</Button>
        </div>
        <For
          each={groups()}
          fallback={<div class="history-empty">{loading() ? "Loading history…" : query() ? "No matches" : "No history yet"}</div>}
        >
          {(group) => (
            <section>
              <div class="history-day">{group.label}</div>
              <For each={group.items}>
                {(item) => (
                  <div
                    class="history-row"
                    title={item.url}
                    onClick={(event) => open(item.url, event.ctrlKey || event.metaKey)}
                    onAuxClick={(event) => {
                      if (event.button !== 1) return;
                      event.preventDefault();
                      open(item.url, true);
                    }}
                  >
                    <span class="history-icon"><IconGlobe /></span>
                    <span class="history-meta">
                      <span class="history-name">{item.title || hostOf(item.url)}</span>
                      <span class="history-url">{hostOf(item.url)}</span>
                    </span>
                    <span class="history-time">{timeLabel(item.time)}</span>
                    <IconButton
                      title="Remove from history"
                      onClick={(event) => {
                        event.stopPropagation();
                        remove(item.url);
                      }}
                    >
                      <IconTrash />
                    </IconButton>
                  </div>
                )}
              </For>
            </section>
          )}
        </For>
        <Show when={loading() && items().length > 0}>
          <div class="history-loading">Loading…</div>
        </Show>
      </div>
    </div>
  );
}
