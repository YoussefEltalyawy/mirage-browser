# Third-Party Notices

Mirage uses open-source components and system runtimes. This file identifies the significant components relevant to the distributed application and source repository. License texts that are not already shipped in their component directories are collected under [`third_party/licenses`](third_party/licenses/).

This file is provided for attribution and transparency. The exact dependency versions are recorded in `Cargo.lock` and `package-lock.json`.

## Components distributed with Mirage

### Node.js

- **License:** MIT
- **Use:** bundled JavaScript runtime for the `mirage-browser` agent CLI
- **Project:** <https://nodejs.org/>
- **Notice:** the license text is included in release packages at `agent/runtime/LICENSE`.

### ego-lite SDK

- **License:** MIT
- **Use:** vendored browser-agent SDK under `agent/sdk`
- **Project:** <https://github.com/citrolabs/ego-lite> (exact vendored commit recorded in `agent/sdk/SOURCE.txt`)
- **Notice:** the license text is included at `agent/sdk/LICENSE`.

### PDF.js (`pdfjs-dist`)

- **License:** Apache License 2.0
- **Use:** PDF rendering in Mirage's built-in PDF viewer/editor
- **Project:** <https://github.com/mozilla/pdf.js>
- **License text:** [`third_party/licenses/PDFjs-LICENSE.txt`](third_party/licenses/PDFjs-LICENSE.txt)

### pdf-lib

- **License:** MIT
- **Use:** PDF editing and writing
- **Project:** <https://github.com/Hopding/pdf-lib>
- **License text:** [`third_party/licenses/pdf-lib-LICENSE.txt`](third_party/licenses/pdf-lib-LICENSE.txt)

### SolidJS

- **License:** MIT
- **Use:** browser chrome user interface
- **Project:** <https://github.com/solidjs/solid>
- **License text:** [`third_party/licenses/SolidJS-LICENSE.txt`](third_party/licenses/SolidJS-LICENSE.txt)

### SQLite

- **License:** public domain
- **Use:** profile-scoped browsing history storage, bundled through `rusqlite`/`libsqlite3-sys`
- **Project:** <https://sqlite.org/>

### Rust crate dependencies

Mirage's native executable is built from Rust crates recorded in `Cargo.lock`. Most are dual-licensed under MIT OR Apache-2.0; additional license families include Unicode-3.0, Zlib, BSD-2-Clause, CC0-1.0/MIT-0, and public-domain-style licensing. Representative license texts are included in:

- [`third_party/licenses/Apache-2.0.txt`](third_party/licenses/Apache-2.0.txt)
- [`third_party/licenses/Unicode-3.0.txt`](third_party/licenses/Unicode-3.0.txt)
- [`third_party/licenses/Zlib.txt`](third_party/licenses/Zlib.txt)
- [`third_party/licenses/BSD-2-Clause.txt`](third_party/licenses/BSD-2-Clause.txt)

Significant direct Rust dependencies include `serde`, `serde_json`, `rusqlite`, `webview2-com`, `windows`, `windows-core`, `zip`, `sha2`, `base64`, `url`, and `percent-encoding`.

### JavaScript build/runtime dependencies

The packaged browser UI is built from npm dependencies recorded in `package-lock.json`. Significant distributed or build-time packages include SolidJS, PDF.js, pdf-lib, Vite, TypeScript, and their transitive dependencies. Their licenses are primarily MIT and Apache-2.0, with smaller numbers of ISC, BSD, CC-BY, MPL-2.0, 0BSD, and Zlib-licensed packages in the dependency graph.

## Required runtime not distributed by Mirage

### Microsoft Edge WebView2 Runtime

- **Use:** required Chromium web-rendering runtime
- **Distribution:** not distributed by Mirage; installed separately on Windows or downloaded from Microsoft
- **Project:** <https://developer.microsoft.com/en-us/microsoft-edge/webview2/>

Use of the WebView2 Runtime is subject to Microsoft's license terms. WebView2 contains Chromium and other components governed by their own licenses. Mirage does not claim ownership of Microsoft Edge, WebView2, Chromium, or Chrome technologies.

## Trademarks

Mirage is an independent project and is not affiliated with or endorsed by Microsoft, Google, the Chromium project, Mozilla, or The Chromium Authors.

- Microsoft, Windows, Microsoft Edge, and WebView2 are trademarks of the Microsoft group of companies.
- Google, Chrome, and the Chrome Web Store are trademarks of Google LLC.
- Chromium is a trademark of The Chromium Authors.
- PDF.js is a Mozilla project.

Trademarks are used only for identification and compatibility descriptions.
