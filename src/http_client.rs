use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::crypto::TlsStream;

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

enum ClientStream {
    Plain(TcpStream),
    Tls(TlsStream),
}

impl Read for ClientStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for ClientStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

fn has_ctl_or_crlf(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn parse_base_url(base_url: &str) -> Result<(bool, String, String, String), String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let (use_tls, after_scheme, default_port) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (true, rest, 443u16)
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        (false, rest, 80u16)
    } else {
        return Err(format!(
            "Only http:// and https:// URLs are supported by built-in client: {base_url}"
        ));
    };

    let host_port = after_scheme.split('/').next().unwrap_or(after_scheme);
    if host_port.is_empty()
        || host_port.contains('@')
        || host_port.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(format!("Invalid target host in base_url: {base_url}"));
    }

    let (bare_host, addr) = if host_port.starts_with('[') {
        let Some(end_bracket) = host_port.find(']') else {
            return Err(format!("Malformed IPv6 host in base_url: {base_url}"));
        };
        let host_only = &host_port[1..end_bracket];
        let rest = &host_port[end_bracket + 1..];
        let addr = if rest.is_empty() {
            format!("{host_port}:{default_port}")
        } else if rest.starts_with(':') {
            host_port.to_string()
        } else {
            return Err(format!("Invalid target host in base_url: {base_url}"));
        };
        (host_only.to_string(), addr)
    } else if let Some((h, _p)) = host_port.split_once(':') {
        (h.to_string(), host_port.to_string())
    } else {
        (host_port.to_string(), format!("{host_port}:{default_port}"))
    };

    if bare_host.is_empty() {
        return Err(format!("Invalid target host in base_url: {base_url}"));
    }

    Ok((use_tls, host_port.to_string(), bare_host, addr))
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

fn read_chunked_body<R: BufRead>(reader: &mut R, limit: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let size_line = read_bounded_line(reader, MAX_CLIENT_LINE_BYTES)?;
        if size_line.is_empty() {
            return Err("Unexpected EOF reading HTTP chunk size".to_string());
        }
        let size_token = size_line
            .trim_end_matches(['\r', '\n'])
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        if size_token.is_empty() || !size_token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Malformed HTTP chunk size".to_string());
        }
        let chunk_len = usize::from_str_radix(size_token, 16)
            .map_err(|_| format!("Malformed HTTP chunk size: {size_token:?}"))?;
        if chunk_len == 0 {
            for trailer_idx in 0..=MAX_CLIENT_HEADERS {
                if trailer_idx == MAX_CLIENT_HEADERS {
                    return Err("Too many HTTP chunked trailers".to_string());
                }
                let trailer = read_bounded_line(reader, MAX_CLIENT_LINE_BYTES)?;
                if trailer.is_empty() || trailer == "\r\n" || trailer == "\n" {
                    break;
                }
            }
            break;
        }
        let new_total = out
            .len()
            .checked_add(chunk_len)
            .filter(|&n| n <= limit)
            .ok_or_else(|| "HTTP chunked response exceeds 32 MiB limit".to_string())?;
        let start = out.len();
        out.resize(new_total, 0);
        reader
            .read_exact(&mut out[start..])
            .map_err(|e| format!("Failed to read HTTP chunk data: {e}"))?;
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|e| format!("Failed to read HTTP chunk terminator: {e}"))?;
        if &crlf != b"\r\n" {
            return Err("Malformed HTTP chunk terminator".to_string());
        }
    }
    Ok(out)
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

    let (use_tls, host_port, bare_host, addr) = parse_base_url(base_url)?;

    let target = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    if target.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err("Request target contains whitespace, control, or CRLF characters".to_string());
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
    let mut tcp_opt = None;
    for sock in addrs {
        match TcpStream::connect_timeout(&sock, Duration::from_secs(10)) {
            Ok(s) => {
                tcp_opt = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let tcp = tcp_opt.ok_or_else(|| {
        format!(
            "Failed to connect to {addr}: {}",
            last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "no resolved addresses".to_string())
        )
    })?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

    let mut stream = if use_tls {
        ClientStream::Tls(TlsStream::connect(&bare_host, tcp)?)
    } else {
        ClientStream::Plain(tcp)
    };

    let mut req = format!("{method} {target} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n");
    let mut has_content_len = false;
    let mut has_user_agent = false;
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("content-length") {
            has_content_len = true;
        }
        if k.eq_ignore_ascii_case("user-agent") {
            has_user_agent = true;
        }
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if !has_user_agent {
        req.push_str("User-Agent: japanhandbook/1.0\r\n");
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
        // Ignore early socket closes so server error responses (e.g. 413/415) can still be read,
        // while propagating timeouts and TLS write errors immediately.
        if let Err(err) = stream.write_all(b) {
            if !matches!(
                err.kind(),
                std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
            ) {
                return Err(format!("Failed to write request body: {err}"));
            }
        }
    }
    if let Err(err) = stream.flush() {
        if !matches!(
            err.kind(),
            std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
        ) {
            return Err(format!("Failed to flush request: {err}"));
        }
    }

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

    let is_chunked = resp_headers
        .get("transfer-encoding")
        .is_some_and(|te| {
            te.to_ascii_lowercase()
                .split(',')
                .any(|part| part.trim() == "chunked")
        });

    let mut resp_body = Vec::new();
    if status != 204 && status != 304 && !method.eq_ignore_ascii_case("HEAD") {
        if is_chunked {
            resp_body = read_chunked_body(&mut reader, MAX_CLIENT_RESPONSE_BYTES)?;
        } else if let Some(cl_str) = resp_headers.get("content-length") {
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

#[cfg(test)]
mod tests {
    use super::{parse_base_url, read_chunked_body};
    use std::io::BufReader;

    #[test]
    fn parse_base_url_handles_http_https_ports_and_ipv6() {
        let (tls, hp, host, addr) = parse_base_url("https://api.resend.com/").unwrap();
        assert!(tls);
        assert_eq!(hp, "api.resend.com");
        assert_eq!(host, "api.resend.com");
        assert_eq!(addr, "api.resend.com:443");

        let (tls2, hp2, host2, addr2) = parse_base_url("http://127.0.0.1:8080").unwrap();
        assert!(!tls2);
        assert_eq!(hp2, "127.0.0.1:8080");
        assert_eq!(host2, "127.0.0.1");
        assert_eq!(addr2, "127.0.0.1:8080");

        let (tls3, hp3, host3, addr3) = parse_base_url("https://[::1]:8443").unwrap();
        assert!(tls3);
        assert_eq!(hp3, "[::1]:8443");
        assert_eq!(host3, "::1");
        assert_eq!(addr3, "[::1]:8443");

        assert!(parse_base_url("ftp://example.com").is_err());
    }

    #[test]
    fn read_chunked_body_decodes_extensions_trailers_and_enforces_limits() {
        let wire = b"5;ext=1\r\nhello\r\n7\r\n world!\r\n0\r\nX-Trailer: ok\r\n\r\n";
        let mut reader = BufReader::new(&wire[..]);
        let decoded = read_chunked_body(&mut reader, 1024).unwrap();
        assert_eq!(decoded, b"hello world!");

        let mut reader_small = BufReader::new(&wire[..]);
        assert!(read_chunked_body(&mut reader_small, 8).is_err());

        let bad_hex = b"ZZ\r\nab\r\n0\r\n\r\n";
        let mut reader_bad = BufReader::new(&bad_hex[..]);
        assert!(read_chunked_body(&mut reader_bad, 1024).is_err());
    }
}
