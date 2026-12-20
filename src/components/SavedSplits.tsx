import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { bookmarkOp, on, type SavedSplit, type Split } from "../ipc";
import { activeSplit, currentSpace, tabById } from "../store";
import { IconSplit, IconTrash } from "./icons";
import { closeMenu, reopenMenu, type MenuItem } from "./Menu";
import { Button, Group, IconButton, TextInput } from "./ui";
import "./saved-splits.css";

function profile() {
  const space = currentSpace();
  if (!space || space.private || space.agent || space.profile?.startsWith("agent-")) return null;
  return space.profile ?? "";
}

function SplitNameForm(p: { split: Split }) {
  const [name, setName] = createSignal("");
  return (
    <form class="split-name-form" onSubmit={(event) => {
      event.preventDefault();
      if (!name().trim()) return;
      bookmarkOp("saveSplit", { name: name().trim(), left: p.split.left, right: p.split.right });
      closeMenu();
    }}>
      <label>
        Save split to Bookmarks
        <TextInput value={name()} onInput={setName} placeholder="Split name" autofocus ref={(el) => el.maxLength = 120} />
      </label>
      <div>
        <Button variant="ghost" onClick={closeMenu}>Cancel</Button>
        <Button type="submit" variant="primary" disabled={!name().trim()}>Save</Button>
      </div>
    </form>
  );
}

export function saveSplitItem(): MenuItem {
  const current = activeSplit();
  const split = current && { ...current };
  const ready = (id: number) => /^(https?:|file:|mirage:\/\/(settings|history|downloads|bookmarks))/.test(tabById(id)?.url ?? "");
  return {
    label: "Save split…",
    disabled: profile() === null || !split || !ready(split.left) || !ready(split.right),
    onSelect: () => {
      if (split) reopenMenu([{ custom: () => <SplitNameForm split={split} /> }]);
    },
  };
}

function pageLabel(raw: string): string {
  try {
    const url = new URL(raw);
    if (url.origin === "https://mirage.pdf") return url.searchParams.get("src") || raw;
    if (url.protocol === "file:") return decodeURIComponent(url.pathname.split("/").pop() || raw);
    return url.host.replace(/^www\./, "") || raw;
  } catch {
    return raw;
  }
}

export function SavedSplits(p: { query: string }) {
  const [pairs, setPairs] = createSignal<SavedSplit[]>([]);
  onCleanup(on("bookmarks", (message) => {
    if (message.profile === profile()) setPairs(message.splits ?? []);
  }));
  const activeProfile = createMemo(profile);
  createEffect(() => {
    setPairs([]);
    if (activeProfile() !== null) bookmarkOp("list");
  });
  const matches = createMemo(() => {
    const query = p.query.trim().toLowerCase();
    return pairs().filter((pair) => !query || [pair.name, pair.left, pair.right, pageLabel(pair.left), pageLabel(pair.right)]
      .some((value) => value.toLowerCase().includes(query)));
  });

  return (
    <Show when={matches().length}>
      <div class="saved-splits">
        <Group title="Saved splits">
          <For each={matches()}>{(pair) => {
            const percent = Math.round(pair.ratio * 100);
            return (
              <div class="saved-split">
                <button type="button" class="saved-split-open" onClick={() => bookmarkOp("openSplit", { id: pair.id })}
                  aria-label={`Open ${pair.name} side by side`} title={`${pair.left}\n${pair.right}`}>
                  <span class="bm-icon"><IconSplit /></span>
                  <span class="bm-meta">
                    <span class="bm-name">{pair.name}</span>
                    <span class="bm-url">{pageLabel(pair.left)} · {pageLabel(pair.right)}</span>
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
