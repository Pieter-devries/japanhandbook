mod common;

use common::TestServer;
use japanhandbook::http_client::http_request;
use serde_json::json;

#[test]
fn security_hardening_content_type_size_caps_prototype_keys_and_trust_proxy() {
    let srv = TestServer::start_with(|cfg| {
        cfg.rate_limit_max = 4;
        cfg.trust_proxy = false;
    });

    // 1. Missing or non-JSON Content-Type -> 415 BEFORE body read
    let no_ct = http_request(
        &srv.base_url,
        "POST",
        "/api/v1/auth/register",
        &[],
        Some(b"{\"email\":\"a@b.jp\",\"password\":\"Password123!\"}"),
    )
    .unwrap();
    assert_eq!(no_ct.status, 415);

    let wrong_ct = http_request(
        &srv.base_url,
        "POST",
        "/api/v1/auth/register",
        &[("Content-Type", "text/plain")],
        Some(b"hello"),
    )
    .unwrap();
    assert_eq!(wrong_ct.status, 415);

    // 2. Malformed percent-encoding -> 400 BAD_REQUEST
    let bad_url = srv.get("/api/v1/guides/%ZZinvalid");
    assert_eq!(bad_url.status, 400);

    // 3. Forbidden JSON prototype-pollution keys -> 400 BAD_REQUEST
    let proto = srv.json(
        "POST",
        "/api/v1/auth/register",
        &[],
        Some(&json!({
            "email": "proto@example.jp",
            "password": "Password123!",
            "__proto__": { "role": "maintainer" }
        })),
    );
    assert_eq!(proto.status, 400);

    // 4. Payload exceeding max_json_body_bytes (64 KB) -> 413 PAYLOAD_TOO_LARGE
    let huge = "a".repeat(70_000);
    let too_big = srv.json(
        "POST",
        "/api/v1/auth/register",
        &[],
        Some(&json!({ "email": "big@example.jp", "password": huge })),
    );
    assert_eq!(too_big.status, 413);

    // 5. TRUST_PROXY=false ignores spoofed X-Forwarded-For headers when rate limiting
    for i in 1..=4 {
        let spoof_ip = format!("203.0.113.{i}");
        let r = srv.get_with_headers("/api/v1/guides", &[("X-Forwarded-For", &spoof_ip)]);
        assert_eq!(r.status, 200);
    }
    let blocked = srv.get_with_headers("/api/v1/guides", &[("X-Forwarded-For", "203.0.113.99")]);
    assert_eq!(blocked.status, 429);
}

#[test]
fn security_hardening_vault_envelope_validation_edges() {
    let srv = TestServer::start();
    let (_, tok) = srv.register_user("env-sec@example.jp", "Env Sec");
    let auth_hdr = format!("Bearer {tok}");

    let bad_envelopes = vec![
        // Weak PBKDF2 iterations (< 100,000)
        json!({
            "alg": "AES-256-GCM",
            "kdf": "PBKDF2-SHA256",
            "kdf_salt": "AAAAAAAAAAAAAAAAAAAAAA==",
            "kdf_params": { "iterations": 5000 },
            "iv": "AAAAAAAAAAAAAAAA",
            "auth_tag": "AAAAAAAAAAAAAAAAAAAAAA==",
            "ciphertext": "AAAA"
        }),
        // Wrong IV length (16 bytes instead of 12)
        json!({
            "alg": "AES-256-GCM",
            "kdf": "PBKDF2-SHA256",
            "kdf_salt": "AAAAAAAAAAAAAAAAAAAAAA==",
            "kdf_params": { "iterations": 210000 },
            "iv": "AAAAAAAAAAAAAAAAAAAAAA==",
            "auth_tag": "AAAAAAAAAAAAAAAAAAAAAA==",
            "ciphertext": "AAAA"
        }),
        // Wrong auth_tag length (12 bytes instead of 16)
        json!({
            "alg": "AES-256-GCM",
            "kdf": "PBKDF2-SHA256",
            "kdf_salt": "AAAAAAAAAAAAAAAAAAAAAA==",
            "kdf_params": { "iterations": 210000 },
            "iv": "AAAAAAAAAAAAAAAA",
            "auth_tag": "AAAAAAAAAAAAAAAA",
            "ciphertext": "AAAA"
        }),
        // Non-power-of-two scrypt N
        json!({
            "alg": "AES-256-GCM",
            "kdf": "scrypt",
            "kdf_salt": "AAAAAAAAAAAAAAAAAAAAAA==",
            "kdf_params": { "N": 20000, "r": 8, "p": 1 },
            "iv": "AAAAAAAAAAAAAAAA",
            "auth_tag": "AAAAAAAAAAAAAAAAAAAAAA==",
            "ciphertext": "AAAA"
        }),
        // Invalid AAD characters
        json!({
            "alg": "AES-256-GCM",
            "kdf": "PBKDF2-SHA256",
            "kdf_salt": "AAAAAAAAAAAAAAAAAAAAAA==",
            "kdf_params": { "iterations": 210000 },
            "iv": "AAAAAAAAAAAAAAAA",
            "auth_tag": "AAAAAAAAAAAAAAAAAAAAAA==",
            "aad": "bad space aad!",
            "ciphertext": "AAAA"
        }),
    ];

    for env in bad_envelopes {
        let res = srv.json(
            "POST",
            "/api/v1/vault/items",
            &[("Authorization", &auth_hdr)],
            Some(&json!({ "item_kind": "profile_note", "crypto_envelope": env })),
        );
        assert_eq!(res.status, 422, "Expected 422 for bad envelope: {env}");
        assert_eq!(res.json().unwrap()["error"]["code"], "INVALID_CRYPTO_ENVELOPE");
    }
}

#[test]
fn tier2_security_headers_host_cookie_clear_site_data_and_security_txt() {
    let srv = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
    });

    // 1. HTML documents emit Permissions-Policy, COOP: same-origin, CORP: same-origin, and base-uri 'none'
    let home = srv.get("/");
    assert_eq!(home.status, 200);
    assert_eq!(
        home.header("permissions-policy"),
        Some("camera=(), geolocation=(), microphone=(), payment=(), usb=()")
    );
    assert_eq!(home.header("cross-origin-opener-policy"), Some("same-origin"));
    assert_eq!(
        home.header("cross-origin-resource-policy"),
        Some("same-origin")
    );
    let csp = home.header("content-security-policy").unwrap_or("");
    assert!(csp.contains("script-src 'none'"));
    assert!(csp.contains("base-uri 'none'"));
    assert!(!csp.contains("base-uri 'self'"));

    // 304 on HTML preserves COOP & CORP
    let home_etag = home.header("etag").expect("home etag").to_string();
    let home_304 = srv.get_with_headers("/", &[("If-None-Match", &home_etag)]);
    assert_eq!(home_304.status, 304);
    assert_eq!(
        home_304.header("cross-origin-opener-policy"),
        Some("same-origin")
    );
    assert_eq!(
        home_304.header("cross-origin-resource-policy"),
        Some("same-origin")
    );

    // HTML error pages also emit COOP + CORP + Permissions-Policy + base-uri 'none'
    let err_html = srv.get_with_headers("/missing-tier2-route", &[("Accept", "text/html")]);
    assert_eq!(err_html.status, 404);
    assert_eq!(
        err_html.header("cross-origin-opener-policy"),
        Some("same-origin")
    );
    assert_eq!(
        err_html.header("cross-origin-resource-policy"),
        Some("same-origin")
    );
    assert!(err_html
        .header("content-security-policy")
        .unwrap_or("")
        .contains("base-uri 'none'"));

    // 2. Public shared assets & discovery endpoints emit CORP: cross-origin (200 and 304)
    for asset in [
        "/tokens.css",
        "/handbook.css",
        "/favicon.svg",
        "/favicon.ico",
        "/og-card.png",
        "/speculation-rules.json",
        "/robots.txt",
        "/sitemap.xml",
        "/llms.txt",
        "/llms-full.txt",
        "/openapi.json",
        "/.well-known/security.txt",
    ] {
        let r = srv.get(asset);
        assert_eq!(r.status, 200, "expected 200 for {asset}");
        assert_eq!(
            r.header("cross-origin-resource-policy"),
            Some("cross-origin"),
            "expected CORP: cross-origin on {asset}"
        );
        assert_eq!(
            r.header("permissions-policy"),
            Some("camera=(), geolocation=(), microphone=(), payment=(), usb=()"),
            "expected Permissions-Policy on {asset}"
        );
        if let Some(etag) = r.header("etag") {
            let r304 = srv.get_with_headers(asset, &[("If-None-Match", etag)]);
            assert_eq!(r304.status, 304, "expected 304 for {asset}");
            assert_eq!(
                r304.header("cross-origin-resource-policy"),
                Some("cross-origin"),
                "expected 304 CORP: cross-origin on {asset}"
            );
        }
    }

    // Private API defaults to CORP: same-origin
    let health = srv.get("/health");
    assert_eq!(health.status, 200);
    assert_eq!(
        health.header("cross-origin-resource-policy"),
        Some("same-origin")
    );

    // 3. RFC 9116 /.well-known/security.txt
    let sec_txt = srv.get("/.well-known/security.txt");
    assert_eq!(sec_txt.status, 200);
    assert_eq!(
        sec_txt.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert!(sec_txt
        .header("cache-control")
        .unwrap_or("")
        .contains("max-age=86400"));
    let sec_body = sec_txt.text();
    assert!(sec_body.contains("Contact: https://github.com/Pieter-devries/japanhandbook/security/advisories/new"));
    assert!(sec_body.contains("Expires: 2027-12-15T23:59:59Z"));
    assert!(sec_body.contains("Preferred-Languages: en, ja"));
    assert!(sec_body.contains("Canonical: https://japanhandbook.jp/.well-known/security.txt"));
    assert!(sec_body.contains("Policy: https://github.com/Pieter-devries/japanhandbook/blob/main/SECURITY.md"));

    // HEAD /.well-known/security.txt matches GET ETag
    let sec_head = http_request(&srv.base_url, "HEAD", "/.well-known/security.txt", &[], None)
        .expect("HEAD security.txt");
    assert_eq!(sec_head.status, 200);
    assert!(sec_head.body.is_empty());
    assert_eq!(sec_head.header("etag"), sec_txt.header("etag"));
    assert_eq!(
        sec_head.header("cross-origin-resource-policy"),
        Some("cross-origin")
    );

    // /speculation-rules.json also excludes /.well-known/*
    let spec_txt = srv.get("/speculation-rules.json").text();
    assert!(spec_txt.contains("/.well-known/*"));

    // Raw-socket verification: exactly ONE Cross-Origin-Resource-Policy header on wire (zero duplicates)
    let raw_head_for = |raw_req: &str| -> String {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        let mut s = TcpStream::connect(srv.server.addr).expect("raw tcp connect");
        s.write_all(raw_req.as_bytes()).expect("raw tcp write");
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).expect("raw tcp read");
        let text = String::from_utf8_lossy(&buf);
        text.split("\r\n\r\n").next().unwrap_or("").to_string()
    };
    for (path, expected_corp) in [
        ("/", "cross-origin-resource-policy: same-origin"),
        ("/og-card.png", "cross-origin-resource-policy: cross-origin"),
        ("/.well-known/security.txt", "cross-origin-resource-policy: cross-origin"),
    ] {
        let head = raw_head_for(&format!(
            "HEAD {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        ));
        let corp_lines: Vec<String> = head
            .lines()
            .map(|l| l.to_ascii_lowercase())
            .filter(|l| l.starts_with("cross-origin-resource-policy:"))
            .collect();
        assert_eq!(
            corp_lines,
            vec![expected_corp.to_string()],
            "expected exactly one CORP header on {path}, got {corp_lines:?}"
        );
    }

    // 4. __Host-jp_session over HTTPS, legacy jp_session fallback, exact-case My Number exemption,
    //    dual server-side revocation, and Clear-Site-Data on both POST /logout and POST /api/v1/auth/logout
    let reg_https = http_request(
        &srv.base_url,
        "POST",
        "/register",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("X-Forwarded-Proto", "https"),
        ],
        Some(b"email=hostcookie%40example.jp&display_name=Host+User&password=CorrectHorseBatteryStaple%212026"),
    )
    .expect("https register");
    assert_eq!(reg_https.status, 303);
    let set_cookie = reg_https.header("set-cookie").expect("Set-Cookie header");
    assert!(
        set_cookie.starts_with("__Host-jp_session="),
        "expected __Host-jp_session over HTTPS, got: {set_cookie}"
    );
    assert!(set_cookie.contains("; HttpOnly"));
    assert!(set_cookie.contains("; SameSite=Lax"));
    assert!(set_cookie.contains("; Path=/"));
    assert!(set_cookie.contains("; Secure"));
    assert!(!set_cookie.to_ascii_lowercase().contains("domain="));

    let raw_token = set_cookie
        .strip_prefix("__Host-jp_session=")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // __Host-jp_session authenticates /account
    let acct_host = srv.get_with_headers(
        "/account",
        &[("Cookie", &format!("__Host-jp_session={raw_token}"))],
    );
    assert_eq!(acct_host.status, 200);
    assert!(acct_host.text().contains("Host User"));

    // Legacy jp_session cookie still authenticates seamlessly during transition
    let acct_legacy = srv.get_with_headers(
        "/account",
        &[("Cookie", &format!("jp_session={raw_token}"))],
    );
    assert_eq!(acct_legacy.status, 200);
    assert!(acct_legacy.text().contains("Host User"));

    // My Number guard exempts exact-case __Host-jp_session, but rejects wrong-case & other cookies with 12 digits
    let twelve_digit_host_cookie = srv.get_with_headers(
        "/",
        &[("Cookie", "__Host-jp_session=abc123456789012xyz")],
    );
    assert_eq!(twelve_digit_host_cookie.status, 200);

    let wrong_case_host_cookie = srv.get_with_headers(
        "/",
        &[("Cookie", "__HOST-JP_SESSION=abc123456789012xyz")],
    );
    assert_eq!(wrong_case_host_cookie.status, 422);

    let twelve_digit_other = srv.get_with_headers(
        "/",
        &[("Cookie", "other_cookie=123456789012")],
    );
    assert_eq!(twelve_digit_other.status, 422);

    // Extract CSRF token and verify 403 CSRF-rejected logout does NOT emit Clear-Site-Data
    let acct_html = acct_host.text();
    let csrf_marker = r#"name="csrf_token" value=""#;
    let csrf_start = acct_html.find(csrf_marker).expect("csrf_token in /account") + csrf_marker.len();
    let csrf_end = acct_html[csrf_start..].find('"').unwrap() + csrf_start;
    let csrf = &acct_html[csrf_start..csrf_end];

    let bad_csrf_logout = http_request(
        &srv.base_url,
        "POST",
        "/logout",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("X-Forwarded-Proto", "https"),
            ("Cookie", &format!("__Host-jp_session={raw_token}")),
        ],
        Some(b"csrf_token=wrong"),
    )
    .expect("bad csrf logout");
    assert_eq!(bad_csrf_logout.status, 403);
    assert!(bad_csrf_logout.header("clear-site-data").is_none());

    // Mint a second session token to verify dual server-side revocation when both cookies are present on logout
    let (_, legacy_tok) = srv.register_user("legacy-co@example.jp", "Legacy Co");
    let logout_body = format!("csrf_token={csrf}");
    let raw_logout_head = raw_head_for(&format!(
        "POST /logout HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nX-Forwarded-Proto: https\r\nCookie: __Host-jp_session={raw_token}; jp_session={legacy_tok}\r\nContent-Length: {}\r\n\r\n{logout_body}",
        logout_body.len()
    ));
    assert!(raw_logout_head.starts_with("HTTP/1.1 303 "));
    assert!(raw_logout_head.contains("Clear-Site-Data: \"cookies\", \"storage\", \"cache\""));
    assert!(
        raw_logout_head.contains("Set-Cookie: jp_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0; Secure"),
        "expected legacy jp_session expiry Set-Cookie on HTTPS logout: {raw_logout_head}"
    );
    assert!(
        raw_logout_head.contains("Set-Cookie: __Host-jp_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0; Secure"),
        "expected __Host-jp_session expiry Set-Cookie on HTTPS logout: {raw_logout_head}"
    );

    // Confirm BOTH session tokens were revoked server-side
    assert_eq!(
        srv.get_with_headers("/api/v1/auth/me", &[("Authorization", &format!("Bearer {raw_token}"))]).status,
        401
    );
    assert_eq!(
        srv.get_with_headers("/api/v1/auth/me", &[("Authorization", &format!("Bearer {legacy_tok}"))]).status,
        401
    );

    // Unauthenticated API logout (401) must NOT emit Clear-Site-Data
    let unauth_api_logout = srv.json("POST", "/api/v1/auth/logout", &[], None);
    assert_eq!(unauth_api_logout.status, 401);
    assert!(unauth_api_logout.header("clear-site-data").is_none());

    // Authenticated API logout emits Clear-Site-Data
    let (_, api_tok) = srv.register_user("apilogout@example.jp", "API Logout");
    let api_logout = srv.json(
        "POST",
        "/api/v1/auth/logout",
        &[("Authorization", &format!("Bearer {api_tok}"))],
        None,
    );
    assert_eq!(api_logout.status, 204);
    assert_eq!(
        api_logout.header("clear-site-data"),
        Some("\"cookies\", \"storage\", \"cache\"")
    );
}

#[test]
fn s04_vault_documents_rejects_dense_json_element_flood() {
    let srv = TestServer::start();
    let (_, tok) = srv.register_user("dense-json@example.jp", "Dense Json");
    let auth_hdr = format!("Bearer {tok}");

    let mut dense = String::from("[");
    for i in 0..66_000 {
        if i > 0 {
            dense.push(',');
        }
        dense.push('1');
    }
    dense.push(']');

    let resp = http_request(
        &srv.base_url,
        "POST",
        "/api/v1/vault/documents",
        &[
            ("Authorization", &auth_hdr),
            ("Content-Type", "application/json"),
        ],
        Some(dense.as_bytes()),
    )
    .expect("dense json request");
    assert_eq!(resp.status, 400, "expected 400 for >65536 JSON elements, got {}", resp.status);
}

#[test]
fn s08_canonical_origin_ignores_spoofed_host_and_untrusted_proto() {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    let srv = TestServer::start();

    let send_spoofed_host = |path: &str| -> String {
        let mut stream = TcpStream::connect(srv.server.addr).expect("connect raw tcp");
        let raw = format!(
            "GET {path} HTTP/1.1\r\nHost: evil.example\r\nX-Forwarded-Proto: http\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(raw.as_bytes()).expect("write request");
        stream.flush().expect("flush");
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).expect("read response");
        String::from_utf8_lossy(&buf).into_owned()
    };

    let robots_raw = send_spoofed_host("/robots.txt");
    let (robots_head, robots_body) = robots_raw.split_once("\r\n\r\n").expect("http split");
    assert!(robots_head.starts_with("HTTP/1.1 200 OK"), "{robots_head}");
    assert!(!robots_head.to_ascii_lowercase().contains("vary: host"));
    assert!(robots_body.contains("https://japanhandbook.jp/sitemap.xml"));
    assert!(!robots_body.contains("evil.example"));

    let sitemap_raw = send_spoofed_host("/sitemap.xml");
    let (sitemap_head, sitemap_body) = sitemap_raw.split_once("\r\n\r\n").expect("http split");
    assert!(sitemap_head.starts_with("HTTP/1.1 200 OK"), "{sitemap_head}");
    assert!(!sitemap_head.to_ascii_lowercase().contains("vary: host"));
    assert!(sitemap_body.contains("https://japanhandbook.jp/guides"));
    assert!(!sitemap_body.contains("evil.example"));

    let set_city = srv.get_with_headers("/set-city?city=setagaya-ku", &[("X-Forwarded-Proto", "https")]);
    assert_eq!(set_city.status, 302);
    assert!(!set_city.header("set-cookie").unwrap().contains("; Secure"));
    assert!(set_city.header("strict-transport-security").is_none());
}

#[test]
fn s09_explicit_cache_control_headers_across_routes() {
    let srv = TestServer::start();
    let (_, tok) = srv.register_user("cache-matrix@example.jp", "Cache Matrix");
    let (_, pat) = srv.create_api_key(&tok, "cache-key", None);

    // Errors -> private, no-store
    assert_eq!(
        srv.get("/nonexistent-s09-route").header("cache-control"),
        Some("private, no-store")
    );
    assert_eq!(
        srv.get("/api/v1/vault/items").header("cache-control"),
        Some("private, no-store")
    );

    // Parameterized calculator GETs, /set-lang, /set-city -> private, no-store
    assert_eq!(
        srv.get("/tools/take-home?annual_gross_yen=5000000")
            .header("cache-control"),
        Some("private, no-store")
    );
    assert_eq!(
        srv.get("/set-lang?lang=ja").header("cache-control"),
        Some("private, no-store")
    );
    assert_eq!(
        srv.get("/set-city?city=setagaya-ku").header("cache-control"),
        Some("private, no-store")
    );

    // API key requests on personal/read endpoints -> private, no-store
    assert_eq!(
        srv.get_with_headers("/api/v1/requests", &[("X-API-Key", &pat)])
            .header("cache-control"),
        Some("private, no-store")
    );
    assert_eq!(
        srv.get_with_headers("/api/v1/proposals?mine=true", &[("X-API-Key", &pat)])
            .header("cache-control"),
        Some("private, no-store")
    );

    // Negotiated Markdown on guide route -> private, no-cache
    assert_eq!(
        srv.get_with_headers(
            "/guides/rental-contracts-tenant-rights-disputes-kanto",
            &[("Accept", "text/markdown")]
        )
        .header("cache-control"),
        Some("private, no-cache")
    );

    // Cookie/header-personalized SSR -> private, max-age=60
    assert_eq!(
        srv.get_with_headers("/", &[("Cookie", "jp_lang=ja")])
            .header("cache-control"),
        Some("private, max-age=60")
    );

    // Dynamic /health, unauthenticated dynamic endpoints & mutating POSTs -> private, no-store
    assert_eq!(
        srv.get("/health").header("cache-control"),
        Some("private, no-store")
    );
    assert_eq!(
        srv.get("/requests").header("cache-control"),
        Some("private, no-store")
    );
    assert_eq!(
        srv.get("/checklist").header("cache-control"),
        Some("private, no-store")
    );
    assert_eq!(
        srv.json(
            "POST",
            "/api/v1/scam-check/analyze",
            &[],
            Some(&json!({ "category": "exterior_gaiko", "sales_channel": "direct", "notes": "hello" }))
        )
        .header("cache-control"),
        Some("private, no-store")
    );

    // Canonical bare SSR and bare calculator GET -> public, max-age=60, stale-while-revalidate=300
    let home = srv.get("/");
    assert_eq!(
        home.header("cache-control"),
        Some("public, max-age=60, stale-while-revalidate=300")
    );
    let home_etag = home.header("etag").unwrap().to_string();
    let html_over_md_304 = srv.get_with_headers(
        "/",
        &[
            ("Accept", "text/html, text/markdown;q=0.5"),
            ("If-None-Match", &home_etag),
        ],
    );
    assert_eq!(html_over_md_304.status, 304);
    assert_ne!(
        html_over_md_304.header("cache-control"),
        Some("private, no-cache")
    );
    assert_eq!(
        srv.get("/tools/take-home").header("cache-control"),
        Some("public, max-age=60, stale-while-revalidate=300")
    );
}

#[test]
fn s04_raw_guard_seed_stops_at_max_json_elements() {
    let mut dense = String::from("[");
    for i in 0..65_600 {
        if i > 0 {
            dense.push(',');
        }
        dense.push('1');
    }
    dense.push(']');
    let err = japanhandbook::my_number_guard::assert_raw_json_no_my_number(
        "/api/v1/vault/documents",
        dense.as_bytes(),
    )
    .expect_err("RawGuardSeed must reject > MAX_RAW_JSON_ELEMENTS");
    assert_eq!(err.status, 400);
}



