import type { JSX } from "solid-js";

const Svg = (p: { children: JSX.Element; size?: number }) => (
  <svg
    width={p.size ?? 16}
    height={p.size ?? 16}
    viewBox="0 0 16 16"
    fill="none"
    stroke="currentColor"
    stroke-width="1.5"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    {p.children}
  </svg>
);

export const IconBack = () => <Svg><path d="M10 3.5 5.5 8l4.5 4.5" /></Svg>;
export const IconForward = () => <Svg><path d="M6 3.5 10.5 8 6 12.5" /></Svg>;
export const IconReload = () => (
  <Svg><path d="M13 8a5 5 0 1 1-1.6-3.7" /><path d="M13 2.8v2.7h-2.7" /></Svg>
);
export const IconStop = () => <Svg><path d="M4.5 4.5l7 7M11.5 4.5l-7 7" /></Svg>;
export const IconSidebar = () => (
  <Svg><rect x="2" y="3" width="12" height="10" rx="2" /><path d="M6.5 3v10" /></Svg>
);
export const IconPlus = () => <Svg><path d="M8 3.5v9M3.5 8h9" /></Svg>;
export const IconClose = () => <Svg size={14}><path d="M4.5 4.5l7 7M11.5 4.5l-7 7" /></Svg>;
export const IconSearch = () => (
  <Svg size={14}><circle cx="7" cy="7" r="4" /><path d="m10 10 3 3" /></Svg>
);
export const IconLock = () => (
  <Svg size={12}><rect x="3.5" y="7" width="9" height="6.5" rx="1.5" /><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" /></Svg>
);
export const IconGlobe = () => (
  <Svg size={16}><circle cx="8" cy="8" r="5.5" /><path d="M2.5 8h11M8 2.5c1.6 1.6 2.3 3.5 2.3 5.5S9.6 11.9 8 13.5C6.4 11.9 5.7 10 5.7 8S6.4 4.1 8 2.5Z" /></Svg>
);
export const IconSpeaker = () => (
  <Svg size={14}><path d="M3 6.2h2L8 4v8L5 9.8H3z" /><path d="M10.5 6a2.6 2.6 0 0 1 0 4" /></Svg>
);

/* Caption glyphs follow Windows 11 proportions (10px, hairline). */
const Cap = (p: { children: JSX.Element }) => (
  <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1" aria-hidden="true">
    {p.children}
  </svg>
);
export const CapMin = () => <Cap><path d="M0 5h10" /></Cap>;
export const CapMax = () => <Cap><rect x="0.5" y="0.5" width="9" height="9" rx="1" /></Cap>;
export const CapRestore = () => (
  <Cap><rect x="0.5" y="2.5" width="7" height="7" rx="1" /><path d="M2.5 2.5V1.5a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-1" /></Cap>
);
export const CapClose = () => <Cap><path d="M0.5 0.5l9 9M9.5 0.5l-9 9" /></Cap>;
export const IconPuzzle = () => (
  <Svg><path d="M6.5 2.75a1.5 1.5 0 0 1 3 0V4h2.25c.41 0 .75.34.75.75V7h-1.25a1.5 1.5 0 0 0 0 3h1.25v2.25c0 .41-.34.75-.75.75H9.5v-1.25a1.5 1.5 0 0 0-3 0V13H4.25a.75.75 0 0 1-.75-.75V10h1.25a1.5 1.5 0 0 0 0-3H3.5V4.75c0-.41.34-.75.75-.75H6.5z" /></Svg>
);
export const IconMore = () => (
  <Svg size={14}><circle cx="4" cy="8" r="0.9" fill="currentColor" /><circle cx="8" cy="8" r="0.9" fill="currentColor" /><circle cx="12" cy="8" r="0.9" fill="currentColor" /></Svg>
);
