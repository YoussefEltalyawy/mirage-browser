import { createUniqueId } from "solid-js";

/** A piece of the Mirage mark, painted in the active Space's colors. */
export default function Horizon() {
  const sun = createUniqueId();
  return (
    <svg class="m-horizon" viewBox="0 0 320 88" preserveAspectRatio="xMaxYMax slice" aria-hidden="true">
      <defs>
        <linearGradient id={sun} x2="0" y2="1">
          <stop stop-color="#ffdf99" />
          <stop offset="1" stop-color="#ff946b" />
        </linearGradient>
      </defs>
      <path d="M214 49a23 23 0 0 1 46 0Z" fill={`url(#${sun})`} />
      <path fill="currentColor" opacity=".19" d="M0 53Q52 29 106 46T216 48Q246 52 272 42T320 29V88H0Z" />
      <path fill="currentColor" opacity=".32" d="M0 62Q54 77 120 52C170 33 213 64 267 51Q293 44 320 48V88H0Z" />
      <path fill="currentColor" opacity=".52" d="M0 75C82 46 126 50 186 62S262 66 320 51V88H0Z" />
      <path stroke="#ffe3aa" stroke-linecap="round" opacity=".9" d="M216 54h39m-31 3h22m-14 3h16m-19 3h8" />
      <path fill="var(--m-popover)" d="M0 61Q44 81 107 67C185 50 228 98 320 63V88H0Z" />
    </svg>
  );
}
