mod common;

use common::TestServer;
use japanhandbook::client::vault_crypto::{
    decrypt_vault_document, decrypt_vault_json, derive_vault_key, encrypt_vault_document,
    encrypt_vault_json,
};
use japanhandbook::crypto::sha256_hex;
use rusqlite::Connection;
use serde_json::json;

#[test]
fn ac5_personal_api_keys_full_agent_coverage_scopes_and_revocation() {
    let srv = TestServer::start();
    let (user, session_tok) = srv.register_user("agent-owner@example.jp", "Agent Owner");
    let session_hdr = format!("Bearer {session_tok}");

    let (default_key_meta, default_secret_key) =
        srv.create_api_key(&session_tok, "default-scoped-agent", None);
    let default_scopes = default_key_meta["scopes"].as_array().unwrap();
    assert_eq!(
        default_scopes
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>(),
        vec!["public:read", "proposals:write"]
    );
    let denied_vault = srv.get_with_headers(
        "/api/v1/vault/items",
        &[("Authorization", &format!("Bearer {default_secret_key}"))],
    );
    assert_eq!(denied_vault.status, 403);

    let (key_meta, secret_key) = srv.create_api_key(
        &session_tok,
        "my-personal-ai-agent",
        Some(&["public:read", "proposals:write", "vault:read", "vault:write"]),
    );
    let key_id = key_meta["id"].as_str().unwrap().to_string();
    assert!(secret_key.starts_with("jh_pat_"));
    assert_eq!(key_meta["key_prefix"], &secret_key[..14]);

    // Verify SHA-256 hash stored at rest, never plaintext secret
    let expected_hash = sha256_hex(secret_key.as_bytes());
    let conn = Connection::open(srv.data_dir.join("japanhandbook.db")).unwrap();
    let stored_hash: String = conn
        .query_row("SELECT key_hash FROM api_keys WHERE id = ?1", [&key_id], |r| r.get(0))
        .unwrap();
    assert_eq!(stored_hash, expected_hash);

    // List API keys never leaks secret_key or key_hash
    let list_keys = srv.get_with_headers("/api/v1/api-keys", &[("Authorization", &session_hdr)]);
    assert_eq!(list_keys.status, 200);
    assert!(!list_keys.text().contains(&secret_key));
    assert!(!list_keys.text().contains(&expected_hash));

    // Agent accesses personal & public routes via Bearer and X-API-Key
    let bearer_pat = format!("Bearer {secret_key}");
    let me_bearer = srv.get_with_headers("/api/v1/auth/me", &[("Authorization", &bearer_pat)]);
    assert_eq!(me_bearer.status, 200);
    assert_eq!(me_bearer.json().unwrap()["auth_method"], "api_key");
    assert_eq!(me_bearer.json().unwrap()["user"]["id"], user["id"]);

    let me_xkey = srv.get_with_headers("/api/v1/auth/me", &[("X-API-Key", &secret_key)]);
    assert_eq!(me_xkey.status, 200);

    let guides = srv.get_with_headers("/api/v1/guides", &[("X-API-Key", &secret_key)]);
    assert_eq!(guides.status, 200);
    assert_eq!(
        guides.json().unwrap()["total"],
        japanhandbook::seeds::all_kanto_guides().len()
    );

    // Vault item + doc roundtrip via Personal API Key
    let pass = "agent-passphrase";
    let key = derive_vault_key(pass, None, Some(100_000)).unwrap();
    let item_env = encrypt_vault_json(&key, &json!({ "ward": "Meguro-ku", "child_age": 2 }), Some("jh-vault-v1"), 1).unwrap();
    let post_item = srv.json(
        "POST",
        "/api/v1/vault/items",
        &[("Authorization", &bearer_pat)],
        Some(&json!({ "item_kind": "profile_note", "crypto_envelope": item_env })),
    );
    assert_eq!(post_item.status, 201);
    let item_id = post_item.json().unwrap()["item"]["id"].as_str().unwrap().to_string();

    let got_item = srv.get_with_headers(&format!("/api/v1/vault/items/{item_id}"), &[("X-API-Key", &secret_key)]);
    assert_eq!(got_item.status, 200);
    assert_eq!(decrypt_vault_json(pass, &got_item.json().unwrap()["item"]).unwrap()["ward"], "Meguro-ku");

    let mut doc_body = encrypt_vault_document(&key, "lease.pdf", "application/pdf", "Lease", b"LEASE-BYTES").unwrap();
    doc_body.as_object_mut().unwrap().insert("doc_kind".to_string(), json!("contract"));
    let post_doc = srv.json("POST", "/api/v1/vault/documents", &[("X-API-Key", &secret_key)], Some(&doc_body));
    assert_eq!(post_doc.status, 201);
    let doc_id = post_doc.json().unwrap()["document"]["id"].as_str().unwrap().to_string();
    let doc_meta = srv.get_with_headers(&format!("/api/v1/vault/documents/{doc_id}"), &[("X-API-Key", &secret_key)]);
    let doc_blob = srv.get_with_headers(&format!("/api/v1/vault/documents/{doc_id}/blob"), &[("Authorization", &bearer_pat)]);
    let dec_doc = decrypt_vault_document(pass, &doc_meta.json().unwrap(), &doc_blob.body).unwrap();
    assert_eq!(dec_doc.content, b"LEASE-BYTES");

    // Unauthenticated & invalid credentials -> 401
    assert_eq!(srv.get("/api/v1/auth/me").status, 401);
    assert_eq!(srv.get("/api/v1/vault/items").status, 401);
    assert_eq!(srv.get_with_headers("/api/v1/vault/items", &[("Authorization", "Bearer jh_pat_fake")]).status, 401);
    assert_eq!(srv.get_with_headers("/api/v1/vault/items", &[("Authorization", "Bearer jlg_pat_fake")]).status, 401);

    // Existing legacy jlg_pat_ key continues authenticating via backwards-compatible lookup
    let legacy_secret = ["jlg_pat_", "legacytesttoken0123456789abcd"].concat();
    let legacy_hash = sha256_hex(legacy_secret.as_bytes());
    conn.execute(
        "INSERT INTO api_keys (id, user_id, name, key_prefix, key_hash, scopes_json, last_used_at, revoked_at, created_at)
         VALUES ('legacy-key-1', ?1, 'legacy-agent', 'jlg_pat_legacy', ?2, '[\"public:read\"]', NULL, NULL, '2026-01-01T00:00:00Z')",
        [user["id"].as_str().unwrap(), legacy_hash.as_str()],
    )
    .unwrap();
    let legacy_auth = srv.get_with_headers("/api/v1/auth/me", &[("Authorization", &format!("Bearer {legacy_secret}"))]);
    assert_eq!(legacy_auth.status, 200);
    assert_eq!(legacy_auth.json().unwrap()["auth_method"], "api_key");

    // Read-only key cannot write to vault -> 403
    let (_, ro_secret) = srv.create_api_key(&session_tok, "ro-agent", Some(&["public:read", "vault:read"]));
    let ro_hdr = format!("Bearer {ro_secret}");
    assert_eq!(srv.get_with_headers("/api/v1/vault/items", &[("Authorization", &ro_hdr)]).status, 200);
    assert_eq!(
        srv.json(
            "POST",
            "/api/v1/vault/items",
            &[("Authorization", &ro_hdr)],
            Some(&json!({ "item_kind": "profile_note", "crypto_envelope": item_env })),
        )
        .status,
        403
    );

    // Revoke key -> immediate 401
    let revoke = srv.json(
        "DELETE",
        &format!("/api/v1/api-keys/{key_id}"),
        &[("Authorization", &session_hdr)],
        None,
    );
    assert_eq!(revoke.status, 200);
    assert_eq!(srv.get_with_headers("/api/v1/auth/me", &[("Authorization", &bearer_pat)]).status, 401);
    assert_eq!(srv.get_with_headers("/api/v1/vault/items", &[("X-API-Key", &secret_key)]).status, 401);
}

#[test]
fn ac5_per_ip_rate_limiting_enforced_on_public_and_auth_buckets() {
    let srv = TestServer::start_with(|cfg| {
        cfg.rate_limit_max = 5;
        cfg.auth_rate_limit_max = 3;
        cfg.rate_limit_window_ms = 60_000;
    });

    // Public bucket: 5 allowed, 6th and 7th -> 429
    for i in 1..=5 {
        let resp = srv.get("/api/v1/guides");
        assert_eq!(resp.status, 200, "Expected 200 on request {i}");
        assert_eq!(resp.header("x-ratelimit-limit"), Some("5"));
        assert_eq!(resp.header("x-ratelimit-remaining"), Some((5 - i).to_string().as_str()));
    }
    for _ in 0..2 {
        let resp = srv.get("/api/v1/guides");
        assert_eq!(resp.status, 429);
        assert_eq!(resp.json().unwrap()["error"]["code"], "RATE_LIMIT_EXCEEDED");
        assert_eq!(resp.header("x-ratelimit-remaining"), Some("0"));
        let retry: u64 = resp.header("retry-after").unwrap().parse().unwrap();
        assert!(retry >= 1);
    }

    // /health is exempt from rate limiting
    assert_eq!(srv.get("/health").status, 200);

    // Separate auth bucket: 3 allowed (401 invalid login), 4th -> 429
    for i in 1..=3 {
        let resp = srv.json(
            "POST",
            "/api/v1/auth/login",
            &[],
            Some(&json!({ "email": "nobody@example.jp", "password": "WrongPassword123!" })),
        );
        assert_eq!(resp.status, 401, "Expected 401 on auth attempt {i}");
        assert_eq!(resp.header("x-ratelimit-limit"), Some("3"));
    }
    let blocked = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[],
        Some(&json!({ "email": "nobody@example.jp", "password": "WrongPassword123!" })),
    );
    assert_eq!(blocked.status, 429);
    assert_eq!(blocked.json().unwrap()["error"]["code"], "RATE_LIMIT_EXCEEDED");
}

#[test]
fn s11_per_account_login_throttling_across_rotating_ips() {
    let srv = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
        cfg.rate_limit_max = 100;
        cfg.auth_rate_limit_max = 100;
        cfg.rate_limit_window_ms = 60_000;
    });
    let _ = srv.register_user("lockout-target@example.jp", "Target User");

    for i in 1..=5 {
        let xff = format!("203.0.113.{i}");
        let resp = srv.json(
            "POST",
            "/api/v1/auth/login",
            &[("X-Forwarded-For", &xff)],
            Some(&json!({
                "email": "lockout-target@example.jp",
                "password": "WrongPassword!2026"
            })),
        );
        assert_eq!(resp.status, 401, "Expected 401 on failed login {i}");
    }

    let throttled = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[("X-Forwarded-For", "198.51.100.77")],
        Some(&json!({
            "email": "Lockout-Target@example.jp",
            "password": "WrongPassword!2026"
        })),
    );
    assert_eq!(throttled.status, 429);
    assert_eq!(throttled.json().unwrap()["error"]["code"], "RATE_LIMIT_EXCEEDED");
    let retry: u64 = throttled.header("retry-after").unwrap().parse().unwrap();
    assert!(retry >= 1);

    // Other accounts remain unaffected across IPs
    let other = srv.json(
        "POST",
        "/api/v1/auth/login",
        &[("X-Forwarded-For", "198.51.100.78")],
        Some(&json!({
            "email": "unrelated-account@example.jp",
            "password": "WrongPassword!2026"
        })),
    );
    assert_eq!(other.status, 401);

    // SSR POST /login hitting AccountLoginLimiter returns 429 with exactly ONE X-RateLimit-Limit header
    let body_form = "email=lockout-target%40example.jp&password=WrongPassword%212026";
    let mut stream = std::net::TcpStream::connect(srv.server.addr).unwrap();
    use std::io::{Read, Write};
    let req = format!(
        "POST /login HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-For: 198.51.100.79\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body_form.len(),
        body_form
    );
    stream.write_all(req.as_bytes()).unwrap();
    stream.flush().unwrap();
    let mut raw_resp = String::new();
    stream.read_to_string(&mut raw_resp).unwrap();
    let head = raw_resp.split("\r\n\r\n").next().unwrap_or("");
    assert!(head.starts_with("HTTP/1.1 429 "), "{head}");
    let limit_hdr_count = head
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("x-ratelimit-limit:"))
        .count();
    assert_eq!(limit_hdr_count, 1, "expected 1 X-RateLimit-Limit header, got: {head}");
}

