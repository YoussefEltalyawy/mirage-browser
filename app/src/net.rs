use std::ffi::c_void;
use std::net::IpAddr;
use std::ptr;

use windows::core::{Error, HSTRING, PCWSTR};
use windows::Win32::Foundation::GetLastError;
use windows::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void, name: &str) -> Result<Self, String> {
        if handle.is_null() {
            Err(format!("{name} failed with Win32 error {}", unsafe { GetLastError().0 }))
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

struct UrlParts {
    secure: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn split_url(url: &str) -> Result<UrlParts, String> {
    let url = url::Url::parse(url).map_err(|e| format!("invalid URL: {e}"))?;
    let secure = match url.scheme() {
        "https" => true,
        "http" => false,
        _ => return Err("only HTTP and HTTPS URLs are supported".into()),
    };
    if !secure && !is_loopback_host(url.host_str().unwrap_or_default()) {
        return Err("plain HTTP is allowed only for loopback hosts".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("credentials in URLs are not allowed".into());
    }
    let host = url.host_str().ok_or("URL has no host")?.to_string();
    let port = url.port_or_known_default().ok_or("URL has no port")?;
    let mut path_and_query = if url.path().is_empty() { "/".to_string() } else { url.path().to_string() };
    if let Some(query) = url.query() {
        path_and_query.push('?');
        path_and_query.push_str(query);
    }
    Ok(UrlParts { secure, host, port, path_and_query })
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn handle_error(name: &str, error: Error) -> String {
    format!("{name} failed: {error}")
}

pub fn get(url: &str, max_bytes: usize, timeout_ms: u32) -> Result<Vec<u8>, String> {
    get_with_headers(url, max_bytes, timeout_ms, &[])
}

pub fn get_with_headers(
    url: &str,
    max_bytes: usize,
    timeout_ms: u32,
    headers: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    get_with_progress(url, max_bytes, timeout_ms, headers, &mut |_, _| {})
}

pub fn get_with_progress(
    url: &str,
    max_bytes: usize,
    timeout_ms: u32,
    headers: &[(&str, &str)],
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<Vec<u8>, String> {
    let parts = split_url(url)?;
    let agent = HSTRING::from(format!("Mirage/{}", env!("CARGO_PKG_VERSION")));
    let timeout = timeout_ms.max(1).min(i32::MAX as u32) as i32;
    unsafe {
        let mut session = WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            let auto_error = GetLastError().0;
            session = WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
            if session.is_null() {
                return Err(format!("WinHttpOpen failed: automatic proxy error {auto_error}; default proxy error {}", GetLastError().0));
            }
        }
        let session = Handle::new(session, "WinHttpOpen")?;
        WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout).map_err(|e| handle_error("WinHttpSetTimeouts", e))?;

        let host = HSTRING::from(parts.host);
        let connection = Handle::new(WinHttpConnect(session.0, &host, parts.port, 0), "WinHttpConnect")?;
        let verb = HSTRING::from("GET");
        let path = HSTRING::from(parts.path_and_query);
        let flags = if parts.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Handle::new(
            WinHttpOpenRequest(connection.0, &verb, &path, PCWSTR::null(), PCWSTR::null(), ptr::null(), flags),
            "WinHttpOpenRequest",
        )?;
        let redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP.to_ne_bytes();
        WinHttpSetOption(
            Some(request.0 as *const c_void),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_policy),
        )
        .map_err(|e| handle_error("WinHttpSetOption", e))?;
        if !headers.is_empty() {
            let mut request_headers = String::new();
            for (name, value) in headers {
                if name.is_empty()
                    || name
                        .bytes()
                        .any(|byte| byte <= 0x20 || byte == b':' || byte == 0x7f)
                    || value.contains('\r')
                    || value.contains('\n')
                {
                    return Err("invalid HTTP request header".into());
                }
                request_headers.push_str(name);
                request_headers.push_str(": ");
                request_headers.push_str(value);
                request_headers.push_str("\r\n");
            }
            let request_headers = HSTRING::from(request_headers);
            WinHttpAddRequestHeaders(
                request.0,
                &request_headers,
                WINHTTP_ADDREQ_FLAG_ADD,
            )
            .map_err(|e| handle_error("WinHttpAddRequestHeaders", e))?;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|e| handle_error("WinHttpSendRequest", e))?;
        WinHttpReceiveResponse(request.0, ptr::null_mut()).map_err(|e| handle_error("WinHttpReceiveResponse", e))?;

        let mut status = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut status_len,
            ptr::null_mut(),
        )
        .map_err(|e| handle_error("WinHttpQueryHeaders", e))?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP request returned status {status}"));
        }

        let mut total = 0u64;
        let mut total_len = std::mem::size_of::<u64>() as u32;
        let total = WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            PCWSTR::null(),
            Some((&mut total as *mut u64).cast()),
            &mut total_len,
            ptr::null_mut(),
        )
        .ok()
        .map(|_| total);

        let mut body = Vec::new();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut read)
                .map_err(|e| handle_error("WinHttpReadData", e))?;
            if read == 0 {
                break;
            }
            if body.len().saturating_add(read as usize) > max_bytes {
                return Err(format!("HTTP response exceeded the {max_bytes}-byte limit"));
            }
            body.extend_from_slice(&buffer[..read as usize]);
            on_progress(body.len() as u64, total);
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn splits_url_scheme_host_port_and_path_query() {
        let parts = split_url("https://updates.example.test:8443/service/check?x=1&y=two").unwrap();
        assert!(parts.secure);
        assert_eq!(parts.host, "updates.example.test");
        assert_eq!(parts.port, 8443);
        assert_eq!(parts.path_and_query, "/service/check?x=1&y=two");
    }

    #[test]
    fn permits_plain_http_only_for_loopback() {
        assert!(!split_url("http://127.0.0.1:8080/update?q=1").unwrap().secure);
        assert!(!split_url("http://localhost/update").unwrap().secure);
        assert!(split_url("http://updates.example.test/update").is_err());
        assert!(split_url("file:///tmp/extension.crx").is_err());
    }

    #[test]
    fn reports_download_progress() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let started = Instant::now();
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(started.elapsed() < Duration::from_secs(30));
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("localhost server failed: {error}"),
                }
            };
            // Windows inherits nonblocking mode from the listener, even before request bytes arrive.
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).unwrap();
            let body = vec![b'x'; 100_000];
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        });

        let mut progress = Vec::new();
        let result = get_with_progress(
            &format!("http://{address}/x"),
            100_000,
            20_000,
            &[],
            &mut |downloaded, total| progress.push((downloaded, total)),
        );
        server.join().unwrap();
        let body = result.unwrap();

        assert_eq!(body.len(), 100_000);
        assert_eq!(progress.last(), Some(&(100_000, Some(100_000))));
        assert!(progress.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    }
}
