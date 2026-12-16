mod common;

use common::TestServer;
use japanhandbook::db::SCHEMA_SQL;
use serde_json::json;

#[test]
fn ac4_strict_my_number_prohibition_schema_policy_and_defense_in_depth() {
    // 1. Schema invariant: zero My Number tables or columns
    let lower_schema = SCHEMA_SQL.to_lowercase();
    for forbidden in ["my_number", "mynumber", "kojin_bango", "individual_number", "マイナンバー", "個人番号"] {
        assert!(
            !lower_schema.contains(forbidden),
            "SQLite schema must never contain My Number field: {forbidden}"
        );
    }

    let srv = TestServer::start();
    let (_, tok) = srv.register_user("mynum-test@example.jp", "MyNum Tester");
    let auth_hdr = format!("Bearer {tok}");

    // 2. Policy endpoint & response header
    let policy = srv.get("/api/v1/policy/my-number");
    assert_eq!(policy.status, 200);
    assert_eq!(policy.header("x-my-number-policy"), Some("prohibited"));
    assert_eq!(policy.json().unwrap()["policy"], "strictly_prohibited");

    // 3. Reject My Number across query strings, headers, auth, vault (including smuggled ciphertext!), and info requests
    let blocked_cases = vec![
        // Query param 12-digit
        srv.get("/api/v1/guides?q=123456789012"),
        // Query param forbidden key
        srv.get("/api/v1/guides?my_number=abc"),
        // Header X-Filename with Japanese keyword
        srv.get_with_headers("/api/v1/guides", &[("X-Filename", "マイナンバー通知カード.pdf")]),
        // Forbidden key in auth registration
        srv.json(
            "POST",
            "/api/v1/auth/register",
            &[],
            Some(&json!({
                "email": "mn-user@example.jp",
                "password": "ValidPassword123!",
                "my_number": "123456789012"
            })),
        ),
        // Full-width digits + prolonged sound mark in info request
        srv.json(
            "POST",
            "/api/v1/requests",
            &[("Authorization", &auth_hdr)],
            Some(&json!({
                "title": "Tax help",
                "question": "Here is my ID １２３４ー５６７８ー９０１２ please check"
            })),
        ),
        // Smuggled plaintext 12-digit My Number inside vault ciphertext field (non-base64!)
        srv.json(
            "POST",
            "/api/v1/vault/items",
            &[("Authorization", &auth_hdr)],
            Some(&json!({
                "item_kind": "profile_note",
                "crypto_envelope": {
                    "alg": "AES-256-GCM",
                    "kdf": "PBKDF2-SHA256",
                    "kdf_salt": "AAAAAAAAAAAAAAAAAAAAAA==",
                    "kdf_params": { "iterations": 210000 },
                    "iv": "AAAAAAAAAAAAAAAA",
                    "auth_tag": "AAAAAAAAAAAAAAAAAAAAAA==",
                    "ciphertext": "my-number-is-1234-5678-9012!"
                }
            })),
        ),
        // Forbidden Japanese key inside vault body
        srv.json(
            "POST",
            "/api/v1/vault/items",
            &[("Authorization", &auth_hdr)],
            Some(&json!({
                "item_kind": "profile_note",
                "個人番号": "999988887777"
            })),
        ),
    ];

    for resp in blocked_cases {
        assert_eq!(
            resp.status, 422,
            "Expected 422 MY_NUMBER_PROHIBITED, got {} ({})",
            resp.status,
            resp.text()
        );
        let body = resp.json().unwrap();
        assert_eq!(body["error"]["code"], "MY_NUMBER_PROHIBITED");
        let txt = resp.text();
        assert!(!txt.contains("123456789012"), "Error response must never echo My Number");
        assert!(!txt.contains("999988887777"), "Error response must never echo My Number");
    }

    // 4. Neutral educational/policy prose in info request (no digits near keyword) IS allowed
    let benign_req = srv.json(
        "POST",
        "/api/v1/requests",
        &[("Authorization", &auth_hdr)],
        Some(&json!({
            "title": "Online moving via Mynaportal",
            "question": "Can residents file Tenshutsu Todoke online using Mynaportal without sharing any personal ID number with third parties?",
            "region": "kanto",
            "prefecture": "tokyo"
        })),
    );
    assert_eq!(benign_req.status, 201);

    // 5. Verify captured server logs never logged any blocked 12-digit strings
    let logs = srv.captured_logs_string();
    assert!(!logs.contains("123456789012"));
    assert!(!logs.contains("999988887777"));
    assert!(!logs.contains("１２３４"));
}
