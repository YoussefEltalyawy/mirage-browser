<p align="center">
  <img src="public/mirage-icon.png" width="96" alt="Mirage icon">
</p>

# Mirage

Fast, minimal, Arc-inspired browser for Windows. A native Rust host (Win32 +
DirectComposition) using the system WebView2 (Chromium) in **visual hosting**
mode — no Tauri, no Electron.

## Features

- **Native shell, web content** — the browser chrome is a SolidJS UI over a
  Rust/Win32 host; pages render in WebView2 composition visuals with GPU
  fade/slide transitions.
- **Chrome extensions** — install CRMs from the Chrome Web Store: Mirage
  downloads the CRX from Google's update service, verifies the CRX3
  signature like Chrome, and loads it via WebView2.
- **Password manager** — vault encrypted at rest with Windows DPAPI,
  autofill via a Mirage-owned popover (passwords are never handed to pages
  proactively).
- **History** — profile-scoped SQLite history at `mirage://history`, with
  omnibox suggestions.
- **Built-in PDF viewer/editor** — PDF.js + pdf-lib in the UI.
- **DRM** — Widevine and PlayReady playback through WebView2.
- **AI agent bridge** — implements the `globalThis.ego` native-binding
  contract so ego-compatible agents can drive tabs and pages.

## Stack

| Layer | Tech |
|---|---|
| Host | Rust, Win32, DirectComposition |
| UI | SolidJS, Vite, TypeScript |
| Rendering | WebView2 (Chromium, visual hosting) |
| PDF | PDF.js, pdf-lib |

## Build

Prerequisites: Windows with MSVC Build Tools, Rust, and Node.js.

```bash
npm install
npm run build          # UI -> dist/ (embedded into the app)
cargo build --release -p mirage
```

Dev mode: run `npm run dev` (Vite) and `cargo run -p mirage` — debug builds
load the UI from the dev server.

## Status

Personal project, currently at v0.10.0. Built and tested on Windows.
