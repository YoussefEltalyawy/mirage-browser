import { createSignal, onCleanup, onMount } from "solid-js";
import { act, on, send } from "../ipc";
import { IconBack, IconClose, IconForward, IconSearch } from "./icons";
import { IconButton } from "./ui";

export default function FindBar(p: { tab: number; onClose: () => void }) {
  const [text, setText] = createSignal("");
  const [count, setCount] = createSignal(0);
  const [index, setIndex] = createSignal(-1);
  let input!: HTMLInputElement;
  let stopped = false;

  const find = (op: "next" | "prev") => {
    stopped = false;
    send({ kind: "find", op, text: text() });
  };
  const stop = () => {
    if (stopped) return;
    stopped = true;
    send({ kind: "find", op: "stop", text: text() });
  };
  const close = () => {
    stop();
    p.onClose();
    act({ type: "focusContent" });
  };

  onMount(() => requestAnimationFrame(() => input?.focus()));
  onCleanup(stop);
  onCleanup(
    on("findState", (m) => {
      if (m.tab !== p.tab) return;
      setCount(Math.max(0, m.count));
      setIndex(m.index);
    }),
  );
  onCleanup(
    on("ui-action", (m) => {
      if (m.name === "find-next") find("next");
      if (m.name === "find-prev") find("prev");
    }),
  );

  const current = () => (count() > 0 ? Math.min(count(), Math.max(1, index() + 1)) : 0);
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      find(e.shiftKey ? "prev" : "next");
    }
  };

  return (
    <div class="find-bar" data-overlay="" role="search">
      <IconSearch />
      <input
        ref={input}
        type="text"
        value={text()}
        placeholder="Find in page"
        aria-label="Find in page"
        spellcheck={false}
        autocomplete="off"
        onInput={(e) => {
          const query = e.currentTarget.value;
          setText(query);
          stopped = false;
          send({ kind: "find", op: "start", text: query });
        }}
        onKeyDown={onKeyDown}
      />
      <span class="find-bar-count" aria-live="polite">{current()}/{count()}</span>
      <IconButton title="Previous match" disabled={!count()} onClick={() => find("prev")}><IconBack /></IconButton>
      <IconButton title="Next match" disabled={!count()} onClick={() => find("next")}><IconForward /></IconButton>
      <IconButton title="Close find bar" onClick={close}><IconClose /></IconButton>
    </div>
  );
}
