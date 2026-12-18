# Contributing to Mirage

Thanks for helping improve Mirage. This project is still small and fast-moving, so clear issues and focused pull requests are the most useful contributions.

## Before you start

- Check [open issues](https://github.com/YoussefEltalyawy/mirage-browser/issues) and [pull requests](https://github.com/YoussefEltalyawy/mirage-browser/pulls) for related work.
- For a large feature or UI redesign, open an issue or draft proposal first so the direction can be agreed before implementation.
- Read [AGENTS.md](AGENTS.md). It documents Mirage's architecture, platform constraints, QA helpers, and WebView2 pitfalls.

## Development environment

Mirage is a Windows-native application. You need:

- Windows x64
- Stable Rust
- Node.js 22 or newer
- MSVC Build Tools
- Microsoft Edge WebView2 Runtime

Setup:

```powershell
git clone https://github.com/YoussefEltalyawy/mirage-browser.git
cd mirage-browser
npm ci
npm run build
cargo build -p mirage
```

Development loop:

```powershell
npm run dev
cargo run -p mirage
```

Debug builds load the UI from Vite. Set `MIRAGE_UI=embedded` when you want the debug executable to use the embedded `dist/` UI instead.

## Coding guidelines

- Keep changes focused; prefer small pull requests over broad rewrites.
- Match the existing Rust, TypeScript, and CSS style in surrounding files.
- Use LF line endings. `.gitattributes` enforces this for text files.
- Do not introduce Electron or Tauri; Mirage is intentionally a native Rust/WebView2 application.
- Browser UI surfaces outside the sidebar/toolbar should use `src/ui.css` and the primitives in `src/components/ui.tsx`.
- Do not commit credentials, personal browsing data, update signing keys, or local profile data.
- Comments should explain non-obvious platform constraints or invariants, not restate the code.

## Validation

Run the checks relevant to your change:

```powershell
npx tsc --noEmit
npm run build
cargo test -p mirage --locked
cargo build -p mirage --locked
```

For agent, input, navigation, extension, download, or WebView2 behavior changes, also run:

```powershell
npm run e2e:agent
```

If a change cannot be validated locally, explain exactly what was not tested in the pull request.

## Pull requests

- Fill in the pull request template.
- Describe user-facing behavior before implementation details.
- Include screenshots or a short recording for visible UI changes.
- Link the issue being fixed when one exists.
- Keep generated files, build output, and personal local files out of the diff.
- CI must pass before merge unless a failure is clearly unrelated and documented.

## Reporting bugs

Use the bug-report issue template and include:

- Mirage version and Windows version
- Exact steps to reproduce
- Expected and actual behavior
- Screenshots or recordings when visible
- Whether the problem also occurs in Microsoft Edge or another Chromium browser, when relevant

Please do not report security vulnerabilities publicly; use the private process in [SECURITY.md](SECURITY.md).
