import { createSignal } from "solid-js";

export interface Toast {
  text: string;
  thumb?: string;
  action?: { label: string; run: () => void };
}

const [toast, setToast] = createSignal<Toast | null>(null);
export { toast };

let timer: number | undefined;
/** Shows a toast; `ms` 0 keeps it until replaced. */
export function showToast(t: Toast | string, ms = 2600) {
  setToast(typeof t === "string" ? { text: t } : t);
  clearTimeout(timer);
  if (ms) timer = window.setTimeout(() => setToast(null), ms);
}
export const hideToast = () => setToast(null);
