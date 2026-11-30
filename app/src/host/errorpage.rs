//! Mirage-branded error pages, rendered via NavigateToString when a main-frame
//! navigation fails (the WebView2 built-in error page is disabled).

use webview2_com::Microsoft::Web::WebView2::Win32::*;

/// Human-readable (title, message) for a WebView2 navigation error, or None when
/// the failure shouldn't surface an error page (aborted navigations etc.).
pub fn describe(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<(&'static str, &'static str)> {
    // Match on the numeric value: webview2-com 0.39 is missing the newer
    // constants, and a missing constant in a match arm silently becomes a
    // catch-all binding. Values are stable COM ABI.
    let (title, msg) = match status.0 {
        11 => return None, // OPERATION_CANCELED
        8 => ("You're offline", "Mirage can't reach the internet. Check your connection and try again."),
        10 => ("This site can't be reached", "The server's address couldn't be found. Check the address for typos."),
        7 | 18 | 21 => ("Can't connect to this site", "The site refused the connection. It may be down or the address may be wrong."),
        6 | 20 => ("Can't connect to this site", "The connection was reset."),
        5 => ("Can't connect to this site", "The connection was interrupted."),
        13 => ("Connection timed out", "The site took too long to respond."),
        1 | 2 | 3 | 4 | 17 => (
            "Your connection isn't private",
            "The site's security certificate can't be trusted, so Mirage didn't open the page.",
        ),
        9 => ("Invalid response", "The server sent something Mirage couldn't understand."),
        12 => ("Redirect failed", "The site couldn't complete the redirect."),
        19 => ("Dangerous site blocked", "This site has been reported for malware or phishing."),
        0 => ("Can't reach this page", "The site didn't respond. It may be down, or the address may be wrong."),
        _ => ("This page can't be displayed", "Something went wrong while loading this page."),
    };
    Some((title, msg))
}

fn status_code(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> String {
    let name = match status.0 {
        0 => "UNKNOWN",
        1 => "CERTIFICATE_COMMON_NAME_IS_INCORRECT",
        2 => "CERTIFICATE_EXPIRED",
        3 => "CERTIFICATE_IS_INVALID",
        4 => "CERTIFICATE_REVOKED",
        5 => "CONNECTION_ABORTED",
        6 => "CONNECTION_RESET",
        7 => "CANNOT_CONNECT",
        8 => "DISCONNECTED",
        9 => "ERROR_HTTP_INVALID_SERVER_RESPONSE",
        10 => "HOST_NAME_NOT_RESOLVED",
        11 => "OPERATION_CANCELED",
        12 => "REDIRECT_FAILED",
        13 => "TIMEOUT",
        14 => "UNEXPECTED_ERROR",
        15 => "VALID_AUTHENTICATION_CREDENTIALS_REQUIRED",
        16 => "VALID_PROXY_AUTHENTICATION_REQUIRED",
        17 => "TLS_CLIENT_AUTH_CERT_NEEDED",
        18 => "PROXY_CONNECTION_REFUSED",
        19 => "MALWARE_PHISHING_SITE",
        20 => "CONNECTION_CLOSED",
        21 => "SERVER_UNREACHABLE",
        n => return format!("ERROR_{n}"),
    };
    format!("ERR_{name}")
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Mirage's outline brand mark (squircle, horizon, half-sun, twin wave ridges).
const BRAND: &str = r##"<svg width="28" height="28" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
<defs><clipPath id="mc"><rect x="1.5" y="1.5" width="15" height="15" rx="3.6"/></clipPath></defs>
<g clip-path="url(#mc)">
<path d="M1.5 7.3H16.5"/>
<path d="M5.2 7.3a3.8 3.8 0 0 1 7.6 0"/>
<path d="M1.2 9.9c2-.75 4-.15 6.4.62 2.3.74 4.7.3 9.2-.92"/>
<path d="M1.2 14.2c2.3-1.25 4.5-1.35 7-.55 2.4.76 4.8.85 8.6.55"/>
</g>
<rect x="1.5" y="1.5" width="15" height="15" rx="3.6" stroke-width="1.3"/>
</svg>"##;

/// A quiet monochrome error page matching the Ask-style surface system.
/// `theme`: "dark" | "light" | "system".
pub fn render(failed_url: &str, status: COREWEBVIEW2_WEB_ERROR_STATUS, title: &str, msg: &str, theme: &str, hue: u16) -> String {
    let code = status_code(status);
    // JSON-encoded for the script block; "</" must not appear literally in
    // inline <script> or it can terminate the element early.
    let url_json = serde_json::to_string(failed_url)
        .unwrap_or_else(|_| "\"\"".into())
        .replace("</", "<\\/");
    let details_json = serde_json::to_string(&format!("{}\n{}\n{}", title, failed_url, code))
        .unwrap_or_else(|_| "\"\"".into())
        .replace("</", "<\\/");
    let theme_attr = match theme {
        "dark" => " data-theme=\"dark\"",
        "light" => " data-theme=\"light\"",
        _ => "",
    };
    format!(
        r#"<!doctype html><html{theme_attr}><head><meta charset="utf-8"><title>{title}</title>
<style>
:root {{ color-scheme: light dark; }}
html, body {{ margin: 0; height: 100%; }}
body {{
  font-family: "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif;
  display: flex; align-items: center;
  color: #1b1a1f;
  background: #f6f6f7;
}}
main {{
  max-width: 440px;
  margin: 0 auto;
  padding: 0 32px 12vh;
  width: 100%;
  box-sizing: border-box;
  animation: rise 200ms cubic-bezier(0.22, 1, 0.36, 1);
}}
@keyframes rise {{ from {{ opacity: 0; transform: translateY(4px); }} }}
.mark {{ color: #9e9da5; display: block; }}
h1 {{ font-size: 20px; font-weight: 600; letter-spacing: -0.01em; margin: 18px 0 6px; }}
p.msg {{ font-size: 13px; line-height: 1.5; color: #6d6c74; margin: 0 0 12px; }}
p.url {{
  font-family: Consolas, "Cascadia Mono", monospace;
  font-size: 12px;
  color: #9e9da5;
  margin: 0 0 20px;
  word-break: break-all;
}}
.btns {{ display: flex; gap: 8px; }}
button {{
  height: 28px; padding: 0 11px; border: 0; border-radius: 8px;
  font-size: 12.5px; font-weight: 500; font-family: inherit; cursor: pointer;
  background: rgba(0, 0, 0, 0.045); color: #1b1a1f;
  transition: background 120ms cubic-bezier(0.22, 1, 0.36, 1), transform 90ms cubic-bezier(0.22, 1, 0.36, 1), opacity 120ms;
}}
button:hover {{ background: rgba(0, 0, 0, 0.075); }}
button:active {{ transform: scale(0.97); }}
button.primary {{ background: oklch(0.55 0.17 {hue}); color: #fff; box-shadow: 0 1px 2px oklch(0.55 0.17 {hue} / 0.35); }}
button.primary:hover {{ background: oklch(0.50 0.17 {hue}); opacity: 1; }}
p.code {{
  font-family: Consolas, "Cascadia Mono", monospace;
  font-size: 11px;
  color: #9e9da5;
  margin: 16px 0 0;
}}
@media (prefers-color-scheme: dark) {{
  body {{ color: #ececee; background: #19181c; }}
  .mark {{ color: #6b6a72; }}
  p.msg {{ color: #9a99a1; }}
  p.url, p.code {{ color: #6b6a72; }}
  button {{ background: rgba(255, 255, 255, 0.06); color: #ececee; }}
  button:hover {{ background: rgba(255, 255, 255, 0.095); }}
  button.primary {{ background: oklch(0.70 0.15 {hue}); color: oklch(0.17 0.03 {hue}); }}
  button.primary:hover {{ background: oklch(0.75 0.14 {hue}); }}
}}
html[data-theme="dark"] body {{ color: #ececee; background: #19181c; }}
html[data-theme="dark"] .mark {{ color: #6b6a72; }}
html[data-theme="dark"] p.msg {{ color: #9a99a1; }}
html[data-theme="dark"] p.url, html[data-theme="dark"] p.code {{ color: #6b6a72; }}
html[data-theme="dark"] button {{ background: rgba(255, 255, 255, 0.06); color: #ececee; }}
html[data-theme="dark"] button:hover {{ background: rgba(255, 255, 255, 0.095); }}
html[data-theme="dark"] button.primary {{ background: oklch(0.70 0.15 {hue}); color: oklch(0.17 0.03 {hue}); }}
html[data-theme="dark"] button.primary:hover {{ background: oklch(0.75 0.14 {hue}); }}
@media (prefers-reduced-motion: reduce) {{
  main {{ animation: none; }}
  button {{ transition: none; }}
}}
</style></head>
<body><main>
<span class="mark">{brand}</span>
<h1>{title}</h1>
<p class="msg">{msg}</p>
<p class="url">{url}</p>
<div class="btns">
<button id="retry" type="button" class="primary">Try again</button>
<button id="copy" type="button">Copy details</button>
</div>
<p class="code">{code}</p>
</main>
<script>
document.getElementById("retry").addEventListener("click", function () {{
  location.replace({url_json});
}});
document.getElementById("copy").addEventListener("click", function () {{
  if (navigator.clipboard) navigator.clipboard.writeText({details_json});
  this.textContent = "Copied";
}});
</script>
</body></html>"#,
        theme_attr = theme_attr,
        brand = BRAND,
        title = escape_html(title),
        msg = escape_html(msg),
        url = escape_html(failed_url),
        code = escape_html(&code),
        url_json = url_json,
        details_json = details_json,
        hue = hue,
    )
}
