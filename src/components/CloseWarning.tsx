import { createSignal, onCleanup, Show } from "solid-js";
import { on, send, type HostMessages } from "../ipc";
import { Button } from "./ui";
import { IconDownload, IconEdit } from "./icons";
import Horizon from "./Horizon";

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
            <div class="warning-scene" aria-hidden="true">
              <Horizon />
              <span class="warning-tile">{m.documents ? <IconEdit /> : <IconDownload />}</span>
            </div>
            <h2 class="dialog-title" id="close-title">{m.title}</h2>
            <div id="close-description">
              <Show when={m.documents > 0}>
                <p class="dialog-text">{m.documents === 1 ? "Your PDF edits will be lost." : `You’ll lose your edits to ${m.documents} PDFs.`} Cancel to save first.</p>
              </Show>
              <Show when={m.downloads > 0}>
                <p class="dialog-text">{m.downloads === 1 ? "One download" : `${m.downloads} downloads`} will be interrupted.</p>
              </Show>
            </div>
            <div class="dialog-actions">
              <Button onClick={() => answer(false)}>Cancel</Button>
              <Button variant="danger" onClick={() => answer(true)}>{m.confirm}</Button>
            </div>
          </div>
        </div>
      )}
    </Show>
  );
}
