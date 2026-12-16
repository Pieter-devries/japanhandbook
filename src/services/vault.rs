use regex::Regex;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::config::Config;
use crate::crypto::{base64_decode_strict, now_iso8601, sha256_hex, uuid_v4};
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::models::{CryptoEnvelope, EncryptedMeta, VaultDocument, VaultDocumentEnvelope, VaultItem};

const ALLOWED_ITEM_KINDS: &[&str] = &["profile_note", "preference", "search_history", "checklist"];
const ALLOWED_DOC_KINDS: &[&str] = &["tax_slip", "contract", "banking", "other"];
const ALLOWED_KDFS: &[&str] = &["PBKDF2-SHA256", "scrypt", "Argon2id"];
const MAX_VAULT_ITEMS_PER_USER: i64 = 200;
const MAX_VAULT_DOCS_PER_USER: i64 = 50;
const MAX_VAULT_DOC_BYTES_PER_USER: i64 = 50 * 1024 * 1024;
const MAX_VAULT_TOTAL_DOC_BYTES: i64 = 500 * 1024 * 1024;

fn aad_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._:-]{1,64}$").unwrap())
}

fn uuid_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$").unwrap()
    })
}

fn assert_only_keys(
    obj: &serde_json::Map<String, Value>,
    allowed: &[&str],
    context: &str,
) -> ApiResult<()> {
    let set: HashSet<&str> = allowed.iter().copied().collect();
    for key in obj.keys() {
        if !set.contains(key.as_str()) {
            return Err(ApiError::unprocessable(
                "VALIDATION_ERROR",
                format!("Unexpected field in {context}; plaintext fields are not permitted in zero-knowledge vault"),
            )
            .with_details(json!({ "context": context })));
        }
    }
    Ok(())
}

fn decode_b64_exact(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    expected_len: usize,
) -> ApiResult<(String, Vec<u8>)> {
    let raw = obj
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ApiError::unprocessable("INVALID_CRYPTO_ENVELOPE", format!("{field} must be valid base64"))
        })?;
    let bytes = base64_decode_strict(raw).map_err(|_| {
        ApiError::unprocessable("INVALID_CRYPTO_ENVELOPE", format!("{field} must be valid base64"))
    })?;
    if bytes.len() != expected_len {
        return Err(ApiError::unprocessable(
            "INVALID_CRYPTO_ENVELOPE",
            format!("{field} must decode to exactly {expected_len} bytes"),
        ));
    }
    Ok((raw.to_string(), bytes))
}

fn decode_b64_bounded(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    min_len: usize,
    max_len: usize,
) -> ApiResult<(String, Vec<u8>)> {
    let raw = obj
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ApiError::unprocessable("INVALID_CRYPTO_ENVELOPE", format!("{field} must be valid base64"))
        })?;
    let bytes = base64_decode_strict(raw).map_err(|_| {
        ApiError::unprocessable("INVALID_CRYPTO_ENVELOPE", format!("{field} must be valid base64"))
    })?;
    if bytes.len() < min_len || bytes.len() > max_len {
        return Err(ApiError::unprocessable(
            "INVALID_CRYPTO_ENVELOPE",
            format!("{field} decoded length out of allowed range"),
        ));
    }
    Ok((raw.to_string(), bytes))
}

fn validate_kdf_params(kdf: &str, params_val: Option<&Value>) -> ApiResult<Value> {
    let obj = params_val.and_then(Value::as_object).ok_or_else(|| {
        ApiError::unprocessable("INVALID_CRYPTO_ENVELOPE", "kdf_params must be an object")
    })?;

    match kdf {
        "PBKDF2-SHA256" => {
            assert_only_keys(obj, &["iterations"], "kdf_params")?;
            let iter = obj
                .get("iterations")
                .and_then(Value::as_u64)
                .filter(|n| (100_000..=5_000_000).contains(n))
                .ok_or_else(|| {
                    ApiError::unprocessable(
                        "INVALID_CRYPTO_ENVELOPE",
                        "PBKDF2-SHA256 iterations must be between 100000 and 5000000",
                    )
                })?;
            Ok(json!({ "iterations": iter }))
        }
        "scrypt" => {
            assert_only_keys(obj, &["N", "r", "p"], "kdf_params")?;
            let n = obj
                .get("N")
                .and_then(Value::as_u64)
                .filter(|&n| (16384..=1_048_576).contains(&n) && n.is_power_of_two())
                .ok_or_else(|| {
                    ApiError::unprocessable(
                        "INVALID_CRYPTO_ENVELOPE",
                        "Invalid scrypt N parameter",
                    )
                })?;
            let r = obj
                .get("r")
                .and_then(Value::as_u64)
                .filter(|&r| (1..=32).contains(&r))
                .ok_or_else(|| {
                    ApiError::unprocessable(
                        "INVALID_CRYPTO_ENVELOPE",
                        "Invalid scrypt r parameter",
                    )
                })?;
            let p = obj
                .get("p")
                .and_then(Value::as_u64)
                .filter(|&p| (1..=16).contains(&p))
                .ok_or_else(|| {
                    ApiError::unprocessable(
                        "INVALID_CRYPTO_ENVELOPE",
                        "Invalid scrypt p parameter",
                    )
                })?;
            Ok(json!({ "N": n, "r": r, "p": p }))
        }
        "Argon2id" => {
            assert_only_keys(obj, &["memory_kib", "iterations", "parallelism"], "kdf_params")?;
            let mem = obj
                .get("memory_kib")
                .and_then(Value::as_u64)
                .filter(|&m| (16_384..=1_048_576).contains(&m))
                .ok_or_else(|| {
                    ApiError::unprocessable(
                        "INVALID_CRYPTO_ENVELOPE",
                        "Invalid Argon2id memory_kib parameter",
                    )
                })?;
            let it = obj
                .get("iterations")
                .and_then(Value::as_u64)
                .filter(|&i| (1..=32).contains(&i))
                .ok_or_else(|| {
                    ApiError::unprocessable(
                        "INVALID_CRYPTO_ENVELOPE",
                        "Invalid Argon2id iterations parameter",
                    )
                })?;
            let par = obj
                .get("parallelism")
                .and_then(Value::as_u64)
                .filter(|&p| (1..=16).contains(&p))
                .ok_or_else(|| {
                    ApiError::unprocessable(
                        "INVALID_CRYPTO_ENVELOPE",
                        "Invalid Argon2id parallelism parameter",
                    )
                })?;
            Ok(json!({ "memory_kib": mem, "iterations": it, "parallelism": par }))
        }
        _ => Err(ApiError::unprocessable(
            "INVALID_CRYPTO_ENVELOPE",
            "Unsupported KDF",
        )),
    }
}

struct ValidatedCommonEnvelope {
    alg: String,
    kdf: String,
    kdf_salt: String,
    kdf_params: Value,
    iv: String,
    auth_tag: String,
    aad: Option<String>,
    key_version: i64,
    ciphertext_b64: Option<String>,
    ciphertext_bytes: Vec<u8>,
}

fn validate_crypto_envelope(
    env_val: Option<&Value>,
    ciphertext_field: &str,
    max_decoded_bytes: usize,
    retain_b64: bool,
) -> ApiResult<ValidatedCommonEnvelope> {
    let obj = env_val.and_then(Value::as_object).ok_or_else(|| {
        ApiError::unprocessable(
            "INVALID_CRYPTO_ENVELOPE",
            "crypto_envelope must be an object",
        )
    })?;

    let allowed = [
        "alg",
        "kdf",
        "kdf_salt",
        "kdf_params",
        "iv",
        "auth_tag",
        "aad",
        "key_version",
        ciphertext_field,
    ];
    assert_only_keys(obj, &allowed, "crypto_envelope")?;

    let alg = obj
        .get("alg")
        .and_then(Value::as_str)
        .filter(|s| *s == "AES-256-GCM")
        .ok_or_else(|| {
            ApiError::unprocessable("INVALID_CRYPTO_ENVELOPE", "alg must be AES-256-GCM")
        })?
        .to_string();

    let kdf = obj
        .get("kdf")
        .and_then(Value::as_str)
        .filter(|s| ALLOWED_KDFS.contains(s))
        .ok_or_else(|| {
            ApiError::unprocessable(
                "INVALID_CRYPTO_ENVELOPE",
                "kdf must be PBKDF2-SHA256, scrypt, or Argon2id",
            )
        })?
        .to_string();

    let (kdf_salt, _) = decode_b64_bounded(obj, "kdf_salt", 16, 128)?;
    let kdf_params = validate_kdf_params(&kdf, obj.get("kdf_params"))?;
    let (iv, _) = decode_b64_exact(obj, "iv", 12)?;
    let (auth_tag, _) = decode_b64_exact(obj, "auth_tag", 16)?;

    let aad = match obj.get("aad") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if aad_regex().is_match(s) => Some(s.clone()),
        _ => {
            return Err(ApiError::unprocessable(
                "INVALID_CRYPTO_ENVELOPE",
                "aad must be null or match ^[A-Za-z0-9._:-]{1,64}$",
            ));
        }
    };

    let key_version = match obj.get("key_version") {
        None => 1,
        Some(v) => v.as_i64().filter(|n| *n >= 1).ok_or_else(|| {
            ApiError::unprocessable(
                "INVALID_CRYPTO_ENVELOPE",
                "key_version must be an integer >= 1",
            )
        })?,
    };

    let (raw_b64, ciphertext_bytes) =
        decode_b64_bounded(obj, ciphertext_field, 1, max_decoded_bytes)?;
    let ciphertext_b64 = if retain_b64 {
        Some(raw_b64)
    } else {
        drop(raw_b64);
        None
    };

    Ok(ValidatedCommonEnvelope {
        alg,
        kdf,
        kdf_salt,
        kdf_params,
        iv,
        auth_tag,
        aad,
        key_version,
        ciphertext_b64,
        ciphertext_bytes,
    })
}

fn validate_encrypted_meta(meta_val: Option<&Value>) -> ApiResult<EncryptedMeta> {
    let obj = meta_val.and_then(Value::as_object).ok_or_else(|| {
        ApiError::unprocessable(
            "INVALID_CRYPTO_ENVELOPE",
            "encrypted_meta must be an object",
        )
    })?;
    assert_only_keys(obj, &["iv", "auth_tag", "ciphertext_b64"], "encrypted_meta")?;

    let (iv, _) = decode_b64_exact(obj, "iv", 12)?;
    let (auth_tag, _) = decode_b64_exact(obj, "auth_tag", 16)?;
    let (ciphertext_b64, _) = decode_b64_bounded(obj, "ciphertext_b64", 1, 65_536)?;

    Ok(EncryptedMeta {
        iv,
        auth_tag,
        ciphertext_b64,
    })
}

fn row_to_vault_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<VaultItem> {
    let kdf_params_json: String = row.get(5)?;
    let kdf_params: Value = serde_json::from_str(&kdf_params_json).unwrap_or_else(|_| json!({}));
    Ok(VaultItem {
        id: row.get(0)?,
        item_kind: row.get(1)?,
        crypto_envelope: CryptoEnvelope {
            alg: row.get(2)?,
            kdf: row.get(3)?,
            kdf_salt: row.get(4)?,
            kdf_params,
            iv: row.get(6)?,
            auth_tag: row.get(7)?,
            aad: row.get(8)?,
            key_version: row.get(9)?,
            ciphertext: row.get(10)?,
        },
        ciphertext_bytes: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
    })
}

const SELECT_ITEM_COLS: &str =
    "id, item_kind, alg, kdf, kdf_salt, kdf_params_json, iv, auth_tag, aad,
     key_version, ciphertext, ciphertext_bytes, created_at, updated_at";

pub fn create_vault_item(db: &Db, user_id: &str, payload: &Value) -> ApiResult<VaultItem> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;
    assert_only_keys(obj, &["item_kind", "crypto_envelope"], "vault_item")?;

    let item_kind = obj
        .get("item_kind")
        .and_then(Value::as_str)
        .filter(|s| ALLOWED_ITEM_KINDS.contains(s))
        .ok_or_else(|| ApiError::validation("Invalid item_kind", "item_kind"))?;

    let env = validate_crypto_envelope(obj.get("crypto_envelope"), "ciphertext", 524_288, true)?;
    let ciphertext_b64 = env
        .ciphertext_b64
        .ok_or_else(|| ApiError::internal("Missing ciphertext envelope"))?;
    let id = uuid_v4();
    let now = now_iso8601();
    let kdf_params_json = env.kdf_params.to_string();

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let item_count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM vault_items WHERE user_id = ?1",
        params![user_id],
        |r| r.get(0),
    )?;
    if item_count >= MAX_VAULT_ITEMS_PER_USER {
        return Err(ApiError::unprocessable(
            "VAULT_QUOTA_EXCEEDED",
            format!("Vault item limit reached ({MAX_VAULT_ITEMS_PER_USER} items per user)"),
        ));
    }

    tx.execute(
        "INSERT INTO vault_items (
            id, user_id, item_kind, alg, kdf, kdf_salt, kdf_params_json,
            iv, auth_tag, aad, key_version, ciphertext, ciphertext_bytes, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            id,
            user_id,
            item_kind,
            env.alg,
            env.kdf,
            env.kdf_salt,
            kdf_params_json,
            env.iv,
            env.auth_tag,
            env.aad,
            env.key_version,
            ciphertext_b64,
            env.ciphertext_bytes.len() as i64,
            now,
            now
        ],
    )?;

    let created = tx.query_row(
        &format!("SELECT {SELECT_ITEM_COLS} FROM vault_items WHERE id = ?1 AND user_id = ?2"),
        params![id, user_id],
        row_to_vault_item,
    )?;
    tx.commit()?;
    Ok(created)
}

pub fn list_vault_items(db: &Db, user_id: &str, item_kind: Option<&str>) -> ApiResult<Vec<VaultItem>> {
    let conn = db.lock();
    let mut out = Vec::new();
    if let Some(kind) = item_kind.map(str::trim).filter(|s| !s.is_empty()) {
        let mut stmt = conn.prepare(&format!(
            "SELECT {SELECT_ITEM_COLS} FROM vault_items WHERE user_id = ?1 AND item_kind = ?2 ORDER BY created_at DESC LIMIT 200"
        ))?;
        let rows = stmt.query_map(params![user_id, kind], row_to_vault_item)?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let mut stmt = conn.prepare(&format!(
            "SELECT {SELECT_ITEM_COLS} FROM vault_items WHERE user_id = ?1 ORDER BY created_at DESC LIMIT 200"
        ))?;
        let rows = stmt.query_map(params![user_id], row_to_vault_item)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

pub fn get_vault_item(db: &Db, user_id: &str, id: &str) -> ApiResult<VaultItem> {
    let conn = db.lock();
    conn.query_row(
        &format!("SELECT {SELECT_ITEM_COLS} FROM vault_items WHERE id = ?1 AND user_id = ?2"),
        params![id, user_id],
        row_to_vault_item,
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found("Vault item not found"))
}

pub fn update_vault_item(
    db: &Db,
    user_id: &str,
    id: &str,
    payload: &Value,
) -> ApiResult<VaultItem> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;
    assert_only_keys(obj, &["item_kind", "crypto_envelope"], "vault_item")?;

    let env = validate_crypto_envelope(obj.get("crypto_envelope"), "ciphertext", 524_288, true)?;
    let ciphertext_b64 = env
        .ciphertext_b64
        .ok_or_else(|| ApiError::internal("Missing ciphertext envelope"))?;
    let now = now_iso8601();
    let kdf_params_json = env.kdf_params.to_string();

    let conn = db.lock();
    let existing_kind: Option<String> = conn
        .query_row(
            "SELECT item_kind FROM vault_items WHERE id = ?1 AND user_id = ?2",
            params![id, user_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(curr_kind) = existing_kind else {
        return Err(ApiError::not_found("Vault item not found"));
    };

    let next_kind = match obj.get("item_kind") {
        None => curr_kind,
        Some(Value::String(s)) if ALLOWED_ITEM_KINDS.contains(&s.as_str()) => s.clone(),
        _ => return Err(ApiError::validation("Invalid item_kind", "item_kind")),
    };

    conn.execute(
        "UPDATE vault_items
         SET item_kind = ?1, alg = ?2, kdf = ?3, kdf_salt = ?4, kdf_params_json = ?5,
             iv = ?6, auth_tag = ?7, aad = ?8, key_version = ?9,
             ciphertext = ?10, ciphertext_bytes = ?11, updated_at = ?12
         WHERE id = ?13 AND user_id = ?14",
        params![
            next_kind,
            env.alg,
            env.kdf,
            env.kdf_salt,
            kdf_params_json,
            env.iv,
            env.auth_tag,
            env.aad,
            env.key_version,
            ciphertext_b64,
            env.ciphertext_bytes.len() as i64,
            now,
            id,
            user_id
        ],
    )?;

    let updated = conn.query_row(
        &format!("SELECT {SELECT_ITEM_COLS} FROM vault_items WHERE id = ?1 AND user_id = ?2"),
        params![id, user_id],
        row_to_vault_item,
    )?;
    Ok(updated)
}

pub fn delete_vault_item(db: &Db, user_id: &str, id: &str) -> ApiResult<()> {
    let conn = db.lock();
    let changed = conn.execute(
        "DELETE FROM vault_items WHERE id = ?1 AND user_id = ?2",
        params![id, user_id],
    )?;
    if changed == 0 {
        return Err(ApiError::not_found("Vault item not found"));
    }
    Ok(())
}

// ---------- Encrypted Document Blobs ----------

fn safe_blob_path(blobs_root: &Path, user_id: &str, doc_id: &str) -> ApiResult<(PathBuf, String)> {
    if !uuid_regex().is_match(user_id) || !uuid_regex().is_match(doc_id) {
        return Err(ApiError::bad_request("Invalid vault identifier"));
    }
    let rel = format!("{user_id}/{doc_id}.enc");
    let full = blobs_root.join(user_id).join(format!("{doc_id}.enc"));
    Ok((full, rel))
}

fn write_blob_atomic(blobs_root: &Path, user_id: &str, doc_id: &str, bytes: &[u8]) -> ApiResult<String> {
    let (full, rel) = safe_blob_path(blobs_root, user_id, doc_id)?;
    let user_dir = full
        .parent()
        .ok_or_else(|| ApiError::internal("Invalid blob directory"))?;
    fs::create_dir_all(user_dir).map_err(|_| ApiError::internal("Failed to create blob directory"))?;

    let tmp_path = user_dir.join(format!("{doc_id}.enc.tmp.{}", uuid_v4()));
    fs::write(&tmp_path, bytes).map_err(|_| ApiError::internal("Failed to write encrypted blob"))?;
    if fs::rename(&tmp_path, &full).is_err() {
        let _ = fs::remove_file(&tmp_path);
        return Err(ApiError::internal("Failed to finalize encrypted blob"));
    }
    Ok(rel)
}

fn row_to_vault_doc(row: &rusqlite::Row<'_>) -> rusqlite::Result<VaultDocument> {
    let kdf_params_json: String = row.get(5)?;
    let kdf_params: Value = serde_json::from_str(&kdf_params_json).unwrap_or_else(|_| json!({}));
    Ok(VaultDocument {
        id: row.get(0)?,
        doc_kind: row.get(1)?,
        crypto_envelope: VaultDocumentEnvelope {
            alg: row.get(2)?,
            kdf: row.get(3)?,
            kdf_salt: row.get(4)?,
            kdf_params,
            iv: row.get(6)?,
            auth_tag: row.get(7)?,
            aad: row.get(8)?,
            key_version: row.get(9)?,
        },
        encrypted_meta: EncryptedMeta {
            iv: row.get(10)?,
            auth_tag: row.get(11)?,
            ciphertext_b64: row.get(12)?,
        },
        blob_sha256: row.get(13)?,
        blob_size_bytes: row.get(14)?,
        created_at: row.get(15)?,
        updated_at: row.get(16)?,
    })
}

const SELECT_DOC_COLS: &str =
    "id, doc_kind, alg, kdf, kdf_salt, kdf_params_json, iv, auth_tag, aad, key_version,
     encrypted_meta_iv, encrypted_meta_auth_tag, encrypted_meta_ciphertext,
     blob_sha256, blob_size_bytes, created_at, updated_at";

pub fn create_vault_document(
    db: &Db,
    config: &Config,
    user_id: &str,
    payload: &Value,
) -> ApiResult<VaultDocument> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;
    assert_only_keys(
        obj,
        &["doc_kind", "crypto_envelope", "encrypted_meta"],
        "vault_document",
    )?;

    let doc_kind = obj
        .get("doc_kind")
        .and_then(Value::as_str)
        .filter(|s| ALLOWED_DOC_KINDS.contains(s))
        .ok_or_else(|| ApiError::validation("Invalid doc_kind", "doc_kind"))?;

    let env = validate_crypto_envelope(
        obj.get("crypto_envelope"),
        "ciphertext_blob_b64",
        config.max_vault_blob_bytes,
        false,
    )?;
    let meta = validate_encrypted_meta(obj.get("encrypted_meta"))?;

    let doc_id = uuid_v4();
    let now = now_iso8601();
    let blob_sha256 = sha256_hex(&env.ciphertext_bytes);
    let blob_size = env.ciphertext_bytes.len() as i64;
    let blobs_root = config.vault_blobs_dir();
    let kdf_params_json = env.kdf_params.to_string();

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let (user_docs, user_bytes): (i64, i64) = tx.query_row(
        "SELECT COUNT(*), COALESCE(SUM(blob_size_bytes), 0) FROM vault_documents WHERE user_id = ?1",
        params![user_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if user_docs >= MAX_VAULT_DOCS_PER_USER {
        return Err(ApiError::unprocessable(
            "VAULT_QUOTA_EXCEEDED",
            format!("Vault document limit reached ({MAX_VAULT_DOCS_PER_USER} documents per user)"),
        ));
    }
    if user_bytes.saturating_add(blob_size) > MAX_VAULT_DOC_BYTES_PER_USER {
        return Err(ApiError::unprocessable(
            "VAULT_QUOTA_EXCEEDED",
            "Per-user vault document storage quota exceeded (50 MiB)",
        ));
    }
    let total_bytes: i64 = tx.query_row(
        "SELECT COALESCE(SUM(blob_size_bytes), 0) FROM vault_documents",
        [],
        |r| r.get(0),
    )?;
    if total_bytes.saturating_add(blob_size) > MAX_VAULT_TOTAL_DOC_BYTES {
        return Err(ApiError::unprocessable(
            "VAULT_QUOTA_EXCEEDED",
            "Server vault document storage quota exceeded",
        ));
    }

    let blob_rel_path = write_blob_atomic(&blobs_root, user_id, &doc_id, &env.ciphertext_bytes)?;
    let insert_res = tx.execute(
        "INSERT INTO vault_documents (
            id, user_id, doc_kind, alg, kdf, kdf_salt, kdf_params_json,
            iv, auth_tag, aad, key_version,
            encrypted_meta_iv, encrypted_meta_auth_tag, encrypted_meta_ciphertext,
            blob_rel_path, blob_sha256, blob_size_bytes, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        params![
            doc_id,
            user_id,
            doc_kind,
            env.alg,
            env.kdf,
            env.kdf_salt,
            kdf_params_json,
            env.iv,
            env.auth_tag,
            env.aad,
            env.key_version,
            meta.iv,
            meta.auth_tag,
            meta.ciphertext_b64,
            blob_rel_path,
            blob_sha256,
            blob_size,
            now,
            now
        ],
    );

    if let Err(err) = insert_res {
        if let Ok((full, _)) = safe_blob_path(&blobs_root, user_id, &doc_id) {
            let _ = fs::remove_file(full);
        }
        return Err(err.into());
    }

    let created = tx.query_row(
        &format!("SELECT {SELECT_DOC_COLS} FROM vault_documents WHERE id = ?1 AND user_id = ?2"),
        params![doc_id, user_id],
        row_to_vault_doc,
    )?;
    tx.commit()?;
    Ok(created)
}

pub fn list_vault_documents(
    db: &Db,
    user_id: &str,
    doc_kind: Option<&str>,
) -> ApiResult<Vec<VaultDocument>> {
    let conn = db.lock();
    let mut out = Vec::new();
    if let Some(kind) = doc_kind.map(str::trim).filter(|s| !s.is_empty()) {
        let mut stmt = conn.prepare(&format!(
            "SELECT {SELECT_DOC_COLS} FROM vault_documents WHERE user_id = ?1 AND doc_kind = ?2 ORDER BY created_at DESC LIMIT 200"
        ))?;
        let rows = stmt.query_map(params![user_id, kind], row_to_vault_doc)?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let mut stmt = conn.prepare(&format!(
            "SELECT {SELECT_DOC_COLS} FROM vault_documents WHERE user_id = ?1 ORDER BY created_at DESC LIMIT 200"
        ))?;
        let rows = stmt.query_map(params![user_id], row_to_vault_doc)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

pub fn get_vault_document(db: &Db, user_id: &str, id: &str) -> ApiResult<VaultDocument> {
    let conn = db.lock();
    conn.query_row(
        &format!("SELECT {SELECT_DOC_COLS} FROM vault_documents WHERE id = ?1 AND user_id = ?2"),
        params![id, user_id],
        row_to_vault_doc,
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found("Vault document not found"))
}

pub fn read_vault_document_blob(
    db: &Db,
    config: &Config,
    user_id: &str,
    id: &str,
) -> ApiResult<Vec<u8>> {
    let conn = db.lock();
    let exists: Option<String> = conn
        .query_row(
            "SELECT id FROM vault_documents WHERE id = ?1 AND user_id = ?2",
            params![id, user_id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(ApiError::not_found("Vault document not found"));
    }
    drop(conn);

    let (full, _) = safe_blob_path(&config.vault_blobs_dir(), user_id, id)?;
    fs::read(full).map_err(|_| ApiError::not_found("Encrypted document blob not found"))
}

pub fn delete_vault_document(db: &Db, config: &Config, user_id: &str, id: &str) -> ApiResult<()> {
    let conn = db.lock();
    let changed = conn.execute(
        "DELETE FROM vault_documents WHERE id = ?1 AND user_id = ?2",
        params![id, user_id],
    )?;
    if changed == 0 {
        return Err(ApiError::not_found("Vault document not found"));
    }
    drop(conn);

    if let Ok((full, _)) = safe_blob_path(&config.vault_blobs_dir(), user_id, id) {
        let _ = fs::remove_file(full);
    }
    Ok(())
}
