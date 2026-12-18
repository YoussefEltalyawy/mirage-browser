# Security Policy

## Supported versions

Security fixes are normally applied to the latest release line. Older releases may not receive backports while Mirage is in early public development.

| Version | Supported |
| --- | --- |
| Latest release | Yes |
| Older releases | Best effort only |

## Reporting a vulnerability

Please do **not** open a public GitHub issue for a security vulnerability.

Use GitHub's private vulnerability reporting for this repository when available: open the repository's **Security** tab and choose **Report a vulnerability**. Include as much detail as you can:

- affected Mirage version and Windows version
- reproduction steps or proof of concept
- whether the issue involves page content, local files, passwords, extensions, updates, or the agent bridge
- impact and any mitigation you are aware of

If private reporting is unavailable, contact the maintainer at `yousefeltalyawy@gmail.com` and avoid sharing exploit details publicly until a fix is available.

## Security-sensitive areas

Reports are especially welcome for issues involving:

- password vault encryption or autofill
- update manifest/signature verification
- extension package verification or privilege boundaries
- cross-profile or cross-space data access
- the AI agent bridge and Personal-profile approval flow
- navigation, download, certificate, or external-protocol handling
- arbitrary file access, code execution, or persistence

## Response expectations

This is an independent open-source project, but security reports are prioritized. You should receive an acknowledgement as soon as practical. Please allow reasonable time for investigation, fixing, and release coordination before public disclosure.
