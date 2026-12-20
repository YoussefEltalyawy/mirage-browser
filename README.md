<p align="center">
  <img src="public/mirage-icon.png" width="96" alt="Mirage icon">
</p>

<h1 align="center">Mirage</h1>

<p align="center">
  A fast, minimal, Arc-inspired browser for Windows.<br>
  Native Rust/Win32 shell, WebView2 rendering, and an agent-ready automation bridge — no Electron, no Tauri.
</p>

<p align="center">
  <a href="https://github.com/YoussefEltalyawy/mirage-browser/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/YoussefEltalyawy/mirage-browser?display_name=tag"></a>
  <a href="https://github.com/YoussefEltalyawy/mirage-browser/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/YoussefEltalyawy/mirage-browser/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <img alt="Platform: Windows x64" src="https://img.shields.io/badge/platform-Windows%20x64-0078D4">
</p>

<p align="center">
  <a href="https://github.com/YoussefEltalyawy/mirage-browser/releases/latest"><strong>Download Mirage for Windows</strong></a> ·
  <a href="#features">Features</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <img src="docs/media/showcase.gif" alt="Mirage browser showcase: adaptive navigation, tabs, bookmarks, settings, and PDF viewing"><br>
  <a href="docs/media/showcase.mp4">Watch the full adaptive top-bar showcase video</a>
</p>

## Why Mirage?

Mirage explores what a modern Windows browser can be when the shell is truly native: small, fast, visually quiet, and automatable without giving up Chromium compatibility. Pages run in the system WebView2 runtime while Mirage's own interface is a lightweight SolidJS application composited directly by a Rust host.

## Features

- **Native Windows shell** — frameless Win32 windowing, DirectComposition visuals, Mica/Acrylic materials, GPU transitions, and responsive tab management.
- **Arc-inspired Spaces** — organize browsing into color-coded spaces with pinned and essential tabs.
- **Bookmarks and bookmarklets** — persistent profile-scoped bookmarks plus executable `javascript:` bookmarklets, available in both sidebar and in-page navigation modes.
- **Chrome Web Store extensions** — install compatible extensions; Mirage verifies CRX3 packages before loading them through WebView2.
- **Built-in password manager** — Windows DPAPI-encrypted vault, user-approved autofill, and no proactive password exposure to pages.
- **Built-in PDF viewer/editor** — open, inspect, annotate, rotate, and save PDFs without leaving the browser.
- **Downloads and history** — profile-scoped SQLite history, omnibox suggestions, and a native downloads interface.
- **Configurable interface** — theme, window material, navigation layout, space colors, and locally installed interface fonts.
- **Signed app updates** — update manifests are signed and include version, size, and download progress in Settings.
- **AI agent bridge** — the bundled `mirage-browser` CLI implements the ego-compatible automation contract for agent-driven browsing.
- **DRM playback** — Widevine and PlayReady support through WebView2 where the system runtime and service permit it.

## Showcase

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/hero.png" alt="Mirage main window with adaptive navigation and web content">
      <p align="center"><strong>Minimal native browser chrome</strong></p>
    </td>
    <td width="50%">
      <img src="docs/media/adaptive.png" alt="Mirage adaptive top bar matching the web.dev site color">
      <p align="center"><strong>Adaptive top bar follows the site</strong></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/media/spaces.png" alt="Mirage spaces overview and tab organization">
      <p align="center"><strong>Spaces, pinned tabs, and essentials</strong></p>
    </td>
    <td width="50%">
      <img src="docs/media/bookmarks.png" alt="Mirage bookmarks panel with JavaScript bookmarklets">
      <p align="center"><strong>Bookmarks and bookmarklets</strong></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/media/settings.png" alt="Mirage appearance settings with local font picker">
      <p align="center"><strong>Appearance and local interface fonts</strong></p>
    </td>
    <td width="50%">
      <img src="docs/media/bookmarklet.png" alt="Mirage after running an invert-colors bookmarklet">
      <p align="center"><strong>Executable JavaScript bookmarklets</strong></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/media/pdf.png" alt="Mirage built-in PDF viewer and editor">
      <p align="center"><strong>Built-in PDF viewer/editor</strong></p>
    </td>
    <td width="50%">
      <img src="docs/media/extensions.png" alt="Mirage extension settings and Chrome Web Store integration">
      <p align="center"><strong>Chrome-compatible extensions</strong></p>
    </td>
  </tr>
</table>

## Download

**Requirements:** Windows 10/11 x64 and the Microsoft Edge WebView2 Runtime. The runtime is already present on most current Windows systems; if needed, install it from [Microsoft's WebView2 page](https://developer.microsoft.com/en-us/microsoft-edge/webview2/).

1. Download `Mirage-<version>-x64.zip` from the [latest release](https://github.com/YoussefEltalyawy/mirage-browser/releases/latest).
2. Extract the archive.
3. Run `Mirage.exe`.
4. Optional: use `mirage-browser` in the bundled `agent` directory for AI-agent automation.

Mirage checks for signed application updates from **Settings → Mirage updates**. Browsing data is stored locally under `%LOCALAPPDATA%\Mirage`.

## Build from source

Prerequisites:

- Windows x64
- Rust (stable)
- Node.js 22 or newer
- MSVC Build Tools
- Microsoft Edge WebView2 Runtime

```powershell
git clone https://github.com/YoussefEltalyawy/mirage-browser.git
cd mirage-browser
npm ci
npm run build
cargo build --release -p mirage
```

The release executable is `target\release\mirage.exe` with the web UI embedded.

For development, run the Vite dev server and a debug build:

```powershell
npm run dev
cargo run -p mirage
```

Debug builds load the chrome UI from the dev server by default. Set `MIRAGE_UI=embedded` to use the embedded `dist/` build instead.

## Test and QA

```powershell
npx tsc --noEmit
npm run build
cargo test -p mirage --locked
cargo build -p mirage --locked
npm run e2e:agent
```

The end-to-end agent suite requires a Windows WebView2 runtime and builds the agent automation path as well as the browser.

## Architecture

| Layer | Technology |
|---|---|
| Native host | Rust, Win32, DirectComposition |
| Web rendering | Microsoft WebView2 / Chromium in visual-hosting mode |
| Browser interface | SolidJS, TypeScript, Vite |
| PDF experience | PDF.js and pdf-lib |
| Local data | JSON state files, SQLite history, Windows DPAPI password vault |
| Agent automation | Named-pipe bridge, CDP-compatible target emulation, bundled Node.js runtime |

Important implementation notes for contributors live in [AGENTS.md](AGENTS.md).

## Privacy and security

Mirage does not include a telemetry system. Normal browser activity still involves the websites, search engines, extension services, update services, and web platform APIs you choose to use.

- Passwords are encrypted at rest with Windows DPAPI.
- Autofill happens only after user approval in Mirage's own UI.
- Agent automation is isolated into agent profiles/spaces; access to the Personal profile requires approval.
- Update manifests are signed before release and verified by the updater.

Please report security issues privately as described in [SECURITY.md](SECURITY.md).

## Project status

Mirage is an early public project built primarily for Windows x64. It is usable and actively developed, but still evolving; expect occasional sharp edges, especially around niche extension APIs and platform integrations.

Current release: **v0.14.0**

## Contributing

Contributions, bug reports, and thoughtful feature proposals are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## License and notices

Mirage is released under the [MIT License](LICENSE). Third-party components and required runtime notices are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Mirage is an independent project and is not affiliated with or endorsed by Microsoft, Google, the Chromium project, or The Chromium Authors. Microsoft Edge WebView2, Windows, Chrome, and Chromium are trademarks of their respective owners.
