import { createSignal, onCleanup, Show } from "solid-js";
import { act, on, send } from "../ipc";
import { activeTab, fullscreen, regionPicking, setRegionPicking } from "../store";
import { hideToast, showToast, toast } from "../toast";
import { realTabUrl } from "./Omnibox";

/** Drag-to-select overlay for region screenshots (drawn over the live page). */
export function RegionPicker() {
  const [start, setStart] = createSignal<[number, number] | null>(null);
  const [end, setEnd] = createSignal<[number, number] | null>(null);
  const rect = () => {
    const a = start(), b = end();
    if (!a || !b) return null;
    return [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.abs(a[0] - b[0]), Math.abs(a[1] - b[1])] as const;
  };
  const cancel = () => {
    setRegionPicking(false);
    setStart(null);
    setEnd(null);
    act({ type: "focusContent" });
  };
  const captureVisible = () => {
    setRegionPicking(false);
    setStart(null);
    setEnd(null);
    act({ type: "screenshot", mode: "visible" });
  };
  const onKey = (e: KeyboardEvent) => regionPicking() && e.key === "Escape" && cancel();
  window.addEventListener("keydown", onKey);
  onCleanup(() => window.removeEventListener("keydown", onKey));

  return (
    <Show when={regionPicking()}>
      <div
        class="region-picker"
        onContextMenu={(e) => e.preventDefault()}
        onPointerCancel={cancel}
        onPointerDown={(e) => {
          if (e.button === 2) {
            cancel();
            return;
          }
          if (e.button !== 0) return;
          (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
          setStart([e.clientX, e.clientY]);
          setEnd([e.clientX, e.clientY]);
        }}
        onPointerMove={(e) => start() && setEnd([e.clientX, e.clientY])}
        onPointerUp={() => {
          if (!start()) return;
          const r = rect();
          setRegionPicking(false);
          setStart(null);
          setEnd(null);
          if (r && r[2] > 4 && r[3] > 4) send({ kind: "screenshot", rect: [...r] });
          else act({ type: "focusContent" });
        }}
      >
        <Show
          when={rect()}
          fallback={
            <div class="region-hint" onPointerDown={(e) => e.stopPropagation()} onPointerUp={(e) => e.stopPropagation()}>
              <span>Drag to capture an area</span>
              <button type="button" class="region-hint-btn" onClick={captureVisible}>
                {fullscreen() ? "Capture screen" : "Visible page"}
              </button>
              <span class="region-hint-esc">Esc</span>
            </div>
          }
        >
          {(r) => (
            <div class="region-box" style={{ left: `${r()[0]}px`, top: `${r()[1]}px`, width: `${r()[2]}px`, height: `${r()[3]}px` }}>
              <span class="region-size" classList={{ inside: r()[1] + r()[3] > window.innerHeight - 32 }}>
                {Math.round(r()[2] * devicePixelRatio)} × {Math.round(r()[3] * devicePixelRatio)}
              </span>
            </div>
          )}
        </Show>
      </div>
    </Show>
  );
}

/** Wires host screenshot results and UI actions (region picker, copy link) to toasts. */
export function useBrowserActions() {
  onCleanup(
    on("ui-action", (m) => {
      if (m.name === "screenshot-region") setRegionPicking(true);
      if (m.name === "copy-url") {
        const raw = activeTab()?.url;
        const url = raw ? realTabUrl(raw) : "";
        if (url) navigator.clipboard.writeText(url).then(() => showToast("Link copied"), () => showToast("Couldn't copy the link"));
        act({ type: "focusContent" });
      }
    }),
  );
  onCleanup(
    on("screenshot", (m) => {
      if (m.error) return showToast(`Screenshot failed: ${m.error}`);
      const text =
        m.copied && m.path
          ? "Screenshot copied and saved"
          : m.copied
            ? "Screenshot copied to clipboard"
            : "Screenshot saved";
      showToast(
        {
          text,
          thumb: m.thumb,
          action: m.path ? { label: "Show in folder", run: () => send({ kind: "reveal", path: m.path! }) } : undefined,
        },
        5000,
      );
    }),
  );
  onCleanup(
    on("pdfSaved", (m) => {
      if (m.error) return showToast(`Couldn't save PDF: ${m.error}`);
      showToast(
        {
          text: `Saved ${m.name ?? "PDF"}`,
          action: m.path ? { label: "Show in folder", run: () => send({ kind: "reveal", path: m.path! }) } : undefined,
        },
        4500,
      );
    }),
  );
}

export function ToastHost() {
  return (
    <Show when={toast()}>
      {(t) => (
        <div class="toast" classList={{ rich: !!t().thumb }} role="status" data-overlay={t().action ? "" : undefined}>
          <Show when={t().thumb}>
            <img class="toast-thumb" src={t().thumb} alt="" />
          </Show>
          <div class="toast-body">
            <span>{t().text}</span>
            <Show when={t().action}>
              {(a) => (
                <button
                  class="toast-action"
                  onClick={() => {
                    a().run();
                    hideToast();
                  }}
                >
                  {a().label}
                </button>
              )}
            </Show>
          </div>
        </div>
      )}
    </Show>
  );
}
