import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { bookmarkOp, type Bookmark } from "../ipc";
import { activeTab, bookmarks, bookmarksPanelOpen, currentSpace, openBookmarksPage, setBookmarksPanelOpen } from "../store";
import { IconEdit, IconGlobe, IconPlus, IconStar, IconTrash } from "./icons";
import { Button, IconButton, SearchField, TextInput } from "./ui";
import { SavedSplits } from "./SavedSplits";

const PANEL_N = 7;

export function bookmarkHost(url: string): string {
  if (url.toLowerCase().startsWith("javascript:")) return "Runs code on the current page";
  try {
    const u = new URL(url);
    if (u.protocol === "mirage:") return url.replace(/\/+$/, "");
    if (u.protocol === "file:") return decodeURIComponent(u.pathname.split("/").pop() || "Local file");
    return u.host.replace(/^www\./, "") || url;
  } catch {
    return url;
  }
}

function openBookmark(bookmark: Bookmark, newTab = false) {
  bookmarkOp("open", { id: bookmark.id, newTab });
  setBookmarksPanelOpen(false);
}

function BookmarkRow(p: { bookmark: Bookmark; compact?: boolean; onEdit?: (b: Bookmark) => void; onRemove?: (b: Bookmark) => void }) {
  const b = () => p.bookmark;
  return (
    <div
      class="bm-row"
      classList={{ compact: !!p.compact }}
      title={b().bookmarklet ? `${b().title} — bookmarklet` : b().url}
      onClick={(event) => openBookmark(b(), event.ctrlKey || event.metaKey)}
      onAuxClick={(event) => {
        if (event.button !== 1) return;
        event.preventDefault();
        openBookmark(b(), true);
      }}
    >
      <span class="bm-icon" classList={{ js: b().bookmarklet }}>
        <Show when={b().bookmarklet} fallback={<IconGlobe />}><span>JS</span></Show>
      </span>
      <span class="bm-meta">
        <span class="bm-name">{b().title}</span>
        <span class="bm-url">{bookmarkHost(b().url)}</span>
      </span>
      <Show when={p.onEdit}>
        <IconButton title="Edit bookmark" onClick={(event) => { event.stopPropagation(); p.onEdit?.(b()); }}>
          <IconEdit />
        </IconButton>
      </Show>
      <Show when={p.onRemove}>
        <IconButton title="Delete bookmark" onClick={(event) => { event.stopPropagation(); p.onRemove?.(b()); }}>
          <IconTrash />
        </IconButton>
      </Show>
    </div>
  );
}

/** Anchored quick panel under the navigation-bar bookmarks button. */
export function BookmarksPanel() {
  const [closing, setClosing] = createSignal(false);
  const [render, setRender] = createSignal(false);
  createEffect(() => {
    if (bookmarksPanelOpen()) {
      setRender(true);
      setClosing(false);
    } else if (render()) {
      setClosing(true);
      const timer = setTimeout(() => {
        setRender(false);
        setClosing(false);
      }, 110);
      onCleanup(() => clearTimeout(timer));
    }
  });
  const close = () => setBookmarksPanelOpen(false);
  const currentBookmark = () => bookmarks().find((item) => item.url === activeTab()?.url);
  const toggleCurrent = () => {
    bookmarkOp("toggle");
    close();
  };
  return (
    <Show when={render()}>
      <div class="bm-panel" classList={{ closing: closing() }} data-overlay>
        <div class="bm-panel-head">
          <span>Bookmarks</span>
          <IconButton title={currentBookmark() ? "Remove current page from bookmarks" : "Bookmark current page"} onClick={toggleCurrent} disabled={!activeTab()}>
            <IconPlus />
          </IconButton>
        </div>
        <Show when={activeTab()}>
          <div class="bm-current" classList={{ saved: !!currentBookmark() }} onClick={toggleCurrent}>
            <span class="bm-current-star"><IconStar filled={!!currentBookmark()} /></span>
            <span class="bm-meta">
              <span class="bm-name">{activeTab()?.title || bookmarkHost(activeTab()?.url ?? "")}</span>
              <span class="bm-url">{currentBookmark() ? "Saved — click to remove" : "Click to bookmark this page"}</span>
            </span>
          </div>
        </Show>
        <Show when={bookmarks().length} fallback={<div class="bm-panel-empty">No bookmarks yet</div>}>
          <div class="bm-panel-list">
            <For each={bookmarks().slice(0, PANEL_N)}>{(bookmark) => <BookmarkRow bookmark={bookmark} compact />}</For>
          </div>
        </Show>
        <div class="bm-panel-foot">
          <button type="button" class="m-btn ghost" style={{ width: "100%", "justify-content": "center" }} onClick={() => { close(); openBookmarksPage(); }}>
            Manage bookmarks
          </button>
        </div>
      </div>
    </Show>
  );
}

/** Navigation-bar button + panel; works in both sidebar and in-page navigation layouts. */
export default function BookmarksButton() {
  const currentBookmark = () => bookmarks().find((item) => item.url === activeTab()?.url);
  const unavailable = () => !!(currentSpace()?.private || currentSpace()?.agent);
  return (
    <Show when={!unavailable()}>
      <div class="bm-wrap">
        <button
          class="icon-btn bm-btn"
          classList={{ on: bookmarksPanelOpen() || !!currentBookmark() }}
          title="Bookmarks"
          onClick={() => setBookmarksPanelOpen(!bookmarksPanelOpen())}
        >
          <IconStar filled={!!currentBookmark()} />
        </button>
        <BookmarksPanel />
      </div>
    </Show>
  );
}

/** Full-page bookmarks manager (mirage://bookmarks). */
export function BookmarksPage() {
  const [query, setQuery] = createSignal("");
  const [editing, setEditing] = createSignal<{ id: number | null } | null>(null);
  const [title, setTitle] = createSignal("");
  const [url, setUrl] = createSignal("");

  const filtered = createMemo(() => {
    const q = query().trim().toLowerCase();
    if (!q) return bookmarks();
    return bookmarks().filter((bookmark) => `${bookmark.title}\n${bookmark.url}`.toLowerCase().includes(q));
  });

  const startAdd = () => {
    setEditing({ id: null });
    setTitle("");
    setUrl("");
  };
  const startEdit = (bookmark: Bookmark) => {
    setEditing({ id: bookmark.id });
    setTitle(bookmark.title);
    setUrl(bookmark.url);
  };
  const save = () => {
    if (!url().trim()) return;
    const id = editing()?.id;
    if (id == null) bookmarkOp("add", { title: title(), url: url() });
    else bookmarkOp("update", { id, title: title(), url: url() });
    setEditing(null);
  };
  const remove = (bookmark: Bookmark) => bookmarkOp("remove", { id: bookmark.id });

  return (
    <div class="history-page bookmarks-page" data-overlay>
      <div class="history-col">
        <div class="history-head">
          <h1 class="history-title">Bookmarks</h1>
          <SearchField pill width={260} value={query()} onInput={setQuery} placeholder="Search bookmarks" />
          <Button icon={<IconPlus />} onClick={startAdd}>Add</Button>
        </div>
        <Show when={editing()}>
          <div class="bm-editor">
            <TextInput value={title()} onInput={setTitle} placeholder="Name" autofocus />
            <TextInput value={url()} onInput={setUrl} placeholder="https://example.com or javascript:…" mono />
            <div class="bm-editor-actions">
              <Button variant="primary" disabled={!url().trim()} onClick={save}>{editing()?.id == null ? "Add bookmark" : "Save"}</Button>
              <Button variant="ghost" onClick={() => setEditing(null)}>Cancel</Button>
            </div>
            <p class="bm-editor-hint">Use a <code>javascript:</code> URL for a bookmarklet. It runs in the active web page when clicked.</p>
          </div>
        </Show>
        <SavedSplits query={query()} />
        <div class="bm-list">
          <For
            each={filtered()}
            fallback={<div class="history-empty">{query() ? "No matches" : "No bookmarks yet"}</div>}
          >
            {(bookmark) => <BookmarkRow bookmark={bookmark} onEdit={startEdit} onRemove={remove} />}
          </For>
        </div>
      </div>
    </div>
  );
}
