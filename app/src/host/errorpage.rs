//! Mirage-branded error pages, rendered via NavigateToString when a main-frame
//! navigation fails (the WebView2 built-in error page is disabled).

use webview2_com::Microsoft::Web::WebView2::Win32::*;

// Match numeric status values through the WebView2 bindings, not bare numbers.
const UNKNOWN: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN.0;
const CERTIFICATE_COMMON_NAME_IS_INCORRECT: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT.0;
const CERTIFICATE_EXPIRED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED.0;
const CLIENT_CERTIFICATE_CONTAINS_ERRORS: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS.0;
const CERTIFICATE_REVOKED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED.0;
const CERTIFICATE_IS_INVALID: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID.0;
const SERVER_UNREACHABLE: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE.0;
const TIMEOUT: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT.0;
const ERROR_HTTP_INVALID_SERVER_RESPONSE: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_ERROR_HTTP_INVALID_SERVER_RESPONSE.0;
const CONNECTION_ABORTED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED.0;
const CONNECTION_RESET: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET.0;
const DISCONNECTED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED.0;
const CANNOT_CONNECT: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT.0;
const HOST_NAME_NOT_RESOLVED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED.0;
const OPERATION_CANCELED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED.0;
const REDIRECT_FAILED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_REDIRECT_FAILED.0;
const UNEXPECTED_ERROR: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_UNEXPECTED_ERROR.0;
const VALID_AUTHENTICATION_CREDENTIALS_REQUIRED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_VALID_AUTHENTICATION_CREDENTIALS_REQUIRED.0;
const VALID_PROXY_AUTHENTICATION_REQUIRED: i32 = COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED.0;

/// Human-readable (title, message) for a WebView2 navigation error, or None when
/// the failure shouldn't surface an error page (aborted navigations etc.).
pub fn describe(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<(&'static str, &'static str)> {
    let (title, msg) = match status.0 {
        CONNECTION_ABORTED | OPERATION_CANCELED => return None,
        DISCONNECTED => ("You're offline", "Mirage can't reach the internet. Check your connection and try again."),
        HOST_NAME_NOT_RESOLVED => ("This site can't be reached", "The server's address couldn't be found. Check the address for typos."),
        CANNOT_CONNECT | SERVER_UNREACHABLE => ("Can't connect to this site", "The site refused the connection. It may be down or the address may be wrong."),
        CONNECTION_RESET => ("Can't connect to this site", "The connection was reset."),
        TIMEOUT => ("Connection timed out", "The site took too long to respond."),
        CERTIFICATE_COMMON_NAME_IS_INCORRECT | CERTIFICATE_EXPIRED | CLIENT_CERTIFICATE_CONTAINS_ERRORS | CERTIFICATE_REVOKED | CERTIFICATE_IS_INVALID => (
            "Your connection isn't private",
            "The site's security certificate can't be trusted, so Mirage didn't open the page.",
        ),
        ERROR_HTTP_INVALID_SERVER_RESPONSE => ("Invalid response", "The server sent something Mirage couldn't understand."),
        REDIRECT_FAILED => ("Redirect failed", "The site couldn't complete the redirect."),
        UNKNOWN => ("Can't reach this page", "The site didn't respond. It may be down, or the address may be wrong."),
        _ => ("This page can't be displayed", "Something went wrong while loading this page."),
    };
    Some((title, msg))
}

pub fn is_certificate_error(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> bool {
    matches!(
        status.0,
        CERTIFICATE_COMMON_NAME_IS_INCORRECT
            | CERTIFICATE_EXPIRED
            | CLIENT_CERTIFICATE_CONTAINS_ERRORS
            | CERTIFICATE_REVOKED
            | CERTIFICATE_IS_INVALID
    )
}

fn status_code(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> String {
    let name = match status.0 {
        UNKNOWN => "UNKNOWN",
        CERTIFICATE_COMMON_NAME_IS_INCORRECT => "CERTIFICATE_COMMON_NAME_IS_INCORRECT",
        CERTIFICATE_EXPIRED => "CERTIFICATE_EXPIRED",
        CLIENT_CERTIFICATE_CONTAINS_ERRORS => "CLIENT_CERTIFICATE_CONTAINS_ERRORS",
        CERTIFICATE_REVOKED => "CERTIFICATE_REVOKED",
        CERTIFICATE_IS_INVALID => "CERTIFICATE_IS_INVALID",
        SERVER_UNREACHABLE => "SERVER_UNREACHABLE",
        TIMEOUT => "TIMEOUT",
        ERROR_HTTP_INVALID_SERVER_RESPONSE => "ERROR_HTTP_INVALID_SERVER_RESPONSE",
        CONNECTION_ABORTED => "CONNECTION_ABORTED",
        CONNECTION_RESET => "CONNECTION_RESET",
        DISCONNECTED => "DISCONNECTED",
        CANNOT_CONNECT => "CANNOT_CONNECT",
        HOST_NAME_NOT_RESOLVED => "HOST_NAME_NOT_RESOLVED",
        OPERATION_CANCELED => "OPERATION_CANCELED",
        REDIRECT_FAILED => "REDIRECT_FAILED",
        UNEXPECTED_ERROR => "UNEXPECTED_ERROR",
        VALID_AUTHENTICATION_CREDENTIALS_REQUIRED => "VALID_AUTHENTICATION_CREDENTIALS_REQUIRED",
        VALID_PROXY_AUTHENTICATION_REQUIRED => "VALID_PROXY_AUTHENTICATION_REQUIRED",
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
    let cert_button = if is_certificate_error(status) {
        r#"<button id="cert-proceed" type="button">Proceed anyway (unsafe)</button>"#
    } else {
        ""
    };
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
{cert_button}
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
var proceed = document.getElementById("cert-proceed");
if (proceed) proceed.addEventListener("click", function () {{
  location.href = "mirage://cert-proceed";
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
        cert_button = cert_button,
        hue = hue,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webview2_status_values() {
        assert_eq!(UNKNOWN, 0);
        assert_eq!(CERTIFICATE_COMMON_NAME_IS_INCORRECT, 1);
        assert_eq!(CERTIFICATE_EXPIRED, 2);
        assert_eq!(CLIENT_CERTIFICATE_CONTAINS_ERRORS, 3);
        assert_eq!(CERTIFICATE_REVOKED, 4);
        assert_eq!(CERTIFICATE_IS_INVALID, 5);
        assert_eq!(SERVER_UNREACHABLE, 6);
        assert_eq!(TIMEOUT, 7);
        assert_eq!(ERROR_HTTP_INVALID_SERVER_RESPONSE, 8);
        assert_eq!(CONNECTION_ABORTED, 9);
        assert_eq!(CONNECTION_RESET, 10);
        assert_eq!(DISCONNECTED, 11);
        assert_eq!(CANNOT_CONNECT, 12);
        assert_eq!(HOST_NAME_NOT_RESOLVED, 13);
        assert_eq!(OPERATION_CANCELED, 14);
        assert_eq!(REDIRECT_FAILED, 15);
        assert_eq!(UNEXPECTED_ERROR, 16);
        assert_eq!(VALID_AUTHENTICATION_CREDENTIALS_REQUIRED, 17);
        assert_eq!(VALID_PROXY_AUTHENTICATION_REQUIRED, 18);
    }

    #[test]
    fn navigation_errors() {
        let status = |n| COREWEBVIEW2_WEB_ERROR_STATUS(n);
        assert!(describe(status(CONNECTION_ABORTED)).is_none());
        assert!(describe(status(OPERATION_CANCELED)).is_none());
        assert_eq!(describe(status(DISCONNECTED)).unwrap().0, "You're offline");
        assert_eq!(describe(status(ERROR_HTTP_INVALID_SERVER_RESPONSE)).unwrap().0, "Invalid response");
        assert_eq!(describe(status(HOST_NAME_NOT_RESOLVED)).unwrap().0, "This site can't be reached");
        assert_eq!(describe(status(CONNECTION_RESET)).unwrap().1, "The connection was reset.");
        assert_eq!(describe(status(CERTIFICATE_IS_INVALID)).unwrap().0, "Your connection isn't private");
        assert_eq!(status_code(status(9)), "ERR_CONNECTION_ABORTED");
    }

    #[test]
    fn certificate_error_statuses() {
        let status = |n| COREWEBVIEW2_WEB_ERROR_STATUS(n);
        for n in [
            CERTIFICATE_COMMON_NAME_IS_INCORRECT,
            CERTIFICATE_EXPIRED,
            CLIENT_CERTIFICATE_CONTAINS_ERRORS,
            CERTIFICATE_REVOKED,
            CERTIFICATE_IS_INVALID,
        ] {
            assert!(is_certificate_error(status(n)));
        }
        assert!(!is_certificate_error(status(UNKNOWN)));
        assert!(!is_certificate_error(status(SERVER_UNREACHABLE)));
    }

    #[test]
    fn certificate_proceed_button_is_limited_to_certificate_errors() {
        let page = render(
            "https://example.test/",
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID,
            "Your connection isn't private",
            "Certificate error",
            "light",
            262,
        );
        assert!(page.contains("Proceed anyway (unsafe)"));
        assert!(page.contains("mirage://cert-proceed"));

        let page = render(
            "https://example.test/",
            COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET,
            "Can't connect to this site",
            "Connection reset",
            "light",
            262,
        );
        assert!(!page.contains("Proceed anyway (unsafe)"));
    }
}
