use regex::Regex;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::crypto::{
    base64_decode_strict, base64_encode, base64url_encode, constant_time_eq, now_iso8601,
    now_minus_minutes_iso8601, now_plus_hours_iso8601, now_plus_minutes_iso8601, random_bytes,
    scrypt_derive, sha256_hex, uuid_v4,
};
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::i18n::ReaderLang;
use crate::logger::Logger;
use crate::models::{ApiKeyMeta, AuthContext, UserPublic};
use crate::services::email;

pub const ALLOWED_API_KEY_SCOPES: &[&str] = &[
    "public:read",
    "proposals:write",
    "vault:read",
    "vault:write",
];

const SCRYPT_N: u64 = 16384;
const SCRYPT_R: u64 = 8;
const SCRYPT_P: u64 = 1;
const MAX_LOGIN_PASSWORD_BYTES: usize = 1024;
const MAX_ACTIVE_SCRYPT: usize = 2;
const MAX_QUEUED_SCRYPT: usize = 16;

struct ScryptQueueState {
    active: usize,
    waiting: usize,
}

fn scrypt_gate() -> &'static (std::sync::Mutex<ScryptQueueState>, std::sync::Condvar) {
    static GATE: OnceLock<(std::sync::Mutex<ScryptQueueState>, std::sync::Condvar)> =
        OnceLock::new();
    GATE.get_or_init(|| {
        (
            std::sync::Mutex::new(ScryptQueueState {
                active: 0,
                waiting: 0,
            }),
            std::sync::Condvar::new(),
        )
    })
}

struct ScryptPermit;

impl Drop for ScryptPermit {
    fn drop(&mut self) {
        let (lock, cvar) = scrypt_gate();
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.active = state.active.saturating_sub(1);
        cvar.notify_one();
    }
}

fn acquire_scrypt_permit() -> ApiResult<ScryptPermit> {
    let (lock, cvar) = scrypt_gate();
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    if state.active < MAX_ACTIVE_SCRYPT {
        state.active += 1;
        return Ok(ScryptPermit);
    }
    if state.waiting >= MAX_QUEUED_SCRYPT {
        return Err(
            ApiError::new(503, "AUTH_BUSY", "Authentication service busy; retry shortly")
                .with_header("Retry-After", "2"),
        );
    }
    state.waiting += 1;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        if state.active < MAX_ACTIVE_SCRYPT {
            state.waiting = state.waiting.saturating_sub(1);
            state.active += 1;
            return Ok(ScryptPermit);
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            state.waiting = state.waiting.saturating_sub(1);
            return Err(
                ApiError::new(503, "AUTH_BUSY", "Authentication service busy; retry shortly")
                    .with_header("Retry-After", "2"),
            );
        }
        let (next_state, _) = cvar
            .wait_timeout(state, deadline.saturating_duration_since(now))
            .unwrap_or_else(|e| e.into_inner());
        state = next_state;
    }
}

fn email_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[^\s@]+@[^\s@]+\.[^\s@]+$").unwrap())
}

fn hash_password_raw(password: &str) -> ApiResult<String> {
    let salt = random_bytes(16).map_err(|_| ApiError::internal("CSPRNG failure"))?;
    let derived = scrypt_derive(password.as_bytes(), &salt, SCRYPT_N, SCRYPT_R, SCRYPT_P, 64)
        .map_err(|_| ApiError::internal("Password derivation failed"))?;
    Ok(format!(
        "scrypt${SCRYPT_N}${SCRYPT_R}${SCRYPT_P}${}${}",
        base64_encode(&salt),
        base64_encode(&derived)
    ))
}

fn dummy_password_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        hash_password_raw("dummy-password-for-timing-mitigation").expect("dummy hash")
    })
}

pub fn hash_password(password: &str) -> ApiResult<String> {
    let _permit = acquire_scrypt_permit()?;
    hash_password_raw(password)
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    if password.len() > MAX_LOGIN_PASSWORD_BYTES {
        return false;
    }
    let parts: Vec<&str> = stored.split('$').collect();
    if parts.len() != 6 || parts[0] != "scrypt" {
        return false;
    }
    let (Ok(n), Ok(r), Ok(p)) = (
        parts[1].parse::<u64>(),
        parts[2].parse::<u64>(),
        parts[3].parse::<u64>(),
    ) else {
        return false;
    };
    if n < 2 || r == 0 || p == 0 {
        return false;
    }
    let (Ok(salt), Ok(expected)) = (base64_decode_strict(parts[4]), base64_decode_strict(parts[5]))
    else {
        return false;
    };
    if salt.is_empty() || expected.is_empty() {
        return false;
    }
    match scrypt_derive(password.as_bytes(), &salt, n, r, p, expected.len()) {
        Ok(derived) => constant_time_eq(&derived, &expected),
        Err(_) => false,
    }
}

fn verify_password_gated(password: &str, stored: &str) -> ApiResult<bool> {
    let _permit = acquire_scrypt_permit()?;
    Ok(verify_password(password, stored))
}

pub fn hash_token(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

fn create_session_in_tx(
    conn: &rusqlite::Connection,
    user_id: &str,
    ttl_hours: u64,
) -> ApiResult<(String, String)> {
    let raw_bytes = random_bytes(32).map_err(|_| ApiError::internal("CSPRNG failure"))?;
    let token = base64url_encode(&raw_bytes);
    let token_hash = hash_token(&token);
    let now = now_iso8601();
    let expires_at = now_plus_hours_iso8601(ttl_hours);
    let session_id = uuid_v4();

    conn.execute(
        "INSERT INTO sessions (id, user_id, token_hash, expires_at, revoked_at, created_at)
         VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
        params![session_id, user_id, token_hash, expires_at, now],
    )?;

    Ok((session_id, token))
}

fn validate_email(raw: Option<&Value>) -> ApiResult<String> {
    let s = raw
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 254 && email_regex().is_match(s))
        .ok_or_else(|| ApiError::validation("A valid email address is required", "email"))?;
    Ok(s.to_lowercase())
}

pub fn validate_email_input(raw: Option<&Value>) -> ApiResult<String> {
    validate_email(raw)
}

fn validate_password(raw: Option<&Value>) -> ApiResult<String> {
    let s = raw
        .and_then(Value::as_str)
        .filter(|s| s.len() >= 8 && s.len() <= 1024)
        .ok_or_else(|| {
            ApiError::validation("Password must be between 8 and 1024 characters", "password")
        })?;
    Ok(s.to_string())
}

fn validate_display_name(raw: Option<&Value>) -> ApiResult<Option<String>> {
    match raw {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.len() > 120 {
                return Err(ApiError::validation(
                    "display_name must be at most 120 characters",
                    "display_name",
                ));
            }
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        _ => Err(ApiError::validation(
            "display_name must be a string",
            "display_name",
        )),
    }
}

pub fn register_user(db: &Db, config: &Config, payload: &Value) -> ApiResult<(UserPublic, String)> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;
    let email = validate_email(obj.get("email"))?;
    if email.ends_with(".japanhandbook.local")
        || email.ends_with("@japanhandbook.local")
        || email.ends_with(".japanpass.local")
        || email.ends_with("@japanpass.local")
    {
        return Err(ApiError::validation(
            "Reserved internal email domain is not allowed",
            "email",
        ));
    }
    let password = validate_password(obj.get("password"))?;
    let display_name = validate_display_name(obj.get("display_name"))?;

    let password_hash = hash_password(&password)?;
    let user_id = uuid_v4();
    let now = now_iso8601();

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let existing: Option<String> = tx
        .query_row(
            "SELECT id FROM users WHERE email = ?1",
            params![email],
            |r| r.get(0),
        )
        .optional()?;
    if existing.is_some() {
        return Err(ApiError::conflict(
            "An account with this email already exists",
        ));
    }

    tx.execute(
        "INSERT INTO users (id, email, display_name, password_hash, role, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'member', ?5, ?6)",
        params![user_id, email, display_name, password_hash, now, now],
    )?;

    let (_, session_token) = create_session_in_tx(&tx, &user_id, config.session_ttl_hours)?;
    tx.commit()?;

    Ok((
        UserPublic {
            id: user_id,
            email,
            display_name,
            role: "member".to_string(),
            created_at: now,
        },
        session_token,
    ))
}

pub fn bootstrap_maintainer(
    db: &Db,
    email_raw: &str,
    password: &str,
    display_name: Option<&str>,
) -> ApiResult<UserPublic> {
    let email = validate_email(Some(&json!(email_raw)))?;
    let _ = validate_password(Some(&json!(password)))?;
    let dn = display_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let password_hash = hash_password(password)?;
    let now = now_iso8601();

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let existing: Option<(String, String)> = tx
        .query_row(
            "SELECT id, created_at FROM users WHERE email = ?1",
            params![email],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let user = if let Some((id, created_at)) = existing {
        tx.execute(
            "UPDATE users SET role = 'maintainer', password_hash = ?1, display_name = COALESCE(?2, display_name), updated_at = ?3 WHERE id = ?4",
            params![password_hash, dn, now, id],
        )?;
        tx.execute(
            "UPDATE sessions SET revoked_at = ?1 WHERE user_id = ?2 AND revoked_at IS NULL",
            params![now, id],
        )?;
        let final_dn: Option<String> = tx.query_row(
            "SELECT display_name FROM users WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        UserPublic {
            id,
            email,
            display_name: final_dn,
            role: "maintainer".to_string(),
            created_at,
        }
    } else {
        let id = uuid_v4();
        tx.execute(
            "INSERT INTO users (id, email, display_name, password_hash, role, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'maintainer', ?5, ?6)",
            params![id, email, dn, password_hash, now, now],
        )?;
        UserPublic {
            id,
            email,
            display_name: dn,
            role: "maintainer".to_string(),
            created_at: now,
        }
    };

    tx.commit()?;
    Ok(user)
}

const ACCOUNT_LOGIN_WINDOW_MS: u64 = 900_000;
const ACCOUNT_LOGIN_MAX_FAILURES: u32 = 5;
const ACCOUNT_LOGIN_MAX_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, Copy)]
struct AccountLoginBucket {
    failures: u32,
    reset_at_ms: u64,
}

pub struct AccountLoginLimiter {
    window_ms: u64,
    max_failures: u32,
    max_entries: usize,
    buckets: Mutex<HashMap<String, AccountLoginBucket>>,
}

impl Default for AccountLoginLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl AccountLoginLimiter {
    pub fn new() -> Self {
        Self {
            window_ms: ACCOUNT_LOGIN_WINDOW_MS,
            max_failures: ACCOUNT_LOGIN_MAX_FAILURES,
            max_entries: ACCOUNT_LOGIN_MAX_ENTRIES,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_window_and_limit(window_ms: u64, max_failures: u32) -> Self {
        Self {
            window_ms: window_ms.max(100),
            max_failures: max_failures.max(1),
            max_entries: ACCOUNT_LOGIN_MAX_ENTRIES,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    fn canonical_key(email: &str) -> String {
        email.trim().to_lowercase()
    }

    pub fn check_allowed(&self, email: &str) -> ApiResult<()> {
        let key = Self::canonical_key(email);
        if key.is_empty() {
            return Ok(());
        }
        let now_ms = Self::now_ms();
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get(&key).copied() {
            if entry.reset_at_ms > now_ms {
                if entry.failures >= self.max_failures {
                    let retry_after = ((entry.reset_at_ms - now_ms) / 1000).max(1);
                    let reset_epoch_secs = entry.reset_at_ms.div_ceil(1000);
                    return Err(ApiError::rate_limited(
                        retry_after,
                        self.max_failures,
                        reset_epoch_secs,
                    ));
                }
            } else {
                map.remove(&key);
            }
        }
        Ok(())
    }

    pub fn record_failure(&self, email: &str) {
        let key = Self::canonical_key(email);
        if key.is_empty() {
            return;
        }
        let now_ms = Self::now_ms();
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= self.max_entries {
            map.retain(|_, v| v.reset_at_ms > now_ms);
            if !map.contains_key(&key) && map.len() >= self.max_entries {
                let evict_count = (self.max_entries / 10).max(1);
                let mut candidates: Vec<(String, u32, u64)> = map
                    .iter()
                    .map(|(k, v)| (k.clone(), v.failures, v.reset_at_ms))
                    .collect();
                candidates.sort_by_key(|(_, count, reset_at)| (*count, *reset_at));
                for (k, _, _) in candidates.into_iter().take(evict_count) {
                    map.remove(&k);
                }
            }
        }
        let entry = map.entry(key).or_insert(AccountLoginBucket {
            failures: 0,
            reset_at_ms: now_ms.saturating_add(self.window_ms),
        });
        if entry.reset_at_ms <= now_ms {
            entry.failures = 1;
            entry.reset_at_ms = now_ms.saturating_add(self.window_ms);
        } else {
            entry.failures = entry.failures.saturating_add(1);
        }
    }

    pub fn clear(&self, email: &str) {
        let key = Self::canonical_key(email);
        if key.is_empty() {
            return;
        }
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(&key);
    }
}

pub fn login_user(db: &Db, config: &Config, payload: &Value) -> ApiResult<(UserPublic, String)> {
    login_user_with_limiter(db, config, payload, None)
}

pub fn login_user_with_limiter(
    db: &Db,
    config: &Config,
    payload: &Value,
    limiter: Option<&AccountLoginLimiter>,
) -> ApiResult<(UserPublic, String)> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("email and password are required", "body"))?;
    let email_raw = obj
        .get("email")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::validation("email and password are required", "email"))?;
    let password = obj
        .get("password")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::validation("email and password are required", "password"))?;

    let email = email_raw.trim().to_lowercase();
    if email.len() > 320 {
        return Err(ApiError::validation(
            "Email exceeds maximum length",
            "email",
        ));
    }
    if password.len() > MAX_LOGIN_PASSWORD_BYTES {
        return Err(ApiError::validation(
            "Password exceeds maximum length (1024 bytes)",
            "password",
        ));
    }
    if email.is_empty() || password.is_empty() {
        return Err(ApiError::unauthorized("Invalid email or password"));
    }

    if let Some(lim) = limiter {
        lim.check_allowed(&email)?;
    }

    let row: Option<(String, String, Option<String>, String, String, String)> = {
        let conn = db.lock();
        conn.query_row(
            "SELECT id, email, display_name, password_hash, role, created_at FROM users WHERE email = ?1",
            params![email],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?
    };

    let Some((id, email, display_name, stored_hash, role, created_at)) = row else {
        let _ = verify_password_gated(password, dummy_password_hash())?;
        if let Some(lim) = limiter {
            lim.record_failure(&email);
        }
        return Err(ApiError::unauthorized("Invalid email or password"));
    };

    if !verify_password_gated(password, &stored_hash)? {
        if let Some(lim) = limiter {
            lim.record_failure(&email);
        }
        return Err(ApiError::unauthorized("Invalid email or password"));
    }

    if let Some(lim) = limiter {
        lim.clear(&email);
    }

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let (_, session_token) = create_session_in_tx(&tx, &id, config.session_ttl_hours)?;
    tx.commit()?;

    Ok((
        UserPublic {
            id,
            email,
            display_name,
            role,
            created_at,
        },
        session_token,
    ))
}

pub fn logout_session(db: &Db, session_id: &str) -> ApiResult<()> {
    let now = now_iso8601();
    let conn = db.lock();
    conn.execute(
        "UPDATE sessions SET revoked_at = ?1 WHERE id = ?2 AND revoked_at IS NULL",
        params![now, session_id],
    )?;
    Ok(())
}

pub fn is_api_key_token(token: &str) -> bool {
    token.starts_with("jh_pat_") || token.starts_with("jlg_pat_")
}

pub fn revoke_session_by_raw_token(db: &Db, raw_token: &str) {
    let trimmed = raw_token.trim();
    if trimmed.is_empty() || is_api_key_token(trimmed) {
        return;
    }
    let token_hash = hash_token(trimmed);
    let now = now_iso8601();
    let conn = db.lock();
    let _ = conn.execute(
        "UPDATE sessions SET revoked_at = ?1 WHERE token_hash = ?2 AND revoked_at IS NULL",
        params![now, token_hash],
    );
}

pub fn create_api_key(db: &Db, user_id: &str, payload: &Value) -> ApiResult<(ApiKeyMeta, String)> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;

    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 100)
        .ok_or_else(|| {
            ApiError::validation(
                "API key name must be a non-empty string up to 100 characters",
                "name",
            )
        })?
        .to_string();

    let scopes: Vec<String> = match obj.get("scopes") {
        None => vec!["public:read".to_string(), "proposals:write".to_string()],
        Some(Value::Array(arr)) if !arr.is_empty() => {
            let mut seen = HashSet::new();
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().ok_or_else(|| {
                    ApiError::validation("scopes contains an invalid or duplicate scope", "scopes")
                })?;
                if !ALLOWED_API_KEY_SCOPES.contains(&s) || !seen.insert(s) {
                    return Err(ApiError::validation(
                        "scopes contains an invalid or duplicate scope",
                        "scopes",
                    ));
                }
                out.push(s.to_string());
            }
            out
        }
        _ => {
            return Err(ApiError::validation(
                "scopes must be a non-empty array of valid scope names",
                "scopes",
            ));
        }
    };

    let id = uuid_v4();
    let secret_bytes = random_bytes(24).map_err(|_| ApiError::internal("CSPRNG failure"))?;
    let secret_key = format!("jh_pat_{}", base64url_encode(&secret_bytes));
    let key_prefix = secret_key[..14].to_string();
    let key_hash = hash_token(&secret_key);
    let now = now_iso8601();
    let scopes_json = serde_json::to_string(&scopes)
        .map_err(|_| ApiError::internal("Failed to serialize scopes"))?;

    let conn = db.lock();
    conn.execute(
        "INSERT INTO api_keys (id, user_id, name, key_prefix, key_hash, scopes_json, last_used_at, revoked_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, NULL, ?7)",
        params![id, user_id, name, key_prefix, key_hash, scopes_json, now],
    )?;

    Ok((
        ApiKeyMeta {
            id,
            name,
            key_prefix,
            scopes,
            last_used_at: None,
            revoked_at: None,
            created_at: now,
        },
        secret_key,
    ))
}

pub fn list_api_keys(db: &Db, user_id: &str) -> ApiResult<Vec<ApiKeyMeta>> {
    let conn = db.lock();
    let mut stmt = conn.prepare(
        "SELECT id, name, key_prefix, scopes_json, last_used_at, revoked_at, created_at
         FROM api_keys
         WHERE user_id = ?1
         ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map(params![user_id], |r| {
        let scopes_json: String = r.get(3)?;
        let scopes: Vec<String> = serde_json::from_str(&scopes_json).unwrap_or_default();
        Ok(ApiKeyMeta {
            id: r.get(0)?,
            name: r.get(1)?,
            key_prefix: r.get(2)?,
            scopes,
            last_used_at: r.get(4)?,
            revoked_at: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;

    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn revoke_api_key(db: &Db, user_id: &str, key_id: &str) -> ApiResult<(String, String)> {
    let conn = db.lock();
    let existing: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT id, revoked_at FROM api_keys WHERE id = ?1 AND user_id = ?2",
            params![key_id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let Some((id, existing_revoked)) = existing else {
        return Err(ApiError::not_found("API key not found"));
    };

    let revoked_at = match existing_revoked {
        Some(ts) => ts,
        None => {
            let now = now_iso8601();
            conn.execute(
                "UPDATE api_keys SET revoked_at = ?1 WHERE id = ?2 AND user_id = ?3",
                params![now, key_id, user_id],
            )?;
            now
        }
    };

    Ok((id, revoked_at))
}

pub fn resolve_token(db: &Db, token: &str) -> Option<AuthContext> {
    if token.is_empty() {
        return None;
    }
    let token_hash = hash_token(token);
    let now_iso = now_iso8601();
    let conn = db.lock();

    if is_api_key_token(token) {
        struct ApiKeyUserRow {
            api_key_id: String,
            scopes_json: String,
            uid: String,
            email: String,
            display_name: Option<String>,
            role: String,
            created_at: String,
        }
        let row: Option<ApiKeyUserRow> = conn
            .query_row(
                "SELECT ak.id, ak.scopes_json, u.id, u.email, u.display_name, u.role, u.created_at
                 FROM api_keys ak
                 JOIN users u ON u.id = ak.user_id
                 WHERE ak.key_hash = ?1 AND ak.revoked_at IS NULL",
                params![token_hash],
                |r| {
                    Ok(ApiKeyUserRow {
                        api_key_id: r.get(0)?,
                        scopes_json: r.get(1)?,
                        uid: r.get(2)?,
                        email: r.get(3)?,
                        display_name: r.get(4)?,
                        role: r.get(5)?,
                        created_at: r.get(6)?,
                    })
                },
            )
            .optional()
            .ok()?;

        let ApiKeyUserRow {
            api_key_id,
            scopes_json,
            uid,
            email,
            display_name,
            role,
            created_at,
        } = row?;
        let _ = conn.execute(
            "UPDATE api_keys SET last_used_at = ?1 WHERE id = ?2",
            params![now_iso, api_key_id],
        );
        let scopes: Vec<String> = serde_json::from_str(&scopes_json).unwrap_or_default();
        return Some(AuthContext {
            user: UserPublic {
                id: uid,
                email,
                display_name,
                role,
                created_at,
            },
            method: "api_key".to_string(),
            session_id: None,
            api_key_id: Some(api_key_id),
            scopes,
        });
    }

    let row: Option<(String, String, String, Option<String>, String, String)> = conn
        .query_row(
            "SELECT s.id, u.id, u.email, u.display_name, u.role, u.created_at
             FROM sessions s
             JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ?1 AND s.revoked_at IS NULL AND s.expires_at > ?2",
            params![token_hash, now_iso],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()
        .ok()?;

    let (session_id, uid, email, display_name, role, created_at) = row?;
    Some(AuthContext {
        user: UserPublic {
            id: uid,
            email,
            display_name,
            role,
            created_at,
        },
        method: "session".to_string(),
        session_id: Some(session_id),
        api_key_id: None,
        scopes: vec!["*".to_string()],
    })
}

const PASSWORD_RESET_CAP_PER_WINDOW: i64 = 3;
const PASSWORD_RESET_CAP_WINDOW_MINUTES: u64 = 15;

#[derive(Debug, Clone)]
pub struct PasswordResetDispatch {
    pub token_id: String,
    pub to_email: String,
    pub reset_url: String,
    pub lang: ReaderLang,
}

fn is_non_resettable_account(user_id: &str, email: &str, role: &str, password_hash: &str) -> bool {
    role.eq_ignore_ascii_case("guest")
        || user_id.eq_ignore_ascii_case("guest")
        || user_id.starts_with("guest-")
        || email.eq_ignore_ascii_case("guest@japanhandbook.local")
        || email.eq_ignore_ascii_case("guest@japanhandbook.jp")
        || email.eq_ignore_ascii_case("guest@jlg.local")
        || email.eq_ignore_ascii_case("community-guest@japanhandbook.local")
        || email.eq_ignore_ascii_case("community-guest@japanpass.local")
        || password_hash.trim().is_empty()
        || password_hash.starts_with('!')
        || password_hash == "*"
        || password_hash.eq_ignore_ascii_case("disabled")
}

fn build_password_reset_url(config: &Config, raw_token: &str, lang: ReaderLang) -> String {
    let base = config.public_base_url.trim_end_matches('/');
    let mut url = format!("{base}/reset-password?token={raw_token}");
    if lang != ReaderLang::En {
        url.push_str("&lang=");
        url.push_str(lang.code());
    }
    url
}

pub fn prepare_password_reset(
    db: &Db,
    config: &Config,
    raw_email: &str,
    lang: ReaderLang,
) -> ApiResult<Option<PasswordResetDispatch>> {
    let norm_email = raw_email.trim().to_ascii_lowercase();
    if norm_email.is_empty() {
        return Ok(None);
    }

    let raw_bytes = random_bytes(32).map_err(|e| ApiError::internal(&e))?;
    let raw_token = base64url_encode(&raw_bytes);
    let token_hash = hash_token(&raw_token);
    let token_id = uuid_v4();
    let now = now_iso8601();
    let expires_at = now_plus_minutes_iso8601(config.password_reset_ttl_minutes);
    let window_start = now_minus_minutes_iso8601(PASSWORD_RESET_CAP_WINDOW_MINUTES);

    let mut conn = db.lock();
    let issued_to: Option<String> = {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut stmt = tx.prepare(
            "SELECT id, email, role, password_hash FROM users WHERE lower(email) = lower(?1) LIMIT 1",
        )?;
        let user_row = match stmt.query_row(params![&norm_email], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        }) {
            Ok(row) => Some(row),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(err) => return Err(err.into()),
        };
        drop(stmt);

        if let Some((user_id, email, role, password_hash)) = user_row {
            if is_non_resettable_account(&user_id, &email, &role, &password_hash) {
                None
            } else {
                tx.execute(
                    "DELETE FROM password_reset_tokens WHERE expires_at <= ?1 AND created_at < ?1",
                    params![&window_start],
                )?;

                let recent_count: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM password_reset_tokens WHERE user_id = ?1 AND created_at >= ?2",
                    params![&user_id, &window_start],
                    |row| row.get(0),
                )?;
                if recent_count >= PASSWORD_RESET_CAP_PER_WINDOW {
                    None
                } else {
                    tx.execute(
                        "UPDATE password_reset_tokens SET used_at = ?1 WHERE user_id = ?2 AND used_at IS NULL",
                        params![&now, &user_id],
                    )?;

                    tx.execute(
                        "INSERT INTO password_reset_tokens (id, user_id, token_hash, expires_at, used_at, created_at)
                         VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
                        params![&token_id, &user_id, &token_hash, &expires_at, &now],
                    )?;

                    tx.commit()?;
                    Some(email)
                }
            }
        } else {
            None
        }
    };

    Ok(issued_to.map(|to_email| PasswordResetDispatch {
        token_id,
        to_email,
        reset_url: build_password_reset_url(config, &raw_token, lang),
        lang,
    }))
}

pub fn revoke_password_reset_token(db: &Db, token_id: &str) -> ApiResult<()> {
    let conn = db.lock();
    conn.execute(
        "DELETE FROM password_reset_tokens WHERE id = ?1 AND used_at IS NULL",
        params![token_id],
    )?;
    Ok(())
}

pub fn dispatch_password_reset_email(
    db: &Db,
    config: &Config,
    logger: &Logger,
    dispatch: &PasswordResetDispatch,
) {
    match email::send_password_reset_email(
        config,
        &dispatch.to_email,
        &dispatch.reset_url,
        &dispatch.token_id,
        dispatch.lang,
    ) {
        Ok(email_id) => {
            logger.log_password_reset_dispatched(&dispatch.token_id, &email_id);
        }
        Err(reason) => {
            let _ = revoke_password_reset_token(db, &dispatch.token_id);
            logger.log_password_reset_failed(&dispatch.token_id, &reason);
        }
    }
}

pub fn request_password_reset(
    db: &Db,
    config: &Config,
    logger: &Logger,
    body: &Value,
    lang: ReaderLang,
) -> ApiResult<()> {
    if !config.email_enabled() {
        return Err(ApiError::new(
            503,
            "EMAIL_NOT_CONFIGURED",
            format!(
                "Password reset email is not configured on this server. Contact {} for assistance.",
                config.email_reply_to
            ),
        ));
    }

    let email = validate_email(body.get("email"))?;
    let Some(dispatch) = prepare_password_reset(db, config, &email, lang)? else {
        return Ok(());
    };

    dispatch_password_reset_email(db, config, logger, &dispatch);
    Ok(())
}

pub fn verify_password_reset_token(db: &Db, raw_token: &str) -> bool {
    let trimmed = raw_token.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return false;
    }

    let token_hash = hash_token(trimmed);
    let now = now_iso8601();
    let conn = db.lock();

    let mut stmt = match conn.prepare(
        "SELECT u.id, u.email, u.role, u.password_hash
         FROM password_reset_tokens t
         JOIN users u ON u.id = t.user_id
         WHERE t.token_hash = ?1 AND t.used_at IS NULL AND t.expires_at > ?2
         LIMIT 1",
    ) {
        Ok(s) => s,
        Err(_) => return false,
    };

    let row = stmt.query_row(params![&token_hash, &now], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    });

    match row {
        Ok((uid, email, role, password_hash)) => {
            !is_non_resettable_account(&uid, &email, &role, &password_hash)
        }
        Err(_) => false,
    }
}

pub fn complete_password_reset(db: &Db, body: &Value) -> ApiResult<()> {
    let raw_token = body
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if raw_token.is_empty() || raw_token.len() > 256 {
        return Err(ApiError::new(
            400,
            "INVALID_RESET_TOKEN",
            "This password reset link is invalid or has expired.",
        ));
    }

    let password = validate_password(body.get("password"))?;
    if let Some(confirm_val) = body.get("password_confirm") {
        let confirm = confirm_val.as_str().unwrap_or("");
        if confirm != password {
            return Err(ApiError::validation(
                "Passwords do not match",
                "password_confirm",
            ));
        }
    }

    // Reject unknown/expired/used reset tokens before acquiring an expensive scrypt permit.
    if !verify_password_reset_token(db, raw_token) {
        return Err(ApiError::new(
            400,
            "INVALID_RESET_TOKEN",
            "This password reset link is invalid or has expired.",
        ));
    }

    let new_hash = hash_password(&password)?;
    let token_hash = hash_token(raw_token);
    let now = now_iso8601();

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let row = {
        let mut stmt = tx.prepare(
            "SELECT t.id, u.id, u.email, u.role, u.password_hash
             FROM password_reset_tokens t
             JOIN users u ON u.id = t.user_id
             WHERE t.token_hash = ?1 AND t.used_at IS NULL AND t.expires_at > ?2
             LIMIT 1",
        )?;
        match stmt.query_row(params![&token_hash, &now], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        }) {
            Ok(v) => Some(v),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(e.into()),
        }
    };

    let Some((token_id, user_id, email, role, password_hash)) = row else {
        return Err(ApiError::new(
            400,
            "INVALID_RESET_TOKEN",
            "This password reset link is invalid or has expired.",
        ));
    };

    if is_non_resettable_account(&user_id, &email, &role, &password_hash) {
        return Err(ApiError::new(
            400,
            "INVALID_RESET_TOKEN",
            "This password reset link is invalid or has expired.",
        ));
    }

    let changed = tx.execute(
        "UPDATE password_reset_tokens
         SET used_at = ?1
         WHERE id = ?2 AND used_at IS NULL AND expires_at > ?1",
        params![&now, &token_id],
    )?;
    if changed != 1 {
        return Err(ApiError::new(
            400,
            "INVALID_RESET_TOKEN",
            "This password reset link is invalid or has expired.",
        ));
    }

    tx.execute(
        "UPDATE users SET password_hash = ?1, updated_at = ?2 WHERE id = ?3",
        params![&new_hash, &now, &user_id],
    )?;

    tx.execute(
        "UPDATE password_reset_tokens SET used_at = ?1 WHERE user_id = ?2 AND used_at IS NULL",
        params![&now, &user_id],
    )?;

    tx.execute(
        "UPDATE sessions SET revoked_at = ?1 WHERE user_id = ?2 AND revoked_at IS NULL",
        params![&now, &user_id],
    )?;

    tx.execute(
        "UPDATE api_keys SET revoked_at = ?1 WHERE user_id = ?2 AND revoked_at IS NULL",
        params![&now, &user_id],
    )?;

    tx.commit()?;
    Ok(())
}
