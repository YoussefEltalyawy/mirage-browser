# Mirage: agent & developer notes

Fast, minimal, Arc-inspired browser for Windows. Tauri v2 (Rust) + system WebView2. No Electron.

## Environment (this machine)
- Run `source /g/dev/env.sh` first in bash (portable Rust + Node 22 on G:). MSVC Build Tools live in `G:\BuildTools`.
- Files must use LF line endings (`.gitattributes`). The write tool sometimes produces CRLF, so normalize with `sed -i 's/\r$//' <files>`.

## Commands
- `npx vite` (port 1430) + `cargo run -p mirage` gives the real app in dev. `npm run app:dev` does both.
- `npm run build`: typecheck + UI bundle. `cargo test -p mirage`: Rust unit tests (state reducer, omnibox).
- QA (app running with `MIRAGE_CDP_PORT=9333` env so all webviews expose CDP):
  - `powershell -ExecutionPolicy Bypass -File scripts/shot.ps1 -Out .shots/x.png` captures a native window screenshot, including WebView2 content.
  - `node scripts/drive.mjs pages|eval "<js>"|act '<Action json>'|key Control+T` drives the UI webview.
  - `powershell -ExecutionPolicy Bypass -File scripts/mem.ps1` reports the memory of the whole process tree.
- `npx vite` alone in a normal browser uses the mock backend (`src/ipc.ts`). Add `?demo` for sample tabs.

## Architecture
- One frameless Mica window (`main`). A full-window transparent `ui` webview (SolidJS chrome) sits beneath N child tab webviews (`tab-<id>`, `Window::add_child`, Tauri `unstable` feature). All share one WebView2 environment, so browser args MUST be identical for every webview (`browser::with_args`).
- `src-tauri/src/browser.rs`: all state. `Data::reduce(Action) -> Vec<Effect>` is pure and unit-tested. `dispatch` applies effects outside the data lock. Never hold the `data` lock across a Tauri window/webview call (the main thread may need it → deadlock). Webview-creating code must run off the main thread (async commands / `browser::spawn`).
- `src-tauri/src/webview2.rs`: raw COM (accelerator keys → shortcuts, nav state, favicon, audio, memory target, corner clipping).
- Rust → UI events: `state` (full snapshot, structural changes), `tab` (single tab metadata), `ui-action`. UI → Rust: `action` command with a tagged `Action`.
- Layout constants (INSET, SIDEBAR_WIDTH, RADIUS) are duplicated in `browser.rs` and `src/styles.css`. Keep them in sync.
- Shortcuts are defined in `browser::shortcut` (used while a page has focus) and mirrored in `src/shortcuts.ts` (used while the chrome has focus).
- Security: the capability `ui` is scoped to the `ui` webview label only. Tab webviews get no IPC permissions.
- QA runs should set `MIRAGE_SESSION=G:\Mirage\.shots\qa-session.json` (debug builds only) so they never touch the real session at `%APPDATA%\app.mirage.browser\session.json`.
- Playwright `connectOverCDP` emulates `prefers-color-scheme: light` on attach. Call `page.emulateMedia({ colorScheme: null })` first (drive.mjs does this), or screenshots will show the wrong theme.

## State model (M2)
- `src-tauri/src/state.rs` holds the pure reducer: spaces (each with its own active tab), tabs in one global Vec (the sidebar shows a space's pinned tabs, then Today), and the closed-tab stack. Pinned tabs "close" by unloading and resetting to `pinned_url`. New tabs go to the top of Today.
- `session.rs` writes the whole `State` as JSON, debounced (800ms) on a blocking thread, plus a final save on exit. On restore every tab is `Discarded`. Only the current space's active tab gets a webview, created after `ui_ready`.
- Playwright `connectOverCDP` also makes hidden tabs report `document.visibilityState === "visible"` while attached. Use raw CDP to check real visibility.

## M3: hibernation and command bar
- Hibernation (`State::sweep`, driven every 30s by `browser::start_sweeper`): a hidden tab is suspended (WebView2 TrySuspend) after 2 min and discarded (webview closed) after 15 min. At most `MAX_LIVE` background webviews are kept (LRU). The visible tab and tabs playing audio are exempt. Debug-only overrides for QA: `MIRAGE_SUSPEND_MS`, `MIRAGE_DISCARD_MS`, `MIRAGE_SWEEP_MS`.
- Command bar (Ctrl+T / Ctrl+K / New Tab): `overlay` state. Native webviews always draw above the UI, so `Effect::Capture` JPEG-snapshots the visible tab and hides it. The snapshot is served to the UI webview only via the `snap://` protocol (`http://snap.localhost/<seq>`). Any committing action closes the overlay and re-shows or switches the tab.
- `scripts/coldstart.ps1` measures launch → visible window on a release build (`cargo build --release -p mirage --features tauri/custom-protocol`). The window is shown immediately (Mica, transparent UI, no white flash) and the chrome paints about 1.1–1.3s after launch (warm disk), mostly WebView2 environment and renderer startup.
