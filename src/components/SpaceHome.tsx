import { createMemo, createSignal, createUniqueId, For, onCleanup, onMount, Show } from "solid-js";
import { act, actTyped, bookmarkOp, type Bookmark, type Space } from "../ipc";
import { artwork, customize, favoriteLimit, favoriteLinks, firstGlyph, firstVisit, homeBookmarks, homeKey, homePreferences } from "../spaceHome";
import { bookmarkProfile, bookmarks, commandOpen, openBookmarksPage, overviewOpen, state } from "../store";
import { bookmarkHost } from "./Bookmarks";
import { IconBack, IconCheck, IconClose, IconEdit, IconForward, IconGlobe, IconMask, IconMirage, IconPlus, IconSearch, IconStar } from "./icons";
import { Button, IconButton, Kbd, SearchField, Switch } from "./ui";
import "./space-home.css";

const colors = [
  [262, "Violet"], [200, "Sky"], [152, "Mint"], [24, "Apricot"],
  [340, "Rose"], [46, "Honey"], [0, "Red"], [180, "Teal"],
] as const;

// Keep the sun and its reflection in the central 300 units. The same panorama
// crops from the sides for a narrow window, the preset swatches and Space cards.
export function HomeScene(p: { art: typeof artwork[number] }) {
  const id = createUniqueId();
  const paint = (name: string) => `url(#${id}-${name})`;
  const orbit = () => p.art === "Orbit";
  return (
    <span class="home-scene" data-art={p.art} aria-hidden="true">
      <Show when={p.art !== "None" && p.art !== "Afterglow"}>
        <svg viewBox="-1500 0 3000 300" preserveAspectRatio="xMidYMid slice">
          <defs>
            <linearGradient id={id + "-sky"} x2="0" y2="1">
              <stop stop-color="var(--zenith)" />
              <stop offset=".57" stop-color="var(--sky)" />
              <stop offset="1" stop-color="var(--horizon)" />
            </linearGradient>
            <radialGradient id={id + "-glow"}>
              <stop stop-color="var(--glow)" />
              <stop offset=".42" stop-color="var(--glow)" stop-opacity=".5" />
              <stop offset="1" stop-color="var(--glow)" stop-opacity="0" />
            </radialGradient>
            <linearGradient id={id + "-sun"} x2="0" y2="1">
              <stop stop-color="var(--light)" />
              <stop offset="1" stop-color="var(--glow)" />
            </linearGradient>
            <linearGradient id={id + "-water"} x2="0" y2="1">
              <stop stop-color="var(--sea)" />
              <stop offset="1" stop-color="var(--dusk)" />
            </linearGradient>
            <linearGradient id={id + "-ridge"} gradientUnits="userSpaceOnUse" x1="-380" y1="220" x2="360" y2="160">
              <stop stop-color="var(--dusk)" />
              <stop offset=".52" stop-color="var(--crest)" />
              <stop offset="1" stop-color="var(--dusk)" />
            </linearGradient>
            <linearGradient id={id + "-shore"} x2="0" y2="1">
              <stop stop-color="var(--deep)" />
              <stop offset="1" stop-color="var(--dusk)" />
            </linearGradient>
          </defs>
          <path fill={paint("sky")} d="M-1500 0H1500V152H-1500Z" />
          <ellipse cy="142" rx="440" ry="238" fill={paint("glow")} />
          <Show when={orbit()} fallback={
            <g fill="var(--light)" opacity=".29">
              <path d="M-510 101 Q-397 94 -347 95 T-213 100 Q-317 105 -510 101M-290 112 Q-191 105 -121 111Z" />
              <path d="M136 81 Q267 74 345 79 T490 83 Q393 87 136 81M80 91 Q159 86 219 91Z" />
            </g>
          }>
            <g fill="var(--light)">
              <path d="M-136 52l2 7 7 2-7 2-2 7-2-7-7-2 7-2ZM189 82l2 6 6 2-6 2-2 6-2-6-6-2 6-2Z" />
              <circle cx="-226" cy="93" r="2" /><circle cx="76" cy="27" r="1.6" />
              <circle cx="-72" cy="35" r="1.5" /><circle cx="295" cy="47" r="2.4" />
              <circle cx="-332" cy="41" r="2" /><circle cx="122" cy="103" r="1.4" />
              <circle cx="151" cy="45" r="8" opacity=".7" />
            </g>
          </Show>
          <g class="home-sun">
            <circle cy={orbit() ? 82 : 132} r={orbit() ? 46 : 76} fill={paint("sun")} />
            <Show when={orbit()}>
              <path d="M-46 82C-174 142 7 103 81 60Q123 34 38 55" stroke="var(--light)" stroke-width="3" fill="none" />
            </Show>
          </g>
          <path fill={paint("water")} d="M-1500 150Q0 146 1500 150V300H-1500Z" />
          <ellipse cy="189" rx="211" ry="41" fill={paint("glow")} opacity=".74" />
          <path class="home-reflection" fill={paint("sun")} opacity=".86" d="M-68 154Q0 151 68 154C98 159 13 162 42 167S88 173 38 176S-22 182 12 185S39 191 8 194S32 201 12 204Q-6 207 -27 203C-63 199 17 196 -25 191S-78 181 -42 177S-19 170 -49 167S-105 156 -68 154Z" />
          <path fill="var(--light)" opacity=".62" d="M-130 171q29-4 53 0q-29 3-53 0M82 162q21-3 55 0q-23 3-55 0M55 187q28-4 40 0q-14 3-40 0" />
          <path fill="var(--crest)" opacity=".64" d="M-1500 92C-930 97 -722 169 -499 125S-283 146 -171 139Q-118 139 -69 153H-1500ZM1500 94C743 156 640 70 477 110S294 111 191 133Q112 144 75 151H1500Z" />
          <path fill={paint("ridge")} d="M-1500 118C-836 215 -645 71 -486 141S-230 108 -84 180S104 194 227 156S355 178 545 128S1111 171 1500 100V300H-1500Z" />
          <Show when={p.art === "Tides"}>
            <path fill="var(--light)" opacity=".76" d="M-540 204Q-385 185 -322 204C-160 267 -158 159 -44 211S79 184 176 181Q258 179 390 233Q255 188 183 191C72 198 77 272 -52 216S-151 285 -321 210Q-390 190 -540 204Z" />
          </Show>
          <path fill={paint("shore")} d="M-1500 130C-938 48 -663 256 -521 183S-343 203 -251 215S-87 179 20 221S210 220 315 201S536 132 639 188S1154 56 1500 140V300H-1500Z" />
          <path class="home-bank" fill="var(--bank, var(--deep))" d="M-1500 166Q-813 157 -567 228C-343 292 -276 174 -125 229S71 257 211 224S416 302 623 217Q845 148 1500 162V301H-1500Z" />
        </svg>
      </Show>
    </span>
  );
}

function Tour(p: { space: Space; close: () => void; replay: boolean }) {
  const [step, setStep] = createSignal(0);
  let panel!: HTMLElement;
  onMount(() => {
    if (p.replay) panel.focus();
  });
  const steps = [
    {
      title: "Welcome to Mirage",
      icon: () => <img src="/mirage-icon.png" alt="" />,
      text: () => <>You’re in <bdi>{p.space.name}</bdi>. Select <Kbd>+</Kbd> in the sidebar to create another Space with its own tabs and favorites.</>,
    },
    {
      title: "Search from any tab",
      icon: IconSearch,
      text: () => <>Press <Kbd>Ctrl</Kbd> <Kbd>T</Kbd> to open an address, search the web or jump to another tab. Press <Kbd>Esc</Kbd> to return.</>,
    },
    {
      title: "Make this Space yours",
      icon: IconEdit,
      text: () => <>Choose Customize to change the landscape and pick favorite bookmarks. Close your last tab to return Home.</>,
    },
  ];
  return (
    <section ref={panel} class="home-panel home-tour" aria-label="Mirage tour" tabIndex={-1}>
      <div aria-live="polite" aria-atomic="true">
        <Show keyed when={steps[step()]}>
          {(page) => (
            <div class="home-tour-page">
              <span aria-hidden="true">{page.icon()}</span>
              <div>
                <strong>{page.title}</strong>
                <p>{page.text()}</p>
              </div>
            </div>
          )}
        </Show>
      </div>
      <div class="home-controls">
        <div class="home-progress" role="progressbar" aria-label="Tour step"
          aria-valuemin={1} aria-valuemax={steps.length} aria-valuenow={step() + 1}>
          <For each={steps}>{(_, i) => <span classList={{ current: step() === i() }} />}</For>
        </div>
        <Show when={step() < steps.length - 1}>
          <Button variant="ghost" onClick={p.close}>Skip tour</Button>
        </Show>
        <Show when={step() > 0}>
          <IconButton title="Previous step" onClick={() => setStep(step() - 1)}><IconBack /></IconButton>
        </Show>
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
                <HomeScene art={art} />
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

function LocalTime() {
  const [now, setNow] = createSignal(new Date());
  const time = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
  const date = new Intl.DateTimeFormat(undefined, { weekday: "long", month: "long", day: "numeric" });
  let timer: number;
  const refresh = () => {
    clearTimeout(timer);
    if (document.hidden) return;
    setNow(new Date());
    timer = window.setTimeout(refresh, 60000 - Date.now() % 60000);
  };
  onMount(() => {
    refresh();
    document.addEventListener("visibilitychange", refresh);
  });
  onCleanup(() => {
    clearTimeout(timer);
    document.removeEventListener("visibilitychange", refresh);
  });
  return <time class="home-time">{time.format(now())} · {date.format(now())}</time>;
}

function PersonalHome(p: { space: Space }) {
  const prefs = () => homePreferences(p.space);
  const items = createMemo(() => homeBookmarks(p.space, bookmarkProfile(), bookmarks()));
  const favorites = createMemo(() => favoriteLinks(items(), prefs().favorites));
  const task = () => state.homeTask?.space === p.space.id ? state.homeTask : undefined;
  const [editing, setEditing] = createSignal(false);
  const [tour, setTour] = createSignal<"welcome" | "replay" | null>(state.focused && firstVisit() ? "welcome" : null);
  const [query, setQuery] = createSignal("");
  let home!: HTMLElement;
  let search!: HTMLInputElement;
  const closePanel = () => {
    setEditing(false);
    setTour(null);
    home.scrollTop = 0;
    search.focus();
  };
  onMount(() => {
    if (document.activeElement === document.body && !commandOpen() && !overviewOpen()) search.focus({ preventScroll: true });
  });
  return (
    <section ref={home} class="space-home" classList={{ scenic: !prefs().minimal && prefs().art === "Afterglow" }}
      aria-label="Space Home" onKeyDown={(event) => {
      if (event.key === "Escape" && !event.isComposing && (editing() || tour())) {
        event.stopPropagation();
        closePanel();
      }
    }}>
      <Show when={!prefs().minimal && prefs().art !== "None"}>
        <HomeScene art={prefs().art} />
      </Show>
      <div class="home-body" classList={{ "behind-launcher": commandOpen() }} inert={commandOpen()}>
        <header>
          <h1>
            <Show when={prefs().icon}><span aria-hidden="true">{prefs().icon}</span></Show>
            <bdi>{p.space.name}</bdi>
          </h1>
          <Show when={!prefs().minimal}><LocalTime /></Show>
        </header>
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
            <Show when={!prefs().minimal && !favorites().length}>
              <Button variant="ghost" icon={<IconStar />} onClick={openBookmarksPage}>Add favorites</Button>
            </Show>
            <Button variant="ghost" icon={<IconEdit />} onClick={() => {
              setTour(null);
              setEditing(true);
            }}>Customize</Button>
            <Show when={!tour()}>
              <Button variant="ghost" onClick={() => setTour("replay")}>Replay tour</Button>
            </Show>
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
