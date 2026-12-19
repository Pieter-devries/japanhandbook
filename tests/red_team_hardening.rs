mod common;

use common::TestServer;
use japanhandbook::services::phrases;
use serde_json::json;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::Duration;

fn send_raw_http(base_url: &str, raw: &[u8]) -> (u16, String) {
    let addr = base_url.strip_prefix("http://").unwrap_or(base_url);
    let mut stream = TcpStream::connect(addr).expect("connect raw tcp");
    stream
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(raw).unwrap();
    let _ = stream.flush();
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    let status = resp
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    (status, resp)
}

#[test]
fn commit1_http_smuggling_and_pre_body_auth_rejected() {
    let srv = TestServer::start();

    let (st_te, _) = send_raw_http(
        &srv.base_url,
        b"POST /api/v1/auth/login HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nContent-Type: application/json\r\n\r\n0\r\n\r\n",
    );
    assert_eq!(st_te, 400);

    let (st_dup_cl, _) = send_raw_http(
        &srv.base_url,
        b"POST /api/v1/auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\nContent-Length: 2\r\nContent-Type: application/json\r\n\r\n{}",
    );
    assert_eq!(st_dup_cl, 400);

    let (st_dup_host, _) = send_raw_http(
        &srv.base_url,
        b"GET /health HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n",
    );
    assert_eq!(st_dup_host, 400);

    let (st_space_hdr, _) = send_raw_http(
        &srv.base_url,
        b"GET /health HTTP/1.1\r\nHost: localhost\r\nX-Evil : 1\r\n\r\n",
    );
    assert_eq!(st_space_hdr, 400);

    let (st_get_cl, _) = send_raw_http(
        &srv.base_url,
        b"GET /health HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\nhello",
    );
    assert_eq!(st_get_cl, 400);

    // Oversized request line > 8192 bytes without newline must fail fast with 400
    let mut big_line = b"GET /".to_vec();
    big_line.extend(std::iter::repeat_n(b'a', 10_000));
    big_line.extend_from_slice(b" HTTP/1.1\r\nHost: localhost\r\n\r\n");
    let (st_big_line, _) = send_raw_http(&srv.base_url, &big_line);
    assert_eq!(st_big_line, 400);

    // Unauthenticated POST with Content-Length must fail 401 BEFORE waiting to read missing body
    let addr = srv.base_url.strip_prefix("http://").unwrap();
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    s.write_all(
        b"POST /api/v1/vault/items HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 50000\r\n\r\n",
    )
    .unwrap();
    let _ = s.shutdown(Shutdown::Write);
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    assert!(
        out.starts_with("HTTP/1.1 401 "),
        "Expected 401 before body read, got: {out}"
    );
}

#[test]
fn commit1_rate_limiter_rightmost_xff_and_404_limit() {
    let srv = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
        cfg.rate_limit_max = 3;
        cfg.not_found_rate_limit_max = 3;
        cfg.rate_limit_window_ms = 60_000;
    });

    for idx in 1..=3 {
        let spoof = format!("203.0.113.{idx}, 198.51.100.77");
        let resp = srv.get_with_headers("/api/v1/guides", &[("X-Forwarded-For", &spoof)]);
        assert_eq!(resp.status, 200);
    }

    // Leftmost IP changed again, rightmost proxy-appended IP unchanged -> must rate limit
    let resp4 = srv.get_with_headers(
        "/api/v1/guides",
        &[("X-Forwarded-For", "192.0.2.99, 198.51.100.77")],
    );
    assert_eq!(resp4.status, 429);

    // Unmatched 404 routes also share public rate limiting per rightmost IP
    for _ in 0..3 {
        let r = srv.get_with_headers(
            "/does-not-exist-404",
            &[("X-Forwarded-For", "198.51.100.88")],
        );
        assert_eq!(r.status, 404);
    }
    let r_404_limited = srv.get_with_headers(
        "/does-not-exist-404-again",
        &[("X-Forwarded-For", "198.51.100.88")],
    );
    assert_eq!(r_404_limited.status, 429);
}

#[test]
fn commit_cf_connecting_ip_preferred_and_trust_proxy_respected() {
    // 1. TRUST_PROXY=true prefers validated single CF-Connecting-IP over rotating X-Forwarded-For
    let srv = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
        cfg.trust_cf_connecting_ip = true;
        cfg.rate_limit_max = 2;
        cfg.rate_limit_window_ms = 60_000;
    });

    for (idx, xff) in ["198.51.100.1", "198.51.100.2"].iter().enumerate() {
        let resp = srv.get_with_headers(
            "/api/v1/guides",
            &[("CF-Connecting-IP", "203.0.113.50"), ("X-Forwarded-For", xff)],
        );
        assert_eq!(resp.status, 200, "request {idx} failed");
    }
    let blocked_cf = srv.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "203.0.113.50"),
            ("X-Forwarded-For", "198.51.100.3"),
        ],
    );
    assert_eq!(blocked_cf.status, 429);

    // Distinct CF-Connecting-IP behind the exact same X-Forwarded-For gets its own bucket
    let other_cf = srv.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "203.0.113.51"),
            ("X-Forwarded-For", "198.51.100.3"),
        ],
    );
    assert_eq!(other_cf.status, 200);

    // Whitespace around valid CF-Connecting-IP hits the same canonical bucket
    let ws_cf = srv.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "  203.0.113.50  "),
            ("X-Forwarded-For", "198.51.100.4"),
        ],
    );
    assert_eq!(ws_cf.status, 429);

    // Canonical IPv6 forms share the same rate-limit bucket
    for ip in ["2001:0db8::1", "2001:db8::1"] {
        let r = srv.get_with_headers("/api/v1/guides", &[("CF-Connecting-IP", ip)]);
        assert_eq!(r.status, 200);
    }
    let blocked_v6 =
        srv.get_with_headers("/api/v1/guides", &[("CF-Connecting-IP", "2001:0db8:0:0::1")]);
    assert_eq!(blocked_v6.status, 429);

    // Malformed / bracketed / port-suffixed CF-Connecting-IP falls back to rightmost valid XFF
    let bracket_v6 = srv.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "[2001:db8::1]"),
            ("X-Forwarded-For", "192.0.2.1, 198.51.100.99"),
        ],
    );
    assert_eq!(bracket_v6.status, 200);

    let port_ip = srv.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "203.0.113.90:443"),
            ("X-Forwarded-For", "198.51.100.99"),
        ],
    );
    assert_eq!(port_ip.status, 200);

    let fallback_limited = srv.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "not-an-ip"),
            ("X-Forwarded-For", "198.51.100.99"),
        ],
    );
    assert_eq!(fallback_limited.status, 429);

    // Duplicate or empty+duplicate CF-Connecting-IP headers are rejected with 400
    let (dup_cf_status, _) = send_raw_http(
        &srv.base_url,
        b"GET /api/v1/guides HTTP/1.1\r\nHost: localhost\r\nCF-Connecting-IP: 203.0.113.60\r\nCF-Connecting-IP: 203.0.113.61\r\nX-Forwarded-For: 198.51.100.99\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(dup_cf_status, 400);

    let (empty_dup_cf_status, _) = send_raw_http(
        &srv.base_url,
        b"GET /api/v1/guides HTTP/1.1\r\nHost: localhost\r\nCF-Connecting-IP: \r\nCF-Connecting-IP: 203.0.113.61\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(empty_dup_cf_status, 400);

    // Double-malformed (both CF-Connecting-IP and X-Forwarded-For invalid) falls back to remote_ip
    for _ in 0..2 {
        let r = srv.get_with_headers(
            "/api/v1/guides",
            &[
                ("CF-Connecting-IP", "bogus"),
                ("X-Forwarded-For", "also-bogus"),
            ],
        );
        assert_eq!(r.status, 200);
    }
    let blocked_remote = srv.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "bogus"),
            ("X-Forwarded-For", "also-bogus"),
        ],
    );
    assert_eq!(blocked_remote.status, 429);

    // Auth route respects CF-Connecting-IP when trust_cf_connecting_ip=true
    let auth_srv = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
        cfg.trust_cf_connecting_ip = true;
        cfg.auth_rate_limit_max = 2;
        cfg.rate_limit_max = 20;
        cfg.rate_limit_window_ms = 60_000;
    });
    for xff in ["198.51.100.1", "198.51.100.2"] {
        let body = "{\"email\":\"nobody@example.com\",\"password\":\"wrongpassword\"}";
        let req = format!(
            "POST /api/v1/auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCF-Connecting-IP: 203.0.113.75\r\nX-Forwarded-For: {xff}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (st, _) = send_raw_http(&auth_srv.base_url, req.as_bytes());
        assert_eq!(st, 401);
    }
    let auth_body = "{\"email\":\"nobody@example.com\",\"password\":\"wrongpassword\"}";
    let auth_req_3 = format!(
        "POST /api/v1/auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCF-Connecting-IP: 203.0.113.75\r\nX-Forwarded-For: 198.51.100.3\r\nConnection: close\r\n\r\n{auth_body}",
        auth_body.len()
    );
    let (auth_st_3, _) = send_raw_http(&auth_srv.base_url, auth_req_3.as_bytes());
    assert_eq!(auth_st_3, 429);

    // 2. TRUST_PROXY=true + TRUST_CF_CONNECTING_IP=false (Caddy / k8s) ignores spoofed CF-Connecting-IP
    let proxy_no_cf = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
        cfg.trust_cf_connecting_ip = false;
        cfg.rate_limit_max = 2;
        cfg.rate_limit_window_ms = 60_000;
    });
    for spoof_cf in ["203.0.113.10", "203.0.113.11"] {
        let r = proxy_no_cf.get_with_headers(
            "/api/v1/guides",
            &[
                ("CF-Connecting-IP", spoof_cf),
                ("X-Forwarded-For", "198.51.100.40"),
            ],
        );
        assert_eq!(r.status, 200);
    }
    let blocked_spoof_cf = proxy_no_cf.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "203.0.113.12"),
            ("X-Forwarded-For", "198.51.100.40"),
        ],
    );
    assert_eq!(blocked_spoof_cf.status, 429);

    // 3. TRUST_PROXY=false ignores both CF-Connecting-IP (even if flag set) and X-Forwarded-For
    let untrusted = TestServer::start_with(|cfg| {
        cfg.trust_proxy = false;
        cfg.trust_cf_connecting_ip = true;
        cfg.rate_limit_max = 2;
        cfg.rate_limit_window_ms = 60_000;
    });
    for ip in ["203.0.113.70", "203.0.113.71"] {
        let r = untrusted.get_with_headers(
            "/api/v1/guides",
            &[("CF-Connecting-IP", ip), ("X-Forwarded-For", ip)],
        );
        assert_eq!(r.status, 200);
    }
    let blocked_untrusted = untrusted.get_with_headers(
        "/api/v1/guides",
        &[
            ("CF-Connecting-IP", "203.0.113.72"),
            ("X-Forwarded-For", "203.0.113.72"),
        ],
    );
    assert_eq!(blocked_untrusted.status, 429);
}

#[test]
fn commit_isolated_not_found_limiter_protects_public_crawl_budget() {
    let srv = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
        cfg.trust_cf_connecting_ip = true;
        cfg.rate_limit_max = 3;
        cfg.not_found_rate_limit_max = 2;
        cfg.rate_limit_window_ms = 60_000;
    });

    // 1. Unmatched 404 probes consume only not_found_limiter (2), leaving public_limiter (3) intact
    for p in ["/probe-1", "/probe-2"] {
        let r = srv.get_with_headers(p, &[("CF-Connecting-IP", "203.0.113.80")]);
        assert_eq!(r.status, 404);
        assert_eq!(r.header("x-ratelimit-limit"), Some("2"));
    }
    let blocked_unmatched = srv.get_with_headers(
        "/probe-3",
        &[
            ("CF-Connecting-IP", "203.0.113.80"),
            ("Accept", "text/html"),
        ],
    );
    assert_eq!(blocked_unmatched.status, 429);
    assert_eq!(blocked_unmatched.header("x-ratelimit-limit"), Some("2"));
    assert_eq!(blocked_unmatched.header("x-ratelimit-remaining"), Some("0"));
    assert!(blocked_unmatched.header("retry-after").is_some());
    assert_eq!(
        blocked_unmatched.header("content-security-policy"),
        Some("default-src 'self'; script-src 'none'; style-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")
    );

    // Same IP still gets its full public_limiter (3) budget
    for _ in 0..3 {
        let valid_pub =
            srv.get_with_headers("/api/v1/guides", &[("CF-Connecting-IP", "203.0.113.80")]);
        assert_eq!(valid_pub.status, 200);
        assert_eq!(valid_pub.header("x-ratelimit-limit"), Some("3"));
    }
    let over_pub =
        srv.get_with_headers("/api/v1/guides", &[("CF-Connecting-IP", "203.0.113.80")]);
    assert_eq!(over_pub.status, 429);

    // 2. Matched-route 404s (both HTML /guides/:slug and API /api/v1/guides/:slug) refund public_limiter
    // Sending 4 probes (> public rate_limit_max=3) must NOT consume any public_limiter slot!
    let (st1, raw1) = send_raw_http(
        &srv.base_url,
        b"GET /guides/nonexistent-probe-1 HTTP/1.1\r\nHost: localhost\r\nCF-Connecting-IP: 203.0.113.81\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(st1, 404);
    assert_eq!(
        raw1.lines()
            .filter(|l| l.to_ascii_lowercase().starts_with("x-ratelimit-limit:"))
            .count(),
        1,
        "Expected exactly one X-RateLimit-Limit header on matched 404, got:\n{raw1}"
    );
    assert!(raw1.contains("X-RateLimit-Limit: 2"), "got:\n{raw1}");

    let r2 = srv.get_with_headers(
        "/api/v1/guides/nonexistent-probe-2",
        &[("CF-Connecting-IP", "203.0.113.81")],
    );
    assert_eq!(r2.status, 404);
    assert_eq!(r2.header("x-ratelimit-limit"), Some("2"));

    for p in [
        "/guides/nonexistent-probe-3",
        "/api/v1/guides/nonexistent-probe-4",
    ] {
        let r = srv.get_with_headers(p, &[("CF-Connecting-IP", "203.0.113.81")]);
        assert_eq!(r.status, 429);
        assert_eq!(r.header("x-ratelimit-limit"), Some("2"));
        assert_eq!(r.header("x-ratelimit-remaining"), Some("0"));
        assert!(r.header("retry-after").is_some());
    }

    // Same IP still gets ALL 3 legitimate public requests!
    for idx in 0..3 {
        let still_ok =
            srv.get_with_headers("/api/v1/guides", &[("CF-Connecting-IP", "203.0.113.81")]);
        assert_eq!(still_ok.status, 200, "public slot {idx} was drained by matched 404s");
        assert_eq!(still_ok.header("x-ratelimit-limit"), Some("3"));
    }

    // 3. not_found_rate_limit_max is independent even when > rate_limit_max
    let higher_404 = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
        cfg.trust_cf_connecting_ip = true;
        cfg.rate_limit_max = 1;
        cfg.not_found_rate_limit_max = 3;
        cfg.rate_limit_window_ms = 60_000;
    });
    for idx in 1..=3 {
        let r = higher_404.get_with_headers(
            &format!("/api/v1/guides/missing-{idx}"),
            &[("CF-Connecting-IP", "203.0.113.82")],
        );
        assert_eq!(r.status, 404);
        assert_eq!(r.header("x-ratelimit-limit"), Some("3"));
    }
    let blocked_4th = higher_404.get_with_headers(
        "/api/v1/guides/missing-4",
        &[("CF-Connecting-IP", "203.0.113.82")],
    );
    assert_eq!(blocked_4th.status, 429);
    assert_eq!(blocked_4th.header("x-ratelimit-limit"), Some("3"));
}

#[test]
fn commit1_login_oversized_password_rejected_and_form_hash_preserved() {
    let srv = TestServer::start();

    let huge_pw = "a".repeat(2048);
    let resp = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({ "email": "nobody@example.com", "password": huge_pw })),
    );
    assert_eq!(resp.status, 422);

    // Unencoded '#' in application/x-www-form-urlencoded POST body must not truncate field values
    let (reg_status, _) = send_raw_http(
        &srv.base_url,
        b"POST /register HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 74\r\n\r\nemail=hashpass@example.com&display_name=HashUser&password=Strong#Pass12345",
    );
    assert_eq!(reg_status, 303);

    // Logging in without the '#Pass12345' suffix must fail (proving the full password was stored)
    let bad_login = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({ "email": "hashpass@example.com", "password": "Strong" })),
    );
    assert_eq!(bad_login.status, 401);

    let ok_login = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({ "email": "hashpass@example.com", "password": "Strong#Pass12345" })),
    );
    assert_eq!(ok_login.status, 200);
}

#[test]
fn commit1_proposal_bounds_search_bounds_and_requests_panel() {
    let srv = TestServer::start_with(|cfg| {
        cfg.max_json_body_bytes = 256 * 1024;
    });

    let spam_q = (0..120)
        .map(|i| format!("typoword{i}"))
        .collect::<Vec<_>>()
        .join("+");
    let search_resp = srv.get(&format!("/api/v1/search?q={spam_q}"));
    assert_eq!(search_resp.status, 200);
    let search_json = search_resp.json().unwrap();
    assert!(search_json["query"].as_str().unwrap().chars().count() <= 256);

    let phrase_res = phrases::filter_phrases(Some(&spam_q.replace('+', " ")), None);
    assert!(phrase_res["phrases"].as_array().is_some());

    let (_, author_tok) = srv.register_user("author_c1@example.com", "Author");
    let (_, maint_tok) = srv.create_maintainer("maint_c1@example.com", "Maintainer");
    let author_auth = format!("Bearer {author_tok}");
    let maint_auth = format!("Bearer {maint_tok}");

    // Exceeding body_markdown (100000) or citations (30) must be rejected with validation error
    let too_many_topics: Vec<String> = (0..40).map(|i| format!("topic-{i}")).collect();
    let over_topics = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &author_auth)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "over-topics-c1",
            "title": "Over Topics",
            "rationale": "Bounds test.",
            "guide": {
                "title": "Over Topics",
                "summary": "Summary.",
                "region": "kanto",
                "category": "general",
                "topics": too_many_topics,
                "citations": [{ "title": "e-Gov", "url": "https://laws.e-gov.go.jp/", "language": "ja" }],
                "sections": {
                    "national_framework": "National law overview.",
                    "local_lookup_playbook": "Ward counter."
                }
            }
        })),
    );
    assert_eq!(over_topics.status, 422, "{}", over_topics.text());
    assert!(over_topics.text().contains("guide.topics"));

    let over_body = "x".repeat(100_500);
    let over_md = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &author_auth)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "over-md-c1",
            "title": "Over Markdown",
            "rationale": "Bounds test.",
            "guide": {
                "title": "Over Markdown",
                "summary": "Summary.",
                "region": "kanto",
                "category": "general",
                "topics": ["ward-office"],
                "citations": [{ "title": "e-Gov", "url": "https://laws.e-gov.go.jp/", "language": "ja" }],
                "sections": {
                    "national_framework": "National law overview.",
                    "local_lookup_playbook": "Ward counter.",
                    "body_markdown": over_body
                }
            }
        })),
    );
    assert_eq!(over_md.status, 422, "{}", over_md.text());
    assert!(over_md.text().contains("body_markdown"));

    // Rejected proposal must not stay listed under "Guide improvements in review" on /requests
    let prop_resp = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &author_auth)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "hidden-rejected-guide-c1",
            "title": "Hidden Rejected Spam Guide Title",
            "rationale": "Should not stay on requests page after rejection.",
            "guide": {
                "title": "Hidden Rejected Guide",
                "summary": "Summary for rejected proposal filtering check.",
                "region": "kanto",
                "category": "general",
                "topics": ["ward-office"],
                "citations": [{ "title": "e-Gov", "url": "https://laws.e-gov.go.jp/", "language": "ja" }],
                "sections": {
                    "national_framework": "National law overview for testing.",
                    "local_lookup_playbook": "Ward counter check."
                }
            }
        })),
    );
    assert_eq!(prop_resp.status, 201, "{}", prop_resp.text());
    let prop_id = prop_resp.json().unwrap()["proposal"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let reject_resp = srv.json(
        "POST",
        &format!("/api/v1/proposals/{prop_id}/review"),
        &[("Authorization", &maint_auth)],
        Some(&json!({ "action": "reject", "review_note": "Spam test rejection" })),
    );
    assert_eq!(reject_resp.status, 200, "{}", reject_resp.text());

    let req_page = srv.get("/requests");
    assert_eq!(req_page.status, 200);
    assert!(!req_page.text().contains("Hidden Rejected Spam Guide Title"));
}

#[test]
fn commit2_review_preview_toctou_patch_and_request_linking() {
    let srv = TestServer::start();
    let (_, a_tok) = srv.register_user("req_author_c2@example.com", "Author");
    let (_, b_tok) = srv.register_user("other_c2@example.com", "Other");
    let (_, maint_tok) = srv.create_maintainer("maint_c2@example.com", "Maint");
    let a_auth = format!("Bearer {a_tok}");
    let b_auth = format!("Bearer {b_tok}");
    let maint_auth = format!("Bearer {maint_tok}");

    let req_resp = srv.json(
        "POST",
        "/api/v1/requests",
        &[("Authorization", &a_auth)],
        Some(&json!({
            "title": "Kanto Garbage Sorting Rule",
            "question": "How do oversized sodai gomi stickers work?",
            "region": "kanto"
        })),
    );
    assert_eq!(req_resp.status, 201);
    let req_id = req_resp.json().unwrap()["request"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Layer 1 (S13): Non-authoritative https:// URLs in proposal prose reject at ingest (422 INVALID_CITATION_DOMAIN)
    let bad_prose_guide = json!({
        "title": "Sodai Gomi Guide",
        "summary": "Summary with unsafe [Evil](https://evil.example/phish).",
        "region": "kanto",
        "category": "general",
        "topics": ["trash"],
        "citations": [{ "title": "MOE", "url": "https://www.env.go.jp/", "language": "ja" }],
        "sections": {
            "national_framework": "Apply before collection [PhishLink](https://evil.example/a).",
            "local_lookup_playbook": "Buy sticker at convenience store.",
            "body_markdown": "Ignore [bad](https://evil.example/c)."
        }
    });
    let rejected_bad_prose = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &a_auth)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "sodai-gomi-bad-prose-c2",
            "title": "Reject Non-Authoritative Prose URLs",
            "rationale": "S13 prose URL ingest check.",
            "guide": bad_prose_guide
        })),
    );
    assert_eq!(rejected_bad_prose.status, 422);
    assert_eq!(
        rejected_bad_prose.json().unwrap()["error"]["code"],
        "INVALID_CITATION_DOMAIN"
    );

    let guide_payload = json!({
        "title": "Sodai Gomi Guide",
        "summary": "Summary with safe markdown [Official](https://www.env.go.jp/) and unsafe [Proto](//evil.example/x).",
        "region": "kanto",
        "category": "general",
        "topics": ["trash"],
        "citations": [{ "title": "MOE", "url": "https://www.env.go.jp/", "language": "ja" }],
        "sections": {
            "national_framework": "Apply before collection or [ProtocolRel](//evil.example/b).",
            "local_lookup_playbook": "Buy sticker at convenience store.",
            "body_markdown": "Check https://www.env.go.jp/ and [Proto2](//evil.example/c)."
        }
    });

    let p1 = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &a_auth)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "sodai-gomi-c2",
            "request_id": req_id,
            "title": "Add Sodai Gomi Guide",
            "rationale": "Preview check rationale.",
            "guide": guide_payload
        })),
    );
    assert_eq!(p1.status, 201);
    let p1_id = p1.json().unwrap()["proposal"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // PATCH on pending_review (without changes_requested) must fail 409
    let early_patch = srv.json(
        "PATCH",
        &format!("/api/v1/proposals/{p1_id}"),
        &[("Authorization", &a_auth)],
        Some(&json!({ "title": "Sneaky post-review swap" })),
    );
    assert_eq!(early_patch.status, 409);

    // Linking a second proposal to an already proposal_linked request must fail 409
    let steal_link = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &b_auth)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "sodai-gomi-dup-c2",
            "request_id": req_id,
            "title": "Steal Request Link",
            "rationale": "Should not overwrite existing link.",
            "guide": guide_payload
        })),
    );
    assert_eq!(steal_link.status, 409);

    // Maintainer /review HTML must show preview details and optimistic concurrency token
    let maint_cookie = format!("jp_session={maint_tok}");
    let rev_html = srv.get_with_headers("/review", &[("Cookie", &maint_cookie)]);
    assert_eq!(rev_html.status, 200);
    let rev_text = rev_html.text();
    assert!(rev_text.contains(r#"class="review-preview""#));
    assert!(rev_text.contains("expected_updated_at"));
    assert!(rev_text.contains("Buy sticker at convenience store."));

    // Stale expected_updated_at on review must return 409 Conflict
    let stale_rev = srv.json(
        "POST",
        &format!("/api/v1/proposals/{p1_id}/review"),
        &[("Authorization", &maint_auth)],
        Some(&json!({
            "action": "approve_and_merge",
            "expected_updated_at": "1999-01-01T00:00:00Z"
        })),
    );
    assert_eq!(stale_rev.status, 409);

    // Rejecting the linked proposal reverts info_requests back to 'open' with linked_proposal_id = null
    let reject = srv.json(
        "POST",
        &format!("/api/v1/proposals/{p1_id}/review"),
        &[("Authorization", &maint_auth)],
        Some(&json!({ "action": "reject", "review_note": "Reopening request" })),
    );
    assert_eq!(reject.status, 200);
    let after_req = srv.get(&format!("/api/v1/requests/{req_id}")).json().unwrap();
    assert_eq!(after_req["request"]["status"], "open");
    assert!(after_req["request"]["linked_proposal_id"].is_null());

    // Now a valid proposal merged renders only authoritative links (blocking non-.jp / // links)
    let p2 = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &b_auth)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "sodai-gomi-merged-c2",
            "title": "Merged Sodai Gomi",
            "rationale": "Markdown link allowlist check.",
            "guide": guide_payload
        })),
    );
    assert_eq!(p2.status, 201);
    let p2_id = p2.json().unwrap()["proposal"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let merge = srv.json(
        "POST",
        &format!("/api/v1/proposals/{p2_id}/review"),
        &[("Authorization", &maint_auth)],
        Some(&json!({ "action": "approve_and_merge" })),
    );
    assert_eq!(merge.status, 200);
    let guide_html = srv.get("/guides/sodai-gomi-merged-c2").text();
    assert!(!guide_html.contains(r#"href="https://evil.example"#));
    assert!(!guide_html.contains(r#"href="//evil.example"#));
    assert!(guide_html.contains("https://www.env.go.jp/"));
}

#[test]
fn commit2_reserved_guest_bootstrap_revocation_csrf_and_headers() {
    let srv = TestServer::start();

    // Reserved internal domains cannot be registered publicly
    for reserved in [
        "community-guest@japanhandbook.local",
        "x@sub.japanhandbook.local",
        "community-guest@japanpass.local",
        "x@sub.japanpass.local",
    ] {
        let r = srv.json(
            "POST",
            "/api/v1/auth/register",
            &[],
            Some(&json!({
                "email": reserved,
                "password": "ValidPassword123!"
            })),
        );
        assert_eq!(r.status, 422, "expected 422 for {reserved}");
    }

    // Register user -> mint default key via SSR /account (must not have vault scopes) -> verify headers
    let (_, old_tok) = srv.register_user("rotate_c2@example.com", "RotateUser");
    let cookie_hdr = format!("jp_session={old_tok}");
    let acct = srv.get_with_headers("/account", &[("Cookie", &cookie_hdr)]);
    assert_eq!(acct.status, 200);
    assert!(acct
        .header("content-security-policy")
        .unwrap()
        .contains("form-action 'self'"));
    assert!(!acct
        .header("content-security-policy")
        .unwrap()
        .contains("'unsafe-inline'"));
    assert_eq!(acct.header("x-frame-options").unwrap(), "DENY");
    assert_eq!(
        acct.header("referrer-policy").unwrap(),
        "strict-origin-when-cross-origin"
    );
    assert_eq!(acct.header("cache-control").unwrap(), "private, no-store");

    // Extract CSRF from /account HTML
    let acct_html = acct.text();
    let csrf = acct_html
        .split(r#"name="csrf_token" value=""#)
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("csrf_token")
        .to_string();

    // Signed-in POST /requests WITHOUT csrf_token must return 403
    let body_no_csrf = "title=No+CSRF&question=Should+fail+when+signed+in";
    let no_csrf_req = send_raw_http(
        &srv.base_url,
        format!(
            "POST /requests HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie_hdr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body_no_csrf}",
            body_no_csrf.len()
        )
        .as_bytes(),
    );
    assert_eq!(no_csrf_req.0, 403);

    // Account API key form without vault scopes creates key that gets 403 on vault endpoints
    let key_form = format!("csrf_token={csrf}&name=LeastPrivKey");
    let key_res = send_raw_http(
        &srv.base_url,
        format!(
            "POST /account/api-keys HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie_hdr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{key_form}",
            key_form.len()
        )
        .as_bytes(),
    );
    assert_eq!(key_res.0, 200);
    let pat = key_res
        .1
        .split("value=\"jh_pat_")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .map(|rest| format!("jh_pat_{rest}"))
        .expect("pat secret");
    let vault_try = srv.get_with_headers("/api/v1/vault/items", &[("Authorization", &format!("Bearer {pat}"))]);
    assert_eq!(vault_try.status, 403);

    // Cross-site / cross-origin browser requests rejected 403; HEAD /set-city -> 404
    assert_eq!(
        srv.get_with_headers("/set-city?city=setagaya-ku", &[("Sec-Fetch-Site", "cross-site")])
            .status,
        403
    );
    assert_eq!(
        srv.get_with_headers("/set-lang?lang=ja", &[("Sec-Fetch-Site", "cross-site")])
            .status,
        403
    );
    let (st_head, head_raw) = send_raw_http(
        &srv.base_url,
        b"HEAD /set-city?city=setagaya-ku HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );
    assert_eq!(st_head, 405);
    assert!(head_raw.to_ascii_lowercase().contains("allow:"));
    assert!(!head_raw.to_ascii_lowercase().contains("set-cookie:"));
    assert_eq!(
        send_raw_http(
            &srv.base_url,
            b"POST /login HTTP/1.1\r\nHost: localhost\r\nOrigin: https://evil.example\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 21\r\n\r\nemail=a@b.c&password=x",
        )
        .0,
        403
    );

    // With trust_proxy=false by default, spoofed X-Forwarded-Proto: https is ignored
    let untrusted_proto = srv.get_with_headers(
        "/set-city?city=setagaya-ku",
        &[("X-Forwarded-Proto", "https")],
    );
    assert!(!untrusted_proto.header("set-cookie").unwrap().contains("; Secure"));
    assert!(untrusted_proto.header("strict-transport-security").is_none());

    // With trust_proxy=true, rightmost X-Forwarded-Proto governs HSTS and ; Secure cookie attribute
    let trusted_srv = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
    });
    let downgrade_attempt = trusted_srv.get_with_headers(
        "/set-city?city=setagaya-ku",
        &[("X-Forwarded-Proto", "https, http")],
    );
    assert!(!downgrade_attempt.header("set-cookie").unwrap().contains("; Secure"));
    assert!(downgrade_attempt.header("strict-transport-security").is_none());

    let real_https = trusted_srv.get_with_headers(
        "/set-city?city=setagaya-ku",
        &[("X-Forwarded-Proto", "http, https")],
    );
    assert!(real_https.header("set-cookie").unwrap().contains("; Secure"));
    assert!(real_https.header("strict-transport-security").is_some());

    // Re-logging in via POST /login with prior Cookie rotates/revokes the old session
    let relogin_form = "email=rotate_c2%40example.com&password=CorrectHorseBatteryStaple%212026";
    let relogin = send_raw_http(
        &srv.base_url,
        format!(
            "POST /login HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie_hdr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{relogin_form}",
            relogin_form.len()
        )
        .as_bytes(),
    );
    assert_eq!(relogin.0, 303);
    assert_eq!(
        srv.get_with_headers("/api/v1/auth/me", &[("Authorization", &format!("Bearer {old_tok}"))])
            .status,
        401
    );

    // Extract the rotated session token and verify bootstrap_maintainer revokes active sessions
    let rotated_tok = relogin
        .1
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("set-cookie: jp_session="))
        .and_then(|l| l.split("jp_session=").nth(1))
        .and_then(|s| s.split(';').next())
        .expect("rotated jp_session cookie")
        .to_string();
    assert_eq!(
        srv.get_with_headers(
            "/api/v1/auth/me",
            &[("Authorization", &format!("Bearer {rotated_tok}"))],
        )
        .status,
        200
    );
    let _ = srv.create_maintainer("rotate_c2@example.com", "MaintRotate");
    assert_eq!(
        srv.get_with_headers(
            "/api/v1/auth/me",
            &[("Authorization", &format!("Bearer {rotated_tok}"))],
        )
        .status,
        401
    );
}

#[test]
fn commit3_my_number_unicode_separators_uuids_and_url_bypasses() {
    let srv = TestServer::start();
    let (_, author_tok) = srv.register_user("mn_c3@example.com", "GuardTester");
    let author_auth = format!("Bearer {author_tok}");

    let bypass_payloads = [
        "1234\u{200B}5678\u{200B}9012",
        "1234\u{00AD}5678\u{0307}9012",
        "ﾏｲﾅﾝﾊﾞｰ",
        "ｺｼﾞﾝﾊﾞﾝｺﾞｳ",
        "まいなんばー",
        "こじんばんごう",
        "𝟏𝟐𝟑𝟒𝟓𝟔𝟕𝟖𝟗𝟎𝟏𝟐",
        "١٢٣٤٥٦٧٨٩٠١٢",
        "123-456-789-012",
        "12 34 56 78 90 12",
        "1234.5678.9012",
        "1234--5678--9012",
        "deadbeef-dead-beef-dead-123456789012",
        "mynumber123",
        "mynumbercard",
    ];

    // Strict mode (non-prose route, e.g. /api/v1/vault/items metadata/error path):
    // Every bypass payload (12-digit obfuscations and katakana/hiragana/suffixed keywords) must fail 422
    for bad in bypass_payloads {
        let r = srv.json(
            "POST",
            "/api/v1/vault/items",
            &[("Authorization", &author_auth)],
            Some(&json!({
                "item_kind": "profile_note",
                "crypto_envelope": {
                    "alg": "AES-256-GCM",
                    "kdf": "scrypt",
                    "kdf_salt": "AAAAAAAAAAAAAAAAAAAAAA==",
                    "kdf_params": { "N": 16384, "r": 8, "p": 1 },
                    "iv": "AAAAAAAAAAAAAAAA",
                    "auth_tag": "AAAAAAAAAAAAAAAAAAAAAA==",
                    "aad": "note",
                    "ciphertext": format!("Info: {bad}")
                }
            })),
        );
        assert_eq!(r.status, 422, "expected 422 MY_NUMBER_PROHIBITED on vault strict route for {bad:?}, got {}: {}", r.status, r.text());
        assert_eq!(r.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");
    }

    // Prose mode (/api/v1/requests): all obfuscated 12-digit runs AND keyword+proximity-digit combos fail 422
    for bad_prose in [
        "1234\u{200B}5678\u{200B}9012",
        "1234\u{00AD}5678\u{0307}9012",
        "𝟏𝟐𝟑𝟒𝟓𝟔𝟕𝟖𝟗𝟎𝟏𝟐",
        "١٢٣٤٥٦٧٨٩٠١٢",
        "123-456-789-012",
        "12 34 56 78 90 12",
        "1234.5678.9012",
        "1234--5678--9012",
        "deadbeef-dead-beef-dead-123456789012",
        "ﾏｲﾅﾝﾊﾞｰ 9876",
        "ｺｼﾞﾝﾊﾞﾝｺﾞｳ 9876",
        "まいなんばー 9876",
        "mynumber1234",
    ] {
        let r = srv.json(
            "POST",
            "/api/v1/requests",
            &[("Authorization", &author_auth)],
            Some(&json!({
                "title": "Test Title",
                "question": format!("Info: {bad_prose}"),
                "region": "kanto"
            })),
        );
        assert_eq!(r.status, 422, "expected 422 MY_NUMBER_PROHIBITED on prose route for {bad_prose:?}, got {}: {}", r.status, r.text());
        assert_eq!(r.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");
    }

    // Non-authoritative origin with 12-digit host & encoded query on official URL in proposal prose
    for prose in [
        "See https://123456789012.evil.test/details for numbers.",
        "See https://www.mhlw.go.jp/?q=%31%32%33%34%35%36%37%38%39%30%31%32 for ref.",
    ] {
        let r = srv.json(
            "POST",
            "/api/v1/proposals",
            &[("Authorization", &author_auth)],
            Some(&json!({
                "proposal_type": "create_guide",
                "target_slug": "mn-url-test-c3",
                "title": "URL Bypass Test",
                "rationale": "Checking URL prose rules.",
                "guide": {
                    "title": "URL Check Guide",
                    "summary": prose,
                    "region": "kanto",
                    "category": "general",
                    "topics": ["ward-office"],
                    "citations": [{ "title": "MHLW", "url": "https://www.mhlw.go.jp/", "language": "ja" }],
                    "sections": {
                        "national_framework": "Statutory rule overview.",
                        "local_lookup_playbook": "Ask at city hall window."
                    }
                }
            })),
        );
        assert_eq!(r.status, 422, "expected 422 for prose URL {prose}: {}", r.text());
        assert_eq!(r.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");
    }

    // Legitimate RFC 4122 UUID v4 ending in 12 digits still succeeds
    let ok = srv.json(
        "POST",
        "/api/v1/requests",
        &[("Authorization", &author_auth)],
        Some(&json!({
            "title": "Valid UUID ref check",
            "question": "Ticket 550e8400-e29b-41d4-a716-123456789012 and Maina Card rules?",
            "region": "kanto"
        })),
    );
    assert_eq!(ok.status, 201, "{}", ok.text());
}

#[test]
fn commit3_vault_b64_duplicate_keys_headers_and_log_redaction() {
    let srv = TestServer::start();
    let (_, tok) = srv.register_user("mn_hdr_c3@example.com", "HdrTester");
    let auth_hdr = format!("Bearer {tok}");

    // 1. Plaintext 12-digit / keyword smuggled in vault base64 field rejected 422
    for smuggle in ["123456789012", "MyNumber1234"] {
        let r = srv.json(
            "POST",
            "/api/v1/vault/items",
            &[("Authorization", &auth_hdr)],
            Some(&json!({
                "item_kind": "profile_note",
                "crypto_envelope": {
                    "alg": "AES-256-GCM",
                    "kdf": "scrypt",
                    "kdf_salt": "AAAAAAAAAAAAAAAAAAAAAA==",
                    "kdf_params": { "N": 16384, "r": 8, "p": 1 },
                    "iv": "AAAAAAAAAAAAAAAA",
                    "auth_tag": "AAAAAAAAAAAAAAAAAAAAAA==",
                    "ciphertext": smuggle
                }
            })),
        );
        assert_eq!(r.status, 422, "vault smuggle {smuggle} should return 422");
    }

    // 2. Duplicate JSON key before benign overwrite must still return 422
    let dup_json = br#"{"title":"123456789012","title":"Benign title","question":"Valid text here","region":"kanto"}"#;
    let mut raw_req = format!(
        "POST /api/v1/requests HTTP/1.1\r\nHost: localhost\r\nAuthorization: {auth_hdr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        dup_json.len()
    )
    .into_bytes();
    raw_req.extend_from_slice(dup_json);
    let (st_dup_json, body_dup_json) = send_raw_http(&srv.base_url, &raw_req);
    assert_eq!(st_dup_json, 422, "{body_dup_json}");

    // 3. Duplicate form field on POST /requests must still return 422
    let dup_form = "title=Benign&title=123456789012&question=Valid+question+text";
    let (st_dup_form, _) = send_raw_http(
        &srv.base_url,
        format!(
            "POST /requests HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{dup_form}",
            dup_form.len()
        )
        .as_bytes(),
    );
    assert_eq!(st_dup_form, 422);

    // 4. Headers (Referer, User-Agent, Cookie) checked for My Number
    assert_eq!(
        srv.get_with_headers(
            "/health",
            &[("Referer", "https://example.org/?q=%31%32%33%34%35%36%37%38%39%30%31%32")],
        )
        .status,
        422
    );
    assert_eq!(
        srv.get_with_headers("/health", &[("User-Agent", "mynumber-scanner/1.0")])
            .status,
        422
    );
    assert_eq!(
        srv.get_with_headers("/health", &[("Cookie", "tracker=1234-5678-9012")])
            .status,
        422
    );

    // 5. Log redaction & sanitization: PII path in 422 / 404 probes must not appear in logs
    let mn_probe = srv.get("/api/v1/vault/items/987654321098");
    assert_eq!(mn_probe.status, 422);
    let not_found_probe = srv.get("/secret-unmatched-probe-path-xyz");
    assert_eq!(not_found_probe.status, 404);
    let ansi_probe = send_raw_http(
        &srv.base_url,
        b"GET /guides/ansi%1B%5B31m%E2%80%AEtest HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );
    assert_eq!(ansi_probe.0, 404);

    let logs = srv.captured_logs_string();
    assert!(logs.contains("[REDACTED_MY_NUMBER_POLICY]"));
    assert!(logs.contains("/<not-found>"));
    assert!(!logs.contains("987654321098"));
    assert!(!logs.contains("secret-unmatched-probe-path-xyz"));
    assert!(!logs.contains('\x1b'));
    assert!(!logs.contains('\u{202E}'));
}

#[test]
fn commit4_medicine_combo_safety_preserves_plain_tylenol() {
    use japanhandbook::services::medicine_checker::check_medicine_query;

    for combo in ["Aleve-D", "Aleve-D Sinus & Cold", "Tylenol Cold & Sinus"] {
        let res = check_medicine_query(&json!({ "q": combo })).unwrap();
        let top = &res["entries"][0];
        assert_eq!(
            top["id"], "sudafed-pseudoephedrine",
            "expected sudafed-pseudoephedrine for {combo}, got {top}"
        );
        assert_eq!(top["verdict"], "advance_permit_required");
    }

    for cod_combo in ["Tylenol 3", "Tylenol #3"] {
        let res = check_medicine_query(&json!({ "q": cod_combo })).unwrap();
        let top = &res["entries"][0];
        assert_eq!(
            top["id"], "codeine",
            "expected codeine warning for {cod_combo}, got {top}"
        );
        assert_eq!(top["verdict"], "advance_permit_required");
    }

    let plain = check_medicine_query(&json!({ "q": "Tylenol" })).unwrap();
    assert_eq!(plain["entries"][0]["id"], "tylenol-acetaminophen");
    assert_eq!(plain["entries"][0]["verdict"], "otc_two_months");
}

#[test]
fn commit4_calculators_wareki_scam_checklist_tax_and_calendar() {
    let srv = TestServer::start();

    // 1. Loan amortization near-zero APR must not produce NaN / ¥0 monthly payment
    let loan = srv.json(
        "POST",
        "/api/v1/tools/loan-finder",
        &[],
        Some(&json!({
            "purpose": "car",
            "visa_status": "pr",
            "loan_amount_jpy": 1_200_000,
            "term_years": 1,
            "quoted_apr_pct": 1e-16
        })),
    );
    assert_eq!(loan.status, 200, "{}", loan.text());
    let loan_j = loan.json().unwrap();
    assert_eq!(
        loan_j["amortization_comparison"]["quoted_monthly_jpy"],
        100_000
    );
    let loan_max = srv.json(
        "POST",
        "/api/v1/tools/loan-finder",
        &[],
        Some(&json!({
            "purpose": "house_buy",
            "visa_status": "pr",
            "loan_amount_jpy": 10_000_000_000_u64,
            "term_years": 35,
            "quoted_apr_pct": 10.0
        })),
    );
    assert_eq!(loan_max.status, 200, "{}", loan_max.text());
    let loan_huge = srv.json(
        "POST",
        "/api/v1/tools/loan-finder",
        &[],
        Some(&json!({
            "purpose": "house_buy",
            "visa_status": "pr",
            "loan_amount_jpy": 99_000_000_000_u64,
            "term_years": 35,
            "quoted_apr_pct": 10.0
        })),
    );
    assert_eq!(loan_huge.status, 400, "{}", loan_huge.text());
    let loan_u64_max = srv.json(
        "POST",
        "/api/v1/tools/loan-finder",
        &[],
        Some(&json!({
            "purpose": "house_buy",
            "visa_status": "pr",
            "loan_amount_jpy": u64::MAX,
            "term_years": 35,
            "quoted_apr_pct": 10.0
        })),
    );
    assert_eq!(loan_u64_max.status, 400, "{}", loan_u64_max.text());

    // 2. PR points: explicit years_in_japan=0 blocks 1y/3y fast-track eligibility; management salary floor warns
    let pr0 = srv.json(
        "POST",
        "/api/v1/tools/pr-points",
        &[],
        Some(&json!({
            "track": "technical",
            "education": "doctorate",
            "work_years": 10,
            "annual_income_jpy": 10_000_000,
            "age": 29,
            "years_in_japan": 0,
            "hsp_points_held_years": 5,
            "current_visa_length_years": 5
        })),
    );
    assert_eq!(pr0.status, 200);
    assert_eq!(pr0.json().unwrap()["eligible_now"], false);

    let pr_tech_low = srv.json(
        "POST",
        "/api/v1/tools/pr-points",
        &[],
        Some(&json!({
            "track": "technical",
            "annual_income_jpy": 2_000_000
        })),
    );
    assert_eq!(pr_tech_low.status, 200);
    assert!(pr_tech_low.text().contains("minimum expected annual salary"));

    let pr_mgmt_low = srv.json(
        "POST",
        "/api/v1/tools/pr-points",
        &[],
        Some(&json!({
            "track": "management",
            "annual_income_jpy": 2_000_000
        })),
    );
    assert_eq!(pr_mgmt_low.status, 200);
    assert!(!pr_mgmt_low.text().contains("minimum expected annual salary"));

    // 3. Tax residency keeps worldwide assets >= overseas assets (ALR > ¥300M + > ¥20M income triggers even if worldwide entered lower)
    let tax = srv.json(
        "POST",
        "/api/v1/tools/tax-residency",
        &[],
        Some(&json!({
            "overseas_assets_jpy": 350_000_000,
            "total_worldwide_assets_jpy": 1_000_000,
            "annual_income_jpy": 25_000_000
        })),
    );
    assert_eq!(tax.status, 200);
    assert_eq!(
        tax.json().unwrap()["assets_and_liabilities_report"]["required"],
        true
    );

    // 4. Move-out cost extreme values must not wrap negative
    let moveout = srv.json(
        "POST",
        "/api/v1/tools/moveout-cost",
        &[],
        Some(&json!({ "deposit_paid_jpy": 9_000_000_000_000_000_000u64 })),
    );
    assert_eq!(moveout.status, 200);
    assert!(
        moveout.json().unwrap()["estimated_deposit_refund_jpy"]
            .as_i64()
            .unwrap()
            >= 0
    );

    // 5. Move-in cost rejects malformed strings like "12abc34" with 422
    let bad_movein = srv.json(
        "POST",
        "/api/v1/tools/movein-cost",
        &[],
        Some(&json!({ "monthly_rent_yen": "12abc34" })),
    );
    assert_eq!(bad_movein.status, 422);

    // 6. Scam check: invalid sales_channel rejected; "sketch" does not trigger "etc" phishing false positive
    let bad_chan = srv.json(
        "POST",
        "/api/v1/scam-check/analyze",
        &[],
        Some(&json!({ "category": "tax_payment_phishing", "sales_channel": "whatsapp" })),
    );
    assert_eq!(bad_chan.status, 400);

    let sketch = srv.json(
        "POST",
        "/api/v1/scam-check/analyze",
        &[],
        Some(&json!({
            "category": "tax_payment_phishing",
            "sales_channel": "direct",
            "notes": "I had a sketchy phone conversation about receipts etcetera"
        })),
    );
    assert_eq!(sketch.status, 200);
    assert!(!sketch
        .json()
        .unwrap()["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["code"] == "TAX_OR_DELIVERY_PHISHING"));

    let real_etc = srv.json(
        "POST",
        "/api/v1/scam-check/analyze",
        &[],
        Some(&json!({
            "category": "tax_payment_phishing",
            "sales_channel": "direct",
            "notes": "Received email claiming ETC card suspended"
        })),
    );
    assert_eq!(real_etc.status, 200);
    assert!(real_etc
        .json()
        .unwrap()["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["code"] == "TAX_OR_DELIVERY_PHISHING"));

    // 7. Checklist rejects fractional "1.5" years and tiny 2-char area "ku"
    let chk = srv.json(
        "POST",
        "/api/v1/checklist",
        &[],
        Some(&json!({ "years_in_japan": "1.5", "mun": "ku" })),
    );
    assert_eq!(chk.status, 200);
    let chk_j = chk.json().unwrap();
    assert!(chk_j["profile"]["years_in_japan"].is_null());
    assert!(chk_j["local_area_hub"].is_null());

    // 8. Form Helper reverse Wareki validates calendar dates and era boundaries
    assert_eq!(
        srv.get("/api/v1/tools/form-helper?mode=wareki_to_western&era=reiwa&era_year=1&month=4&day=30")
            .status,
        400
    );
    assert_eq!(
        srv.get("/api/v1/tools/form-helper?mode=wareki_to_western&era=reiwa&era_year=8&month=2&day=30")
            .status,
        400
    );
    let r1_may1 = srv.get("/api/v1/tools/form-helper?mode=wareki_to_western&era=reiwa&era_year=1&month=5&day=1");
    assert_eq!(r1_may1.status, 200);
    assert_eq!(
        r1_may1.json().unwrap()["conversion"]["western_display"],
        "2019-05-01"
    );

    // 9. Take-home clamps effective_deduction_pct <= 100.0 even when fixed social premiums exceed gross
    let low_th = srv.json(
        "POST",
        "/api/v1/tools/take-home",
        &[],
        Some(&json!({ "annual_gross_yen": 100_000, "employment_mode": "freelancer" })),
    );
    assert_eq!(low_th.status, 200);
    assert!(
        low_th.json().unwrap()["summary"]["effective_deduction_pct"]
            .as_f64()
            .unwrap()
            <= 100.0
    );

    // 10. Calendar multi-day ICS DTEND spans window & rejects malformed '+2026-...' date
    let multi_ics = srv.get("/calendar/event/feb-16-mar-15-kakutei-shinkoku.ics?year=2026");
    assert_eq!(multi_ics.status, 200, "{}", multi_ics.text());
    let ics_txt = multi_ics.text();
    assert!(ics_txt.contains("DTSTART;VALUE=DATE:20260216"));
    assert!(ics_txt.contains("DTEND;VALUE=DATE:20260316"));
    assert_eq!(
        srv.get("/calendar/event/within-14-days-move-in-ward.ics?date=%2B2026-03-20")
            .status,
        400
    );
}

#[test]
fn commit5_crypto_zeroize_kdf_bounds_content_symlink_and_http_client_hardening() {
    use japanhandbook::client::vault_crypto;
    use japanhandbook::content;
    use japanhandbook::crypto;
    use japanhandbook::http_client;

    // 1. Volatile zeroization + KDF bounds + iteration u32 overflow check
    let mut secret = [0xA5u8; 32];
    crypto::zeroize_bytes(&mut secret);
    assert!(secret.iter().all(|&b| b == 0));

    assert!(crypto::pbkdf2_sha256(b"pw", b"0123456789abcdef", 5_000_001, 32).is_err());
    assert!(crypto::scrypt_derive(b"pw", b"0123456789abcdef", 3, 8, 1, 32).is_err());
    assert!(crypto::scrypt_derive(b"pw", b"0123456789abcdef", 2_097_152, 8, 1, 32).is_err());

    let overflow_env = json!({
        "alg": "AES-256-GCM",
        "kdf": "PBKDF2-SHA256",
        "kdf_salt": "MDEyMzQ1Njc4OWFiY2RlZg==",
        "kdf_params": { "iterations": (u32::MAX as u64) + 100_000 },
        "iv": "MDEyMzQ1Njc4OWFi",
        "auth_tag": "MDEyMzQ1Njc4OWFiY2RlZg==",
        "ciphertext": "YWFhYQ=="
    });
    assert!(vault_crypto::decrypt_vault_json("pw", &overflow_env).is_err());

    // 2. Content reader rejects symlink escapes outside content_root
    #[cfg(unix)]
    {
        let root = std::env::temp_dir().join(format!("jp-croot-{}", crypto::uuid_v4()));
        let outside = std::env::temp_dir().join(format!("jp-cout-{}", crypto::uuid_v4()));
        std::fs::create_dir_all(root.join("guides")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.json"), r#"{"secret":true}"#).unwrap();

        std::os::unix::fs::symlink(
            outside.join("secret.json"),
            root.join("guides").join("leak.json"),
        )
        .unwrap();

        assert!(content::read_content_file_from(&root, "guides/leak.json").is_err());
        assert!(content::read_content_dir_json_from(&root, "guides").is_err());

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    // 3. Built-in http_client rejects CRLF injection, bad schemes, and authority userinfo
    assert!(http_client::http_request(
        "http://127.0.0.1:1",
        "GET",
        "/health HTTP/1.1\r\nX-Injected: yes",
        &[],
        None
    )
    .is_err());
    assert!(http_client::http_request(
        "http://127.0.0.1:1",
        "GET",
        "/health",
        &[("X-Test", "ok\r\nX-Evil: 1")],
        None
    )
    .is_err());
    assert!(http_client::http_request("file:///etc/passwd", "GET", "/", &[], None).is_err());
    assert!(http_client::http_request("http://user@127.0.0.1:1", "GET", "/", &[], None).is_err());

    // 4. k8s/deploy.yaml preserves NodePort 30880 while enforcing Pod Security restricted
    let deploy_yaml = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("k8s/deploy.yaml"),
    )
    .unwrap();
    assert!(deploy_yaml.contains("nodePort: 30880"));
    assert!(deploy_yaml.contains("runAsNonRoot: true"));
    assert!(deploy_yaml.contains("readOnlyRootFilesystem: true"));
    assert!(deploy_yaml.contains("automountServiceAccountToken: false"));
    assert!(deploy_yaml.contains("memory: \"256Mi\""));
}

#[test]
fn commit7_strict_guard_percent_encoded_and_spaced_katakana_dash() {
    let srv = TestServer::start();

    // Percent-encoded URL/query payload in strict search query must be decoded and rejected with 422
    let pct_q = srv.get(
        "/api/v1/search?q=https%3A%2F%2Fexample.com%2F%3F%256d%2579%256e%2575%256d%2562%2565%2572%3D1234%252D5678%252D9012",
    );
    assert_eq!(pct_q.status, 422, "{}", pct_q.text());

    // Spaced katakana prolonged sound mark U+30FC separator ("1234 ー 5678 ー 9012")
    let kana_dash = srv.get(
        "/api/v1/search?q=1234%20%E3%83%BC%205678%20%E3%83%BC%209012",
    );
    assert_eq!(kana_dash.status, 422, "{}", kana_dash.text());
}

#[test]
fn commit8_review_remediation_false_positives_docs_and_review_actions() {
    let srv = TestServer::start();

    // 1. Legitimate .go.jp Referer & Chrome UA version digits must not false-positive 422
    let ok_home = srv.get_with_headers(
        "/",
        &[
            ("Referer", "https://www.digital.go.jp/policies/mynumber"),
            ("User-Agent", "Mozilla/5.0 Chrome/131.0.6778.1000"),
        ],
    );
    assert_eq!(ok_home.status, 200);

    let ok_ipv4_ref = srv.get_with_headers(
        "/health",
        &[("Referer", "http://192.168.100.100/check")],
    );
    assert_eq!(ok_ipv4_ref.status, 200);

    // 2. Normal phone/duration/date-path/English prose must not false-positive 422
    let safe_notes = srv.json(
        "POST",
        "/api/v1/scam-check/analyze",
        &[],
        Some(&json!({
            "category": "tax_payment_phishing",
            "sales_channel": "direct",
            "notes": "0120-123-456 24時間受付 Tel 03-1234-5678 15 min https://example.com/2026/01/15/1234 my numbers and individual numbering"
        })),
    );
    assert_eq!(safe_notes.status, 200, "{}", safe_notes.text());

    // 3. Spaced halfwidth katakana middle dot U+FF65 and synthetic non-v4 UUID smuggle ARE rejected 422
    assert_eq!(
        srv.get("/api/v1/search?q=1234%20%EF%BD%A5%205678%20%EF%BD%A5%209012")
            .status,
        422
    );
    assert_eq!(
        srv.get("/api/v1/search?q=00000000-0000-0000-0000-123456789012")
            .status,
        422
    );

    // 4. /llms.txt & /openapi.json document changes_requested PATCH & expected_updated_at
    let llms = srv.get("/llms.txt").text();
    assert!(llms.contains("changes_requested"));
    assert!(llms.contains("expected_updated_at"));
    let oa = srv.get("/openapi.json").text();
    assert!(oa.contains("changes_requested"));
    assert!(oa.contains("expected_updated_at"));

    // 5. Maintainer /review UI exposes request_changes action button
    let (_author, author_tok) = srv.register_user("c8a@example.jp", "AuthorC8");
    let (_maint, mtok) = srv.create_maintainer("c8m@example.jp", "MaintC8");
    let prop_res = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &format!("Bearer {author_tok}"))],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "c8-review-actions-kanto",
            "title": "Add c8 action test",
            "rationale": "Testing request_changes button in SSR.",
            "guide": {
                "title": "C8 Review Action Test",
                "summary": "Summary",
                "category": "immigration",
                "region": "kanto",
                "topics": ["test"],
                "sections": {
                    "national_framework": "Framework",
                    "local_lookup_playbook": "Playbook",
                    "worked_examples": [],
                    "common_traps": ["Trap: avoid"]
                },
                "citations": [{"url": "https://www.moj.go.jp/", "title": "MOJ", "language": "ja"}],
                "last_verified_at": "2026-12-11"
            }
        })),
    );
    assert_eq!(prop_res.status, 201, "{}", prop_res.text());
    let rev = srv.get_with_headers("/review", &[("Cookie", &format!("jp_session={mtok}"))]);
    assert_eq!(rev.status, 200);
    assert!(rev.text().contains(r#"value="request_changes""#));
}

#[test]
fn s06_combined_header_deadline_and_busy_keep_alive_shedding() {
    // Part A: Combined request-line + header duration exceeding 5s returns 408
    let srv_timeout = TestServer::start();
    let addr = srv_timeout.base_url.strip_prefix("http://").unwrap();
    let mut slow = TcpStream::connect(addr).expect("connect slowloris");
    slow.set_read_timeout(Some(Duration::from_secs(7))).unwrap();
    slow.write_all(b"GET /health HTTP/1.1\r\n").unwrap();
    slow.flush().unwrap();
    std::thread::sleep(Duration::from_millis(2800));
    slow.write_all(b"Host: localhost\r\n").unwrap();
    slow.flush().unwrap();
    std::thread::sleep(Duration::from_millis(2800));
    let _ = slow.write_all(b"\r\n");
    let _ = slow.flush();
    let mut timeout_resp = String::new();
    let _ = slow.read_to_string(&mut timeout_resp);
    assert!(
        timeout_resp.starts_with("HTTP/1.1 408 "),
        "Expected 408 after >5s combined line+headers, got: {timeout_resp}"
    );
    drop(slow);

    // Part B: Busy worker pressure sheds keep-alive with Connection: close
    let srv_busy = TestServer::start_with(|cfg| {
        cfg.worker_threads = 2;
    });
    let busy_addr = srv_busy.base_url.strip_prefix("http://").unwrap();
    let mut holder = TcpStream::connect(busy_addr).expect("connect busy holder");
    holder.write_all(b"GET /health HTTP/1.1\r\n").unwrap();
    holder.flush().unwrap();
    std::thread::sleep(Duration::from_millis(100));

    let mut req2 = TcpStream::connect(busy_addr).expect("connect req2");
    req2.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    req2.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n")
        .unwrap();
    req2.flush().unwrap();
    let mut resp2 = String::new();
    req2.read_to_string(&mut resp2).unwrap();
    drop(holder);
    let head2 = resp2.split("\r\n\r\n").next().unwrap_or("").to_ascii_lowercase();
    assert!(head2.starts_with("http/1.1 200 ok"), "expected 200 OK, got: {head2}");
    assert!(
        head2.contains("connection: close"),
        "expected keep-alive shedding under busy workers, got: {head2}"
    );
}

#[test]
fn o06_options_returns_204_without_consuming_404_budget_and_405_sets_allow() {
    let srv = TestServer::start_with(|cfg| {
        cfg.rate_limit_max = 100;
        cfg.not_found_rate_limit_max = 5;
    });

    for path in ["/", "/api/v1/guides"] {
        for _ in 0..10 {
            let (st, raw) = send_raw_http(
                &srv.base_url,
                format!("OPTIONS {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            );
            assert_eq!(st, 204, "expected 204 on OPTIONS {path}, got: {raw}");
            let lower = raw.to_ascii_lowercase();
            assert!(lower.contains("allow:"), "missing Allow header on OPTIONS {path}: {raw}");
            assert!(
                lower.contains("cache-control: private, no-store"),
                "missing no-store on OPTIONS {path}: {raw}"
            );
        }
    }

    // 20 OPTIONS calls did not touch the 5-request 404 limiter
    let not_found = srv.get("/definitely-missing-after-options");
    assert_eq!(not_found.status, 404);

    // Unsupported method on matched route -> 405 Method Not Allowed with Allow header
    let (st_del, raw_del) = send_raw_http(
        &srv.base_url,
        b"DELETE /api/v1/guides HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(st_del, 405);
    assert!(raw_del.to_ascii_lowercase().contains("allow:"));

    // GET-only route /set-city advertises GET, OPTIONS without HEAD
    let (st_opt_city, raw_opt_city) = send_raw_http(
        &srv.base_url,
        b"OPTIONS /set-city?city=setagaya-ku HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(st_opt_city, 204);
    let allow_line = raw_opt_city
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("allow:"))
        .unwrap_or("");
    assert!(allow_line.contains("GET") && allow_line.contains("OPTIONS"));
    assert!(!allow_line.contains("HEAD"), "GET-only route must not advertise HEAD: {allow_line}");

    // OPTIONS with non-zero Content-Length must reject 400 and close connection (no keep-alive desync)
    let (st_opt_body, raw_opt_body) = send_raw_http(
        &srv.base_url,
        b"OPTIONS / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 43\r\n\r\nGET /health HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );
    assert_eq!(st_opt_body, 400, "OPTIONS with body must reject 400: {raw_opt_body}");
    assert!(
        !raw_opt_body[raw_opt_body.find('\n').unwrap_or(0)..].contains("HTTP/1.1 200"),
        "OPTIONS body must not desync keep-alive into a second HTTP response: {raw_opt_body}"
    );
}

#[test]
fn s07_early_rejections_400_415_429_never_log_raw_my_number_path() {
    let srv = TestServer::start_with(|cfg| {
        cfg.rate_limit_max = 2;
        cfg.not_found_rate_limit_max = 2;
    });

    // 1. Early 400 (GET with Content-Length > 0, before body/guard runs)
    let (st_400, _) = send_raw_http(
        &srv.base_url,
        b"GET /guides/987654321098 HTTP/1.1\r\nHost: localhost\r\nContent-Length: 1\r\nConnection: close\r\n\r\na",
    );
    assert_eq!(st_400, 400);

    // 2. Early 415 (POST with disallowed Content-Type on matched route; consumes 1st Public token)
    let (st_415, _) = send_raw_http(
        &srv.base_url,
        b"POST /requests/987654321098/vote HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi",
    );
    assert_eq!(st_415, 415);

    // 3. Exhaust 2nd Public token and trigger early 429 on matched API route carrying 12 digits
    let warm = srv.get("/api/v1/meta/taxonomy");
    assert_eq!(warm.status, 200);
    let r429 = srv.get("/api/v1/guides/987654321098");
    assert_eq!(r429.status, 429);

    let logs = srv.captured_logs_string();
    assert!(logs.contains("[REDACTED_MY_NUMBER_POLICY]"));
    assert!(
        !logs.contains("987654321098"),
        "Raw 12-digit path segment leaked into request logs after early rejections: {logs}"
    );
}

