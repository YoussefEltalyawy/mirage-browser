import { createSignal, For, onCleanup, Show } from "solid-js";
import { extensionOp, on, type HostMessages } from "../ipc";

type Install = HostMessages["install"];

const [current, setCurrent] = createSignal<Install | null>(null);
const [toast, setToast] = createSignal<string | null>(null);

/** The confirmation dialog is modal: the host routes all input to the UI while it's open. */
export const installOpen = () => {
  const p = current()?.phase;
  return p === "confirm" || p === "installing" || p === "error";
};

let toastTimer: number | undefined;
function showToast(text: string) {
  setToast(text);
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => setToast(null), 2600);
}

export default function InstallDialog() {
  onCleanup(
    on("install", (m) => {
      if (m.phase === "done") {
        setCurrent(null);
        showToast(`${m.name ?? "Extension"} added to Mirage`);
      } else if (m.phase === "cancelled") {
        setCurrent(null);
      } else if (m.phase === "loading") {
        clearTimeout(toastTimer);
        setToast("Fetching extension…");
      } else {
        setToast(null);
        if (m.phase === "confirm") shownAt = performance.now();
        setCurrent((prev) => ({ ...prev, ...m }));
      }
    }),
  );

  // The dialog appears seconds after the click; ignore input that was already in flight so a
  // stray Space/Enter can't grant permissions.
  let shownAt = 0;
  const answer = (ok: boolean) => {
    const c = current();
    if (!c) return;
    if (ok && performance.now() - shownAt < 600) return;
    if (c.phase === "error") return setCurrent(null);
    extensionOp("confirm", { id: c.id, ok });
    if (!ok) setCurrent(null);
  };

  return (
    <>
      <Show when={installOpen()}>
        <div class="dialog-backdrop" onPointerDown={(e) => e.target === e.currentTarget && current()?.phase !== "installing" && answer(false)}>
          <div class="dialog" role="dialog" aria-modal="true" onKeyDown={(e) => e.key === "Escape" && answer(false)}>
            <Show
              when={current()?.phase !== "error"}
              fallback={
                <>
                  <p class="dialog-title">Couldn't add the extension</p>
                  <p class="dialog-text">{current()?.error}</p>
                  <div class="dialog-actions">
                    <button class="btn primary" ref={(el) => requestAnimationFrame(() => el.focus())} onClick={() => answer(false)}>OK</button>
                  </div>
                </>
              }
            >
              <div class="dialog-head">
                <Show when={current()?.icon} fallback={<div class="dialog-icon placeholder" />}>
                  <img class="dialog-icon" src={current()!.icon!} alt="" />
                </Show>
                <div>
                  <p class="dialog-title">{current()?.update ? "Update" : "Add"} “{current()?.name}”?</p>
                  <p class="dialog-text">From the Chrome Web Store</p>
                </div>
              </div>
              <Show when={current()?.permissions?.length}>
                <p class="dialog-label">It can:</p>
                <ul class="dialog-perms">
                  <For each={current()?.permissions}>{(p) => <li>{p}</li>}</For>
                </ul>
              </Show>
              <div class="dialog-actions">
                <button class="btn" disabled={current()?.phase === "installing"} ref={(el) => requestAnimationFrame(() => el.focus())} onClick={() => answer(false)}>
                  Cancel
                </button>
                <button class="btn primary" disabled={current()?.phase === "installing"} onClick={() => answer(true)}>
                  {current()?.phase === "installing" ? "Adding…" : current()?.update ? "Update" : "Add extension"}
                </button>
              </div>
            </Show>
          </div>
        </div>
      </Show>
      <Show when={toast()}>
        <div class="toast" role="status">{toast()}</div>
      </Show>
    </>
  );
}
