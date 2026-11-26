---
name: mirage-browser
description: Use the Mirage browser for browser tasks when the user asks for Mirage, or when Mirage is the user's browser. Open and operate websites, fill forms, click, take screenshots, extract page data, and sign in, in your own Mirage Space and agent profile (your own cookies and logins), handing control to the user for logins, CAPTCHAs, or 2FA.
metadata:
  bootstrap: "true"
---

# mirage-browser

Before any browser task, run:

```bash
mirage-browser skill
```

and follow its output. It prints the usage guide that matches the installed
Mirage version.

The guide ends with a line starting `[mirage-browser:skill] end of guide`. If
that line is missing, the output was truncated: save it to a file and read it in
parts, for example `mirage-browser skill > "$TMPDIR/mirage-browser-skill.md"`,
or `mirage-browser skill > "$env:TEMP\mirage-browser-skill.md"` in PowerShell.

If `mirage-browser` is not found, ask the user to install or update Mirage
(it adds `mirage-browser` to PATH), and that Mirage is running.
