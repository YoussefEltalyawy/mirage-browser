// Ask-style design system primitives: monochrome, fills instead of borders,
// quick physical motion. Styled by src/ui.css.
import { createEffect, createSignal, For, onCleanup, Show, type JSX } from "solid-js";

/* ------------------------------------------------------------------ Group */

export function Group(p: { title?: string; note?: JSX.Element | string; actions?: JSX.Element; children: JSX.Element }) {
  return (
    <section class="m-group-wrap">
      <Show when={p.title != null || p.actions != null}>
        <header class="m-group-head">
          <span class="m-group-title">{p.title}</span>
          <span class="m-group-actions">{p.actions}</span>
        </header>
      </Show>
      <div class="m-group">{p.children}</div>
      <Show when={p.note != null}>
        <p class="m-group-note">{p.note}</p>
      </Show>
    </section>
  );
}

/* -------------------------------------------------------------------- Row */

export function Row(p: {
  label: JSX.Element | string;
  desc?: JSX.Element | string;
  icon?: JSX.Element;
  disabled?: boolean;
  onClick?: () => void;
  children?: JSX.Element;
}) {
  const labelText = () => (typeof p.label === "string" ? p.label : "");
  const descText = () => (typeof p.desc === "string" ? p.desc : "");
  const inner = (
    <>
      <Show when={p.icon}>
        <span class="m-row-icon">{p.icon}</span>
      </Show>
      <span class="m-row-text">
        <span class="m-row-label">{p.label}</span>
        <Show when={p.desc != null}>
          <span class="m-row-desc">{p.desc}</span>
        </Show>
      </span>
      <Show when={p.children != null}>
        <span class="m-row-ctl" classList={{ dim: !!p.disabled }}>{p.children}</span>
      </Show>
    </>
  );
  if (p.onClick) {
    return (
      <button type="button" class="m-row click" data-label={labelText()} data-desc={descText()} onClick={p.onClick}>
        {inner}
      </button>
    );
  }
  return (
    <div class="m-row" data-label={labelText()} data-desc={descText()}>
      {inner}
    </div>
  );
}

/* -------------------------------------------------------------- Segmented */

export function Segmented<T extends string>(p: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
}) {
  let track: HTMLDivElement | undefined;
  const [pos, setPos] = createSignal<{ x: number; y: number; w: number; h: number } | null>(null);

  const measure = () => {
    if (!track) return;
    const idx = p.options.findIndex((o) => o.value === p.value);
    const btn = track.querySelectorAll(".m-seg-btn")[idx] as HTMLElement | undefined;
    setPos(btn ? { x: btn.offsetLeft, y: btn.offsetTop, w: btn.offsetWidth, h: btn.offsetHeight } : null);
  };
  createEffect(() => {
    p.value;
    measure();
  });
  const ro = new ResizeObserver(measure);
  onCleanup(() => ro.disconnect());

  const onKey = (e: KeyboardEvent) => {
    if (p.disabled || !["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) return;
    const idx = p.options.findIndex((o) => o.value === p.value);
    const next = e.key === "Home" ? 0 : e.key === "End" ? p.options.length - 1
      : (idx + (e.key === "ArrowRight" ? 1 : -1) + p.options.length) % p.options.length;
    if (next >= 0 && next < p.options.length) {
      e.preventDefault();
      track?.querySelectorAll<HTMLButtonElement>(".m-seg-btn")[next]?.focus();
      p.onChange(p.options[next].value);
    }
  };

  return (
    <div
      ref={(el) => {
        track = el;
        ro.observe(el);
        requestAnimationFrame(measure);
      }}
      class="m-seg"
      classList={{ disabled: !!p.disabled }}
      role="radiogroup"
      onKeyDown={onKey}
    >
      <span
        class="m-seg-thumb"
        style={pos() ? { transform: `translate(${pos()!.x}px, ${pos()!.y}px)`, width: `${pos()!.w}px`, height: `${pos()!.h}px` } : { opacity: "0" }}
      />
      <For each={p.options}>
        {(o) => (
          <button
            type="button"
            role="radio"
            aria-checked={p.value === o.value}
            tabIndex={p.value === o.value ? 0 : -1}
            class="m-seg-btn"
            classList={{ on: p.value === o.value }}
            disabled={p.disabled}
            onClick={() => p.onChange(o.value)}
          >
            {o.label}
          </button>
        )}
      </For>
    </div>
  );
}

/* ----------------------------------------------------------------- Switch */

export function Switch(p: { checked: boolean; onChange: (v: boolean) => void; disabled?: boolean; label?: string }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={p.checked}
      aria-label={p.label}
      class="m-switch"
      classList={{ on: p.checked }}
      disabled={p.disabled}
      onClick={() => p.onChange(!p.checked)}
    >
      <span class="m-switch-knob" />
    </button>
  );
}

/* ----------------------------------------------------------------- Button */

export function Button(p: {
  variant?: "default" | "primary" | "ghost" | "danger";
  icon?: JSX.Element;
  onClick?: (e: MouseEvent) => void;
  disabled?: boolean;
  title?: string;
  type?: "button" | "submit";
  children?: JSX.Element;
}) {
  return (
    <button
      type={p.type ?? "button"}
      class={`m-btn ${p.variant ?? "default"}`}
      title={p.title}
      disabled={p.disabled}
      onClick={(e) => p.onClick?.(e)}
    >
      <Show when={p.icon}>
        <span class="m-btn-icon">{p.icon}</span>
      </Show>
      {p.children}
    </button>
  );
}

/* ------------------------------------------------------------- IconButton */

export function IconButton(p: { title: string; onClick: (e: MouseEvent) => void; children: JSX.Element; active?: boolean; disabled?: boolean }) {
  return (
    <button
      type="button"
      class="m-iconbtn"
      classList={{ active: !!p.active }}
      title={p.title}
      aria-label={p.title}
      disabled={p.disabled}
      onClick={(e) => p.onClick(e)}
    >
      {p.children}
    </button>
  );
}

/* ------------------------------------------------------------ SearchField */

export function SearchField(p: {
  value: string;
  onInput: (v: string) => void;
  placeholder: string;
  kbd?: string;
  pill?: boolean;
  width?: number;
  autofocus?: boolean;
  onKeyDown?: (e: KeyboardEvent) => void;
  ref?: (el: HTMLInputElement) => void;
}) {
  return (
    <span class="m-search" classList={{ pill: !!p.pill }} style={p.width ? { width: `${p.width}px` } : {}}>
      <svg class="m-search-icon" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round">
        <circle cx="7" cy="7" r="4" />
        <path d="m10 10 3 3" />
      </svg>
      <input
        ref={(el) => {
          p.ref?.(el);
          if (p.autofocus) requestAnimationFrame(() => el.focus());
        }}
        type="text"
        value={p.value}
        placeholder={p.placeholder}
        spellcheck={false}
        onInput={(e) => p.onInput(e.currentTarget.value)}
        onKeyDown={(e) => p.onKeyDown?.(e)}
      />
      <Show when={p.kbd}>
        <kbd class="m-kbd">{p.kbd}</kbd>
      </Show>
    </span>
  );
}

/* ------------------------------------------------------------------- Kbd */

export function Kbd(p: { children: JSX.Element | string }) {
  return <kbd class="m-kbd">{p.children}</kbd>;
}

/* ----------------------------------------------------------------- Slider */

export function Slider(p: { value: number; min: number; max: number; onInput: (v: number) => void; ariaLabel?: string; disabled?: boolean }) {
  const pct = () => ((p.value - p.min) / (p.max - p.min)) * 100;
  return (
    <input
      type="range"
      class="m-slider"
      aria-label={p.ariaLabel}
      min={p.min}
      max={p.max}
      value={p.value}
      disabled={p.disabled}
      style={{ "--pct": `${pct()}%` }}
      onInput={(e) => p.onInput(Number(e.currentTarget.value))}
    />
  );
}

/* ------------------------------------------------------------------- Dots */

export function Dots(p: { options: { value: number; color: string; title: string }[]; value: number; onChange: (v: number) => void }) {
  return (
    <span class="m-dots">
      <For each={p.options}>
        {(o) => (
          <button
            type="button"
            class="m-dot"
            classList={{ on: p.value === o.value }}
            title={o.title}
            style={{ background: o.color }}
            onClick={() => p.onChange(o.value)}
          />
        )}
      </For>
    </span>
  );
}

/* -------------------------------------------------------------- TextInput */

export function TextInput(p: {
  value: string;
  onInput: (v: string) => void;
  placeholder?: string;
  type?: string;
  autofocus?: boolean;
  mono?: boolean;
  onKeyDown?: (e: KeyboardEvent) => void;
  ref?: (el: HTMLInputElement) => void;
}) {
  return (
    <input
      ref={(el) => {
        p.ref?.(el);
        if (p.autofocus) requestAnimationFrame(() => el.focus());
      }}
      class="m-input"
      classList={{ mono: !!p.mono }}
      type={p.type ?? "text"}
      value={p.value}
      placeholder={p.placeholder}
      spellcheck={false}
      onInput={(e) => p.onInput(e.currentTarget.value)}
      onKeyDown={(e) => p.onKeyDown?.(e)}
    />
  );
}

/* ------------------------------------------------------------------ Select */

export function Select(p: {
  value: string;
  options: { value: string; label: string }[];
  onChange: (v: string) => void;
  ariaLabel?: string;
  disabled?: boolean;
}) {
  return (
    <select
      class="m-select"
      aria-label={p.ariaLabel}
      value={p.value}
      disabled={p.disabled}
      onChange={(e) => p.onChange(e.currentTarget.value)}
    >
      <For each={p.options}>{(option) => <option value={option.value}>{option.label}</option>}</For>
    </select>
  );
}

/* --------------------------------------------- inline destructive confirm */

/** Inline confirm state machine: the second `arm` call fires; the first auto-cancels. */
export function useInlineConfirm(autoCancelMs = 6000) {
  const [armedKey, setArmedKey] = createSignal<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const arm = (key: string, fn: () => void) => {
    if (armedKey() === key) {
      setArmedKey(null);
      clearTimeout(timer);
      fn();
    } else {
      setArmedKey(key);
      clearTimeout(timer);
      timer = setTimeout(() => setArmedKey(null), autoCancelMs);
    }
  };
  const cancel = () => {
    setArmedKey(null);
    clearTimeout(timer);
  };
  onCleanup(() => clearTimeout(timer));
  return { armedKey, arm, cancel };
}

/** Status text with a small coloured dot (Setup rows etc). */
export function StatusText(p: { tone: "ok" | "warn" | "dim"; children: JSX.Element | string }) {
  return (
    <span class={`m-status ${p.tone}`}>
      <span class="m-status-dot" />
      {p.children}
    </span>
  );
}
