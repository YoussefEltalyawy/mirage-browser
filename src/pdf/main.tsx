import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { render } from "solid-js/web";
import * as pdfjs from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { BlendMode, LineCapStyle, PDFDocument, rgb, StandardFonts } from "pdf-lib";
import "./pdf.css";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

type Tool = "select" | "pen" | "highlight" | "text" | "rect" | "arrow" | "eraser";
type Pt = [number, number]; // normalized [0..1, 0..1] on page

interface StrokeAnn {
  id: string;
  page: number;
  kind: "pen" | "highlight";
  color: string;
  size: number; // points at scale=1
  pts: Pt[];
}

interface ShapeAnn {
  id: string;
  page: number;
  kind: "rect" | "arrow";
  color: string;
  size: number;
  a: Pt;
  b: Pt;
}

interface TextAnn {
  id: string;
  page: number;
  kind: "text";
  color: string;
  size: number;
  at: Pt;
  text: string;
}

type Ann = StrokeAnn | ShapeAnn | TextAnn;

const PEN_COLORS = ["#111827", "#ef4444", "#2563eb", "#16a34a", "#9333ea", "#f97316"];
const HI_COLORS = ["#facc15", "#4ade80", "#f472b6", "#38bdf8", "#fb923c", "#c084fc"];

const uid = () => Math.random().toString(36).slice(2, 10);

function hexToRgb01(hex: string): [number, number, number] {
  const h = hex.replace("#", "");
  const n = parseInt(h.length === 3 ? h.split("").map((c) => c + c).join("") : h, 16) || 0;
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

function bytesToBase64(bytes: Uint8Array): string {
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    bin += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(bin);
}

const webview = (window as unknown as {
  chrome?: {
    webview?: {
      postMessage(m: unknown): void;
      addEventListener(t: "message", f: (e: { data: unknown }) => void): void;
    };
  };
}).chrome?.webview;

function drawStrokePath(ctx: CanvasRenderingContext2D, pts: Pt[], w: number, h: number) {
  if (!pts.length) return;
  ctx.beginPath();
  ctx.moveTo(pts[0][0] * w, pts[0][1] * h);
  if (pts.length === 1) {
    ctx.lineTo(pts[0][0] * w + 0.1, pts[0][1] * h + 0.1);
  } else {
    for (let i = 1; i < pts.length - 1; i++) {
      const mx = ((pts[i][0] + pts[i + 1][0]) / 2) * w;
      const my = ((pts[i][1] + pts[i + 1][1]) / 2) * h;
      ctx.quadraticCurveTo(pts[i][0] * w, pts[i][1] * h, mx, my);
    }
    const last = pts[pts.length - 1];
    ctx.lineTo(last[0] * w, last[1] * h);
  }
  ctx.stroke();
}

function drawArrow(ctx: CanvasRenderingContext2D, a: Pt, b: Pt, w: number, h: number, size: number) {
  const [x1, y1, x2, y2] = [a[0] * w, a[1] * h, b[0] * w, b[1] * h];
  const angle = Math.atan2(y2 - y1, x2 - x1);
  const head = Math.max(10, size * 3.4);
  ctx.beginPath();
  ctx.moveTo(x1, y1);
  ctx.lineTo(x2, y2);
  ctx.moveTo(x2, y2);
  ctx.lineTo(x2 - head * Math.cos(angle - Math.PI / 6), y2 - head * Math.sin(angle - Math.PI / 6));
  ctx.moveTo(x2, y2);
  ctx.lineTo(x2 - head * Math.cos(angle + Math.PI / 6), y2 - head * Math.sin(angle + Math.PI / 6));
  ctx.stroke();
}

function hitAnn(a: Ann, p: Pt, tol: number): boolean {
  switch (a.kind) {
    case "pen":
    case "highlight": {
      const r = tol + (a.kind === "highlight" ? 0.018 : 0.008);
      return a.pts.some(([x, y]) => Math.hypot(x - p[0], y - p[1]) < r);
    }
    case "rect":
    case "arrow": {
      const [minX, maxX] = [Math.min(a.a[0], a.b[0]) - tol, Math.max(a.a[0], a.b[0]) + tol];
      const [minY, maxY] = [Math.min(a.a[1], a.b[1]) - tol, Math.max(a.a[1], a.b[1]) + tol];
      return p[0] >= minX && p[0] <= maxX && p[1] >= minY && p[1] <= maxY;
    }
    case "text":
      return Math.abs(p[0] - a.at[0]) < 0.08 && Math.abs(p[1] - a.at[1]) < 0.04;
  }
}

interface PageMeta {
  num: number;
  width: number;
  height: number;
}

function PageView(p: {
  doc: pdfjs.PDFDocumentProxy;
  meta: PageMeta;
  zoom: () => number;
  tool: () => Tool;
  color: () => string;
  size: () => number;
  anns: () => Ann[];
  addAnn: (a: Ann) => void;
  updateAnn: (id: string, patch: Partial<TextAnn>) => void;
  eraseAt: (page: number, pt: Pt) => void;
  onVisible: (num: number) => void;
}) {
  let wrap!: HTMLDivElement;
  let pdfCv!: HTMLCanvasElement;
  let hiCv!: HTMLCanvasElement;
  let drawCv!: HTMLCanvasElement;
  const [visible, setVisible] = createSignal(p.meta.num <= 3);
  const [draft, setDraft] = createSignal<Ann | null>(null);
  const [editingId, setEditingId] = createSignal<string | null>(null);

  const w = () => Math.round(p.meta.width * p.zoom());
  const h = () => Math.round(p.meta.height * p.zoom());

  onMount(() => {
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (e.isIntersecting) {
            setVisible(true);
            if (e.intersectionRatio > 0.35) p.onVisible(p.meta.num);
          }
        }
      },
      { rootMargin: "500px 0px", threshold: [0.01, 0.4] },
    );
    io.observe(wrap);
    onCleanup(() => io.disconnect());
  });

  // Render PDF base layer at HiDPI whenever visible & zoom changes.
  let renderTask: pdfjs.RenderTask | null = null;
  createEffect(() => {
    if (!visible()) return;
    const scale = p.zoom();
    const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
    let cancelled = false;
    p.doc.getPage(p.meta.num).then((page) => {
      if (cancelled) return;
      renderTask?.cancel();
      const vp = page.getViewport({ scale: scale * dpr });
      pdfCv.width = Math.ceil(vp.width);
      pdfCv.height = Math.ceil(vp.height);
      const ctx = pdfCv.getContext("2d")!;
      renderTask = page.render({ canvasContext: ctx, canvas: pdfCv, viewport: vp });
      renderTask.promise.catch(() => {});
    });
    onCleanup(() => {
      cancelled = true;
      renderTask?.cancel();
    });
  });

  // Render ink & shape layers whenever annotations, draft, or zoom change.
  createEffect(() => {
    const cw = w();
    const ch = h();
    const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
    const list = [...p.anns(), ...(draft() ? [draft()!] : [])];
    for (const [cv, mode] of [[hiCv, "highlight"], [drawCv, "draw"]] as const) {
      cv.width = Math.max(1, Math.round(cw * dpr));
      cv.height = Math.max(1, Math.round(ch * dpr));
      const ctx = cv.getContext("2d")!;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, cw, ch);
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      for (const a of list) {
        if (mode === "highlight" && a.kind === "highlight") {
          ctx.save();
          ctx.globalAlpha = 0.38;
          ctx.strokeStyle = a.color;
          ctx.lineWidth = a.size * p.zoom();
          drawStrokePath(ctx, a.pts, cw, ch);
          ctx.restore();
        } else if (mode === "draw" && a.kind === "pen") {
          ctx.strokeStyle = a.color;
          ctx.lineWidth = a.size * p.zoom();
          drawStrokePath(ctx, a.pts, cw, ch);
        } else if (mode === "draw" && a.kind === "rect") {
          ctx.strokeStyle = a.color;
          ctx.lineWidth = a.size * p.zoom();
          const [x1, y1, x2, y2] = [a.a[0] * cw, a.a[1] * ch, a.b[0] * cw, a.b[1] * ch];
          ctx.strokeRect(Math.min(x1, x2), Math.min(y1, y2), Math.abs(x2 - x1), Math.abs(y2 - y1));
        } else if (mode === "draw" && a.kind === "arrow") {
          ctx.strokeStyle = a.color;
          ctx.lineWidth = a.size * p.zoom();
          drawArrow(ctx, a.a, a.b, cw, ch, a.size * p.zoom());
        }
      }
    }
  });

  const relPt = (e: PointerEvent): Pt => {
    const r = wrap.getBoundingClientRect();
    return [
      Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)),
      Math.max(0, Math.min(1, (e.clientY - r.top) / r.height)),
    ];
  };

  const onDown = (e: PointerEvent) => {
    const t = p.tool();
    if (e.button !== 0 || t === "select") return;
    if ((e.target as HTMLElement).closest(".pdf-note")) return;
    const pt = relPt(e);
    if (t === "text") {
      const id = uid();
      p.addAnn({ id, page: p.meta.num, kind: "text", color: p.color(), size: p.size(), at: pt, text: "" });
      setEditingId(id);
      return;
    }
    const target = e.currentTarget as HTMLElement;
    target.setPointerCapture(e.pointerId);
    if (t === "eraser") {
      p.eraseAt(p.meta.num, pt);
      const mv = (ev: PointerEvent) => p.eraseAt(p.meta.num, relPt(ev));
      const up = () => {
        target.removeEventListener("pointermove", mv);
        target.removeEventListener("pointerup", up);
        target.removeEventListener("pointercancel", up);
      };
      target.addEventListener("pointermove", mv);
      target.addEventListener("pointerup", up);
      target.addEventListener("pointercancel", up);
      return;
    }

    const id = uid();
    if (t === "pen" || t === "highlight") {
      const cur: StrokeAnn = { id, page: p.meta.num, kind: t, color: p.color(), size: p.size(), pts: [pt] };
      setDraft(cur);
      const mv = (ev: PointerEvent) => {
        const np = relPt(ev);
        const last = cur.pts[cur.pts.length - 1];
        if (Math.hypot(np[0] - last[0], np[1] - last[1]) > 0.0015) {
          cur.pts = [...cur.pts, np];
          setDraft({ ...cur });
        }
      };
      const up = () => {
        target.removeEventListener("pointermove", mv);
        target.removeEventListener("pointerup", up);
        target.removeEventListener("pointercancel", up);
        const d = draft();
        setDraft(null);
        if (d) p.addAnn(d);
      };
      target.addEventListener("pointermove", mv);
      target.addEventListener("pointerup", up);
      target.addEventListener("pointercancel", up);
    } else if (t === "rect" || t === "arrow") {
      const cur: ShapeAnn = { id, page: p.meta.num, kind: t, color: p.color(), size: p.size(), a: pt, b: pt };
      setDraft(cur);
      const mv = (ev: PointerEvent) => setDraft({ ...cur, b: relPt(ev) });
      const up = () => {
        target.removeEventListener("pointermove", mv);
        target.removeEventListener("pointerup", up);
        target.removeEventListener("pointercancel", up);
        const d = draft() as ShapeAnn | null;
        setDraft(null);
        if (d && Math.hypot(d.b[0] - d.a[0], d.b[1] - d.a[1]) > 0.005) p.addAnn(d);
      };
      target.addEventListener("pointermove", mv);
      target.addEventListener("pointerup", up);
      target.addEventListener("pointercancel", up);
    }
  };

  const textNotes = createMemo(() => p.anns().filter((a): a is TextAnn => a.kind === "text"));

  return (
    <div ref={wrap} class="pdf-page" data-page={p.meta.num} style={{ width: `${w()}px`, height: `${h()}px` }}>
      <canvas ref={pdfCv} class="pdf-canvas" />
      <canvas ref={hiCv} class="pdf-ink-highlight" />
      <canvas ref={drawCv} class="pdf-ink-draw" />
      <div
        class="pdf-hit"
        classList={{
          draw: p.tool() === "pen" || p.tool() === "highlight" || p.tool() === "rect" || p.tool() === "arrow",
          text: p.tool() === "text",
          eraser: p.tool() === "eraser",
        }}
        onPointerDown={onDown}
      >
        <For each={textNotes()}>
          {(note) => {
            const dragNote = (e: PointerEvent) => {
              if (p.tool() === "eraser") {
                e.stopPropagation();
                p.eraseAt(p.meta.num, note.at);
                return;
              }
              if (editingId() === note.id || e.button !== 0) return;
              e.stopPropagation();
              const el = e.currentTarget as HTMLElement;
              const start = { x: e.clientX, y: e.clientY, at: [...note.at] as Pt };
              const r = wrap.getBoundingClientRect();
              el.setPointerCapture(e.pointerId);
              const mv = (ev: PointerEvent) => {
                p.updateAnn(note.id, {
                  at: [
                    Math.max(0, Math.min(0.95, start.at[0] + (ev.clientX - start.x) / r.width)),
                    Math.max(0, Math.min(0.95, start.at[1] + (ev.clientY - start.y) / r.height)),
                  ],
                });
              };
              const up = () => {
                el.removeEventListener("pointermove", mv);
                el.removeEventListener("pointerup", up);
              };
              el.addEventListener("pointermove", mv);
              el.addEventListener("pointerup", up);
            };
            return (
              <div
                class="pdf-note"
                style={{
                  left: `${note.at[0] * 100}%`,
                  top: `${note.at[1] * 100}%`,
                  color: note.color,
                  "font-size": `${note.size * p.zoom()}px`,
                }}
                onPointerDown={dragNote}
                onDblClick={() => setEditingId(note.id)}
              >
                <Show
                  when={editingId() === note.id}
                  fallback={<span>{note.text || "Text"}</span>}
                >
                  <textarea
                    value={note.text}
                    placeholder="Type note…"
                    ref={(el) => requestAnimationFrame(() => el.focus())}
                    onInput={(e) => p.updateAnn(note.id, { text: e.currentTarget.value })}
                    onBlur={(e) => {
                      setEditingId(null);
                      if (!e.currentTarget.value.trim()) p.eraseAt(p.meta.num, note.at);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") (e.currentTarget as HTMLTextAreaElement).blur();
                    }}
                  />
                </Show>
              </div>
            );
          }}
        </For>
      </div>
    </div>
  );
}

async function rasterizeUnicodeText(text: string, color: string, fontSizePt: number): Promise<{ png: Uint8Array; w: number; h: number }> {
  const scale = 3;
  const lines = text.split("\n");
  const cv = document.createElement("canvas");
  const ctx = cv.getContext("2d")!;
  const px = fontSizePt * scale;
  const lh = px * 1.25;
  ctx.font = `${px}px "Segoe UI", Tahoma, Arial, sans-serif`;
  const maxW = Math.max(...lines.map((l) => ctx.measureText(l).width), px);
  cv.width = Math.ceil(maxW + px * 0.4);
  cv.height = Math.ceil(lines.length * lh + px * 0.3);
  ctx.font = `${px}px "Segoe UI", Tahoma, Arial, sans-serif`;
  ctx.fillStyle = color;
  ctx.textBaseline = "top";
  lines.forEach((l, i) => ctx.fillText(l, 0, i * lh));
  const blob: Blob = await new Promise((res) => cv.toBlob((b) => res(b!), "image/png"));
  return { png: new Uint8Array(await blob.arrayBuffer()), w: cv.width / scale, h: cv.height / scale };
}

async function exportPdfBytes(rawBytes: Uint8Array, anns: Ann[]): Promise<Uint8Array> {
  const pdf = await PDFDocument.load(rawBytes, { ignoreEncryption: true });
  const pages = pdf.getPages();
  const font = await pdf.embedFont(StandardFonts.Helvetica);

  for (const a of anns) {
    const page = pages[a.page - 1];
    if (!page) continue;
    const { width, height } = page.getSize();
    const [cr, cg, cb] = hexToRgb01(a.color);
    const col = rgb(cr, cg, cb);

    if (a.kind === "pen" || a.kind === "highlight") {
      const isHi = a.kind === "highlight";
      const pts = a.pts.map(([px, py]) => [+(px * width).toFixed(2), +(py * height).toFixed(2)] as const);
      if (!pts.length) continue;
      let d = `M ${pts[0][0]} ${pts[0][1]}`;
      if (pts.length === 1) {
        d += ` L ${(pts[0][0] + 0.2).toFixed(2)} ${(pts[0][1] + 0.2).toFixed(2)}`;
      } else {
        for (let i = 1; i < pts.length - 1; i++) {
          const mx = +((pts[i][0] + pts[i + 1][0]) / 2).toFixed(2);
          const my = +((pts[i][1] + pts[i + 1][1]) / 2).toFixed(2);
          d += ` Q ${pts[i][0]} ${pts[i][1]} ${mx} ${my}`;
        }
        const last = pts[pts.length - 1];
        d += ` L ${last[0]} ${last[1]}`;
      }
      page.drawSvgPath(d, {
        x: 0,
        y: height,
        borderColor: col,
        borderWidth: a.size,
        borderOpacity: isHi ? 0.34 : 1,
        borderLineCap: LineCapStyle.Round,
        blendMode: isHi ? BlendMode.Multiply : BlendMode.Normal,
      });
    } else if (a.kind === "rect") {
      const x = Math.min(a.a[0], a.b[0]) * width;
      const w = Math.abs(a.b[0] - a.a[0]) * width;
      const h = Math.abs(a.b[1] - a.a[1]) * height;
      const y = (1 - Math.max(a.a[1], a.b[1])) * height;
      page.drawRectangle({ x, y, width: w, height: h, borderColor: col, borderWidth: a.size });
    } else if (a.kind === "arrow") {
      const [x1, y1] = [a.a[0] * width, (1 - a.a[1]) * height];
      const [x2, y2] = [a.b[0] * width, (1 - a.b[1]) * height];
      const angle = Math.atan2(y2 - y1, x2 - x1);
      const head = Math.max(10, a.size * 3.4);
      const lineOpts = { thickness: a.size, color: col, lineCap: LineCapStyle.Round };
      page.drawLine({ start: { x: x1, y: y1 }, end: { x: x2, y: y2 }, ...lineOpts });
      for (const s of [-1, 1]) {
        page.drawLine({
          start: { x: x2, y: y2 },
          end: { x: x2 - head * Math.cos(angle + (s * Math.PI) / 6), y: y2 - head * Math.sin(angle + (s * Math.PI) / 6) },
          ...lineOpts,
        });
      }
    } else if (a.kind === "text" && a.text.trim()) {
      const ascii = /^[\x09\x0a\x0d\x20-\x7e]*$/.test(a.text);
      if (ascii) {
        page.drawText(a.text, {
          x: a.at[0] * width + 2,
          y: (1 - a.at[1]) * height - a.size,
          size: a.size,
          font,
          color: col,
          lineHeight: a.size * 1.25,
        });
      } else {
        const { png, w, h } = await rasterizeUnicodeText(a.text, a.color, a.size);
        const img = await pdf.embedPng(png);
        page.drawImage(img, {
          x: a.at[0] * width,
          y: (1 - a.at[1]) * height - h,
          width: w,
          height: h,
        });
      }
    }
  }
  return pdf.save();
}

function PdfApp() {
  const srcUrl = new URLSearchParams(location.search).get("src") || "";
  const fileName = (() => {
    try {
      const u = new URL(srcUrl);
      const last = decodeURIComponent(u.pathname.split("/").pop() || "");
      return last.toLowerCase().endsWith(".pdf") ? last : `${last || "document"}.pdf`;
    } catch {
      return "document.pdf";
    }
  })();

  let viewport!: HTMLDivElement;
  const [doc, setDoc] = createSignal<pdfjs.PDFDocumentProxy | null>(null);
  const [rawBytes, setRawBytes] = createSignal<Uint8Array | null>(null);
  const [pages, setPages] = createSignal<PageMeta[]>([]);
  const [error, setError] = createSignal<string | null>(null);
  const [tool, setTool] = createSignal<Tool>("pen");
  const [penColor, setPenColor] = createSignal("#ef4444");
  const [hiColor, setHiColor] = createSignal("#facc15");
  const [penSize, setPenSize] = createSignal(2.5);
  const [hiSize, setHiSize] = createSignal(22);
  const [textSize, setTextSize] = createSignal(15);
  const [zoom, setZoom] = createSignal(1.25);
  const [curPage, setCurPage] = createSignal(1);
  const [history, setHistory] = createSignal<Ann[][]>([[]]);
  const [histIdx, setHistIdx] = createSignal(0);
  const [savedIdx, setSavedIdx] = createSignal(0);
  const [saving, setSaving] = createSignal(false);

  const anns = () => history()[histIdx()] ?? [];
  const dirty = () => histIdx() !== savedIdx();

  const pushAnns = (next: Ann[]) => {
    const base = history().slice(0, histIdx() + 1);
    base.push(next);
    setHistory(base);
    setHistIdx(base.length - 1);
  };

  const activeColor = () => (tool() === "highlight" ? hiColor() : penColor());
  const setActiveColor = (c: string) => (tool() === "highlight" ? setHiColor(c) : setPenColor(c));
  const activeSize = () => (tool() === "highlight" ? hiSize() : tool() === "text" ? textSize() : penSize());
  const setActiveSize = (n: number) =>
    tool() === "highlight" ? setHiSize(n) : tool() === "text" ? setTextSize(n) : setPenSize(n);

  const undo = () => histIdx() > 0 && setHistIdx(histIdx() - 1);
  const redo = () => histIdx() + 1 < history().length && setHistIdx(histIdx() + 1);

  const save = async (mode: "save" | "save-as") => {
    const bytes = rawBytes();
    if (!bytes || saving()) return;
    setSaving(true);
    try {
      const out = await exportPdfBytes(bytes, anns());
      if (webview) {
        webview.postMessage({
          mirage: "pdf-save",
          mode,
          src: srcUrl,
          name: mode === "save" ? fileName : fileName.replace(/\.pdf$/i, "-annotated.pdf"),
          base64: bytesToBase64(out),
        });
      } else {
        const blob = new Blob([out as BlobPart], { type: "application/pdf" });
        const a = document.createElement("a");
        a.href = URL.createObjectURL(blob);
        a.download = fileName;
        a.click();
        setSavedIdx(histIdx());
      }
    } finally {
      setSaving(false);
    }
  };

  onMount(async () => {
    document.title = fileName;
    webview?.addEventListener("message", (e) => {
      const d = e.data as { saved?: boolean } | null;
      if (d?.saved) setSavedIdx(histIdx());
    });

    const onKey = (e: KeyboardEvent) => {
      const activeTag = (document.activeElement as HTMLElement | null)?.tagName;
      const typing = activeTag === "TEXTAREA" || activeTag === "INPUT";
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void save(e.shiftKey ? "save-as" : "save");
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        if (typing) return;
        e.preventDefault();
        if (e.shiftKey) redo();
        else undo();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y" && !typing) {
        e.preventDefault();
        redo();
        return;
      }
      if (typing || e.ctrlKey || e.metaKey || e.altKey) return;
      const k = e.key.toLowerCase();
      if (k === "v") setTool("select");
      else if (k === "p") setTool("pen");
      else if (k === "h") setTool("highlight");
      else if (k === "t") setTool("text");
      else if (k === "r") setTool("rect");
      else if (k === "a") setTool("arrow");
      else if (k === "e") setTool("eraser");
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));

    if (!srcUrl) {
      setError("Open a PDF file to start annotating.");
      return;
    }
    try {
      const fetchUrl = webview ? `/__doc?src=${encodeURIComponent(srcUrl)}` : srcUrl;
      const resp = await fetch(fetchUrl);
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      const buf = new Uint8Array(await resp.arrayBuffer());
      setRawBytes(buf.slice());
      const loaded = await pdfjs.getDocument({ data: buf }).promise;
      const metas: PageMeta[] = [];
      for (let i = 1; i <= loaded.numPages; i++) {
        const pg = await loaded.getPage(i);
        const vp = pg.getViewport({ scale: 1 });
        metas.push({ num: i, width: vp.width, height: vp.height });
      }
      if (metas[0] && viewport) {
        const fit = Math.min(1.6, Math.max(0.75, (viewport.clientWidth - 72) / metas[0].width));
        setZoom(Math.round(fit * 20) / 20);
      }
      setPages(metas);
      setDoc(loaded);
    } catch (err) {
      setError(`Couldn't load PDF: ${(err as Error).message}`);
    }
  });

  const jumpToPage = (num: number) => {
    const n = Math.max(1, Math.min(pages().length || 1, num));
    setCurPage(n);
    viewport?.querySelector<HTMLElement>(`[data-page="${n}"]`)?.scrollIntoView({ behavior: "smooth", block: "start" });
  };

  const swatches = () => (tool() === "highlight" ? HI_COLORS : PEN_COLORS);

  return (
    <div class="pdf-shell">
      <header class="pdf-toolbar">
        <button class="tool-btn" classList={{ on: tool() === "select" }} title="Select / Scroll (V)" onClick={() => setTool("select")}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3.5 2.5l8.5 6-4 .8 2 4.2-1.8.8-2-4.2-2.7 2.4z" /></svg>
        </button>
        <button class="tool-btn" classList={{ on: tool() === "pen" }} title="Pen (P)" onClick={() => setTool("pen")}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M11.2 2.3a1.6 1.6 0 0 1 2.3 2.3L5.6 12.5 2.5 13.3l.8-3.1z" /></svg>
          <span>Pen</span>
        </button>
        <button class="tool-btn" classList={{ on: tool() === "highlight" }} title="Highlighter (H)" onClick={() => setTool("highlight")}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="m9.5 3 3.5 3.5-5.5 5.5H4v-3.5z" /><path d="M2.5 13.5h11" /></svg>
          <span>Highlight</span>
        </button>
        <button class="tool-btn" classList={{ on: tool() === "text" }} title="Text note (T)" onClick={() => setTool("text")}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M3 3.5h10M8 3.5v9M5.5 12.5h5" /></svg>
          <span>Text</span>
        </button>
        <button class="tool-btn" classList={{ on: tool() === "rect" }} title="Box (R)" onClick={() => setTool("rect")}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="2.5" y="3.5" width="11" height="9" rx="1.5" /></svg>
        </button>
        <button class="tool-btn" classList={{ on: tool() === "arrow" }} title="Arrow (A)" onClick={() => setTool("arrow")}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 13 13 3M7.5 3H13v5.5" /></svg>
        </button>
        <button class="tool-btn" classList={{ on: tool() === "eraser" }} title="Eraser (E)" onClick={() => setTool("eraser")}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="m7 3 6 6-4.5 4.5H4.2L2 11.3zM2.5 13.5h11" /></svg>
        </button>

        <Show when={tool() !== "select" && tool() !== "eraser"}>
          <div class="pdf-sep" />
          <div class="palette">
            <For each={swatches()}>
              {(c) => (
                <button
                  class="color-dot"
                  classList={{ on: activeColor().toLowerCase() === c }}
                  style={{ background: c }}
                  title={c}
                  onClick={() => setActiveColor(c)}
                />
              )}
            </For>
          </div>
          <label class="size-wrap" title="Size">
            <input
              type="range"
              min={tool() === "highlight" ? 12 : tool() === "text" ? 10 : 1}
              max={tool() === "highlight" ? 38 : tool() === "text" ? 36 : 12}
              step={tool() === "pen" ? 0.5 : 1}
              value={activeSize()}
              onInput={(e) => setActiveSize(Number(e.currentTarget.value))}
            />
          </label>
        </Show>

        <div class="pdf-sep" />
        <button class="tool-btn" title="Undo (Ctrl+Z)" disabled={histIdx() === 0} onClick={undo}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M6 4 2.5 7.5 6 11" /><path d="M3 7.5h6.5a4 4 0 0 1 0 8H8" /></svg>
        </button>
        <button class="tool-btn" title="Redo (Ctrl+Y)" disabled={histIdx() + 1 >= history().length} onClick={redo}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="m10 4 3.5 3.5L10 11" /><path d="M13 7.5H6.5a4 4 0 0 0 0 8H8" /></svg>
        </button>

        <div class="toolbar-spacer" />

        <Show when={pages().length > 0}>
          <div class="page-pill">
            <input
              class="page-input"
              value={curPage()}
              onChange={(e) => jumpToPage(Number(e.currentTarget.value) || 1)}
            />
            <span>/ {pages().length}</span>
          </div>
          <div class="pdf-sep" />
          <div class="zoom-pill">
            <button class="tool-btn" title="Zoom out" onClick={() => setZoom((z) => Math.max(0.5, Math.round((z - 0.15) * 20) / 20))}>−</button>
            <span>{Math.round(zoom() * 100)}%</span>
            <button class="tool-btn" title="Zoom in" onClick={() => setZoom((z) => Math.min(3, Math.round((z + 0.15) * 20) / 20))}>+</button>
          </div>
          <div class="pdf-sep" />
        </Show>

        <button class="tool-btn" title="Open another PDF…" onClick={() => webview?.postMessage({ mirage: "open-pdf" })}>
          Open…
        </button>
        <button class="tool-btn" title="Save a copy as…" disabled={!rawBytes() || saving()} onClick={() => void save("save-as")}>
          Save As
        </button>
        <button class="tool-btn primary" title="Save PDF (Ctrl+S)" disabled={!rawBytes() || saving()} onClick={() => void save("save")}>
          <Show when={dirty()}><span class="dirty-dot" /></Show>
          <span>{saving() ? "Saving…" : "Save"}</span>
        </button>
      </header>

      <div
        ref={viewport}
        class="pdf-viewport"
        onWheel={(e) => {
          if (e.ctrlKey) {
            e.preventDefault();
            setZoom((z) => Math.max(0.5, Math.min(3, Math.round((z - Math.sign(e.deltaY) * 0.1) * 20) / 20)));
          }
        }}
      >
        <Show
          when={doc()}
          fallback={
            <div class="pdf-status">
              <p>{error() ?? "Loading PDF…"}</p>
              <Show when={error()}>
                <button class="tool-btn primary" onClick={() => webview?.postMessage({ mirage: "open-pdf" })}>
                  Open PDF file…
                </button>
              </Show>
            </div>
          }
        >
          {(d) => (
            <For each={pages()}>
              {(meta) => (
                <PageView
                  doc={d()}
                  meta={meta}
                  zoom={zoom}
                  tool={tool}
                  color={activeColor}
                  size={activeSize}
                  anns={() => anns().filter((a) => a.page === meta.num)}
                  addAnn={(a) => pushAnns([...anns(), a])}
                  updateAnn={(id, patch) =>
                    pushAnns(anns().map((a) => (a.id === id && a.kind === "text" ? { ...a, ...patch } : a)))
                  }
                  eraseAt={(pg, pt) => {
                    const next = anns().filter((a) => a.page !== pg || !hitAnn(a, pt, 0.014));
                    if (next.length !== anns().length) pushAnns(next);
                  }}
                  onVisible={setCurPage}
                />
              )}
            </For>
          )}
        </Show>
      </div>
    </div>
  );
}

render(() => <PdfApp />, document.getElementById("root")!);
