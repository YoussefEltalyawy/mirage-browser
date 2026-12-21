import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { bookmarkOp, on, type SavedSplit, type Split } from "../ipc";
import { matchesQuery } from "../managerUtils";
import { activeSplit, currentSpace, tabById } from "../store";
import { IconTrash } from "./icons";
import { closeMenu, reopenMenu, type MenuItem } from "./Menu";
import { Button, Group, IconButton, TextInput } from "./ui";
import "./saved-splits.css";

function profile() {
  const space = currentSpace();
  if (!space || space.private || space.agent || space.profile?.startsWith("agent-")) return null;
  return space.profile ?? "";
}

function pageLabel(raw: string): string {
  try {
    let url = new URL(raw);
    const src = url.origin === "https://mirage.pdf" && url.searchParams.get("src");
    if (src) url = new URL(src);
    if (src || url.protocol === "file:") {
      const file = url.pathname.split("/").pop();
      if (file) return decodeURIComponent(file);
    }
    return url.host.replace(/^www\./, "") || raw;
  } catch {
    return raw;
  }
}

function SplitPreview(p: { left: string; right: string; ratio: number }) {
  const initial = (label: string) => Array.from(label.trim())[0]?.toUpperCase();
  return (
    <span class="split-mini" aria-hidden="true" style={{ "grid-template-columns": `${p.ratio}fr ${1 - p.ratio}fr` }}>
      <span>{initial(p.left)}</span>
      <span>{initial(p.right)}</span>
    </span>
  );
}

function SplitNameForm(p: { split: Split; returnFocus?: HTMLElement }) {
  const left = () => pageLabel(tabById(p.split.left)?.url ?? "");
  const right = () => pageLabel(tabById(p.split.right)?.url ?? "");
  const percent = () => Math.round(p.split.ratio * 100);
  const [name, setName] = createSignal(`${left()} + ${right()}`.slice(0, 120));
  const close = () => {
    closeMenu();
    p.returnFocus?.focus();
  };
  return (
    <form class="split-name-form" aria-label="Save split to Bookmarks" onKeyDown={(event) => {
      if (event.key === "Escape" && !event.isComposing) {
        event.stopPropagation();
        close();
      }
    }} onSubmit={(event) => {
      event.preventDefault();
      if (!name().trim()) return;
      bookmarkOp("saveSplit", { name: name().trim(), left: p.split.left, right: p.split.right });
      close();
    }}>
      <strong>Save split to Bookmarks</strong>
      <SplitPreview left={left()} right={right()} ratio={p.split.ratio} />
      <div class="split-legend">
        <span title={left()}><bdi>{left()}</bdi>{percent()}%</span>
        <span title={right()}><bdi>{right()}</bdi>{100 - percent()}%</span>
      </div>
      <label>
        Split name
        <TextInput value={name()} onInput={setName} placeholder="Split name" ref={(el) => {
          el.maxLength = 120;
          requestAnimationFrame(() => {
            if (!el.isConnected) return;
            el.focus();
            el.select();
          });
        }} />
      </label>
      <div class="split-name-actions">
        <Button variant="ghost" onClick={close}>Cancel</Button>
        <Button type="submit" variant="primary" disabled={!name().trim()}>Save</Button>
      </div>
    </form>
  );
}

export function saveSplitItem(returnFocus?: HTMLElement): MenuItem {
  const current = activeSplit();
  const split = current && { ...current };
  const ready = (id: number) => /^(https?:|file:|mirage:\/\/(settings|history|downloads|bookmarks))/.test(tabById(id)?.url ?? "");
  return {
    label: "Save split…",
    disabled: profile() === null || !split || !ready(split.left) || !ready(split.right),
    onSelect: () => {
      if (split) reopenMenu([{ custom: () => <SplitNameForm split={split} returnFocus={returnFocus} /> }]);
    },
  };
}

export function SavedSplits(p: { query: string }) {
  let library: HTMLDivElement | undefined;
  const [pairs, setPairs] = createSignal<SavedSplit[]>([]);
  const entries = createMemo(() => pairs().map((pair) => ({
    ...pair, leftLabel: pageLabel(pair.left), rightLabel: pageLabel(pair.right),
  })));
  const matches = createMemo(() => entries().filter((pair) =>
    matchesQuery(p.query, pair.name, pair.left, pair.right, pair.leftLabel, pair.rightLabel)));

  onCleanup(on("bookmarks", (message) => {
    if (message.profile !== profile()) return;
    const focused = document.activeElement;
    const row = focused?.closest<HTMLElement>(".saved-split");
    if (!row || !library?.contains(row)) {
      setPairs(message.splits ?? []);
      return;
    }
    // Refreshes replace the rows. Keep the same control, or move to a neighbour after deletion.
    const index = matches().findIndex((pair) => pair.id === Number(row.dataset.id));
    const search = library.closest(".bookmarks-page")?.querySelector<HTMLInputElement>(".mgr-search input");
    setPairs(message.splits ?? []);
    if (!library.isConnected) return search?.focus();
    const sameRow = library.querySelector(`[data-id="${row.dataset.id}"]`);
    const control = focused?.matches(".m-iconbtn") ? ".m-iconbtn" : ".saved-split-open";
    const rows = library.querySelectorAll<HTMLButtonElement>(".saved-split-open");
    const next = sameRow?.querySelector<HTMLButtonElement>(control) ?? rows[index] ?? rows[index - 1];
    (next ?? search)?.focus();
  }));
  const activeProfile = createMemo(profile);
  createEffect(() => {
    setPairs([]);
    if (activeProfile() !== null) bookmarkOp("list");
  });

  const move = (event: KeyboardEvent, index: number) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const rows = library?.querySelectorAll<HTMLButtonElement>(".saved-split-open");
    if (!rows?.length) return;
    const keys: Record<string, number> = { ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: rows.length - 1 };
    if (!Object.hasOwn(keys, event.key)) return;
    event.preventDefault();
    rows[keys[event.key]]?.focus();
  };

  return (
    <Show when={matches().length}>
      <div class="saved-splits" ref={library}>
        <Group title="Saved splits" actions={<span class="split-count" role="status">{matches().length} saved</span>}>
          <For each={matches()}>{(pair, index) => {
            const percent = Math.round(pair.ratio * 100);
            const { leftLabel: left, rightLabel: right } = pair;
            return (
              <div class="saved-split" data-id={pair.id}>
                <button type="button" class="saved-split-open" onClick={() => bookmarkOp("openSplit", { id: pair.id })}
                  onKeyDown={(event) => move(event, index())}
                  aria-label={`Open ${pair.name} side by side, left ${left} ${percent}%, right ${right} ${100 - percent}%`}
                  title={`${pair.left}\n${pair.right}`}>
                  <SplitPreview left={left} right={right} ratio={pair.ratio} />
                  <span class="bm-meta">
                    <bdi class="bm-name">{pair.name}</bdi>
                    <span class="split-sites"><bdi>{left}</bdi><bdi>{right}</bdi></span>
                  </span>
                  <span class="saved-split-ratio">{percent} / {100 - percent}</span>
                </button>
                <IconButton title={`Delete saved split ${pair.name}`} onClick={() => bookmarkOp("removeSplit", { id: pair.id })}>
                  <IconTrash />
                </IconButton>
              </div>
            );
          }}</For>
        </Group>
      </div>
    </Show>
  );
}
