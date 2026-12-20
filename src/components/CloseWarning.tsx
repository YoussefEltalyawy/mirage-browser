import { createSignal, onCleanup, Show } from "solid-js";
import { on, send, type HostMessages } from "../ipc";
import { Button } from "./ui";

const [warning, setWarning] = createSignal<HostMessages["closeWarning"]>();
export const closeWarningOpen = () => !!warning();

export default function CloseWarning() {
  onCleanup(on("closeWarning", (m) => setWarning(m)));
  const answer = (confirmed: boolean) => {
    send({ kind: "answerClose", token: warning()?.token, confirmed });
    setWarning(undefined);
  };
  return (
    <Show when={warning()} keyed>
      {(m) => (
        <div class="dialog-backdrop close-warning" data-overlay>
          <div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="close-title" aria-describedby="close-description"
            ref={(node) => requestAnimationFrame(() => node.querySelector("button")?.focus())}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === "Escape") answer(false);
              if (e.key === "Tab") {
                e.preventDefault();
                const buttons = e.currentTarget.querySelectorAll("button");
                buttons[document.activeElement === buttons[0] ? 1 : 0]?.focus();
              }
            }}>
            <p class="dialog-title" id="close-title">{m.title}</p>
            <div id="close-description">
              <Show when={m.documents > 0}>
                <p class="dialog-text">Unsaved changes to {m.documents === 1 ? "one PDF" : `${m.documents} PDFs`} will be lost. Cancel to save first.</p>
              </Show>
              <Show when={m.downloads > 0}>
                <p class="dialog-text">{m.downloads === 1 ? "One download" : `${m.downloads} downloads`} will be interrupted.</p>
              </Show>
            </div>
            <div class="dialog-actions">
              <Button onClick={() => answer(false)}>Cancel</Button>
              <Button variant="danger" onClick={() => answer(true)}>Continue anyway</Button>
            </div>
          </div>
        </div>
      )}
    </Show>
  );
}
