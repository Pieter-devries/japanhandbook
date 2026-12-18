mod common;

use common::TestServer;
use japanhandbook::config::RedactedSecret;
use japanhandbook::services::auth;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
struct CapturedResendRequest {
    path: String,
    headers: HashMap<String, String>,
    body: Value,
}

#[derive(Debug, Clone)]
struct MockReply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    chunked: bool,
}

impl MockReply {
    fn json(status: u16, val: Value) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: serde_json::to_vec(&val).expect("serialize mock json"),
            chunked: false,
        }
    }

    fn chunked_json(status: u16, val: Value) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: serde_json::to_vec(&val).expect("serialize mock json"),
            chunked: true,
        }
    }

    fn status_reason(&self) -> &'static str {
        match self.status {
            200 => "OK",
            202 => "Accepted",
            400 => "Bad Request",
            401 => "Unauthorized",
            429 => "Too Many Requests",
            500 => "Internal Server Error",
            _ => "Status",
        }
    }
}

struct MockResendServer {
    base_url: String,
    requests: Arc<Mutex<Vec<CapturedResendRequest>>>,
    queue: Arc<Mutex<VecDeque<MockReply>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockResendServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock resend server");
        listener
            .set_nonblocking(true)
            .expect("set mock listener nonblocking");
        let addr = listener.local_addr().expect("mock local_addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let req_ref = Arc::clone(&requests);
        let q_ref = Arc::clone(&queue);
        let stop_ref = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_ref.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                        if let Some(captured) = read_mock_http_request(&mut stream) {
                            req_ref
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push(captured);
                            let reply = q_ref
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .pop_front()
                                .unwrap_or_else(|| {
                                    MockReply::json(200, json!({ "id": "re_mock_email_1" }))
                                });
                            write_mock_http_reply(&mut stream, &reply);
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            requests,
            queue,
            stop,
            handle: Some(handle),
        }
    }

    fn enqueue(&self, reply: MockReply) {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(reply);
    }

    fn wait_for_requests(&self, expected: usize) -> Vec<CapturedResendRequest> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if self.request_count() >= expected {
                let mut guard = self.requests.lock().unwrap_or_else(|e| e.into_inner());
                return std::mem::take(&mut *guard);
            }
            thread::sleep(Duration::from_millis(5));
        }
        let guard = self.requests.lock().unwrap_or_else(|e| e.into_inner());
        panic!(
            "Timed out waiting for {expected} Resend requests (got {})",
            guard.len()
        );
    }

    fn request_count(&self) -> usize {
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

fn wait_until(label: &str, timeout_ms: u64, mut cond: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms);
    while std::time::Instant::now() < deadline {
        if cond() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("Timed out waiting for: {label}");
}

impl Drop for MockResendServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_mock_http_request(stream: &mut TcpStream) -> Option<CapturedResendRequest> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 65536 {
            return None;
        }
    }

    let head_str = std::str::from_utf8(&buf[..header_end - 4]).ok()?;
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next()?;
    let path = req_line.split_whitespace().nth(1).unwrap_or("/").to_string();

    let mut headers = HashMap::new();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if kl == "content-length" {
                content_len = val.parse::<usize>().unwrap_or(0);
            }
            headers.insert(kl, val);
        }
    }

    while buf.len() < header_end + content_len {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body_bytes = &buf[header_end..(header_end + content_len).min(buf.len())];
    let body = serde_json::from_slice(body_bytes).unwrap_or(Value::Null);

    Some(CapturedResendRequest {
        path,
        headers,
        body,
    })
}

fn write_mock_http_reply(stream: &mut TcpStream, reply: &MockReply) {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nConnection: close\r\n",
        reply.status,
        reply.status_reason()
    );
    for (k, v) in &reply.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if reply.chunked {
        head.push_str("Transfer-Encoding: chunked\r\n\r\n");
        let _ = stream.write_all(head.as_bytes());
        let split = (reply.body.len() / 2).max(1).min(reply.body.len());
        if split > 0 {
            let _ = stream.write_all(format!("{:x}\r\n", split).as_bytes());
            let _ = stream.write_all(&reply.body[..split]);
            let _ = stream.write_all(b"\r\n");
        }
        if split < reply.body.len() {
            let rem = &reply.body[split..];
            let _ = stream.write_all(format!("{:x}\r\n", rem.len()).as_bytes());
            let _ = stream.write_all(rem);
            let _ = stream.write_all(b"\r\n");
        }
        let _ = stream.write_all(b"0\r\n\r\n");
    } else {
        head.push_str(&format!("Content-Length: {}\r\n\r\n", reply.body.len()));
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&reply.body);
    }
    let _ = stream.flush();
}

struct RawHttpReply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl RawHttpReply {
    fn header_values(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.header_values(name).into_iter().next()
    }
}

fn url_encode_form(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    for b in val.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn form_encode(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode_form(k), url_encode_form(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn send_raw_request(
    base_url: &str,
    method: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> RawHttpReply {
    let addr = base_url.strip_prefix("http://").expect("http:// base_url");
    let mut stream = TcpStream::connect(addr).expect("connect to TestServer");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");

    let has_host = extra_headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("host"));
    let mut req = format!("{method} {path} HTTP/1.1\r\n");
    if !has_host {
        req.push_str(&format!("Host: {addr}\r\n"));
    }
    req.push_str("Connection: close\r\n");
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    req.push_str("\r\n");

    stream.write_all(req.as_bytes()).expect("write request head");
    if !body.is_empty() {
        stream.write_all(body).expect("write request body");
    }
    stream.flush().expect("flush request");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("HTTP response header boundary");
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let body_str = String::from_utf8_lossy(&raw[split + 4..]).to_string();

    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .expect("valid HTTP status code");

    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }

    RawHttpReply {
        status,
        headers,
        body: body_str,
    }
}

fn start_reset_server(mock: &MockResendServer, api_key: &str) -> TestServer {
    let mock_url = mock.base_url.clone();
    let key = api_key.to_string();
    TestServer::start_with(move |cfg| {
        cfg.public_base_url = "https://japanhandbook.jp".to_string();
        cfg.resend_api_base_url = mock_url;
        cfg.resend_api_key = RedactedSecret::new(key);
        cfg.email_from = "JapanHandbook <noreply@japanhandbook.jp>".to_string();
        cfg.email_reply_to = "support@japanhandbook.jp".to_string();
        cfg.password_reset_ttl_minutes = 30;
    })
}

fn extract_reset_token(reset_url: &str) -> String {
    let query = reset_url.split('?').nth(1).expect("reset query string");
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .expect("token param in reset URL")
        .to_string()
}

fn extract_reset_url_from_email(req: &CapturedResendRequest) -> String {
    let text = req.body["text"].as_str().expect("email text body");
    text.lines()
        .find(|l| l.contains("/reset-password?token="))
        .expect("reset URL line in text email")
        .trim()
        .to_string()
}

#[test]
fn full_ssr_password_reset_flow_and_security_headers() {
    let mock = MockResendServer::start();
    let test_key = "re_test_mock_key_ssr_flow";
    let srv = start_reset_server(&mock, test_key);

    // 1. /login shows localized Forgot password link and zero JS/inline styles
    let login_page = srv.get("/login");
    assert_eq!(login_page.status, 200);
    let login_html = login_page.text();
    assert!(login_html.contains(r#"href="/forgot-password""#));
    assert!(login_html.contains("Forgot password?"));
    assert!(!login_html.to_ascii_lowercase().contains("<script"));
    assert!(!login_html.contains("style=\""));

    // 2. GET /forgot-password has strict no-store and noindex headers
    let forgot_get = srv.get("/forgot-password");
    assert_eq!(forgot_get.status, 200);
    assert!(forgot_get
        .header("cache-control")
        .unwrap()
        .contains("no-store"));
    let forgot_html = forgot_get.text();
    assert!(forgot_html.contains(r#"content="noindex, nofollow""#));
    assert!(forgot_html.contains(r#"action="/forgot-password""#));
    assert!(!forgot_html.to_ascii_lowercase().contains("<script"));
    assert!(!forgot_html.contains("style=\""));

    // 3. Register user and capture an existing active session token
    let (_, old_session) = srv.register_user("ssr_user@example.com", "SSR Reset User");
    let old_bearer = format!("Bearer {old_session}");
    assert_eq!(
        srv.get_with_headers("/api/v1/auth/me", &[("Authorization", &old_bearer)])
            .status,
        200
    );

    // 4. Submit same-origin POST /forgot-password
    let form = form_encode(&[("email", "SSR_User@Example.com")]);
    let forgot_post = send_raw_request(
        &srv.base_url,
        "POST",
        "/forgot-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        form.as_bytes(),
    );
    assert_eq!(forgot_post.status, 200);
    assert!(forgot_post.body.contains(r#"content="noindex, nofollow""#));
    assert!(forgot_post
        .body
        .contains("If an account with that email exists, we have sent a password reset link."));

    let captured = mock.wait_for_requests(1);
    assert_eq!(captured.len(), 1);
    let mail = &captured[0];
    assert_eq!(mail.path, "/emails");
    assert_eq!(
        mail.headers.get("authorization").map(String::as_str),
        Some("Bearer re_test_mock_key_ssr_flow")
    );
    assert!(mail
        .headers
        .get("idempotency-key")
        .is_some_and(|k| k.starts_with("password-reset/")));
    assert_eq!(
        mail.body["from"].as_str(),
        Some("JapanHandbook <noreply@japanhandbook.jp>")
    );
    assert_eq!(
        mail.body["reply_to"].as_str(),
        Some("support@japanhandbook.jp")
    );
    assert_eq!(mail.body["to"][0].as_str(), Some("ssr_user@example.com"));

    let reset_url = extract_reset_url_from_email(mail);
    assert!(
        reset_url.starts_with("https://japanhandbook.jp/reset-password?token="),
        "unexpected reset URL: {reset_url}"
    );
    let tok = extract_reset_token(&reset_url);

    // 5. GET /reset-password?token=... sets Referrer-Policy: same-origin (no duplicate header), no-store, noindex.
    // `same-origin` prevents cross-origin `?token=` Referer leaks without causing browsers to send `Origin: null` on POST.
    let reset_get = send_raw_request(
        &srv.base_url,
        "GET",
        &format!("/reset-password?token={tok}"),
        &[],
        b"",
    );
    assert_eq!(reset_get.status, 200);
    assert_eq!(reset_get.header_values("referrer-policy"), vec!["same-origin"]);
    assert!(reset_get.header("cache-control").unwrap().contains("no-store"));
    assert!(reset_get.body.contains(r#"content="noindex, nofollow""#));
    assert!(reset_get.body.contains(r#"name="token""#));
    assert!(!reset_get.body.to_ascii_lowercase().contains("<script"));
    assert!(!reset_get.body.contains("style=\""));

    // 6. Mismatched confirm and blank confirm fail without burning the token
    let mismatch_form = form_encode(&[
        ("token", &tok),
        ("password", "BrandNewPassword!2026"),
        ("password_confirm", "WrongConfirm!2026"),
    ]);
    let mismatch_resp = send_raw_request(
        &srv.base_url,
        "POST",
        "/reset-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        mismatch_form.as_bytes(),
    );
    assert_eq!(mismatch_resp.status, 200);
    assert_eq!(
        mismatch_resp.header_values("referrer-policy"),
        vec!["same-origin"]
    );
    assert!(mismatch_resp.body.contains("Passwords do not match"));
    assert!(mismatch_resp.body.contains(r#"content="noindex, nofollow""#));
    assert!(mismatch_resp.body.contains(r#"name="token""#));

    let blank_confirm_form = form_encode(&[
        ("token", &tok),
        ("password", "BrandNewPassword!2026"),
        ("password_confirm", ""),
    ]);
    let blank_confirm_resp = send_raw_request(
        &srv.base_url,
        "POST",
        "/reset-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        blank_confirm_form.as_bytes(),
    );
    assert_eq!(blank_confirm_resp.status, 200);
    assert!(blank_confirm_resp.body.contains("Passwords do not match"));
    assert!(blank_confirm_resp.body.contains(r#"name="token""#));

    let omitted_confirm_form = form_encode(&[
        ("token", &tok),
        ("password", "BrandNewPassword!2026"),
    ]);
    let omitted_confirm_resp = send_raw_request(
        &srv.base_url,
        "POST",
        "/reset-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        omitted_confirm_form.as_bytes(),
    );
    assert_eq!(omitted_confirm_resp.status, 200);
    assert!(omitted_confirm_resp.body.contains("Passwords do not match"));
    assert!(omitted_confirm_resp.body.contains(r#"name="token""#));

    // 7. Valid POST /reset-password redirects 303 to /login?reset=1, clears session cookie, revokes old session
    let valid_form = form_encode(&[
        ("token", &tok),
        ("password", "BrandNewPassword!2026"),
        ("password_confirm", "BrandNewPassword!2026"),
    ]);
    let cookie_hdr = format!("jp_session={old_session}");
    let reset_post = send_raw_request(
        &srv.base_url,
        "POST",
        "/reset-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
            ("Cookie", &cookie_hdr),
        ],
        valid_form.as_bytes(),
    );
    assert_eq!(reset_post.status, 303);
    assert_eq!(reset_post.header("location"), Some("/login?reset=1"));
    assert_eq!(
        reset_post.header("clear-site-data"),
        Some("\"cookies\", \"storage\", \"cache\"")
    );
    assert_eq!(
        reset_post.header_values("referrer-policy"),
        vec!["same-origin"]
    );
    let set_cookie = reset_post.header("set-cookie").expect("clear cookie");
    assert!(set_cookie.contains("jp_session=") && set_cookie.contains("Max-Age=0"));

    let login_notice_page = srv.get("/login?reset=1");
    assert_eq!(login_notice_page.status, 200);
    assert!(login_notice_page
        .text()
        .contains("Your password has been updated. Please sign in with your new password."));

    // Prior session revoked
    assert_eq!(
        srv.get_with_headers("/api/v1/auth/me", &[("Authorization", &old_bearer)])
            .status,
        401
    );

    // Old password rejected, new password works
    let old_login = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({
            "email": "ssr_user@example.com",
            "password": "CorrectHorseBatteryStaple!2026",
        })),
    );
    assert_eq!(old_login.status, 401);

    let new_login = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({
            "email": "ssr_user@example.com",
            "password": "BrandNewPassword!2026",
        })),
    );
    assert_eq!(new_login.status, 200);

    // Single-use token cannot be replayed on SSR or JSON API
    let replay_get = srv.get(&format!("/reset-password?token={tok}"));
    assert_eq!(replay_get.status, 200);
    assert!(!replay_get.text().contains(r#"name="token""#));

    let replay_api = srv.json(
        "POST",
        "/api/v1/auth/reset-password",
        &[],
        Some(&json!({
            "token": tok,
            "password": "AnotherPassword!2026",
        })),
    );
    assert_eq!(replay_api.status, 400);
    assert_eq!(
        replay_api.json().unwrap()["error"]["code"],
        "INVALID_RESET_TOKEN"
    );

    // Zero secret/token/email leaks in server logs
    let logs = srv.captured_logs_string();
    assert!(!logs.contains(test_key), "RESEND_API_KEY leaked in logs");
    assert!(!logs.contains(&tok), "raw reset token leaked in logs");
    assert!(
        !logs.contains("ssr_user@example.com"),
        "user email PII leaked in logs"
    );
}

#[test]
fn json_api_reset_chunked_resend_supersession_and_multi_session_revocation() {
    let mock = MockResendServer::start();
    let srv = start_reset_server(&mock, "re_test_mock_key_api_flow");

    let (_, sess1) = srv.register_user("api_user@example.com", "API User");
    let login2 = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({
            "email": "api_user@example.com",
            "password": "CorrectHorseBatteryStaple!2026",
        })),
    );
    assert_eq!(login2.status, 200);
    let sess2 = login2.json().unwrap()["session_token"]
        .as_str()
        .unwrap()
        .to_string();

    // First request receives a chunked HTTP/1.1 Resend response
    mock.enqueue(MockReply::chunked_json(200, json!({ "id": "re_chunked_123" })));
    let req1 = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "api_user@example.com" })),
    );
    assert_eq!(req1.status, 202);
    assert!(req1.header("cache-control").unwrap().contains("no-store"));

    let req2 = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "api_user@example.com" })),
    );
    assert_eq!(req2.status, 202);

    let sent = mock.wait_for_requests(2);
    assert_eq!(sent.len(), 2);
    let tok1 = extract_reset_token(&extract_reset_url_from_email(&sent[0]));
    let tok2 = extract_reset_token(&extract_reset_url_from_email(&sent[1]));
    assert_ne!(tok1, tok2);

    // Older token tok1 was invalidated when tok2 was issued
    assert!(!auth::verify_password_reset_token(&srv.server.state.db, &tok1));
    let use_old = srv.json(
        "POST",
        "/api/v1/auth/reset-password",
        &[],
        Some(&json!({
            "token": tok1,
            "password": "UpdatedApiPass!2026",
        })),
    );
    assert_eq!(use_old.status, 400);
    assert_eq!(use_old.json().unwrap()["error"]["code"], "INVALID_RESET_TOKEN");

    // Latest token tok2 succeeds (JSON API does not require password_confirm when omitted)
    let use_new = srv.json(
        "POST",
        "/api/v1/auth/reset-password",
        &[],
        Some(&json!({
            "token": tok2,
            "password": "UpdatedApiPass!2026",
        })),
    );
    assert_eq!(use_new.status, 200);
    assert_eq!(
        use_new.header("clear-site-data"),
        Some("\"cookies\", \"storage\", \"cache\"")
    );
    assert_eq!(use_new.json().unwrap()["ok"], true);

    // All prior active sessions are revoked
    for tok in [&sess1, &sess2] {
        assert_eq!(
            srv.get_with_headers(
                "/api/v1/auth/me",
                &[("Authorization", &format!("Bearer {tok}"))],
            )
            .status,
            401
        );
    }

    // Replaying tok2 fails
    let replay = srv.json(
        "POST",
        "/api/v1/auth/reset-password",
        &[],
        Some(&json!({
            "token": tok2,
            "password": "AnotherApiPass!2026",
        })),
    );
    assert_eq!(replay.status, 400);

    // Logs mention chunked email acceptance ID cleanly without PII
    let logs = srv.captured_logs_string();
    assert!(logs.contains("re_chunked_123"));
    assert!(!logs.contains(&tok1));
    assert!(!logs.contains(&tok2));
}

#[test]
fn anti_enumeration_and_guest_sentinel_rejection() {
    let mock = MockResendServer::start();
    let srv = start_reset_server(&mock, "re_test_mock_key_enum");

    let missing_api = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "definitely_missing@example.com" })),
    );
    assert_eq!(missing_api.status, 202);
    assert_eq!(missing_api.json().unwrap()["ok"], true);

    let guest_api = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "community-guest@japanhandbook.local" })),
    );
    assert_eq!(guest_api.status, 202);
    assert_eq!(guest_api.json().unwrap()["ok"], true);

    let guest_form = form_encode(&[("email", "community-guest@japanhandbook.local")]);
    let guest_ssr = send_raw_request(
        &srv.base_url,
        "POST",
        "/forgot-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        guest_form.as_bytes(),
    );
    assert_eq!(guest_ssr.status, 200);
    assert!(guest_ssr
        .body
        .contains("If an account with that email exists, we have sent a password reset link."));

    thread::sleep(Duration::from_millis(80));
    assert_eq!(mock.request_count(), 0);
    let conn = srv.server.state.db.lock();
    let guest_tokens: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM password_reset_tokens t
             JOIN users u ON u.id = t.user_id
             WHERE lower(u.email) = 'community-guest@japanhandbook.local'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(guest_tokens, 0);
}

#[test]
fn expired_token_rejected_across_ui_and_api() {
    let mock = MockResendServer::start();
    let srv = start_reset_server(&mock, "re_test_mock_key_expiry");
    srv.register_user("expired_user@example.com", "Expiry Tester");

    let req = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "expired_user@example.com" })),
    );
    assert_eq!(req.status, 202);
    let sent = mock.wait_for_requests(1);
    let tok = extract_reset_token(&extract_reset_url_from_email(&sent[0]));

    {
        let conn = srv.server.state.db.lock();
        conn.execute(
            "UPDATE password_reset_tokens SET expires_at = '2020-01-01T00:00:00Z'",
            [],
        )
        .unwrap();
    }

    let get_expired = srv.get(&format!("/reset-password?token={tok}"));
    assert_eq!(get_expired.status, 200);
    assert!(!get_expired.text().contains(r#"name="token""#));
    assert!(get_expired.text().contains("invalid, expired"));

    let post_expired = srv.json(
        "POST",
        "/api/v1/auth/reset-password",
        &[],
        Some(&json!({
            "token": tok,
            "password": "NewPassword!2026",
        })),
    );
    assert_eq!(post_expired.status, 400);
    assert_eq!(
        post_expired.json().unwrap()["error"]["code"],
        "INVALID_RESET_TOKEN"
    );

    // Original password remains untouched
    let orig_login = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({
            "email": "expired_user@example.com",
            "password": "CorrectHorseBatteryStaple!2026",
        })),
    );
    assert_eq!(orig_login.status, 200);
}

#[test]
fn per_account_three_per_15_minutes_cap_and_host_injection_defense() {
    let mock = MockResendServer::start();
    let srv = start_reset_server(&mock, "re_test_mock_key_cap");
    srv.register_user("cap_user@example.com", "Cap Tester");

    // 3 requests succeed even under forged Host / X-Forwarded-Host headers
    let payload = serde_json::to_vec(&json!({ "email": "cap_user@example.com" })).unwrap();
    for i in 0..3 {
        let resp = send_raw_request(
            &srv.base_url,
            "POST",
            "/api/v1/auth/forgot-password",
            &[
                ("Content-Type", "application/json"),
                ("Host", "evil.example"),
                ("X-Forwarded-Host", "attacker.invalid"),
                ("X-Forwarded-Proto", "http"),
            ],
            &payload,
        );
        assert_eq!(resp.status, 202, "attempt {i} failed: {}", resp.body);
    }

    // 4th request silently accepted (anti-enumeration) with zero additional email dispatches
    let fourth = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "cap_user@example.com" })),
    );
    assert_eq!(fourth.status, 202);
    assert_eq!(fourth.json().unwrap()["ok"], true);

    let sent = mock.wait_for_requests(3);
    assert_eq!(sent.len(), 3);
    thread::sleep(Duration::from_millis(80));
    assert_eq!(mock.request_count(), 0);
    for mail in &sent {
        let url = extract_reset_url_from_email(mail);
        assert!(url.starts_with("https://japanhandbook.jp/reset-password?token="));
        assert!(!url.contains("evil.example"));
        assert!(!url.contains("attacker.invalid"));
        assert!(!url.contains("127.0.0.1"));
    }

    // 3rd token still completes reset cleanly
    let third_tok = extract_reset_token(&extract_reset_url_from_email(&sent[2]));
    let complete = srv.json(
        "POST",
        "/api/v1/auth/reset-password",
        &[],
        Some(&json!({
            "token": third_tok,
            "password": "CappedUserNewPass!2026",
        })),
    );
    assert_eq!(complete.status, 200);
}

#[test]
fn cross_origin_csrf_and_my_number_guards_enforced() {
    let mock = MockResendServer::start();
    let srv = start_reset_server(&mock, "re_test_mock_key_guards");

    // Cross-origin & cross-site Sec-Fetch-Site SSR form POSTs rejected with 403
    let forgot_form = form_encode(&[("email", "someone@example.com")]);
    let csrf_forgot = send_raw_request(
        &srv.base_url,
        "POST",
        "/forgot-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", "https://evil.example"),
        ],
        forgot_form.as_bytes(),
    );
    assert_eq!(csrf_forgot.status, 403);

    let fetch_site_forgot = send_raw_request(
        &srv.base_url,
        "POST",
        "/forgot-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Sec-Fetch-Site", "cross-site"),
        ],
        forgot_form.as_bytes(),
    );
    assert_eq!(fetch_site_forgot.status, 403);

    let reset_form = form_encode(&[
        ("token", "dummy"),
        ("password", "NewPassword!2026"),
        ("password_confirm", "NewPassword!2026"),
    ]);
    let csrf_reset = send_raw_request(
        &srv.base_url,
        "POST",
        "/reset-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", "https://evil.example"),
        ],
        reset_form.as_bytes(),
    );
    assert_eq!(csrf_reset.status, 403);

    let fetch_site_reset = send_raw_request(
        &srv.base_url,
        "POST",
        "/reset-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Sec-Fetch-Site", "cross-site"),
        ],
        reset_form.as_bytes(),
    );
    assert_eq!(fetch_site_reset.status, 403);
    assert_eq!(mock.request_count(), 0);

    // Strict My Number guard returns 422 MY_NUMBER_PROHIBITED across all 4 endpoints
    let mn_api_forgot = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "123456789012@example.com" })),
    );
    assert_eq!(mn_api_forgot.status, 422);
    assert_eq!(
        mn_api_forgot.json().unwrap()["error"]["code"],
        "MY_NUMBER_PROHIBITED"
    );

    let mn_api_reset = srv.json(
        "POST",
        "/api/v1/auth/reset-password",
        &[],
        Some(&json!({ "token": "tok", "password": "MyPass123456789012" })),
    );
    assert_eq!(mn_api_reset.status, 422);
    assert_eq!(
        mn_api_reset.json().unwrap()["error"]["code"],
        "MY_NUMBER_PROHIBITED"
    );

    let mn_ssr_forgot_body = form_encode(&[("email", "1234-5678-9012@example.com")]);
    let mn_ssr_forgot = send_raw_request(
        &srv.base_url,
        "POST",
        "/forgot-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        mn_ssr_forgot_body.as_bytes(),
    );
    assert_eq!(mn_ssr_forgot.status, 422);

    let mn_ssr_reset_body = form_encode(&[
        ("token", "123456789012"),
        ("password", "ValidPass!2026"),
        ("password_confirm", "ValidPass!2026"),
    ]);
    let mn_ssr_reset = send_raw_request(
        &srv.base_url,
        "POST",
        "/reset-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        mn_ssr_reset_body.as_bytes(),
    );
    assert_eq!(mn_ssr_reset.status, 422);
}

#[test]
fn resend_retries_500_and_429_and_revokes_token_fail_fast_on_401() {
    let mock = MockResendServer::start();
    let srv = start_reset_server(&mock, "re_test_mock_key_retry");

    srv.register_user("retry_user@example.com", "Retry Tester");
    srv.register_user("ratelimit_user@example.com", "RateLimit Tester");
    srv.register_user("failfast_user@example.com", "FailFast Tester");

    // 1. 500 followed by 200 succeeds on retry with identical Idempotency-Key
    mock.enqueue(MockReply::json(500, json!({ "message": "temporary 500" })));
    mock.enqueue(MockReply::json(200, json!({ "id": "re_retry_ok" })));
    let retry_resp = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "retry_user@example.com" })),
    );
    assert_eq!(retry_resp.status, 202);

    let retry_reqs = mock.wait_for_requests(2);
    assert_eq!(retry_reqs.len(), 2);
    assert_eq!(
        retry_reqs[0].headers.get("idempotency-key"),
        retry_reqs[1].headers.get("idempotency-key")
    );
    let ok_tok = extract_reset_token(&extract_reset_url_from_email(&retry_reqs[1]));
    assert!(auth::verify_password_reset_token(&srv.server.state.db, &ok_tok));

    // 2. 429 Too Many Requests with Retry-After: 0 retries cleanly and succeeds
    let mut rl_reply = MockReply::json(429, json!({ "message": "slow down" }));
    rl_reply
        .headers
        .push(("Retry-After".to_string(), "0".to_string()));
    mock.enqueue(rl_reply);
    mock.enqueue(MockReply::json(200, json!({ "id": "re_429_ok" })));
    let rl_resp = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "ratelimit_user@example.com" })),
    );
    assert_eq!(rl_resp.status, 202);
    let rl_reqs = mock.wait_for_requests(2);
    assert_eq!(rl_reqs.len(), 2);
    assert_eq!(
        rl_reqs[0].headers.get("idempotency-key"),
        rl_reqs[1].headers.get("idempotency-key")
    );
    let rl_tok = extract_reset_token(&extract_reset_url_from_email(&rl_reqs[1]));
    assert!(auth::verify_password_reset_token(&srv.server.state.db, &rl_tok));

    // 3. 401 Unauthorized fails fast (1 attempt only), revokes DB token asynchronously, preserves 202
    mock.enqueue(MockReply::json(401, json!({ "message": "bad api key" })));
    let fail_resp = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "failfast_user@example.com" })),
    );
    assert_eq!(fail_resp.status, 202);

    let fail_reqs = mock.wait_for_requests(1);
    assert_eq!(fail_reqs.len(), 1, "401 must not retry");
    let revoked_tok = extract_reset_token(&extract_reset_url_from_email(&fail_reqs[0]));
    wait_until("401 fail-fast token revocation", 3000, || {
        let conn = srv.server.state.db.lock();
        let remaining: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM password_reset_tokens t
                 JOIN users u ON u.id = t.user_id
                 WHERE lower(u.email) = 'failfast_user@example.com'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(1);
        remaining == 0
    });
    assert!(!auth::verify_password_reset_token(
        &srv.server.state.db,
        &revoked_tok
    ));
    thread::sleep(Duration::from_millis(80));
    assert_eq!(mock.request_count(), 0, "401 must not retry in background");
}

#[test]
fn unconfigured_email_fallback_returns_503_with_configured_reply_to() {
    let srv = TestServer::start_with(|cfg| {
        cfg.email_reply_to = "custom-help@example.com".to_string();
    });

    let get_page = srv.get("/forgot-password");
    assert_eq!(get_page.status, 200);
    let html = get_page.text();
    assert!(html.contains("custom-help@example.com"));
    assert!(!html.contains(r#"action="/forgot-password"#));

    let api_resp = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "anyone@example.com" })),
    );
    assert_eq!(api_resp.status, 503);
    let err = api_resp.json().unwrap();
    assert_eq!(err["error"]["code"], "EMAIL_NOT_CONFIGURED");
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("custom-help@example.com"));

    let form = form_encode(&[("email", "anyone@example.com")]);
    let ssr_resp = send_raw_request(
        &srv.base_url,
        "POST",
        "/forgot-password",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        form.as_bytes(),
    );
    assert_eq!(ssr_resp.status, 503);
    assert!(ssr_resp.body.contains("custom-help@example.com"));
}

#[test]
fn ja_and_zh_hans_localization_openapi_robots_and_safe_auth_next() {
    let mock = MockResendServer::start();
    let srv = start_reset_server(&mock, "re_test_mock_key_i18n");
    srv.register_user("i18n_user@example.com", "Multilingual Tester");

    // 1. OpenAPI & robots.txt
    let spec = srv.get("/openapi.json").json().unwrap();
    assert!(spec["paths"]["/api/v1/auth/forgot-password"]["post"].is_object());
    assert!(spec["paths"]["/api/v1/auth/reset-password"]["post"].is_object());

    let robots = srv.get("/robots.txt").text();
    assert!(robots.contains("Disallow: /forgot-password"));
    assert!(robots.contains("Disallow: /reset-password"));

    let spec_rules = srv.get("/speculation-rules.json").json().unwrap();
    let spec_rules_str = spec_rules.to_string();
    assert!(spec_rules_str.contains(r#""/forgot-password""#));
    assert!(spec_rules_str.contains(r#""/reset-password""#));

    // 2. safe_auth_next blocks /forgot-password and /reset-password redirect loops
    let login_loop_guard = srv.get("/login?next=%2Freset-password%3Ftoken%3Dabc");
    assert_eq!(login_loop_guard.status, 200);
    assert!(login_loop_guard
        .text()
        .contains(r#"name="next" value="/account""#));
    let login_forgot_loop_guard = srv.get("/login?next=%2Fforgot-password");
    assert_eq!(login_forgot_loop_guard.status, 200);
    assert!(login_forgot_loop_guard
        .text()
        .contains(r#"name="next" value="/account""#));

    // 3. Japanese UI, preserved ?lang=ja across SSR POST & redirect, and email
    let login_ja = srv.get("/login?lang=ja").text();
    assert!(login_ja.contains("パスワードをお忘れですか？"));

    let forgot_ja = srv.get("/forgot-password?lang=ja").text();
    assert!(forgot_ja.contains("パスワードの再設定"));
    assert!(forgot_ja.contains("再設定リンクを送信"));
    assert!(forgot_ja.contains(r#"action="/forgot-password?lang=ja""#));

    let form_ja = form_encode(&[("email", "i18n_user@example.com")]);
    let ssr_post_ja = send_raw_request(
        &srv.base_url,
        "POST",
        "/forgot-password?lang=ja",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        form_ja.as_bytes(),
    );
    assert_eq!(ssr_post_ja.status, 200);
    assert!(ssr_post_ja
        .body
        .contains("パスワード再設定リンクを送信しました"));

    let sent_ja = mock.wait_for_requests(1);
    assert_eq!(sent_ja.len(), 1);
    assert_eq!(
        sent_ja[0].body["subject"].as_str(),
        Some("【JapanHandbook】パスワード再設定のご案内")
    );
    let url_ja = extract_reset_url_from_email(&sent_ja[0]);
    assert!(url_ja.contains("&lang=ja"));
    let tok_ja = extract_reset_token(&url_ja);
    let reset_ja = srv.get(&format!("/reset-password?token={tok_ja}&lang=ja")).text();
    assert!(reset_ja.contains("新しいパスワードの設定"));
    assert!(reset_ja.contains("パスワードを更新"));
    assert!(reset_ja.contains(r#"action="/reset-password?lang=ja""#));

    // Completing SSR reset with ?lang=ja redirects to /login?reset=1&lang=ja
    let complete_ja_form = form_encode(&[
        ("token", &tok_ja),
        ("password", "JapaneseNewPass!2026"),
        ("password_confirm", "JapaneseNewPass!2026"),
    ]);
    let complete_ja = send_raw_request(
        &srv.base_url,
        "POST",
        "/reset-password?lang=ja",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", &srv.base_url),
        ],
        complete_ja_form.as_bytes(),
    );
    assert_eq!(complete_ja.status, 303);
    assert_eq!(complete_ja.header("location"), Some("/login?reset=1&lang=ja"));
    let login_reset_ja = srv.get("/login?reset=1&lang=ja").text();
    assert!(login_reset_ja.contains("パスワードを更新しました"));

    // 4. Simplified Chinese UI & email
    let login_zh = srv.get("/login?lang=zh-Hans").text();
    assert!(login_zh.contains("忘记密码？"));

    let forgot_zh = srv.get("/forgot-password?lang=zh-Hans").text();
    assert!(forgot_zh.contains("重置密码"));
    assert!(forgot_zh.contains("发送重置链接"));
    assert!(forgot_zh.contains(r#"action="/forgot-password?lang=zh-Hans""#));

    let req_zh = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "i18n_user@example.com", "lang": "zh-Hans" })),
    );
    assert_eq!(req_zh.status, 202);
    let sent_zh = mock.wait_for_requests(1);
    assert_eq!(sent_zh.len(), 1);
    assert_eq!(
        sent_zh[0].body["subject"].as_str(),
        Some("【JapanHandbook】重置密码链接")
    );
    let url_zh = extract_reset_url_from_email(&sent_zh[0]);
    assert!(url_zh.contains("&lang=zh-Hans"));
    let tok_zh = extract_reset_token(&url_zh);
    let reset_zh = srv
        .get(&format!("/reset-password?token={tok_zh}&lang=zh-Hans"))
        .text();
    assert!(reset_zh.contains("设置新密码"));
    assert!(reset_zh.contains("更新密码"));
    assert!(reset_zh.contains(r#"action="/reset-password?lang=zh-Hans""#));
}

#[test]
fn s01_password_reset_revokes_existing_api_keys() {
    let mock = MockResendServer::start();
    let srv = start_reset_server(&mock, "re_test_mock_key_s01_revokes");

    let (_, session_tok) = srv.register_user("reset_apikey@example.jp", "Reset Key User");
    let (_, pat) = srv.create_api_key(
        &session_tok,
        "reset-revoked-key",
        Some(&["public:read", "vault:read"]),
    );

    assert_eq!(
        srv.get_with_headers("/api/v1/auth/me", &[("X-API-Key", &pat)])
            .status,
        200
    );
    assert_eq!(
        srv.get_with_headers("/api/v1/vault/items", &[("Authorization", &format!("Bearer {pat}"))])
            .status,
        200
    );

    let forgot = srv.json(
        "POST",
        "/api/v1/auth/forgot-password",
        &[],
        Some(&json!({ "email": "reset_apikey@example.jp" })),
    );
    assert_eq!(forgot.status, 202);
    let sent = mock.wait_for_requests(1);
    let reset_tok = extract_reset_token(&extract_reset_url_from_email(&sent[0]));

    let reset = srv.json(
        "POST",
        "/api/v1/auth/reset-password",
        &[],
        Some(&json!({
            "token": reset_tok,
            "password": "BrandNewResetPassword!2026"
        })),
    );
    assert_eq!(reset.status, 200, "{}", reset.text());

    assert_eq!(
        srv.get_with_headers("/api/v1/auth/me", &[("X-API-Key", &pat)])
            .status,
        401
    );
    assert_eq!(
        srv.get_with_headers("/api/v1/vault/items", &[("Authorization", &format!("Bearer {pat}"))])
            .status,
        401
    );
    assert_eq!(
        srv.get_with_headers(
            "/api/v1/auth/me",
            &[("Authorization", &format!("Bearer {session_tok}"))]
        )
        .status,
        401
    );
}

