// Downloads UI: top-bar popover panel, the mirage://downloads page and the
// completion toast/badge wiring. Rows are shared between panel and page.
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { downloadOp, on, type DownloadEntry } from "../ipc";
import {
  downloads,
  downloadsDir,
  downloadsPanelOpen,
  openSettings,
  setDownloadsPanelOpen,
  setDownloadsUnseen,
  toggleDownloadsPage,
} from "../store";
import { showToast } from "../toast";
import {
  IconClose,
  IconFileApp,
  IconFileArchive,
  IconFileAudio,
  IconFileDoc,
  IconFileGeneric,
  IconFileImage,
  IconFilePdf,
  IconFileVideo,
  IconFolder,
  IconPause,
  IconPlay,
  IconReload,
  IconTrash,
} from "./icons";
import { openMenu } from "./Menu";
import { IconButton, SearchField } from "./ui";

export function fmtBytes(n: number): string {
  if (n < 0) return "";
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

function hostOf(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return "";
  }
}

const EXTS: Record<string, string> = {
  zip: "archive", "7z": "archive", rar: "archive", tar: "archive", gz: "archive", "tar.gz": "archive",
  png: "image", jpg: "image", jpeg: "image", gif: "image", webp: "image", svg: "image", bmp: "image", ico: "image",
  mp4: "video", mkv: "video", webm: "video", mov: "video", avi: "video",
  mp3: "audio", wav: "audio", flac: "audio", ogg: "audio", m4a: "audio",
  pdf: "pdf",
  doc: "doc", docx: "doc", xls: "doc", xlsx: "doc", ppt: "doc", pptx: "doc", txt: "doc", md: "doc", csv: "doc",
  exe: "exe", msi: "exe", dll: "exe", bat: "exe", ps1: "exe", "": "other",
};

function fileKind(name: string): string {
  const ext = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
  return EXTS[ext] ?? (EXTS[name.toLowerCase()] ?? "other");
}

/** Monochrome file-kind glyph tile. */
export function FileIcon(p: { name: string; small?: boolean }) {
  const kind = () => fileKind(p.name);
  const glyph = () => {
    switch (kind()) {
      case "image": return <IconFileImage />;
      case "video": return <IconFileVideo />;
      case "audio": return <IconFileAudio />;
      case "archive": return <IconFileArchive />;
      case "pdf": return <IconFilePdf />;
      case "doc": return <IconFileDoc />;
      case "exe": return <IconFileApp />;
      default: return <IconFileGeneric />;
    }
  };
  return <span class="dl-tile" classList={{ sm: !!p.small }}>{glyph()}</span>;
}

function fmtDur(s: number): string {
  s = Math.max(0, Math.round(s));
  if (s < 60) return `${s} sec`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min`;
  return `${Math.round(m / 60)} hr`;
}

/** Remaining-time estimate: WV2's estimatedEndTime first, then the observed
 *  transfer rate; empty when neither is usable. */
function etaText(d: DownloadEntry): string {
  const t = Date.parse(d.estEnd);
  if (d.estEnd && !Number.isNaN(t)) {
    const s = (t - Date.now()) / 1000;
    if (s > 0) return `${fmtDur(s)} left`;
  }
  if (d.state === "inProgress" && d.total > 0 && d.received > 0) {
    const elapsed = (Date.now() - d.started) / 1000;
    if (elapsed > 2) {
      const left = ((d.total - d.received) / d.received) * elapsed;
      if (left > 0) return `~${fmtDur(left)} left`;
    }
  }
  return "";
}

/** Sub-line under the filename, per the Ask-style spec. */
export function statusLine(d: DownloadEntry): string {
  switch (d.state) {
    case "inProgress": {
      const size = d.total > 0 ? `${fmtBytes(d.received)} of ${fmtBytes(d.total)}` : fmtBytes(d.received) || "…";
      const eta = etaText(d);
      return eta ? `${size} · ${eta}` : size;
    }
    case "paused":
      return `Paused · ${d.total > 0 ? `${fmtBytes(d.received)} of ${fmtBytes(d.total)}` : fmtBytes(d.received)}`;
    case "completed":
      return fmtBytes(d.total > 0 ? d.total : d.received) || hostOf(d.url);
    case "failed":
      return d.reason || "Download failed";
    case "interrupted":
      return "Interrupted";
    case "canceled":
      return "Canceled";
  }
}

function progressOf(d: DownloadEntry): number {
  if (d.state !== "inProgress" && d.state !== "paused") return d.state === "completed" ? 1 : 0;
  if (d.total <= 0) return -1; // indeterminate
  return Math.min(1, d.received / d.total);
}

function timeOf(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

function rowMenu(e: MouseEvent, d: DownloadEntry) {
  const items = [];
  if (d.state === "completed" && !d.deleted) {
    items.push({ label: "Open", onSelect: () => downloadOp("open", d.id) });
    items.push({ label: "Show in folder", onSelect: () => downloadOp("showInFolder", d.id) });
  }
  items.push({
    label: "Copy download link",
    onSelect: () => navigator.clipboard.writeText(d.url).then(() => showToast("Download link copied")),
  });
  if (["failed", "interrupted", "canceled"].includes(d.state)) {
    items.push({ label: "Retry", onSelect: () => downloadOp("retry", d.id) });
  }
  items.push({ separator: true as const });
  items.push({ label: "Remove from list", onSelect: () => downloadOp("remove", d.id) });
  openMenu(e, items);
}

/** One download row: tile, name, sub-line (+progress), time ↔ hover actions. */
export function DownloadRow(p: { d: DownloadEntry; compact?: boolean }) {
  const d = () => p.d;
  const pct = () => progressOf(d());
  const active = () => d().state === "inProgress" || d().state === "paused";
  const openable = () => d().state === "completed" && !d().deleted;
  const isErr = () => d().state === "failed" || d().state === "interrupted" || d().state === "canceled";
  const open = () => {
    if (openable()) downloadOp("open", d().id);
  };
  return (
    <div
      class="dl-row"
      classList={{ clickable: openable(), deleted: d().deleted }}
      onClick={open}
      onContextMenu={(e) => rowMenu(e, d())}
      title={d().path}
    >
      <FileIcon name={d().name} small={p.compact} />
      <div class="dl-meta">
        <span class="dl-name">{d().name}</span>
        <span class="dl-sub" classList={{ err: isErr() }}>
          {d().deleted ? "File deleted" : statusLine(d())}
        </span>
        <Show when={active()}>
          <div class="dl-progress" classList={{ indeterminate: pct() < 0 }}>
            <div class="dl-progress-fill" style={pct() >= 0 ? { width: `${Math.round(pct() * 100)}%` } : {}} />
          </div>
        </Show>
      </div>
      <div class="dl-right">
        <span class="dl-time">{timeOf(d().started)}</span>
        <span class="dl-hover-acts">
          <Show when={d().state === "inProgress"}>
            <IconButton title="Pause" onClick={(e) => { e.stopPropagation(); downloadOp("pause", d().id); }}>
              <IconPause />
            </IconButton>
          </Show>
          <Show when={d().state === "paused"}>
            <IconButton title="Resume" onClick={(e) => { e.stopPropagation(); downloadOp("resume", d().id); }}>
              <IconPlay />
            </IconButton>
          </Show>
          <Show when={active()}>
            <IconButton title="Cancel" onClick={(e) => { e.stopPropagation(); downloadOp("cancel", d().id); }}>
              <IconClose />
            </IconButton>
          </Show>
          <Show when={["failed", "interrupted", "canceled"].includes(d().state)}>
            <IconButton title="Retry" onClick={(e) => { e.stopPropagation(); downloadOp("retry", d().id); }}>
              <IconReload />
            </IconButton>
          </Show>
          <Show when={!active() && !d().deleted}>
            <IconButton title="Show in folder" onClick={(e) => { e.stopPropagation(); downloadOp("showInFolder", d().id); }}>
              <IconFolder />
            </IconButton>
          </Show>
          <IconButton title="Remove from list" onClick={(e) => { e.stopPropagation(); downloadOp("remove", d().id); }}>
            <IconTrash />
          </IconButton>
        </span>
      </div>
    </div>
  );
}

/** Aggregate progress for the top-bar ring; -1 = indeterminate, null = idle. */
export function aggregateProgress(): number | null {
  const act = downloads().filter((d) => d.state === "inProgress" || d.state === "paused");
  if (!act.length) return null;
  const total = act.reduce((s, d) => s + Math.max(0, d.total), 0);
  if (total <= 0) return -1;
  return Math.min(1, act.reduce((s, d) => s + Math.max(0, d.received), 0) / total);
}

const PANEL_N = 6;

/** Anchored popover under the top-bar downloads button. */
export function DownloadsPanel() {
  // keep mounted through the 100ms exit animation
  const [closing, setClosing] = createSignal(false);
  const [render, setRender] = createSignal(false);
  createEffect(() => {
    if (downloadsPanelOpen()) {
      setRender(true);
      setClosing(false);
    } else if (render()) {
      setClosing(true);
      const t = setTimeout(() => {
        setRender(false);
        setClosing(false);
      }, 110);
      onCleanup(() => clearTimeout(t));
    }
  });
  const close = () => {
    setDownloadsPanelOpen(false);
    setDownloadsUnseen(false);
  };
  const recent = () => downloads().slice(0, PANEL_N);
  return (
    <Show when={render()}>
      <div class="dl-panel" classList={{ closing: closing() }} data-overlay>
        <div class="dl-panel-head">
          <span>Downloads</span>
          <IconButton title="Open downloads folder" onClick={() => downloadOp("openDir")}>
            <IconFolder />
          </IconButton>
        </div>
        <Show when={recent().length} fallback={<div class="dl-panel-empty">No downloads yet</div>}>
          <For each={recent()}>{(d) => <DownloadRow d={d} compact />}</For>
        </Show>
        <div class="dl-panel-foot">
          <button type="button" class="m-btn ghost" style={{ width: "100%", "justify-content": "center" }} onClick={() => { close(); toggleDownloadsPage(); }}>
            Show all downloads
          </button>
        </div>
      </div>
    </Show>
  );
}

function dayKey(ms: number): string {
  const d = new Date(ms);
  const today = new Date();
  const yest = new Date(today.getTime() - 86400_000);
  if (d.toDateString() === today.toDateString()) return "Today";
  if (d.toDateString() === yest.toDateString()) return "Yesterday";
  return "Earlier";
}

/** Full-page downloads manager (mirage://downloads, Ctrl+J). */
export function DownloadsPage() {
  const [query, setQuery] = createSignal("");
  let searchInput: HTMLInputElement | undefined;

  // Ctrl+F focuses the search field while on the downloads page.
  const onKey = (e: KeyboardEvent) => {
    if ((e.ctrlKey || e.metaKey) && e.key === "f") {
      e.preventDefault();
      searchInput?.focus();
    }
  };
  window.addEventListener("keydown", onKey);
  onCleanup(() => window.removeEventListener("keydown", onKey));

  const filtered = createMemo(() => {
    const q = query().trim().toLowerCase();
    const l = downloads();
    return q ? l.filter((d) => d.name.toLowerCase().includes(q) || d.url.toLowerCase().includes(q)) : l;
  });
  const groups = createMemo(() => {
    const out: { label: string; items: DownloadEntry[] }[] = [];
    for (const d of filtered()) {
      const label = dayKey(d.started);
      let g = out.find((x) => x.label === label);
      if (!g) out.push((g = { label, items: [] }));
      g.items.push(d);
    }
    return out;
  });

  const overflow = (e: MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openMenu(
      { clientX: r.right - 200, clientY: r.bottom + 6, preventDefault: () => {}, stopPropagation: () => {} } as unknown as MouseEvent,
      [
        { label: "Clear completed", disabled: !downloads().some((d) => d.state === "completed"), onSelect: () => downloadOp("clearCompleted") },
        { label: "Clear all", disabled: downloads().length === 0, onSelect: () => downloadOp("clearAll") },
        { separator: true },
        { label: "Download settings", onSelect: () => openSettings("downloads") },
      ],
    );
  };

  return (
    <div class="downloads-page" data-overlay>
      <div class="dl-col">
        <div class="dl-head">
          <h1 class="dl-title">Downloads</h1>
          <SearchField pill width={240} value={query()} onInput={setQuery} placeholder="Search downloads" ref={(el) => (searchInput = el)} />
          <IconButton title="Open downloads folder" onClick={() => downloadOp("openDir")}>
            <IconFolder />
          </IconButton>
          <IconButton title="More" onClick={overflow}>
            <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor"><circle cx="4" cy="8" r="1.2" /><circle cx="8" cy="8" r="1.2" /><circle cx="12" cy="8" r="1.2" /></svg>
          </IconButton>
        </div>
        <For
          each={groups()}
          fallback={<div class="dl-empty">{query() ? "No matches" : "No downloads yet"}</div>}
        >
          {(g) => (
            <section>
              <div class="dl-day">{g.label}</div>
              <For each={g.items}>{(d) => <DownloadRow d={d} />}</For>
            </section>
          )}
        </For>
      </div>
    </div>
  );
}

/** Wires host download pushes to the store signals, page toggle, toast and badge. */
export function useDownloadEvents() {
  const seen = new Map<number, string>();
  const offs = [
    on("ui-action", (m) => {
      if (m.name === "downloads-page") toggleDownloadsPage();
      if (m.name === "downloads-panel") {
        setDownloadsPanelOpen(true);
        setDownloadsUnseen(false);
      }
    }),
    on("downloads", (m) => {
      const now = new Map(m.list.map((d) => [d.id, d.state] as const));
      for (const d of m.list) {
        const prev = seen.get(d.id);
        // Fresh completion (this session or a state flip to completed).
        if (d.state === "completed" && prev !== "completed" && prev !== undefined) {
          if (!downloadsPanelOpen()) {
            showToast({
              text: `${d.name} downloaded`,
              action: { label: "Open", run: () => downloadOp("open", d.id) },
            });
          }
          setDownloadsUnseen(true);
        }
      }
      seen.clear();
      now.forEach((v, k) => seen.set(k, v));
    }),
  ];
  const onDown = (e: PointerEvent) => {
    if (!downloadsPanelOpen()) return;
    const t = e.target as HTMLElement;
    if (!t.closest(".dl-wrap") && !t.closest(".dl-panel")) setDownloadsPanelOpen(false);
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    if (downloadsPanelOpen()) {
      e.preventDefault();
      e.stopPropagation();
      setDownloadsPanelOpen(false);
    }
  };
  window.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey, true);
  onCleanup(() => {
    offs.forEach((off) => off());
    window.removeEventListener("pointerdown", onDown, true);
    window.removeEventListener("keydown", onKey, true);
  });
}

void downloadsDir;
