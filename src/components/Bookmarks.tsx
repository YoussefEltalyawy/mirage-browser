import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { bookmarkOp, on, type Bookmark } from "../ipc";
import { activeTab, bookmarks, bookmarksPanelOpen, currentProfileKey, currentSpace, isBookmarksTab, openBookmarksPage, setBookmarksPanelOpen } from "../store";
import { IconEdit, IconGlobe, IconPlus, IconStar, IconTrash } from "./icons";
import { Button, IconButton, Select, TextInput } from "./ui";
import { ManagerSearch } from "./ManagerSearch";
import { SavedSplits } from "./SavedSplits";
import { bookmarkAddress, matchesQuery } from "../managerUtils";
import { showToast } from "../toast";
import "./manager-pages.css";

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

function BookmarkRow(p: {
  bookmark: Bookmark;
  compact?: boolean;
  onEdit?: (b: Bookmark) => void;
  onRemove?: (b: Bookmark) => void;
  disabled?: boolean;
}) {
  const b = () => p.bookmark;
  // Bookmarklets require an active web page. In the manager, open the editor.
  const editOnly = () => !p.compact && b().bookmarklet;
  const initial = createMemo(() => !p.compact && /^https?:/i.test(b().url)
    ? Array.from(bookmarkHost(b().url))[0]?.toUpperCase() : "");
  return (
    <div class="bm-row" classList={{ compact: !!p.compact }}>
      <button type="button" class="bm-open"
        title={b().bookmarklet ? b().title + " — bookmarklet" : b().url}
        disabled={editOnly() && p.disabled}
        onClick={(event) => {
          if (editOnly()) p.onEdit?.(b());
          else openBookmark(b(), event.ctrlKey || event.metaKey);
        }}
        onAuxClick={(event) => {
          if (event.button !== 1 || editOnly()) return;
          event.preventDefault();
          openBookmark(b(), true);
        }}>
        <span class="bm-icon" classList={{ js: b().bookmarklet }}>
          <Show when={b().bookmarklet} fallback={
            <Show when={initial()} fallback={<IconGlobe />}>
              <span class="library-initial" aria-hidden="true">{initial()}</span>
            </Show>
          }><span>JS</span></Show>
        </span>
        <span class="bm-meta">
          <span class="bm-name">{b().title}</span>
          <span class="bm-url">{editOnly() ? "Edit bookmarklet · Run from a web page" : bookmarkHost(b().url)}</span>
        </span>
      </button>
      <Show when={p.onEdit}>
        <IconButton title={"Edit " + b().title} disabled={p.disabled} onClick={() => p.onEdit?.(b())}>
          <IconEdit />
        </IconButton>
      </Show>
      <Show when={p.onRemove}>
        <IconButton title={"Delete " + b().title} disabled={p.disabled} onClick={() => p.onRemove?.(b())}>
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
          <button type="button" class="bm-current" classList={{ saved: !!currentBookmark() }} onClick={toggleCurrent}>
            <span class="bm-current-star"><IconStar filled={!!currentBookmark()} /></span>
            <span class="bm-meta">
              <span class="bm-name">{activeTab()?.title || bookmarkHost(activeTab()?.url ?? "")}</span>
              <span class="bm-url">{currentBookmark() ? "Saved — click to remove" : "Click to bookmark this page"}</span>
            </span>
          </button>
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
  const [sort, setSort] = createSignal("newest");
  const [editing, setEditing] = createSignal<{ id: number | null } | null>(null);
  const [deleting, setDeleting] = createSignal<Bookmark | null>(null);
  const [title, setTitle] = createSignal("");
  const [url, setUrl] = createSignal("");
  const [saving, setSaving] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  let search!: HTMLInputElement;
  let nameInput!: HTMLInputElement;
  let timer: ReturnType<typeof setTimeout>;
  const address = createMemo(() => bookmarkAddress(url()));
  const error = createMemo(() => {
    if (!url().trim()) return "";
    if (!address()) return /^javascript:/i.test(url().trim())
      ? "Enter a bookmarklet with up to 256 KB of code."
      : "Use a full web, file or Mirage URL, or a javascript: bookmarklet.";
    if (bookmarks().some((b) => b.id !== editing()?.id && b.url === address())) return "This address is already bookmarked.";
    return "";
  });
  const filtered = createMemo(() => {
    const items = bookmarks().filter((b) =>
      !query().trim() || matchesQuery(query(), b.title, b.url, b.bookmarklet ? "bookmarklet" : bookmarkHost(b.url)));
    if (sort() === "name") return items.sort((a, b) => a.title.localeCompare(b.title));
    if (sort() === "site") return items.sort((a, b) => bookmarkHost(a.url).localeCompare(bookmarkHost(b.url)));
    return items.sort((a, b) => b.createdAt - a.createdAt || b.id - a.id);
  });

  const startEdit = (b?: Bookmark) => {
    setDeleting(null);
    setTitle(b?.title ?? "");
    setUrl(b?.url ?? "");
    setFailure("");
    setEditing({ id: b?.id ?? null });
    requestAnimationFrame(() => nameInput?.focus());
  };
  const dismiss = () => {
    clearTimeout(timer);
    setSaving(false);
    setEditing(null);
    setDeleting(null);
    setTitle("");
    setUrl("");
    setFailure("");
  };
  createEffect(() => {
    currentProfileKey();
    dismiss();
    setQuery("");
  });
  onCleanup(() => clearTimeout(timer));
  onCleanup(on("bookmarks", (m) => {
    if (!saving() || !editing()) return;
    if (m.profile != null && m.profile !== (currentProfileKey() ?? "")) return;
    const id = editing()!.id;
    const found = m.items.some((b) => (id == null || b.id === id) && b.url === address()
      && (!title().trim() || b.title === title().trim()));
    if (!found) return;
    dismiss();
    setQuery("");
    showToast(id == null ? "Bookmark added" : "Bookmark updated");
    search.focus();
  }));

  const save = (event: Event) => {
    event.preventDefault();
    setFailure("");
    if (saving() || !address() || error() || !editing()) return;
    const id = editing()!.id;
    setSaving(true);
    timer = setTimeout(() => {
      setSaving(false);
      setFailure("Save could not be confirmed. Check the address and try again.");
    }, 5000);
    bookmarkOp(id == null ? "add" : "update", { id, title: title().trim(), url: address() });
  };
  const cancel = () => {
    dismiss();
    search.focus();
  };

  return (
    <div class="history-page bookmarks-page library-page" data-overlay onKeyDown={(e) => {
      if (e.key === "Escape" && !saving() && (editing() || deleting())) {
        e.stopPropagation();
        cancel();
      }
    }}>
      <Show when={!currentSpace()?.private && !currentSpace()?.agent} fallback={
        <div class="history-empty" role="status">Open a personal Space to manage bookmarks.</div>
      }>
        <div class="history-col">
          <header class="library-head">
            <span class="library-mark" aria-hidden="true"><IconStar /></span>
            <div class="library-heading">
              <h1>Bookmarks</h1>
              <span role="status">
                <Show when={query().trim()}>{filtered().length} of </Show>
                {bookmarks().length} saved {bookmarks().length === 1 ? "page" : "pages"}
              </span>
            </div>
            <Button icon={<IconPlus />} disabled={!!editing()} onClick={() => startEdit()}>Add bookmark</Button>
          </header>
          <div class="mgr-tools">
            <ManagerSearch value={query()} onInput={(v) => { setDeleting(null); setQuery(v); }}
              primary={isBookmarksTab} ref={(el) => (search = el)} placeholder="Search bookmarks" />
            <Select ariaLabel="Sort bookmarks" value={sort()} onChange={setSort} options={[
              { value: "newest", label: "Newest first" },
              { value: "name", label: "Name A–Z" },
              { value: "site", label: "By site" },
            ]} />
          </div>
          <Show when={editing()}>
            <form class="bm-editor" onSubmit={save} autocomplete="off">
              <fieldset disabled={saving()}>
                <legend>{editing()?.id == null ? "New bookmark" : "Edit bookmark"}</legend>
                <label>Name
                  <TextInput ref={(el) => (nameInput = el)} value={title()}
                    onInput={(v) => { setFailure(""); setTitle(v); }} placeholder="Optional" />
                </label>
                <label>Address
                  <TextInput value={url()} onInput={(v) => { setFailure(""); setUrl(v); }}
                    placeholder="https://example.com" mono />
                </label>
              </fieldset>
              <Show when={error() || failure()}>
                <div role="alert" class="mgr-error">{error() || failure()}</div>
              </Show>
              <p class="bm-editor-hint">
                A <code>javascript:</code> bookmarklet runs code on the open web page when you select it from Bookmarks.
              </p>
              <div class="bm-editor-actions">
                <Button variant="ghost" disabled={saving()} onClick={cancel}>Cancel</Button>
                <Button variant="primary" type="submit" disabled={!address() || !!error() || saving()}>
                  {saving() ? "Saving…" : editing()?.id == null ? "Add bookmark" : "Save changes"}
                </Button>
              </div>
            </form>
          </Show>
          <SavedSplits query={query()} />
          <div class="bm-list">
            <For each={filtered()} fallback={
              <Show when={!editing()}>
                <div class="library-empty" role="status">
                  <svg class="library-art" viewBox="0 0 196 108" aria-hidden="true">
                    <path class="art-trail" d="M15 67C9 39 72 29 101 30s89 14 78 30q-10 15-42 12" />
                    <path class="art-shade" d="m65 31 44-13q5-1 6 4l15 53-47 14q-5 2-7-4L61 38q-1-5 4-7Z" />
                    <g class="art-paper">
                      <rect x="76" y="22" width="49" height="65" rx="6" />
                      <path d="M84 23v63m7-23h24m-24 7h17" opacity=".5" />
                    </g>
                    <path class="art-accent art-shade" d="M95 22v30l9-7 9 7V22Z" />
                    <path class="art-accent" d="M145 16q0 8 8 8-8 0-8 8 0-8-8-8 8 0 8-8ZM40 69v8m-4-4h8" />
                    <path d="M48 90h90m6 0h9" opacity=".35" />
                  </svg>
                  <Show when={query().trim()} fallback={
                    <>
                      <h2>No bookmarks yet</h2>
                      <p>Use the star in the toolbar to save a page, or add a bookmark by address.</p>
                    </>
                  }>
                    <h2>No matching bookmarks</h2>
                    <Button onClick={() => { setQuery(""); search.focus(); }}>Clear search</Button>
                  </Show>
                </div>
              </Show>
            }>
              {(bookmark) => (
                <Show when={deleting()?.id === bookmark.id} fallback={
                  <BookmarkRow bookmark={bookmark} onEdit={startEdit} onRemove={setDeleting} disabled={!!editing()} />
                }>
                  <div class="mgr-confirm">
                    <span role="alert">Delete “{bookmark.title}”?</span>
                    <Button variant="ghost" onClick={cancel}>Cancel</Button>
                    <Button variant="danger" onClick={() => {
                      bookmarkOp("remove", { id: bookmark.id });
                      cancel();
                    }}>Delete bookmark</Button>
                  </div>
                </Show>
              )}
            </For>
          </div>
        </div>
      </Show>
    </div>
  );
}
