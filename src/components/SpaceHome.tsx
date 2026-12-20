import { createMemo, createSignal, For, onMount, Show } from "solid-js";
import { act, actTyped, bookmarkOp, type Bookmark, type Space } from "../ipc";
import { artwork, customize, favoriteLimit, favoriteLinks, firstGlyph, firstVisit, homeBookmarks, homeKey, homePreferences } from "../spaceHome";
import { bookmarkProfile, bookmarks, commandOpen, openBookmarksPage, overviewOpen, state } from "../store";
import { bookmarkHost } from "./Bookmarks";
import { IconCheck, IconClose, IconEdit, IconForward, IconGlobe, IconMask, IconMirage, IconPlus, IconStar } from "./icons";
import { Button, IconButton, Kbd, SearchField, Switch } from "./ui";
import "./space-home.css";

const colors = [
  [262, "Violet"], [200, "Sky"], [152, "Mint"], [24, "Apricot"],
  [340, "Rose"], [46, "Honey"], [0, "Red"], [180, "Teal"],
] as const;

function Tour(p: { space: Space; close: () => void; replay: boolean }) {
  const [step, setStep] = createSignal(0);
  let panel!: HTMLElement;
  onMount(() => {
    if (p.replay) panel.focus();
  });
  const steps = [
    { title: "Welcome to Mirage", text: () => `You’re in ${p.space.name}. Each Space keeps its own tabs and Home. Use + in the sidebar to create another.` },
    { title: "Search from anywhere", text: () => "Press Ctrl + T to search, open an address or switch tabs. Press Esc to go back." },
    { title: "Make this Space yours", text: () => "Use Customize to choose a Space icon, artwork and favorite bookmarks. Close your last tab to return here." },
  ];
  return (
    <section ref={panel} class="home-panel home-tour" aria-label="Mirage tour" tabIndex={-1}>
      <div aria-live="polite" aria-atomic="true">
        <strong>{steps[step()].title}</strong>
        <p>{steps[step()].text()}</p>
      </div>
      <div class="home-controls">
        <span>{step() + 1} of {steps.length}</span>
        <Button variant="ghost" onClick={p.close}>Skip tour</Button>
        <Button variant="primary" onClick={() => step() === steps.length - 1 ? p.close() : setStep(step() + 1)}>
          {step() === steps.length - 1 ? "Done" : "Next"}
        </Button>
      </div>
    </section>
  );
}

function Customize(p: { space: Space; items: Bookmark[]; favorites: Bookmark[]; close: () => void }) {
  const prefs = () => homePreferences(p.space);
  const [filter, setFilter] = createSignal("");
  const [limit, setLimit] = createSignal(50);
  const choices = createMemo(() => {
    const q = filter().trim().toLowerCase();
    return q ? p.items.filter((item) => (item.title + " " + item.url).toLowerCase().includes(q)) : p.items;
  });
  const toggleFavorite = (id: number) => {
    const ids = p.favorites.map((item) => item.id);
    customize(p.space, { favorites: ids.includes(id) ? ids.filter((i) => i !== id) : [...ids, id] });
  };
  let panel!: HTMLElement;
  onMount(() => panel.focus());
  return (
    <section ref={panel} class="home-panel home-customize" aria-label="Customize Home" tabIndex={-1}>
      <div class="home-controls">
        <strong>Customize Home</strong>
        <IconButton title="Done" onClick={p.close}><IconClose /></IconButton>
      </div>
      <div class="home-controls" role="group" aria-label="Space color">
        <span>Space color</span>
        <For each={colors}>
          {([hue, label]) => (
            <button class="home-swatch" style={{ "--color": hue }} title={label} aria-label={label}
              aria-pressed={p.space.hue === hue} onClick={() => act({ type: "updateSpace", id: p.space.id, hue })}>
              <Show when={p.space.hue === hue}><IconCheck /></Show>
            </button>
          )}
        </For>
      </div>
      <div class="home-controls" role="group" aria-label="Space icon">
        <span>Space icon</span>
        <For each={["", "✦", "☼", "☾", "♧", "◇"]}>
          {(icon) => (
            <button class="home-glyph" aria-label={icon || "Use initial"} aria-pressed={prefs().icon === icon}
              onClick={() => customize(p.space, { icon })}>
              {icon || firstGlyph(p.space.name).toUpperCase()}
            </button>
          )}
        </For>
        <input class="m-input" aria-label="Custom icon, one letter or emoji" placeholder="Custom" maxLength={24}
          value={prefs().icon} onFocus={(e) => e.currentTarget.select()}
          onInput={(e) => {
            if (e.isComposing) return;
            const icon = firstGlyph(e.currentTarget.value);
            e.currentTarget.value = icon;
            customize(p.space, { icon });
          }} />
      </div>
      <div class="home-controls">
        <span>Minimal mode</span>
        <Switch label="Minimal mode" checked={prefs().minimal} onChange={(minimal) => customize(p.space, { minimal })} />
      </div>
      <Show when={!prefs().minimal}>
        <div class="home-art-choices" role="group" aria-label="Artwork">
          <For each={artwork}>
            {(art) => (
              <button aria-pressed={prefs().art === art} onClick={() => customize(p.space, { art })}>
                <span class="home-scene" data-art={art} aria-hidden="true" />
                {art}
              </button>
            )}
          </For>
        </div>
        <div class="home-controls">
          <strong>Favorites · {p.favorites.length}/{favoriteLimit}</strong>
          <Show when={prefs().favorites}>
            <Button variant="ghost" onClick={() => customize(p.space, { favorites: undefined })}>Use first {favoriteLimit}</Button>
          </Show>
          <Button onClick={openBookmarksPage} icon={<IconPlus />}>Bookmarks</Button>
        </div>
        <Show when={p.items.length} fallback={<p>Add a website to Bookmarks to see it here.</p>}>
          <Show when={p.items.length > favoriteLimit}>
            <SearchField value={filter()} placeholder="Filter bookmarks" onInput={(value) => {
              setFilter(value);
              setLimit(50);
            }} />
          </Show>
          <div class="home-options">
            <For each={choices().slice(0, limit())} fallback={<p>No matching bookmarks</p>}>
              {(item) => {
                const selected = () => p.favorites.some((link) => link.id === item.id);
                return (
                  <label title={item.url}>
                    <input type="checkbox" checked={selected()} disabled={!selected() && p.favorites.length >= favoriteLimit}
                      onChange={() => toggleFavorite(item.id)} />
                    <span>{item.title || bookmarkHost(item.url)}</span>
                  </label>
                );
              }}
            </For>
            <Show when={choices().length > limit()}>
              <Button variant="ghost" onClick={() => setLimit((n) => n + 50)}>Show more bookmarks</Button>
            </Show>
          </div>
        </Show>
      </Show>
      <Button variant="primary" onClick={p.close}>Done</Button>
    </section>
  );
}

function PersonalHome(p: { space: Space }) {
  const prefs = () => homePreferences(p.space);
  const items = createMemo(() => homeBookmarks(p.space, bookmarkProfile(), bookmarks()));
  const favorites = createMemo(() => favoriteLinks(items(), prefs().favorites));
  const task = () => state.homeTask?.space === p.space.id ? state.homeTask : undefined;
  const [editing, setEditing] = createSignal(false);
  const [tour, setTour] = createSignal<"welcome" | "replay" | null>(state.focused && firstVisit() ? "welcome" : null);
  const [query, setQuery] = createSignal("");
  let search!: HTMLInputElement;
  const closePanel = () => {
    setEditing(false);
    setTour(null);
    search.focus();
  };
  onMount(() => {
    if (document.activeElement === document.body && !commandOpen() && !overviewOpen()) search.focus({ preventScroll: true });
  });
  return (
    <section class="space-home" aria-label="Space Home" onKeyDown={(event) => {
      if (event.key === "Escape" && !event.isComposing && (editing() || tour())) {
        event.stopPropagation();
        closePanel();
      }
    }}>
      <div class="home-body">
        <Show when={!prefs().minimal && prefs().art !== "None"}>
          <span class="home-scene" data-art={prefs().art} aria-hidden="true" />
        </Show>
        <h1>
          <Show when={prefs().icon}><span aria-hidden="true">{prefs().icon}</span></Show>
          <bdi>{p.space.name}</bdi>
        </h1>
        <form role="search" onSubmit={(event) => {
          event.preventDefault();
          const url = query().trim();
          if (url) actTyped({ type: "newTab", url });
        }}>
          <SearchField value={query()} onInput={setQuery} placeholder="Search or enter address"
            ref={(input) => {
              search = input;
              input.setAttribute("aria-label", "Search or enter address");
              input.autocomplete = "off";
            }} />
          <Show when={query().trim()} fallback={<span class="home-keys"><Kbd>Ctrl</Kbd><Kbd>T</Kbd></span>}>
            <button type="submit" class="m-iconbtn" aria-label="Go"><IconForward /></button>
          </Show>
        </form>
        <Show when={!editing()} fallback={<Customize space={p.space} items={items()} favorites={favorites()} close={closePanel} />}>
          <Show when={!prefs().minimal}>
            <Show when={favorites().length}>
              <nav class="home-links" aria-label="Favorite bookmarks">
                <For each={favorites()}>
                  {(item) => (
                    <button title={item.url} onClick={() => bookmarkOp("open", { id: item.id, newTab: true })}>
                      <span aria-hidden="true">{firstGlyph(bookmarkHost(item.url)).toUpperCase()}</span>
                      <bdi>{item.title || bookmarkHost(item.url)}</bdi>
                    </button>
                  )}
                </For>
              </nav>
            </Show>
            <Show when={task()}>
              {(page) => (
                <button class="home-continue" onClick={() => act({ type: "newTab", url: page().url })}>
                  <IconGlobe />
                  <span>
                    Continue · {bookmarkHost(page().url)}
                    <bdi>{page().title || bookmarkHost(page().url)}</bdi>
                  </span>
                  <IconForward />
                </button>
              )}
            </Show>
          </Show>
          <Show when={tour()}><Tour space={p.space} replay={tour() === "replay"} close={closePanel} /></Show>
          <footer>
            <Show when={!tour()}>
              <Button variant="ghost" onClick={() => setTour("replay")}>Replay tour</Button>
            </Show>
            <Show when={!prefs().minimal && !favorites().length}>
              <Button variant="ghost" icon={<IconStar />} onClick={openBookmarksPage}>Add favorites</Button>
            </Show>
            <Button variant="ghost" icon={<IconEdit />} onClick={() => {
              setTour(null);
              setEditing(true);
            }}>Customize</Button>
          </footer>
        </Show>
      </div>
    </section>
  );
}

export default function SpaceHome(p: { space: Space }) {
  // A new key also clears unsent searches and transient panels on profile/Space changes.
  return (
    <Show keyed when={homeKey(p.space)} fallback={
      <div class="empty">
        <span class="empty-mark"><Show when={p.space.private} fallback={<IconMirage />}><IconMask /></Show></span>
        <p class="empty-title">{p.space.private ? "Private Space" : "Mirage"}</p>
        <p class="empty-hint"><Kbd>Ctrl</Kbd> <Kbd>T</Kbd> to open a tab</p>
      </div>
    }>
      {(_key) => <PersonalHome space={p.space} />}
    </Show>
  );
}
