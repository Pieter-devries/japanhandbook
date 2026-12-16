mod common;

use common::TestServer;
use japanhandbook::client::vault_crypto::{
    decrypt_vault_document, decrypt_vault_json, derive_vault_key, encrypt_vault_document,
    encrypt_vault_json,
};
use serde_json::json;
use std::fs;

#[test]
fn ac3_zero_knowledge_vault_items_documents_isolation_and_zero_plaintext_in_storage_and_logs() {
    let srv = TestServer::start();
    let (_, tok_a) = srv.register_user("alice-vault@example.jp", "Alice");
    let (_, tok_b) = srv.register_user("bob-vault@example.jp", "Bob");
    let auth_a = format!("Bearer {tok_a}");
    let auth_b = format!("Bearer {tok_b}");

    let passphrase = "sangenjaya-ultra-secret-vault-passphrase";
    let key = derive_vault_key(passphrase, None, Some(100_000)).unwrap();

    // 1. Encrypt PII profile item client-side and upload
    let pii_secret = json!({
        "neighborhood": "Sangenjaya-Secret-Block-99",
        "child_age": 2,
        "looking_for": "licensed babysitter and hoikuen",
        "salary_jpy": 11500000
    });
    let env = encrypt_vault_json(&key, &pii_secret, Some("jh-vault-v1"), 1).unwrap();

    let create_item = srv.json(
        "POST",
        "/api/v1/vault/items",
        &[("Authorization", &auth_a)],
        Some(&json!({
            "item_kind": "profile_note",
            "crypto_envelope": env
        })),
    );
    assert_eq!(create_item.status, 201);
    let item_id = create_item.json().unwrap()["item"]["id"].as_str().unwrap().to_string();

    // Retrieve & decrypt locally
    let get_item = srv.get_with_headers(
        &format!("/api/v1/vault/items/{item_id}"),
        &[("Authorization", &auth_a)],
    );
    assert_eq!(get_item.status, 200);
    let decrypted = decrypt_vault_json(passphrase, &get_item.json().unwrap()["item"]).unwrap();
    assert_eq!(decrypted, pii_secret);

    // Wrong passphrase fails AES-GCM authentication
    assert!(decrypt_vault_json("wrong-passphrase", &get_item.json().unwrap()["item"]).is_err());

    // 2. Reject plaintext fields in vault payloads (strict allowlist)
    let plaintext_attempt = srv.json(
        "POST",
        "/api/v1/vault/items",
        &[("Authorization", &auth_a)],
        Some(&json!({
            "item_kind": "profile_note",
            "neighborhood": "Sangenjaya",
            "crypto_envelope": env
        })),
    );
    assert_eq!(plaintext_attempt.status, 422);
    assert_eq!(plaintext_attempt.json().unwrap()["error"]["code"], "VALIDATION_ERROR");

    // 3. Encrypt sensitive tax slip document client-side and upload
    let secret_filename = "2026_gensen_choshuhyo_sangenjaya.pdf";
    let secret_pdf_body = b"%PDF-1.7 SECRET_TAX_SLIP_ANNUAL_GROSS_11500000_JPY";
    let mut doc_payload = encrypt_vault_document(
        &key,
        secret_filename,
        "application/pdf",
        "Confidential withholding slip for Kakutei Shinkoku",
        secret_pdf_body,
    )
    .unwrap();
    doc_payload
        .as_object_mut()
        .unwrap()
        .insert("doc_kind".to_string(), json!("tax_slip"));

    let upload_doc = srv.json(
        "POST",
        "/api/v1/vault/documents",
        &[("Authorization", &auth_a)],
        Some(&doc_payload),
    );
    assert_eq!(upload_doc.status, 201);
    let doc_id = upload_doc.json().unwrap()["document"]["id"].as_str().unwrap().to_string();

    // Download metadata + blob and decrypt locally
    let doc_meta = srv.get_with_headers(
        &format!("/api/v1/vault/documents/{doc_id}"),
        &[("Authorization", &auth_a)],
    );
    assert_eq!(doc_meta.status, 200);
    let doc_blob = srv.get_with_headers(
        &format!("/api/v1/vault/documents/{doc_id}/blob"),
        &[("Authorization", &auth_a)],
    );
    assert_eq!(doc_blob.status, 200);

    let decrypted_doc = decrypt_vault_document(passphrase, &doc_meta.json().unwrap(), &doc_blob.body).unwrap();
    assert_eq!(decrypted_doc.meta["filename"], secret_filename);
    assert_eq!(decrypted_doc.content, secret_pdf_body);

    // 4. Cross-user isolation: Bob gets 404 on Alice's item, doc, and blob
    assert_eq!(
        srv.get_with_headers(&format!("/api/v1/vault/items/{item_id}"), &[("Authorization", &auth_b)]).status,
        404
    );
    assert_eq!(
        srv.get_with_headers(&format!("/api/v1/vault/documents/{doc_id}"), &[("Authorization", &auth_b)]).status,
        404
    );
    assert_eq!(
        srv.get_with_headers(&format!("/api/v1/vault/documents/{doc_id}/blob"), &[("Authorization", &auth_b)]).status,
        404
    );

    // 5. Inspect SQLite DB bytes, WAL bytes, disk blobs, filenames, and server logs for ZERO plaintext PII!
    let forbidden_needles = [
        "Sangenjaya-Secret-Block-99",
        "licensed babysitter",
        "11500000",
        "2026_gensen_choshuhyo_sangenjaya.pdf",
        "SECRET_TAX_SLIP_ANNUAL_GROSS",
        "Confidential withholding slip",
        passphrase,
    ];

    for file_name in ["japanhandbook.db", "japanhandbook.db-wal"] {
        let p = srv.data_dir.join(file_name);
        if p.exists() {
            let raw = fs::read(&p).unwrap();
            let lossy = String::from_utf8_lossy(&raw);
            for needle in forbidden_needles {
                assert!(
                    !lossy.contains(needle),
                    "Server DB file {file_name} leaked plaintext PII: {needle}"
                );
            }
        }
    }

    let blobs_root = srv.data_dir.join("vault_blobs");
    let mut found_blob_count = 0usize;
    for user_entry in fs::read_dir(&blobs_root).unwrap().flatten() {
        for blob_entry in fs::read_dir(user_entry.path()).unwrap().flatten() {
            found_blob_count += 1;
            let fname = blob_entry.file_name().to_string_lossy().to_string();
            assert!(fname.ends_with(".enc"), "Blob must use UUID .enc filename");
            assert!(!fname.contains("gensen"));
            let raw = fs::read(blob_entry.path()).unwrap();
            let lossy = String::from_utf8_lossy(&raw);
            for needle in forbidden_needles {
                assert!(!lossy.contains(needle), "Encrypted blob leaked plaintext: {needle}");
            }
        }
    }
    assert_eq!(found_blob_count, 1);

    let logs = srv.captured_logs_string();
    for needle in forbidden_needles {
        assert!(!logs.contains(needle), "Server logs leaked plaintext PII: {needle}");
    }
}
