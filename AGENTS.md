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
  - With two Mirage instances running, pass `-ProcId <qa pid>` to `input.ps1`/`shot.ps1` or input may hit the wrong window. After force-killing a QA instance, also kill its `msedgewebview2` children (they hold the CDP port and the data-dir lock).
  - `scripts/shot.ps1` (PrintWindow screenshot), `scripts/mem.ps1` (process-tree memory), `scripts/coldstart.ps1` (release cold start).
- Playwright gotchas: `connectOverCDP` emulates a light colour scheme (drive.mjs resets it with `emulateMedia({colorScheme:null})`) and makes hidden tabs report `visibilityState === "visible"`.

## UI design system
- Non-sidebar/toolbar surfaces (Settings, Downloads, Passwords, AI Agents, Spaces overview, command bar, menus, prompts) use `src/ui.css` (`--m-*` monochrome tokens, Ask-browser style) and the primitives in `src/components/ui.tsx` (Group, Row, Segmented, Switch, Button, IconButton, SearchField, Kbd, Slider, Dots, TextInput). Do not restyle the sidebar or the toolbar.
- `mirage://settings[/section]` and `mirage://downloads` are real tabs with no webview (`state::is_internal_url`); the UI renders them in `.content`.

## Architecture
- `app/src/host/`: one process owns a message-only pump and shared browser services, plus a `Win` per browser window. Each `Win` owns its DComp visual tree and layers (back to front): pages → chrome UI (transparent webview covering the window) → extension popups. Tab views keep their owning `WindowId`; `move_view` reparents the WebView2 controller and composition visual without navigating.
  - `window.rs`: frameless but native (WM_NCCALCSIZE/NCHITTEST, snap layouts via HTMAXBUTTON, Mica, DPI, fullscreen); a message-only pump window handles deferred work, timers, and single-instance WM_COPYDATA forwarding.
  - `view.rs`: composition-controller WebViews as visuals (AA rounded clip, GPU fade/slide).
  - `occlusion.rs`: visual hosting gets no occlusion tracking from Chromium, so this pauses views (`View::set_paused`, separate from `visible`) after 2 s minimized, cloaked, fully covered or locked, and resumes at once. Audible and agent tabs are exempt. The UI gets `:root.covered` / `:root.inactive`, which pause endless CSS animations.
  - `input.rs`: routes mouse input: popup > UI overlays (`regions.overlays`/`modal`) > visible page > UI. Keyboard follows `MoveFocus`.
  - `tabs.rs`: tab creation and events. `window.open`/`chrome.tabs.create` become real tabs through `SetNewWindow` (opener kept, closing returns to the opener).
  - `ui.rs`: UI webview in its own profile `mirage-ui` (extensions never touch it) plus the JSON message bridge (`chrome.webview.postMessage` / `PostWebMessageAsJson`).
- **Threading:** everything is on the UI thread. COM callbacks and wndproc never touch `Host` directly; they `defer(|h| …)` jobs (re-entrancy safe). Other threads use `host::post`.
- `app/src/state.rs`: pure reducer (`State::reduce(Action) -> Vec<Effect>`), unit-tested. Overlays (command bar, peek) are UI-only now; pages stay live underneath.
- The UI reports interactive regions (`src/regions.ts`): `[data-drag]` → caption, `[data-max]` → maximize (snap layouts), `[data-overlay]` → takes input over the page, plus a `modal` flag.
- Layout constants (INSET, SIDEBAR_WIDTH, RADIUS, sidebar motion ms) are duplicated in `state.rs`/`host/mod.rs` and `src/styles.css`. Keep them in sync.

## Extensions (`app/src/ext/`)
- Install: on chromewebstore.google.com, `store.js` adds "Add to Mirage". The host downloads the CRX from Google's update service, verifies the CRX3 signed id ↔ key (`crx.rs`), shows a permission dialog, unpacks with `manifest.key` (so the real store id is kept), and calls `ICoreWebView2Profile7::AddBrowserExtension`. The registry is at `<data>/extensions.json`; files are at `<data>/Extensions/<id>/<ver>`.
- Updates: registered extensions are checked after startup and every five hours. Settings → Extensions can start a check; updates adding permissions are staged for explicit approval. Downloads use bounded WinHTTP requests.
- Web messaging is enabled per navigation only on the store origin, and the host also checks every message's Source. Note that `window.chrome.webview` still exists as an object on all pages (a WebView2 detail), but messages from other pages are dropped.
- CRX3 packages are verified like Chrome does: the developer key must hash to the signed id, and its RSA-SHA256 signature over the signed header and archive is checked with the Windows crypto API. Unpacking streams with a size cap.
- Popups (`popup.rs`): a composited default-profile webview anchored under the extensions button, sized to its content. `popup_shim.js` makes `chrome.tabs.query({active, currentWindow})` return the page on screen (WebView2 treats every webview as its own window). The host passes the visible URL in `window.__MIRAGE_TARGET`.
- Known gaps: extensions without a popup (`action.onClicked`), side panels, badge text. Background-script "active tab" queries rely on the page staying focused (the popup takes focus only when clicked).

## DRM
- WebView2 supports Widevine and PlayReady (incl. SL3000). Encrypted test streams play (verified with Shaka + Widevine/PlayReady test servers).

## Password Manager (`app/src/passwords.rs`, `app/src/host/passwords_host.rs`)
- Vault encrypted at rest with Windows DPAPI (`CryptProtectData` + app entropy `Mirage.PasswordVault.v1`) at `<data>/passwords.dat`; password generator uses Windows CNG (`BCryptGenRandom`).
- Pages never receive saved passwords proactively: `autofill.js` only reports input rects and form submissions (verified by `args.Source()`), Mirage's chrome UI (`mirage.ui`) renders the floating Autofill Popover and Save/Update prompt, and `ExecuteScript` fills only on user click after re-verifying the live tab URL (`https:` credentials never fill `http:`).
- Two-step logins use per-tab identifier memory for up to 10 minutes on the same scheme and same host or parent/child hosts; WebView2 general autofill and the `::-ms-reveal`/`::-ms-clear` controls are disabled.

## Browsing history (`app/src/history.rs`)
- SQLite history is owned by a worker thread at `<data>/history.sqlite`, scoped to the active profile; agent profiles and agent Spaces are excluded.
- `mirage://history` lists, searches, and deletes visits. Omnibox suggestions are profile-scoped; search-engine suggestions can be disabled in General settings.

## AI agents (`app/src/agent/`, `agent/`, `app/src/agents.rs`)

Mirage implements the `globalThis.ego` native-binding contract so the unmodified
ego-lite SDK (`G:\dev\ego-lite`, MIT) can drive it. Contract docs live in that
repo under `docs/`.

- **Bridge:** named pipe `\.\pipe\mirage-agent-<hash>` (`agent/pipe.rs`), hash of
  the canonical data dir; the full name is published at `<data>/agent-pipe`.
  DACL grants only the current user's SID, `PIPE_REJECT_REMOTE_CLIENTS`,
  newline-delimited JSON. Requests `{"id","op","task","args"}` →
  `{"id","result"|"error","error_code"}`; raw CDP via `op:"cdp"` with
  `{cdp}`/`{cdpError}` pushes. `hello {agent}` resolves/creates the agent's
  profile (`agents.rs`, registry `<data>/agents.json`, profile id
  `agent-<slug>`); the reply carries `instanceId` (`mirage-<hash>-<pid>`).
- **Approval:** using the `personal` profile requires UI approval
  (`agentPrompt` card in `src/components/AgentUi.tsx`), except in debug builds
  with `MIRAGE_AGENT_AUTO_APPROVE=1`; approval is an internal dispatch flag —
  client JSON can never carry `approved`.
- **Profiles/Spaces:** `Space.profile` (None = personal) + `Space.agent`
  (AgentSpace: agent name, ownership, reason, status) in the pure reducer.
  Script dialogs are disabled and handled centrally for every tab; agent-profile
  dialogs continue through CDP, while page prompts use Mirage UI. Downloads are
  routed through the agent path. Agent tabs in non-visible Spaces stay rendering
  (`bg_render`/hibernation exemptions).
- Restart releases agent ownership because pipe connections do not survive it.
  Agent Spaces without a live connection are released after 10 minutes; the
  delegated-to-user limit is 60 minutes. Debug builds accept
  `MIRAGE_AGENT_IDLE_MS` to shorten the ordinary limit and
  `MIRAGE_AGENT_AUTO_APPROVE=1` to bypass Personal-profile approval prompts.
  Release builds ignore auto-approval. Finished agent-profile Spaces appear
  under Past agent tasks and are pruned after 7 days.
- **CDP/Target emulation (`agent/cdp.rs`):** per-webview flat CDP scoped to the
  selected Space. Page targets = space tabs with REAL WebView2 devtools
  targetIds (`Target.getTargetInfo`, fallback `Page.getFrameTree` frame id).
  `Target.attachToTarget` mints synthetic sessionIds →
  `CallDevToolsProtocolMethod`; child (OOPIF/worker) sessions →
  `CallDevToolsProtocolMethodForSession`. `essential` tabs are never exposed.
  `egoAutomated.ping/enable/disable` are emulated per session; console events
  are hidden by default.
  Page-level events are scoped by session binding (one conn can hold sessions
  in several Spaces); browser-level events by the conn's current task space.
- **WebView2 quirks discovered (do not regress):**
  - `Page.getFrameTree` OMITS cross-site (OOPIF) frames entirely — the CLI
    synthesizes OOPIF frame entries from `iframe` targetInfos in
    `agent/mirage-browser.mjs` (`discoverFrames`).
  - Flatten `setAutoAttach` delivers `worker`/`service_worker`/`shared_worker`
    targets too — cdp.rs records ALL child target types, not just `iframe`.
  - `GetDeferral()` for `ScriptDialogOpening`, `BasicAuthenticationRequested`,
    `PermissionRequested`, `ServerCertificateErrorDetected`, and
    `DownloadStarting` MUST be taken synchronously inside the COM event
    callback; deferred it fails and the operation proceeds with default
    behavior. `LaunchingExternalUriScheme` must be canceled synchronously before
    its Mirage prompt is deferred.
  - Non-agent script dialogs, HTTP authentication, and site permissions use
    `src/components/PagePrompts.tsx`; permission choices are saved in the
    WebView2 profile. External URI schemes call `ShellExecuteW` only after the
    user chooses Open.
  - Mirage persists site permission decisions in `<data>/site-permissions.json` because WebView2 may re-raise `PermissionRequested` with `State=DEFAULT` despite `SetSavesInProfile(true)`.
  - `mirage://cert-proceed` is honored only for a tab with a tracked certificate
    failure. Its host-and-port exception is held in memory for the current
    process only and is never persisted.
  - WV2 emits its own `Page.downloadWillBegin`/`downloadProgress` CDP events
    with unrelated UUID guids — they are NOT forwarded (EVENT_NAMES excludes
    them); synthetic events use the guid that names the
    `SetResultFilePath` file (`<downloadDir>/<guid>`, allowAndName semantics).
  - A navigation that turns into a download (or a .pdf navigation we cancel to open the viewer) FAILS `NavigationCompleted` (status 9 / 14) and `DownloadStarting` fires AFTER it; the error page is delayed 200 ms and skipped when `download_nav`/`pdf_nav` saw that tab in the last 3 s.
  - `COREWEBVIEW2_WEB_ERROR_STATUS` must use the crate constants: 9 = `CONNECTION_ABORTED` / net::ERR_ABORTED and 14 = `OPERATION_CANCELED` never show an error page; failures with `HttpStatusCode > 0` keep the server's page. Stale `NavigationCompleted` events are dropped by `NavigationId`.
  - Before Back, a failed navigation followed by Mirage's `NavigateToString` error page yields `Page.getNavigationHistory` `[..., A, failedURL, data:text/html error page]` (the visible error page reports `about:blank`); Back moves `currentIndex` to A. Forward retries the failed URL and can recreate the error page.
  - Navigation-to-download: do NOT subscribe to download operation events before `deferral.Complete()` (the op wedges IN_PROGRESS); a 500 ms poll + byte-completion fold covers fast downloads.
  - `Page.handleJavaScriptDialog`, `Browser.setDownloadBehavior`,
    `Page.setDownloadBehavior` are emulated in Rust (WV2 rejects them).
  - Runtime 131.0.2903.86 lacks `ICoreWebView2_28::Find`; Mirage always
    intercepts Ctrl+F and falls back to `ExecuteScript` with the CSS Custom
    Highlight API, walking visible text nodes including open shadow roots.
    Find stops on tab switches/navigation.
  - Mirage owns page zoom: WebView2 zoom controls are disabled, Ctrl+=/−/0 and
    Ctrl+wheel use the discrete zoom ladder, and the transient ZoomPill reports
    the current factor. Ctrl+P opens the Windows system print dialog; page
    `window.print()` remains on WebView2's path.
  - The `edge:` scheme is not an omnibox scheme; Edge main-frame and
    new-window navigations are canceled.
- **CLI (`agent/`):** `mirage-browser.exe` and `.cmd`/bash shims prefer bundled
  Node 24 at `agent/runtime/node.exe`, with system Node 22+ as a fallback;
  `mirage-browser.mjs` has zero deps. `sdk/` is the vendored
  ego SDK (`vendor-sdk.mjs` rebuilds it and re-applies the
  `MIRAGE_EGO_INSTANCE_ID` patch to `runtimeInstanceId` — `process.ppid`
  changes per CLI spawn, which would scope the page ledger per invocation).
  `ego.snapshot` is implemented in JS over the same pipe/CDP.
  `skill/` holds `preface.md` + the entry `mirage-browser/SKILL.md`;
  everything resolves relative to the CLI location (repo and
  `%LOCALAPPDATA%\Programs\Mirage\agent` install layouts).
- **PDF behavior:** agent Spaces and profiles keep PDF URLs in WV2's native
  viewer; normal user Spaces use Mirage's PDF editor.
- **Known limitations:** WV2's native PDF embed exposes no `cr-icon-button#save`
  through page DOM/CDP, so agent automation cannot trigger its viewer download;
  some CDP methods WV2 rejects outright (`0x80070057`: load-state extras);
  hit-target JSON key order is WV2-side.
- In-repo `v2 cross-space routing`, `target-scoped event isolation`, and
  `Concurrent TaskSpace downloads` cases pass; no cross-Space event loss has
  been reproduced.
- **Wheel input:** baseline QA confirmed CDP `Input.dispatchMouseEvent`
  `mouseWheel` events scroll in both visible and background agent Spaces, so
  no native `SendMouseInput` fallback is needed. Off-screen `bg_render` agent
  views expand controller bounds to an active device-metrics override while
  keeping the tab's origin.
- **QA/e2e:** run `npm run build`, `cargo build -p mirage`, then
  `npm run e2e:agent`. The driver uses `target/debug/mirage.exe` by default;
  set `MIRAGE_EXE` to select another executable. Set
  `EGO_BROWSER_REAL_E2E_ONLY='["case name"]'` to select cases, or
  `MIRAGE_E2E_KEEP=1` to retain the isolated data directory. Failures listed in
  `agent/e2e/known-failures.json` are accepted baseline failures; unlisted
  failures fail the command, and a listed case that passes emits a warning for
  review.

## Crash/freeze recovery (`app/src/host/recover.rs`)
- WebView2 is out-of-process: if its browser process dies, EVERY webview blanks and the window degrades to a blurred shell (Mica showing the desktop). If a renderer hangs, that page goes dead while the UI still renders. Neither recovers in-process.
- `ProcessFailed` handling: page renderers reload on `RENDER_PROCESS_EXITED`; `RENDER_PROCESS_UNRESPONSIVE` reloads only after ~10 s of repeat events (WV2 re-fires while hung); `BROWSER_PROCESS_EXITED` and any UI-webview failure relaunch Mirage and `process::exit(0)` (no destructors — the dead runtime can hang unwinding). Restarts coalesce via an atomic and are capped (guard file `<data>/crash-restarts`, 3 per 10 min).
- Watchdog thread (`start_watchdog`): posts a UI-thread heartbeat every 2 s; a stall >6 s is appended to `<data>/hang.log`; a continuous 12 s stall auto-relaunches (a synchronous COM call blocked on a hung WV2 browser process can never recover in-process). 30 s grace at startup.
- Verified: killing the WV2 browser process of a QA instance → new Mirage spawns healthy with session restored. QA without OS input: drive.mjs/CDP only — never scripts/input.ps1 while the user is working.

## App updates (`app/src/update.rs`)
- Release workflow: `.github/workflows/release.yml` builds the version-matched Windows release and publishes the zip, signed `mirage-update.json`, and detached signature. Packaging uses `scripts/package-release.ps1`; the zip has `Mirage.exe` at its root plus the same agent runtime files copied by `scripts/install.ps1`.
- The updater downloads through the shared bounded WinHTTP client, verifies the exact manifest bytes with the embedded RSA public key before parsing, checks archive size and SHA-256, rejects unsafe zip paths, then stages under `%LOCALAPPDATA%\Programs\Mirage\update\<version>`. Restart is explicit; the old executable and update directory are removed only after a stable startup.
- `app/src/update_key.txt` is intentionally `UNSET` until the maintainer runs `scripts/new-update-key.ps1` and commits the resulting public key. Never generate or commit a production private key. Test keys belong only in clearly named test fixtures or isolated QA directories.
- Debug-only fixture overrides are `MIRAGE_APP_UPDATE_URL` and `MIRAGE_APP_UPDATE_KEY` (base64 SPKI DER). Release builds ignore these variables. Isolated install QA should set `LOCALAPPDATA` to a temporary directory and use `install.ps1 -TestOnly` to avoid changing user integrations.
