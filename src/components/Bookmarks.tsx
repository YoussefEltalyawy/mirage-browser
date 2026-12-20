import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { bookmarkOp, on, type Bookmark } from "../ipc";
import { activeTab, bookmarks, bookmarksPanelOpen, currentProfileKey, currentSpace, isBookmarksTab, openBookmarksPage, setBookmarksPanelOpen } from "../store";
import { IconEdit, IconGlobe, IconPlus, IconStar, IconTrash } from "./icons";
import { Button, IconButton, Select, TextInput } from "./ui";
import { ManagerSearch } from "./ManagerSearch";
import { SavedSplits } from "./SavedSplits";
import { bookmarkAddress, matchesQuery } from "../managerUtils";
import { showToast } from "../toast";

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
          <Show when={b().bookmarklet} fallback={<IconGlobe />}><span>JS</span></Show>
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
    <div class="history-page bookmarks-page" data-overlay onKeyDown={(e) => {
      if (e.key === "Escape" && !saving() && (editing() || deleting())) {
        e.stopPropagation();
        cancel();
      }
    }}>
      <Show when={!currentSpace()?.private && !currentSpace()?.agent} fallback={
        <div class="history-empty" role="status">Open a personal Space to manage bookmarks.</div>
      }>
        <div class="history-col">
          <div class="history-head">
            <h1 class="history-title">Bookmarks</h1>
            <Button icon={<IconPlus />} disabled={!!editing()} onClick={() => startEdit()}>Add bookmark</Button>
          </div>
          <div class="mgr-tools">
            <ManagerSearch value={query()} onInput={(v) => { setDeleting(null); setQuery(v); }}
              primary={isBookmarksTab} ref={(el) => (search = el)} placeholder="Search names or addresses" />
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
          <Show when={bookmarks().length}>
            <p role="status" class="mgr-count">{filtered().length} of {bookmarks().length} bookmarks</p>
          </Show>
          <div class="bm-list">
            <For each={filtered()} fallback={
              <div class="history-empty" role="status">
                <Show when={query()} fallback="No bookmarks yet. Save a page with the star in the toolbar.">
                  <p>No matching bookmarks</p>
                  <Button onClick={() => { setQuery(""); search.focus(); }}>Clear search</Button>
                </Show>
              </div>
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
