use url::Url;

const SEARCH: &str = "https://www.google.com/search";
const SCHEMES: &[&str] = &["http", "https", "file", "about", "data", "mailto", "view-source", "chrome-extension", "mirage"];

/// Legacy aliases for internal pages.
fn internal_alias(s: &str) -> &str {
    match s.to_ascii_lowercase().as_str() {
        "about:settings" => "mirage://settings",
        "about:downloads" => "mirage://downloads",
        "mirage://passwords" | "about:passwords" => "mirage://settings/passwords",
        "mirage://agents" | "about:agents" => "mirage://settings/agents",
        "mirage://screenshots" | "about:screenshots" => "mirage://settings/screenshots",
        _ => s,
    }
}

/// Turns whatever the user typed into a URL: a full URL, a bare host, or a search.
pub fn resolve(input: &str) -> Url {
    resolve_with(input, "google")
}

pub fn resolve_with(input: &str, engine: &str) -> Url {
    let s = internal_alias(input.trim());
    if let Ok(url) = Url::parse(s) {
        if SCHEMES.contains(&url.scheme()) {
            return url;
        }
    }
    if !s.is_empty() && !s.contains(char::is_whitespace) {
        if let Some(local) = host_kind(s) {
            let scheme = if local { "http" } else { "https" };
            if let Ok(url) = Url::parse(&format!("{scheme}://{s}")) {
                return url;
            }
        }
    }
    search(s, engine)
}

pub fn search(query: &str, engine: &str) -> Url {
    let base = match engine {
        "bing" => "https://www.bing.com/search",
        "duckduckgo" => "https://duckduckgo.com/",
        "brave" => "https://search.brave.com/search",
        _ => SEARCH,
    };
    let mut url = Url::parse(base).expect("valid search url");
    url.query_pairs_mut().append_pair("q", query);
    url
}

/// `Some(true)` for local hosts (served over http), `Some(false)` for public hosts, `None` if not a host.
fn host_kind(s: &str) -> Option<bool> {
    let authority = s.split(['/', '?', '#']).next()?;
    if let Some(rest) = authority.strip_prefix('[') {
        let ip = rest.split_once(']')?.0.parse::<std::net::Ipv6Addr>().ok()?;
        return Some(ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local());
    }
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        Some(_) => return None,
        None => authority,
    };
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") {
        return Some(true);
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return Some(ip.is_loopback() || ip.is_private() || ip.is_link_local());
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    let tld = host.rsplit_once('.')?.1;
    let valid = tld.chars().count() >= 2
        && (tld.chars().all(char::is_alphabetic) || tld.starts_with("xn--"))
        && host.split('.').all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'));
    valid.then(|| tld.eq_ignore_ascii_case("local") || tld.eq_ignore_ascii_case("test"))
}

#[cfg(test)]
mod tests {
    use super::resolve;

    fn r(s: &str) -> String {
        resolve(s).to_string()
    }

    #[test]
    fn urls_and_hosts() {
        assert_eq!(r("https://example.com/a?b=1"), "https://example.com/a?b=1");
        assert_eq!(r("example.com"), "https://example.com/");
        assert_eq!(r("  news.ycombinator.com/item?id=1 "), "https://news.ycombinator.com/item?id=1");
        assert_eq!(r("localhost:3000"), "http://localhost:3000/");
        assert_eq!(r("192.168.1.1"), "http://192.168.1.1/");
        assert_eq!(r("8.8.8.8"), "https://8.8.8.8/");
        assert_eq!(r("about:blank"), "about:blank");
        assert_eq!(r("münchen.de"), "https://xn--mnchen-3ya.de/");
        assert_eq!(r("[::1]:8080"), "http://[::1]:8080/");
        assert_eq!(r("printer.local"), "http://printer.local/");
        assert_eq!(r("example.com."), "https://example.com./");
        assert_eq!(r("mirage://settings"), "mirage://settings");
        assert_eq!(r("mirage://settings/passwords"), "mirage://settings/passwords");
        assert_eq!(r("mirage://downloads"), "mirage://downloads");
        assert_eq!(r("about:settings"), "mirage://settings");
        assert_eq!(r("about:downloads"), "mirage://downloads");
        assert_eq!(r("mirage://passwords"), "mirage://settings/passwords");
        assert_eq!(r("mirage://agents"), "mirage://settings/agents");
        assert_eq!(r("mirage://screenshots"), "mirage://settings/screenshots");
    }

    #[test]
    fn searches() {
        assert_eq!(r("rust tauri"), "https://www.google.com/search?q=rust+tauri");
        assert_eq!(r("hello"), "https://www.google.com/search?q=hello");
        assert_eq!(r("v1.2"), "https://www.google.com/search?q=v1.2");
        assert_eq!(r("foo:bar"), "https://www.google.com/search?q=foo%3Abar");
        assert_eq!(r("c++"), "https://www.google.com/search?q=c%2B%2B");
        assert_eq!(r("edge://settings"), "https://www.google.com/search?q=edge%3A%2F%2Fsettings");
    }
}
