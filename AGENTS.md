# Mirage: agent & developer notes

Fast, minimal, Arc-inspired browser for Windows. A native Rust host (Win32 + DirectComposition) using the system WebView2 (Chromium) in **visual hosting** mode. No Tauri, no Electron.

## Environment (this machine)
- Run `source /g/dev/env.sh` first in bash (portable Rust + Node 22 on G:). MSVC Build Tools are in `G:\BuildTools`.
- Files must use LF line endings (`.gitattributes`). The write tool sometimes produces CRLF, so normalize with `sed -i 's/\r$//' <files>`.
- Write patch scripts as `.cjs` (package.json is `"type": "module"`).

## Commands
- Dev: `npx vite` (port 1430) + `cargo run -p mirage`. Debug builds load the UI from the dev server; set `MIRAGE_UI=embedded` to use the embedded `dist/` instead.
- Release: `npm run build && cargo build --release -p mirage` gives a single exe with the UI embedded (`app/build.rs` → `assets.rs`).
- Tests: `cargo test -p mirage` (state reducer, omnibox, CRX parsing, session). `npx tsc --noEmit` for the UI.
- QA (debug build, `MIRAGE_DATA=G:\Mirage\.shots\qa-data` isolates profile/session/extensions; `MIRAGE_CDP_PORT=9333` exposes CDP for every webview):
  - `node scripts/drive.mjs pages|eval "<js>"|act '<Action json>'` drives the chrome UI.
  - `node scripts/click.mjs "<css selector>" [n] [--right]` sends a real OS click on a UI element.
  - `powershell -ExecutionPolicy Bypass -File scripts/input.ps1 -Click x,y | -Move x,y | -Type text | -Keys "ctrl+t esc" | -Wheel -240 -At x,y` sends real OS input. CDP-injected input bypasses the host's routing and shortcuts, so test those with real input.
  - `scripts/shot.ps1` (PrintWindow screenshot), `scripts/mem.ps1` (process-tree memory), `scripts/coldstart.ps1` (release cold start).
- Playwright gotchas: `connectOverCDP` emulates a light colour scheme (drive.mjs resets it with `emulateMedia({colorScheme:null})`) and makes hidden tabs report `visibilityState === "visible"`.

## Architecture
- `app/src/host/`: one window, one DComp visual tree with layers (back to front): pages → chrome UI (transparent webview covering the window) → extension popups.
  - `window.rs`: frameless but native (WM_NCCALCSIZE/NCHITTEST, snap layouts via HTMAXBUTTON, Mica, DPI, fullscreen, WM_COPYDATA single instance).
  - `view.rs`: composition-controller WebViews as visuals (AA rounded clip, GPU fade/slide).
  - `input.rs`: routes mouse input: popup > UI overlays (`regions.overlays`/`modal`) > visible page > UI. Keyboard follows `MoveFocus`.
  - `tabs.rs`: tab creation and events. `window.open`/`chrome.tabs.create` become real tabs through `SetNewWindow` (opener kept, closing returns to the opener).
  - `ui.rs`: UI webview in its own profile `mirage-ui` (extensions never touch it) plus the JSON message bridge (`chrome.webview.postMessage` / `PostWebMessageAsJson`).
- **Threading:** everything is on the UI thread. COM callbacks and wndproc never touch `Host` directly; they `defer(|h| …)` jobs (re-entrancy safe). Other threads use `host::post`.
- `app/src/state.rs`: pure reducer (`State::reduce(Action) -> Vec<Effect>`), unit-tested. Overlays (command bar, peek) are UI-only now; pages stay live underneath.
- The UI reports interactive regions (`src/regions.ts`): `[data-drag]` → caption, `[data-max]` → maximize (snap layouts), `[data-overlay]` → takes input over the page, plus a `modal` flag.
- Layout constants (INSET, SIDEBAR_WIDTH, RADIUS, sidebar motion ms) are duplicated in `state.rs`/`host/mod.rs` and `src/styles.css`. Keep them in sync.

## Extensions (`app/src/ext/`)
- Install: on chromewebstore.google.com, `store.js` adds "Add to Mirage". The host downloads the CRX from Google's update service, verifies the CRX3 signed id ↔ key (`crx.rs`), shows a permission dialog, unpacks with `manifest.key` (so the real store id is kept), and calls `ICoreWebView2Profile7::AddBrowserExtension`. The registry is at `<data>/extensions.json`; files are at `<data>/Extensions/<id>/<ver>`.
- Web messaging is enabled per navigation only on the store origin, and the host also checks every message's Source. Note that `window.chrome.webview` still exists as an object on all pages (a WebView2 detail), but messages from other pages are dropped.
- CRX3 packages are verified like Chrome does: the developer key must hash to the signed id, and its RSA-SHA256 signature over the signed header and archive is checked with the Windows crypto API. Unpacking streams with a size cap.
- Popups (`popup.rs`): a composited default-profile webview anchored under the extensions button, sized to its content. `popup_shim.js` makes `chrome.tabs.query({active, currentWindow})` return the page on screen (WebView2 treats every webview as its own window). The host passes the visible URL in `window.__MIRAGE_TARGET`.
- Known gaps: extensions without a popup (`action.onClicked`), side panels, badge text. Background-script "active tab" queries rely on the page staying focused (the popup takes focus only when clicked).

## DRM
- WebView2 supports Widevine and PlayReady (incl. SL3000). Encrypted test streams play (verified with Shaka + Widevine/PlayReady test servers).

## Password Manager (`app/src/passwords.rs`, `app/src/host/passwords_host.rs`)
- Vault encrypted at rest with Windows DPAPI (`CryptProtectData` + app entropy `Mirage.PasswordVault.v1`) at `<data>/passwords.dat`; password generator uses Windows CNG (`BCryptGenRandom`).
- Pages never receive saved passwords proactively: `autofill.js` only reports input rects and form submissions (verified by `args.Source()`), Mirage's chrome UI (`mirage.ui`) renders the floating Autofill Popover and Save/Update prompt, and `ExecuteScript` fills only on user click after re-verifying the live tab URL (`https:` credentials never fill `http:`).

