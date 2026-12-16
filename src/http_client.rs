use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const MAX_CLIENT_LINE_BYTES: usize = 16 * 1024;
const MAX_CLIENT_HEADERS: usize = 128;
const MAX_CLIENT_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ClientResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl ClientResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(String::as_str)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    pub fn json(&self) -> Result<Value, String> {
        serde_json::from_slice(&self.body).map_err(|e| format!("JSON decode failed: {e}"))
    }
}

fn has_ctl_or_crlf(s: &str) -> bool {
    s.bytes()
        .any(|b| b < 0x20 || b == 0x7f)
}

fn read_bounded_line<R: BufRead>(reader: &mut R, limit: usize) -> Result<String, String> {
    let mut raw = Vec::with_capacity(256);
    loop {
        let buf = reader
            .fill_buf()
            .map_err(|e| format!("Failed reading HTTP response: {e}"))?;
        if buf.is_empty() {
            break;
        }
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if raw.len() + take > limit {
                return Err("HTTP response line exceeds 16 KiB limit".to_string());
            }
            raw.extend_from_slice(&buf[..take]);
            reader.consume(take);
            break;
        }
        if raw.len() + buf.len() > limit {
            return Err("HTTP response line exceeds 16 KiB limit".to_string());
        }
        raw.extend_from_slice(buf);
        let len = buf.len();
        reader.consume(len);
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

pub fn http_request(
    base_url: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<ClientResponse, String> {
    if method.is_empty()
        || method.bytes().any(|b| b <= 0x20 || b == 0x7f || b == b':')
    {
        return Err(format!("Invalid HTTP method: {method:?}"));
    }

    let trimmed = base_url.trim_end_matches('/');
    let after_scheme = trimmed
        .strip_prefix("http://")
        .ok_or_else(|| format!("Only http:// URLs are supported by built-in client: {base_url}"))?;

    let host_port = after_scheme.split('/').next().unwrap_or(after_scheme);
    if host_port.is_empty()
        || host_port.contains('@')
        || host_port.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(format!("Invalid target host in base_url: {base_url}"));
    }
    let has_port = if host_port.starts_with('[') {
        host_port.contains("]:")
    } else {
        host_port.contains(':')
    };
    let addr = if has_port {
        host_port.to_string()
    } else {
        format!("{host_port}:80")
    };

    let target = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    if has_ctl_or_crlf(&target) {
        return Err("Request target contains illegal control or CRLF characters".to_string());
    }

    for (k, v) in headers {
        if k.is_empty()
            || k.bytes()
                .any(|b| b <= 0x20 || b == 0x7f || b == b':' || b == b'\r' || b == b'\n')
        {
            return Err(format!("Invalid HTTP header name: {k:?}"));
        }
        if has_ctl_or_crlf(v) {
            return Err(format!("HTTP header '{k}' value contains illegal control characters"));
        }
    }

    let addrs: Vec<_> = addr
        .to_socket_addrs()
        .map_err(|e| format!("Failed to resolve {addr}: {e}"))?
        .collect();
    let mut last_err = None;
    let mut stream_opt = None;
    for sock in addrs {
        match TcpStream::connect_timeout(&sock, Duration::from_secs(10)) {
            Ok(s) => {
                stream_opt = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let mut stream = stream_opt.ok_or_else(|| {
        format!(
            "Failed to connect to {addr}: {}",
            last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "no resolved addresses".to_string())
        )
    })?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let mut req = format!("{method} {target} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n");
    let mut has_content_len = false;
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("content-length") {
            has_content_len = true;
        }
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        if !has_content_len {
            req.push_str(&format!("Content-Length: {}\r\n", b.len()));
        }
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Failed to write request headers: {e}"))?;
    if let Some(b) = body {
        // Ignore BrokenPipe/ConnectionReset when server rejects early (e.g., 413/415) so we can still read the HTTP error response
        let _ = stream.write_all(b);
    }
    let _ = stream.flush();

    let mut reader = BufReader::new(stream);
    let status_line = read_bounded_line(&mut reader, MAX_CLIENT_LINE_BYTES)?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("Malformed HTTP status line: {status_line}"))?;

    let mut resp_headers = HashMap::new();
    for header_idx in 0..=MAX_CLIENT_HEADERS {
        if header_idx == MAX_CLIENT_HEADERS {
            return Err("Too many HTTP response headers".to_string());
        }
        let line = read_bounded_line(&mut reader, MAX_CLIENT_LINE_BYTES)?;
        if line.is_empty() {
            break;
        }
        let trimmed_line = line.trim_end_matches(['\r', '\n']);
        if trimmed_line.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed_line.split_once(':') {
            resp_headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let mut resp_body = Vec::new();
    if status != 204 && status != 304 && !method.eq_ignore_ascii_case("HEAD") {
        if let Some(cl_str) = resp_headers.get("content-length") {
            if let Ok(cl) = cl_str.parse::<usize>() {
                if cl > MAX_CLIENT_RESPONSE_BYTES {
                    return Err(format!(
                        "HTTP response Content-Length ({cl} bytes) exceeds 32 MiB limit"
                    ));
                }
                resp_body.resize(cl, 0);
                reader
                    .read_exact(&mut resp_body)
                    .map_err(|e| format!("Failed to read response body: {e}"))?;
            } else {
                (&mut reader)
                    .take((MAX_CLIENT_RESPONSE_BYTES + 1) as u64)
                    .read_to_end(&mut resp_body)
                    .map_err(|e| format!("Failed to read response body: {e}"))?;
                if resp_body.len() > MAX_CLIENT_RESPONSE_BYTES {
                    return Err("HTTP response body exceeded 32 MiB limit".to_string());
                }
            }
        } else {
            (&mut reader)
                .take((MAX_CLIENT_RESPONSE_BYTES + 1) as u64)
                .read_to_end(&mut resp_body)
                .map_err(|e| format!("Failed to read response body: {e}"))?;
            if resp_body.len() > MAX_CLIENT_RESPONSE_BYTES {
                return Err("HTTP response body exceeded 32 MiB limit".to_string());
            }
        }
    }

    Ok(ClientResponse {
        status,
        headers: resp_headers,
        body: resp_body,
    })
}

pub fn http_json(
    base_url: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    json_body: Option<&Value>,
) -> Result<ClientResponse, String> {
    let mut hdrs: Vec<(&str, &str)> = headers.to_vec();
    let payload_bytes = match json_body {
        Some(v) => {
            if !hdrs.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
                hdrs.push(("Content-Type", "application/json"));
            }
            Some(serde_json::to_vec(v).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    http_request(base_url, method, path, &hdrs, payload_bytes.as_deref())
}
