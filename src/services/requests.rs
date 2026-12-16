use regex::Regex;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::OnceLock;

use crate::citations::{is_authoritative_url, parse_strict_https_url};
use crate::crypto::{now_iso8601, uuid_v4};
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::models::{AuthContext, InfoRequest, SuggestedUrl};

pub const ALLOWED_REQUEST_STATUSES: &[&str] = &[
    "open",
    "researching",
    "proposal_linked",
    "fulfilled",
    "declined",
];

fn slug_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").unwrap())
}

fn require_string(obj: &serde_json::Map<String, Value>, field: &str, max_len: usize) -> ApiResult<String> {
    let s = obj
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= max_len)
        .ok_or_else(|| {
            ApiError::validation(
                format!("{field} must be a non-empty string up to {max_len} characters"),
                field,
            )
        })?;
    Ok(s.to_string())
}

fn optional_string(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    max_len: usize,
    slug_format: bool,
) -> ApiResult<Option<String>> {
    match obj.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed.len() > max_len {
                return Err(ApiError::validation(
                    format!("{field} must be at most {max_len} characters"),
                    field,
                ));
            }
            if slug_format {
                let lower = trimmed.to_lowercase();
                if !slug_regex().is_match(&lower) {
                    return Err(ApiError::validation(
                        format!("{field} must be lowercase kebab-case alphanumeric"),
                        field,
                    ));
                }
                Ok(Some(lower))
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        _ => Err(ApiError::validation(format!("{field} must be a string"), field)),
    }
}

fn validate_suggested_urls(raw: Option<&Value>) -> ApiResult<Vec<SuggestedUrl>> {
    let Some(val) = raw else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let arr = val.as_array().ok_or_else(|| {
        ApiError::validation(
            "suggested_urls must be an array of up to 10 HTTPS URLs",
            "suggested_urls",
        )
    })?;
    if arr.len() > 10 {
        return Err(ApiError::validation(
            "suggested_urls must be an array of up to 10 HTTPS URLs",
            "suggested_urls",
        ));
    }

    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let s = item.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
            ApiError::unprocessable(
                "VALIDATION_ERROR",
                "Each suggested_urls entry must be a non-empty URL string",
            )
            .with_details(json!({ "field": "suggested_urls", "index": idx }))
        })?;
        let (href, _) = parse_strict_https_url(s).map_err(|(_, msg)| {
            ApiError::unprocessable("VALIDATION_ERROR", msg)
                .with_details(json!({ "field": "suggested_urls", "index": idx }))
        })?;
        out.push(SuggestedUrl {
            is_authoritative_primary: is_authoritative_url(&href),
            url: href,
        });
    }
    Ok(out)
}

fn row_to_request(row: &rusqlite::Row<'_>, viewer_has_voted: bool) -> rusqlite::Result<InfoRequest> {
    let urls_json: String = row.get(8)?;
    let suggested_urls: Vec<SuggestedUrl> = serde_json::from_str(&urls_json).unwrap_or_default();
    Ok(InfoRequest {
        id: row.get(0)?,
        title: row.get(1)?,
        question: row.get(2)?,
        region: row.get(3)?,
        prefecture: row.get(4)?,
        municipality: row.get(5)?,
        topic: row.get(6)?,
        target_slug: row.get(7)?,
        suggested_urls,
        status: row.get(9)?,
        author_user_id: row.get(10)?,
        linked_proposal_id: row.get(11)?,
        maintainer_note: row.get(12)?,
        vote_count: row.get(13)?,
        viewer_has_voted,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        fulfilled_at: row.get(16)?,
    })
}

const SELECT_REQUEST_COLS: &str =
    "id, title, question, region, prefecture, municipality, topic, target_slug,
     suggested_urls_json, status, author_user_id, linked_proposal_id, maintainer_note,
     vote_count, created_at, updated_at, fulfilled_at";

const MAX_OPEN_INFO_REQUESTS: i64 = 500;
const MAX_GUEST_OPEN_INFO_REQUESTS: i64 = 250;
const MAX_LIST_INFO_REQUESTS: usize = 100;

pub fn create_info_request(db: &Db, author_user_id: &str, payload: &Value) -> ApiResult<InfoRequest> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;

    let title = require_string(obj, "title", 200)?;
    let question = require_string(obj, "question", 5000)?;
    let region = optional_string(obj, "region", 64, true)?.unwrap_or_else(|| "kanto".to_string());
    let prefecture = optional_string(obj, "prefecture", 64, true)?;
    let municipality = optional_string(obj, "municipality", 80, true)?;
    let topic = optional_string(obj, "topic", 64, true)?;
    let target_slug = optional_string(obj, "target_slug", 120, true)?;
    let suggested_urls = validate_suggested_urls(obj.get("suggested_urls"))?;
    let urls_json = serde_json::to_string(&suggested_urls)
        .map_err(|_| ApiError::internal("Failed to serialize suggested_urls"))?;

    let id = uuid_v4();
    let now = now_iso8601();

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let open_count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM info_requests WHERE status = 'open'",
        [],
        |r| r.get(0),
    )?;
    if open_count >= MAX_OPEN_INFO_REQUESTS {
        return Err(ApiError::unprocessable(
            "REQUEST_QUEUE_FULL",
            format!("Open request queue has reached capacity ({MAX_OPEN_INFO_REQUESTS})"),
        ));
    }

    let is_guest_author: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id = ?1 AND lower(email) IN ('community-guest@japanhandbook.local', 'community-guest@japanpass.local'))",
        params![author_user_id],
        |r| r.get(0),
    )?;
    if is_guest_author {
        let guest_open_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM info_requests WHERE status = 'open' AND author_user_id = ?1",
            params![author_user_id],
            |r| r.get(0),
        )?;
        if guest_open_count >= MAX_GUEST_OPEN_INFO_REQUESTS {
            return Err(ApiError::unprocessable(
                "REQUEST_QUEUE_FULL",
                format!("Anonymous open request queue has reached capacity ({MAX_GUEST_OPEN_INFO_REQUESTS}); sign in to submit further requests"),
            ));
        }
    }

    if let Some(slug) = &target_slug {
        let exists: Option<String> = tx
            .query_row("SELECT slug FROM guides WHERE slug = ?1", params![slug], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            return Err(ApiError::not_found("Referenced target_slug guide not found"));
        }
    }

    tx.execute(
        "INSERT INTO info_requests (
            id, title, question, region, prefecture, municipality, topic,
            target_slug, suggested_urls_json, status, author_user_id,
            linked_proposal_id, maintainer_note, vote_count,
            created_at, updated_at, fulfilled_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'open', ?10, NULL, NULL, 1, ?11, ?12, NULL)",
        params![
            id,
            title,
            question,
            region,
            prefecture,
            municipality,
            topic,
            target_slug,
            urls_json,
            author_user_id,
            now,
            now
        ],
    )?;

    tx.execute(
        "INSERT INTO info_request_votes (request_id, user_id, created_at) VALUES (?1, ?2, ?3)",
        params![id, author_user_id, now],
    )?;

    let created = tx.query_row(
        &format!("SELECT {SELECT_REQUEST_COLS} FROM info_requests WHERE id = ?1"),
        params![id],
        |r| row_to_request(r, true),
    )?;
    tx.commit()?;
    Ok(created)
}

#[derive(Default)]
pub struct RequestFilters {
    pub status: Option<String>,
    pub region: Option<String>,
    pub prefecture: Option<String>,
    pub topic: Option<String>,
    pub target_slug: Option<String>,
    pub q: Option<String>,
    pub mine: bool,
    pub sort: Option<String>,
}

pub fn list_info_requests(
    db: &Db,
    filters: &RequestFilters,
    auth: Option<&AuthContext>,
) -> ApiResult<Vec<InfoRequest>> {
    if filters.mine && auth.is_none() {
        return Err(ApiError::unauthorized(
            "Authentication required to list your own requests",
        ));
    }

    let order_sql = match filters.sort.as_deref().map(str::trim) {
        Some("recent") => "ORDER BY created_at DESC, id ASC",
        _ => "ORDER BY vote_count DESC, created_at DESC, id ASC",
    };

    let conn = db.lock();
    let mut voted_ids: HashSet<String> = HashSet::new();
    if let Some(a) = auth {
        let mut vstmt =
            conn.prepare("SELECT request_id FROM info_request_votes WHERE user_id = ?1")?;
        let vrows = vstmt.query_map(params![a.user.id], |r| r.get::<_, String>(0))?;
        for r in vrows {
            voted_ids.insert(r?);
        }
    }

    let status_f = filters
        .status
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let region_f = filters
        .region
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let pref_f = filters
        .prefecture
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let topic_f = filters
        .topic
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let slug_f = filters
        .target_slug
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let q_f = filters
        .q
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());

    let mut where_clauses: Vec<String> = Vec::new();
    let mut sql_params: Vec<rusqlite::types::Value> = Vec::new();
    let mut push_eq_lower = |col: &str, val: Option<&String>| {
        if let Some(v) = val {
            sql_params.push(rusqlite::types::Value::Text(v.clone()));
            where_clauses.push(format!("LOWER({col}) = ?{}", sql_params.len()));
        }
    };
    push_eq_lower("status", status_f.as_ref());
    push_eq_lower("region", region_f.as_ref());
    push_eq_lower("prefecture", pref_f.as_ref());
    push_eq_lower("topic", topic_f.as_ref());
    push_eq_lower("target_slug", slug_f.as_ref());
    if filters.mine {
        if let Some(a) = auth {
            sql_params.push(rusqlite::types::Value::Text(a.user.id.clone()));
            where_clauses.push(format!("author_user_id = ?{}", sql_params.len()));
        }
    }
    let where_sql = if where_clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", where_clauses.join(" AND "))
    };
    let fetch_limit = if q_f.is_some() { 500 } else { MAX_LIST_INFO_REQUESTS };
    let sql = format!(
        "SELECT {SELECT_REQUEST_COLS} FROM info_requests {where_sql} {order_sql} LIMIT {fetch_limit}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(sql_params.iter()), |r| {
        let id: String = r.get(0)?;
        let voted = voted_ids.contains(&id);
        row_to_request(r, voted)
    })?;

    let mut out = Vec::new();
    for item_res in rows {
        let item = item_res?;
        if let Some(ref needle) = q_f {
            let haystack = format!(
                "{} {} {} {} {} {}",
                item.title,
                item.question,
                item.topic.as_deref().unwrap_or(""),
                item.prefecture.as_deref().unwrap_or(""),
                item.municipality.as_deref().unwrap_or(""),
                item.target_slug.as_deref().unwrap_or("")
            )
            .to_lowercase();
            if !haystack.contains(needle) {
                continue;
            }
        }
        out.push(item);
        if out.len() >= MAX_LIST_INFO_REQUESTS {
            break;
        }
    }

    Ok(out)
}

pub fn get_info_request(db: &Db, id: &str, auth: Option<&AuthContext>) -> ApiResult<InfoRequest> {
    let conn = db.lock();
    let voted = if let Some(a) = auth {
        conn.query_row(
            "SELECT 1 FROM info_request_votes WHERE request_id = ?1 AND user_id = ?2",
            params![id, a.user.id],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false)
    } else {
        false
    };

    let req = conn
        .query_row(
            &format!("SELECT {SELECT_REQUEST_COLS} FROM info_requests WHERE id = ?1"),
            params![id],
            |r| row_to_request(r, voted),
        )
        .optional()?;

    req.ok_or_else(|| ApiError::not_found("Information request not found"))
}

pub fn vote_info_request(
    db: &Db,
    request_id: &str,
    user_id: &str,
    payload: Option<&Value>,
) -> ApiResult<InfoRequest> {
    let action = match payload.and_then(Value::as_object).and_then(|o| o.get("action")) {
        None | Some(Value::Null) => "upvote",
        Some(Value::String(s)) if s == "upvote" || s == "remove" => s.as_str(),
        _ => return Err(ApiError::validation("action must be upvote or remove", "action")),
    };

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let exists: Option<String> = tx
        .query_row(
            "SELECT id FROM info_requests WHERE id = ?1",
            params![request_id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(ApiError::not_found("Information request not found"));
    }

    let now = now_iso8601();
    let has_vote: bool = tx
        .query_row(
            "SELECT 1 FROM info_request_votes WHERE request_id = ?1 AND user_id = ?2",
            params![request_id, user_id],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);

    if action == "upvote" && !has_vote {
        tx.execute(
            "INSERT INTO info_request_votes (request_id, user_id, created_at) VALUES (?1, ?2, ?3)",
            params![request_id, user_id, now],
        )?;
    } else if action == "remove" && has_vote {
        tx.execute(
            "DELETE FROM info_request_votes WHERE request_id = ?1 AND user_id = ?2",
            params![request_id, user_id],
        )?;
    }

    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM info_request_votes WHERE request_id = ?1",
        params![request_id],
        |r| r.get(0),
    )?;

    tx.execute(
        "UPDATE info_requests SET vote_count = ?1, updated_at = ?2 WHERE id = ?3",
        params![count, now, request_id],
    )?;

    let updated = tx.query_row(
        &format!("SELECT {SELECT_REQUEST_COLS} FROM info_requests WHERE id = ?1"),
        params![request_id],
        |r| row_to_request(r, action == "upvote"),
    )?;
    tx.commit()?;
    Ok(updated)
}

pub fn triage_info_request(db: &Db, request_id: &str, payload: &Value) -> ApiResult<InfoRequest> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;

    let status = obj
        .get("status")
        .and_then(Value::as_str)
        .filter(|s| ALLOWED_REQUEST_STATUSES.contains(s))
        .ok_or_else(|| {
            ApiError::validation(
                format!("status must be one of {}", ALLOWED_REQUEST_STATUSES.join(", ")),
                "status",
            )
        })?;

    let maintainer_note = optional_string(obj, "maintainer_note", 2000, false)?;
    let linked_proposal_id = optional_string(obj, "linked_proposal_id", 100, false)?;

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let existing: Option<(Option<String>, Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT linked_proposal_id, maintainer_note, fulfilled_at FROM info_requests WHERE id = ?1",
            params![request_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;

    let Some((existing_proposal, existing_note, existing_fulfilled)) = existing else {
        return Err(ApiError::not_found("Information request not found"));
    };

    if let Some(pid) = &linked_proposal_id {
        let p_exists: Option<String> = tx
            .query_row(
                "SELECT id FROM change_proposals WHERE id = ?1",
                params![pid],
                |r| r.get(0),
            )
            .optional()?;
        if p_exists.is_none() {
            return Err(ApiError::not_found("Linked proposal not found"));
        }
    }

    let resolved_proposal = linked_proposal_id.or(existing_proposal);
    if status == "proposal_linked" && resolved_proposal.is_none() {
        return Err(ApiError::conflict(
            "linked_proposal_id is required when setting status to proposal_linked",
        ));
    }

    let now = now_iso8601();
    let fulfilled_at = if status == "fulfilled" {
        Some(existing_fulfilled.unwrap_or_else(|| now.clone()))
    } else {
        None
    };
    let final_note = maintainer_note.or(existing_note);

    tx.execute(
        "UPDATE info_requests
         SET status = ?1, linked_proposal_id = ?2, maintainer_note = ?3,
             updated_at = ?4, fulfilled_at = ?5
         WHERE id = ?6",
        params![status, resolved_proposal, final_note, now, fulfilled_at, request_id],
    )?;

    let updated = tx.query_row(
        &format!("SELECT {SELECT_REQUEST_COLS} FROM info_requests WHERE id = ?1"),
        params![request_id],
        |r| row_to_request(r, false),
    )?;
    tx.commit()?;
    Ok(updated)
}
