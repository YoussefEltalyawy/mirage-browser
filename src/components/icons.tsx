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
export const IconSun = () => (
  <Svg><circle cx="8" cy="8" r="2.75" /><path d="M8 1.75v1.5M8 12.75v1.5M1.75 8h1.5M12.75 8h1.5M3.6 3.6l1.05 1.05M11.35 11.35l1.05 1.05M3.6 12.4l1.05-1.05M11.35 4.65l1.05-1.05" /></Svg>
);
export const IconMoon = () => <Svg><path d="M13 9.6A5.25 5.25 0 1 1 6.4 3a4.25 4.25 0 0 0 6.6 6.6z" /></Svg>;
export const IconGrid = () => (
  <Svg><rect x="2" y="2" width="5" height="5" rx="1.4" /><rect x="9" y="2" width="5" height="5" rx="1.4" /><rect x="2" y="9" width="5" height="5" rx="1.4" /><rect x="9" y="9" width="5" height="5" rx="1.4" /></Svg>
);
export const IconList = () => (
  <Svg><path d="M5 4h8M5 8h8M5 12h8" /><path d="M2.5 4h.5M2.5 8h.5M2.5 12h.5" /></Svg>
);
export const IconDownload = () => (
  <Svg><path d="M8 2.75v7.5M4.75 7 8 10.25 11.25 7" /><path d="M3 12.5v1.25A1.25 1.25 0 0 0 4.25 15h7.5a1.25 1.25 0 0 0 1.25-1.25V12.5" /></Svg>
);
export const IconPause = () => <Svg size={14}><path d="M5 3.5v9M11 3.5v9" /></Svg>;
export const IconPlay = () => <Svg size={14}><path d="M4.5 3.5l8 4.5-8 4.5z" /></Svg>;
export const IconFolder = () => (
  <Svg><path d="M2 4.25A1.25 1.25 0 0 1 3.25 3h3.2c.5 0 .97.24 1.26.65l.75 1h5.29A1.25 1.25 0 0 1 14.75 6v5.75a1.25 1.25 0 0 1-1.25 1.25H3.25A1.25 1.25 0 0 1 2 11.75z" /></Svg>
);
export const IconCamera = () => (
  <Svg><path d="M2.5 5.5A1.5 1.5 0 0 1 4 4h1.25l1-1.25h3.5l1 1.25H12a1.5 1.5 0 0 1 1.5 1.5v5.5A1.5 1.5 0 0 1 12 12.5H4A1.5 1.5 0 0 1 2.5 11z" /><circle cx="8" cy="8.25" r="2.25" /></Svg>
);
export const IconGear = () => (
  <Svg size={14}><circle cx="8" cy="8" r="2" /><path d="M8 1.75l1.1 1.6 1.9-.4.4 1.9 1.6 1.1-1 1.65 1 1.65-1.6 1.1-.4 1.9-1.9-.4L8 14.25l-1.1-1.6-1.9.4-.4-1.9-1.6-1.1 1-1.65-1-1.65 1.6-1.1.4-1.9 1.9.4z" /></Svg>
);
export const IconMuted = () => (
  <Svg size={14}><path d="M3 6.2h2L8 4v8L5 9.8H3z" /><path d="M10.5 6.5l3 3M13.5 6.5l-3 3" /></Svg>
);
export const IconKey = () => (
  <Svg size={14}><circle cx="5.5" cy="8.5" r="3" /><path d="M7.8 6.5 13.5 3M11.5 4.2l1.6 1.8M9.8 5.3l1.4 1.6" /></Svg>
);
export const IconEye = () => (
  <Svg size={14}><path d="M1.8 8s2.3-4.2 6.2-4.2S14.2 8 14.2 8s-2.3 4.2-6.2 4.2S1.8 8 1.8 8z" /><circle cx="8" cy="8" r="1.9" /></Svg>
);
export const IconEyeOff = () => (
  <Svg size={14}><path d="M2.5 2.5l11 11M6.5 6.6a2 2 0 0 0 2.9 2.9M3.6 5.2C2.4 6.3 1.8 8 1.8 8s2.3 4.2 6.2 4.2c1.3 0 2.4-.4 3.3-1M6.3 4c.5-.1 1.1-.2 1.7-.2 3.9 0 6.2 4.2 6.2 4.2a10.4 10.4 0 0 1-1.9 2.5" /></Svg>
);
export const IconCopy = () => (
  <Svg size={14}><rect x="5.5" y="5.5" width="7.5" height="7.5" rx="1.5" /><path d="M3.5 10.5H3a1.5 1.5 0 0 1-1.5-1.5V3.5A1.5 1.5 0 0 1 3 2h5.5A1.5 1.5 0 0 1 10 3.5V4" /></Svg>
);
export const IconSparkle = () => (
  <Svg size={14}><path d="M8 2l1.3 3.7L13 7l-3.7 1.3L8 12 6.7 8.3 3 7l3.7-1.3z" /></Svg>
);
export const IconTrash = () => (
  <Svg size={14}><path d="M3 4.5h10M6 4.5V3a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v1.5M4.5 4.5l.6 8a1.2 1.2 0 0 0 1.2 1.1h3.4a1.2 1.2 0 0 0 1.2-1.1l.6-8" /></Svg>
);
export const IconEdit = () => (
  <Svg size={14}><path d="M10.8 2.6a1.4 1.4 0 0 1 2 2L5.5 12l-2.8.7.7-2.8z" /></Svg>
);
export const IconStar = (p: { filled?: boolean }) => (
  <Svg>
    <path
      d="M8 2.2 9.8 5.8l4 .6-2.9 2.8.7 4L8 11.3l-3.6 1.9.7-4L2.2 6.4l4-.6z"
      fill={p.filled ? "currentColor" : "none"}
    />
  </Svg>
);
export const IconCheck = () => <Svg size={14}><path d="M3.5 8.5l3 3 6-7" /></Svg>;
export const IconBot = () => (
  <Svg>
    <rect x="3" y="5.5" width="10" height="7.5" rx="2" />
    <path d="M8 5.5V3.5M6 3.5h4" />
    <path d="M6 8v1.2M10 8v1.2" />
  </Svg>
);

/** Monoline outline version of Mirage's sunset/horizon/waves emblem, staggered for crisp 1x/2x sidebar rendering. */
export const IconMirage = () => (
  <svg
    width={17}
    height={17}
    viewBox="0 0 18 18"
    fill="none"
    stroke="currentColor"
    stroke-width="1.25"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <defs>
      <clipPath id="mirage-logo-clip">
        <rect x="1.5" y="1.5" width="15" height="15" rx="3.6" />
      </clipPath>
    </defs>
    <g clip-path="url(#mirage-logo-clip)">
      {/* Horizon & rising/setting sun */}
      <path d="M1.5 7.3H16.5" />
      <path d="M5.2 7.3a3.8 3.8 0 0 1 7.6 0" />
      {/* Upper wave: crests left, dips right-of-center, rises right */}
      <path d="M1.2 9.9c2-.75 4-.15 6.4.62 2.3.74 4.7.3 9.2-.92" />
      {/* Lower wave: rises left-center, slopes down right — 3px+ clear separation everywhere */}
      <path d="M1.2 14.2c2.3-1.25 4.5-1.35 7-.55 2.4.76 4.8.85 8.6.55" />
    </g>
    <rect x="1.5" y="1.5" width="15" height="15" rx="3.6" stroke-width="1.3" />
  </svg>
);

/* File-kind glyphs for downloads (monochrome, 18px usage). */
export const IconFileGeneric = () => (
  <Svg size={18}><path d="M4 1.75h5.5L13 5.25v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-11.5a1 1 0 0 1 1-1z" /><path d="M9.5 1.75v3.5H13" /></Svg>
);
export const IconFileImage = () => (
  <Svg size={18}><rect x="2.5" y="3" width="11" height="10" rx="1.5" /><circle cx="5.9" cy="6.4" r="1.1" /><path d="M3 11.5l3.2-3 2.3 2.1 2.5-2.4 2.5 2.3" /></Svg>
);
export const IconFileVideo = () => (
  <Svg size={18}><rect x="2.5" y="3.5" width="11" height="9" rx="1.5" /><path d="M6.8 6.2l3.7 1.8-3.7 1.8z" fill="currentColor" stroke="none" /></Svg>
);
export const IconFileAudio = () => (
  <Svg size={18}><path d="M5.5 11.5V5l6-1.2v6.4" /><circle cx="4" cy="11.7" r="1.7" /><circle cx="10" cy="10.4" r="1.7" /></Svg>
);
export const IconFileArchive = () => (
  <Svg size={18}><rect x="3" y="2" width="10" height="12" rx="1.5" /><path d="M8 2v1.2M8 4.4v1.2M8 6.8v1.2" /><rect x="7" y="9.2" width="2" height="2.6" rx="0.6" /></Svg>
);
export const IconFileDoc = () => (
  <Svg size={18}><path d="M4 1.75h5.5L13 5.25v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-11.5a1 1 0 0 1 1-1z" /><path d="M9.5 1.75v3.5H13" /><path d="M5.5 8.5h5M5.5 10.7h5" /></Svg>
);
export const IconFilePdf = () => (
  <Svg size={18}><path d="M4 1.75h5.5L13 5.25v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-11.5a1 1 0 0 1 1-1z" /><path d="M9.5 1.75v3.5H13" /><path d="M5.4 11.6c.8-2 2.5-3 4-3.4.4-.9.5-1.7 1-1.7.6 0 .4 1.1-.3 1.9.9-.1 1.7-.2 2 .3.2.6-1 1-2 .7-.8.6-1.6 1.3-2.4 1.1-.6.8-1.3 1.7-2 1.7-.6 0-.7-.7-.3-1.6z" stroke-width="0.9" /></Svg>
);
export const IconFileApp = () => (
  <Svg size={18}><rect x="2.5" y="2.5" width="11" height="11" rx="2.5" /><path d="M5.5 8l2 2 3-3.5" /></Svg>
);

export const IconUser = () => (
  <Svg><circle cx="8" cy="5.5" r="2.5" /><path d="M3.5 13.5c.6-2.5 2.4-4 4.5-4s3.9 1.5 4.5 4" /></Svg>
);

/* Two side-by-side rounded panes. */
export const IconSplit = () => (
  <Svg>
    <rect x="1.8" y="3" width="5.4" height="10" rx="1.6" />
    <rect x="8.8" y="3" width="5.4" height="10" rx="1.6" />
  </Svg>
);

/* Window pop-out: a small window lifting out of a larger one. */
export const IconNewWindow = () => (
  <Svg>
    <rect x="1.8" y="4.8" width="8.4" height="8.4" rx="1.8" />
    <path d="M6.2 4.8V3.6a1.8 1.8 0 0 1 1.8-1.8h4.4a1.8 1.8 0 0 1 1.8 1.8v4.4a1.8 1.8 0 0 1-1.8 1.8h-1.2" />
  </Svg>
);
export const IconMask = () => (
  <Svg>
    <path d="M2.2 5.1C3.7 4 5.6 3.4 8 3.4s4.3.6 5.8 1.7l-.8 4.4a1.8 1.8 0 0 1-1.8 1.5H4.8A1.8 1.8 0 0 1 3 9.5z" />
    <path d="m3.1 5.8-1.4-.7m11.2.7 1.4-.7M5.3 7.2h.1m5.2 0h.1" />
  </Svg>
);
