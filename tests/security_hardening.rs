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
