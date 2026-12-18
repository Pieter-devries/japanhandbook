use serde_json::{json, Value};

use crate::crypto::{
    aes_256_gcm_decrypt, aes_256_gcm_encrypt, base64_decode_strict, base64_encode,
    constant_time_eq, pbkdf2_sha256, random_bytes, sha256_hex, zeroize_bytes,
};

pub const DEFAULT_PBKDF2_ITERATIONS: u32 = 210_000;
const MIN_PBKDF2_ITERATIONS: u32 = 100_000;
const MAX_PBKDF2_ITERATIONS: u32 = 5_000_000;

fn validate_envelope_params(env: &Value) -> Result<(&str, u32), String> {
    let alg = env
        .get("alg")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing alg".to_string())?;
    if alg != "AES-256-GCM" {
        return Err(format!("Unsupported cipher algorithm: {alg}"));
    }
    let kdf = env
        .get("kdf")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing kdf".to_string())?;
    if kdf != "PBKDF2-SHA256" {
        return Err(format!("Unsupported KDF: {kdf}"));
    }
    let kdf_salt = env
        .get("kdf_salt")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing kdf_salt".to_string())?;
    let iter_u64 = env
        .get("kdf_params")
        .and_then(|p| p.get("iterations"))
        .and_then(Value::as_u64)
        .ok_or_else(|| "Missing kdf_params.iterations".to_string())?;
    let iterations = u32::try_from(iter_u64).map_err(|_| "iterations out of range".to_string())?;
    Ok((kdf_salt, iterations))
}

fn zeroize_json_value(v: &mut Value) {
    match v {
        Value::String(s) => {
            let mut bytes = std::mem::take(s).into_bytes();
            zeroize_bytes(&mut bytes);
        }
        Value::Array(arr) => {
            for item in arr {
                zeroize_json_value(item);
            }
        }
        Value::Object(map) => {
            for (_, val) in map.iter_mut() {
                zeroize_json_value(val);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone)]
pub struct DerivedVaultKey {
    pub key: [u8; 32],
    pub kdf: String,
    pub kdf_salt: String,
    pub iterations: u32,
}

impl Drop for DerivedVaultKey {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.key);
    }
}

pub fn derive_vault_key(
    passphrase: &str,
    salt_b64: Option<&str>,
    iterations: Option<u32>,
) -> Result<DerivedVaultKey, String> {
    if passphrase.is_empty() {
        return Err("passphrase must be non-empty".to_string());
    }
    let iters = iterations.unwrap_or(DEFAULT_PBKDF2_ITERATIONS);
    if !(MIN_PBKDF2_ITERATIONS..=MAX_PBKDF2_ITERATIONS).contains(&iters) {
        return Err(format!(
            "iterations must be between {MIN_PBKDF2_ITERATIONS} and {MAX_PBKDF2_ITERATIONS}"
        ));
    }

    let (salt_bytes, resolved_salt_b64) = match salt_b64 {
        Some(s) => {
            let decoded = base64_decode_strict(s)?;
            if decoded.len() < 16 || decoded.len() > 128 {
                return Err("salt_b64 must decode to between 16 and 128 bytes".to_string());
            }
            (decoded, s.to_string())
        }
        None => {
            let bytes = random_bytes(16)?;
            let b64 = base64_encode(&bytes);
            (bytes, b64)
        }
    };

    let mut derived = pbkdf2_sha256(passphrase.as_bytes(), &salt_bytes, iters, 32)?;
    let mut key = [0u8; 32];
    key.copy_from_slice(&derived);
    zeroize_bytes(&mut derived);

    Ok(DerivedVaultKey {
        key,
        kdf: "PBKDF2-SHA256".to_string(),
        kdf_salt: resolved_salt_b64,
        iterations: iters,
    })
}

pub fn encrypt_vault_json(
    key_material: &DerivedVaultKey,
    obj: &Value,
    aad: Option<&str>,
    key_version: i64,
) -> Result<Value, String> {
    let mut serialized = serde_json::to_vec(obj).map_err(|e| e.to_string())?;
    let iv = random_bytes(12)?;
    let aad_bytes = aad.map(str::as_bytes);
    let enc_res = aes_256_gcm_encrypt(&key_material.key, &iv, aad_bytes, &serialized);
    zeroize_bytes(&mut serialized);
    let (ciphertext, tag) = enc_res?;

    Ok(json!({
        "alg": "AES-256-GCM",
        "kdf": key_material.kdf,
        "kdf_salt": key_material.kdf_salt,
        "kdf_params": { "iterations": key_material.iterations },
        "iv": base64_encode(&iv),
        "auth_tag": base64_encode(&tag),
        "aad": aad,
        "key_version": key_version,
        "ciphertext": base64_encode(&ciphertext),
    }))
}

pub fn decrypt_vault_json(passphrase: &str, item_or_envelope: &Value) -> Result<Value, String> {
    let env = if item_or_envelope.get("ciphertext").is_some() {
        item_or_envelope
    } else if let Some(inner) = item_or_envelope.get("crypto_envelope") {
        inner
    } else {
        return Err("Missing crypto_envelope or ciphertext".to_string());
    };

    let (kdf_salt, iterations) = validate_envelope_params(env)?;
    let aad_str = env
        .get("aad")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing aad".to_string())?;
    if aad_str != "jh-vault-v1" && aad_str != "jlg-vault-v1" {
        return Err(format!("Unexpected vault item aad: {aad_str}"));
    }

    let derived = derive_vault_key(passphrase, Some(kdf_salt), Some(iterations))?;

    let iv = base64_decode_strict(
        env.get("iv")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing iv".to_string())?,
    )?;
    let tag = base64_decode_strict(
        env.get("auth_tag")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing auth_tag".to_string())?,
    )?;
    let ciphertext = base64_decode_strict(
        env.get("ciphertext")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing ciphertext".to_string())?,
    )?;

    let mut plaintext =
        aes_256_gcm_decrypt(&derived.key, &iv, Some(aad_str.as_bytes()), &ciphertext, &tag)?;
    let parsed =
        serde_json::from_slice(&plaintext).map_err(|e| format!("Invalid decrypted JSON: {e}"));
    zeroize_bytes(&mut plaintext);
    parsed
}

pub fn encrypt_vault_document(
    key_material: &DerivedVaultKey,
    filename: &str,
    mime_type: &str,
    notes: &str,
    content_bytes: &[u8],
) -> Result<Value, String> {
    let doc_aad = "jh-vault-doc-v1";
    let meta_aad = "jh-vault-doc-meta-v1";

    let blob_iv = random_bytes(12)?;
    let (blob_ct, blob_tag) =
        aes_256_gcm_encrypt(&key_material.key, &blob_iv, Some(doc_aad.as_bytes()), content_bytes)?;

    let mut meta_json = serde_json::to_vec(&json!({
        "filename": filename,
        "mime_type": if mime_type.is_empty() { "application/octet-stream" } else { mime_type },
        "notes": notes,
    }))
    .map_err(|e| e.to_string())?;
    let meta_iv = random_bytes(12)?;
    let meta_res = aes_256_gcm_encrypt(
        &key_material.key,
        &meta_iv,
        Some(meta_aad.as_bytes()),
        &meta_json,
    );
    zeroize_bytes(&mut meta_json);
    let (meta_ct, meta_tag) = meta_res?;

    Ok(json!({
        "crypto_envelope": {
            "alg": "AES-256-GCM",
            "kdf": key_material.kdf,
            "kdf_salt": key_material.kdf_salt,
            "kdf_params": { "iterations": key_material.iterations },
            "iv": base64_encode(&blob_iv),
            "auth_tag": base64_encode(&blob_tag),
            "aad": doc_aad,
            "key_version": 1,
            "ciphertext_blob_b64": base64_encode(&blob_ct),
        },
        "encrypted_meta": {
            "iv": base64_encode(&meta_iv),
            "auth_tag": base64_encode(&meta_tag),
            "ciphertext_b64": base64_encode(&meta_ct),
        }
    }))
}

#[derive(Debug, Clone)]
pub struct DecryptedDocument {
    pub meta: Value,
    pub content: Vec<u8>,
}

impl Drop for DecryptedDocument {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.content);
        zeroize_json_value(&mut self.meta);
    }
}

pub fn decrypt_vault_document(
    passphrase: &str,
    doc_meta_response: &Value,
    encrypted_blob: &[u8],
) -> Result<DecryptedDocument, String> {
    let doc = if doc_meta_response.get("crypto_envelope").is_some() {
        doc_meta_response
    } else if let Some(inner) = doc_meta_response.get("document") {
        inner
    } else {
        return Err("Missing document crypto_envelope".to_string());
    };

    let env = doc
        .get("crypto_envelope")
        .ok_or_else(|| "Missing crypto_envelope".to_string())?;
    let enc_meta = doc
        .get("encrypted_meta")
        .ok_or_else(|| "Missing encrypted_meta".to_string())?;

    let (kdf_salt, iterations) = validate_envelope_params(env)?;
    let aad_str = env
        .get("aad")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing aad".to_string())?;
    if aad_str != "jh-vault-doc-v1" && aad_str != "jlg-vault-doc-v1" {
        return Err(format!("Unexpected vault document aad: {aad_str}"));
    }

    if let Some(expected_sha256) = doc
        .get("blob_sha256")
        .and_then(Value::as_str)
        .or_else(|| env.get("blob_sha256").and_then(Value::as_str))
    {
        let expected_norm = expected_sha256.trim().to_ascii_lowercase();
        let actual_hex = sha256_hex(encrypted_blob);
        if actual_hex.len() != expected_norm.len()
            || !constant_time_eq(actual_hex.as_bytes(), expected_norm.as_bytes())
        {
            return Err("Vault blob_sha256 integrity check failed".to_string());
        }
    }

    let derived = derive_vault_key(passphrase, Some(kdf_salt), Some(iterations))?;

    let meta_iv = base64_decode_strict(
        enc_meta
            .get("iv")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing encrypted_meta.iv".to_string())?,
    )?;
    let meta_tag = base64_decode_strict(
        enc_meta
            .get("auth_tag")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing encrypted_meta.auth_tag".to_string())?,
    )?;
    let meta_ct = base64_decode_strict(
        enc_meta
            .get("ciphertext_b64")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing encrypted_meta.ciphertext_b64".to_string())?,
    )?;

    let mut meta_plain = aes_256_gcm_decrypt(
        &derived.key,
        &meta_iv,
        Some(b"jh-vault-doc-meta-v1"),
        &meta_ct,
        &meta_tag,
    )
    .or_else(|_| {
        aes_256_gcm_decrypt(
            &derived.key,
            &meta_iv,
            Some(b"jlg-vault-doc-meta-v1"),
            &meta_ct,
            &meta_tag,
        )
    })?;
    let meta_res: Result<Value, String> =
        serde_json::from_slice(&meta_plain).map_err(|e| format!("Invalid decrypted meta: {e}"));
    zeroize_bytes(&mut meta_plain);
    let meta = meta_res?;

    let blob_iv = base64_decode_strict(
        env.get("iv")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing blob iv".to_string())?,
    )?;
    let blob_tag = base64_decode_strict(
        env.get("auth_tag")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing blob auth_tag".to_string())?,
    )?;

    let content = aes_256_gcm_decrypt(
        &derived.key,
        &blob_iv,
        Some(aad_str.as_bytes()),
        encrypted_blob,
        &blob_tag,
    )?;
    Ok(DecryptedDocument { meta, content })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_document_encrypts_with_jh_aad_and_decrypts_legacy_jlg_aad() {
        let pass = "strong-local-passphrase";
        let derived = derive_vault_key(pass, None, Some(100_000)).unwrap();
        let pkg = encrypt_vault_document(&derived, "tax.pdf", "application/pdf", "2026", b"PDFDATA")
            .unwrap();
        assert_eq!(pkg["crypto_envelope"]["aad"], "jh-vault-doc-v1");
        let blob = base64_decode_strict(
            pkg["crypto_envelope"]["ciphertext_blob_b64"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        let dec = decrypt_vault_document(pass, &pkg, &blob).unwrap();
        assert_eq!(dec.content, b"PDFDATA");
        assert_eq!(dec.meta["filename"], "tax.pdf");

        // Verify legacy jlg-vault-doc-v1 / jlg-vault-doc-meta-v1 envelope also decrypts cleanly.
        let legacy_meta_json = serde_json::to_vec(&json!({
            "filename": "old.pdf",
            "mime_type": "application/pdf",
            "notes": "legacy"
        }))
        .unwrap();
        let legacy_meta_iv = random_bytes(12).unwrap();
        let (legacy_meta_ct, legacy_meta_tag) = aes_256_gcm_encrypt(
            &derived.key,
            &legacy_meta_iv,
            Some(b"jlg-vault-doc-meta-v1"),
            &legacy_meta_json,
        )
        .unwrap();
        let legacy_blob_iv = random_bytes(12).unwrap();
        let (legacy_blob_ct, legacy_blob_tag) = aes_256_gcm_encrypt(
            &derived.key,
            &legacy_blob_iv,
            Some(b"jlg-vault-doc-v1"),
            b"LEGACY-BYTES",
        )
        .unwrap();
        let legacy_pkg = json!({
            "crypto_envelope": {
                "alg": "AES-256-GCM",
                "kdf": derived.kdf,
                "kdf_salt": derived.kdf_salt,
                "kdf_params": { "iterations": derived.iterations },
                "iv": base64_encode(&legacy_blob_iv),
                "auth_tag": base64_encode(&legacy_blob_tag),
                "aad": "jlg-vault-doc-v1",
                "key_version": 1,
            },
            "encrypted_meta": {
                "iv": base64_encode(&legacy_meta_iv),
                "auth_tag": base64_encode(&legacy_meta_tag),
                "ciphertext_b64": base64_encode(&legacy_meta_ct),
            }
        });
        let legacy_dec = decrypt_vault_document(pass, &legacy_pkg, &legacy_blob_ct).unwrap();
        assert_eq!(legacy_dec.content, b"LEGACY-BYTES");
        assert_eq!(legacy_dec.meta["filename"], "old.pdf");
    }

    #[test]
    fn decrypt_rejects_tampered_alg_kdf_iterations_aad_and_blob_sha256() {
        let pass = "strong-local-passphrase";
        let derived = derive_vault_key(pass, None, Some(100_000)).unwrap();

        let item_env =
            encrypt_vault_json(&derived, &json!({ "ward": "Minato" }), Some("jh-vault-v1"), 1)
                .unwrap();
        assert_eq!(decrypt_vault_json(pass, &item_env).unwrap()["ward"], "Minato");

        let mut bad_alg = item_env.clone();
        bad_alg["alg"] = json!("ChaCha20-Poly1305");
        assert!(decrypt_vault_json(pass, &bad_alg)
            .unwrap_err()
            .contains("Unsupported cipher algorithm"));

        let mut bad_kdf = item_env.clone();
        bad_kdf["kdf"] = json!("scrypt");
        bad_kdf.as_object_mut().unwrap().remove("kdf_params");
        assert!(decrypt_vault_json(pass, &bad_kdf)
            .unwrap_err()
            .contains("Unsupported KDF"));

        let mut missing_iters = item_env.clone();
        missing_iters["kdf_params"] = json!({});
        assert!(decrypt_vault_json(pass, &missing_iters)
            .unwrap_err()
            .contains("Missing kdf_params.iterations"));

        let mut swapped_aad = item_env.clone();
        swapped_aad["aad"] = json!("jh-vault-doc-v1");
        assert!(decrypt_vault_json(pass, &swapped_aad)
            .unwrap_err()
            .contains("Unexpected vault item aad"));

        // Document validation: swapped item aad & mismatched blob_sha256
        let doc_pkg =
            encrypt_vault_document(&derived, "res.pdf", "application/pdf", "note", b"DOCBYTES")
                .unwrap();
        let blob = base64_decode_strict(
            doc_pkg["crypto_envelope"]["ciphertext_blob_b64"]
                .as_str()
                .unwrap(),
        )
        .unwrap();

        let mut doc_swapped_aad = doc_pkg.clone();
        doc_swapped_aad["crypto_envelope"]["aad"] = json!("jh-vault-v1");
        assert!(decrypt_vault_document(pass, &doc_swapped_aad, &blob)
            .unwrap_err()
            .contains("Unexpected vault document aad"));

        let mut doc_with_good_sha = doc_pkg.clone();
        doc_with_good_sha["blob_sha256"] = json!(sha256_hex(&blob));
        assert_eq!(
            decrypt_vault_document(pass, &doc_with_good_sha, &blob)
                .unwrap()
                .content,
            b"DOCBYTES"
        );

        let mut doc_with_bad_sha = doc_pkg;
        doc_with_bad_sha["blob_sha256"] = json!("0".repeat(64));
        assert!(decrypt_vault_document(pass, &doc_with_bad_sha, &blob)
            .unwrap_err()
            .contains("blob_sha256"));
    }
}
