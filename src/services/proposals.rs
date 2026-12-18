use regex::Regex;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::sync::OnceLock;

use crate::citations::validate_citations_value;
use crate::crypto::{now_iso8601, today_ymd, uuid_v4};
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::models::{
    AuthContext, Citation, Guide, GuideScope, GuideSections, JapaneseTerm, Proposal, WorkedExample,
};
use crate::services::guides::row_to_guide;

fn slug_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").unwrap())
}

fn require_str(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    max_len: usize,
) -> ApiResult<String> {
    obj.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= max_len)
        .map(str::to_string)
        .ok_or_else(|| {
            ApiError::validation(
                format!("{field} must be a non-empty string up to {max_len} characters"),
                field,
            )
        })
}

fn normalize_str_array(
    val: Option<&Value>,
    field: &str,
    allow_empty: bool,
    max_items: usize,
    max_item_bytes: usize,
) -> ApiResult<Vec<String>> {
    let Some(v) = val else {
        if !allow_empty {
            return Err(ApiError::validation(
                format!("{field} must be a non-empty array"),
                field,
            ));
        }
        return Ok(Vec::new());
    };
    let arr = v
        .as_array()
        .ok_or_else(|| ApiError::validation(format!("{field} must be an array of strings"), field))?;
    if !allow_empty && arr.is_empty() {
        return Err(ApiError::validation(
            format!("{field} must be a non-empty array"),
            field,
        ));
    }
    if arr.len() > max_items {
        return Err(ApiError::validation(
            format!("{field} must contain at most {max_items} items"),
            field,
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let s = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ApiError::unprocessable("VALIDATION_ERROR", format!("{field} must contain non-empty strings"))
                    .with_details(json!({ "field": field, "index": idx }))
            })?;
        if s.len() > max_item_bytes {
            return Err(ApiError::unprocessable(
                "VALIDATION_ERROR",
                format!("{field} entry exceeds {max_item_bytes} bytes"),
            )
            .with_details(json!({ "field": field, "index": idx })));
        }
        out.push(s.to_string());
    }
    Ok(out)
}

#[derive(Debug, Clone)]
struct ValidatedGuidePayload {
    title: String,
    summary: String,
    category: String,
    region: String,
    scope: GuideScope,
    topics: Vec<String>,
    japanese_terms: Vec<JapaneseTerm>,
    sections: GuideSections,
    citations: Vec<Citation>,
    last_verified_at: String,
}

impl ValidatedGuidePayload {
    fn to_json_value(&self) -> Value {
        json!({
            "title": self.title,
            "summary": self.summary,
            "category": self.category,
            "region": self.region,
            "scope": self.scope,
            "topics": self.topics,
            "japanese_terms": self.japanese_terms,
            "sections": self.sections,
            "citations": self.citations,
            "last_verified_at": self.last_verified_at,
        })
    }
}

fn validate_guide_payload(guide_val: Option<&Value>) -> ApiResult<ValidatedGuidePayload> {
    let obj = guide_val
        .and_then(Value::as_object)
        .ok_or_else(|| ApiError::validation("guide must be a JSON object", "guide"))?;

    let title = require_str(obj, "title", 200)?;
    let summary = require_str(obj, "summary", 2000)?;
    let region = require_str(obj, "region", 64)?.to_lowercase();
    if !slug_regex().is_match(&region) {
        return Err(ApiError::validation(
            "guide.region must be lowercase kebab-case",
            "guide.region",
        ));
    }

    let category = match obj.get("category") {
        None | Some(Value::Null) => "general".to_string(),
        Some(Value::String(s)) => {
            let trimmed = s.trim().to_lowercase();
            if trimmed.is_empty() || trimmed.len() > 64 || !slug_regex().is_match(&trimmed) {
                return Err(ApiError::validation(
                    "guide.category must be lowercase kebab-case",
                    "guide.category",
                ));
            }
            trimmed
        }
        _ => {
            return Err(ApiError::validation(
                "guide.category must be a string",
                "guide.category",
            ));
        }
    };

    let citations = validate_citations_value(obj.get("citations").unwrap_or(&Value::Null))?;

    let scope = match obj.get("scope") {
        None | Some(Value::Null) => GuideScope {
            country: "JP".to_string(),
            regions: vec![region.clone()],
            prefectures: vec![],
            municipalities: vec![],
            resident_types: vec![],
            life_stages: vec![],
        },
        Some(Value::Object(sc)) => {
            let country = match sc.get("country") {
                None | Some(Value::Null) => "JP".to_string(),
                _ => require_str(sc, "country", 16)?,
            };
            let regions = match sc.get("regions") {
                None => vec![region.clone()],
                v => normalize_str_array(v, "guide.scope.regions", true, 32, 120)?,
            };
            GuideScope {
                country,
                regions,
                prefectures: normalize_str_array(sc.get("prefectures"), "guide.scope.prefectures", true, 64, 120)?,
                municipalities: normalize_str_array(
                    sc.get("municipalities"),
                    "guide.scope.municipalities",
                    true,
                    64,
                    120,
                )?,
                resident_types: normalize_str_array(
                    sc.get("resident_types"),
                    "guide.scope.resident_types",
                    true,
                    32,
                    120,
                )?,
                life_stages: normalize_str_array(
                    sc.get("life_stages"),
                    "guide.scope.life_stages",
                    true,
                    32,
                    120,
                )?,
            }
        }
        _ => {
            return Err(ApiError::validation(
                "guide.scope must be an object",
                "guide.scope",
            ));
        }
    };

    let topics = normalize_str_array(obj.get("topics"), "guide.topics", false, 32, 120)?;

    let mut japanese_terms = Vec::new();
    if let Some(terms_val) = obj.get("japanese_terms") {
        let arr = terms_val.as_array().ok_or_else(|| {
            ApiError::validation("guide.japanese_terms must be an array", "guide.japanese_terms")
        })?;
        if arr.len() > 100 {
            return Err(ApiError::validation(
                "guide.japanese_terms must contain at most 100 entries",
                "guide.japanese_terms",
            ));
        }
        for (idx, item) in arr.iter().enumerate() {
            let t = item.as_object().ok_or_else(|| {
                ApiError::unprocessable("VALIDATION_ERROR", "Each japanese_terms entry must be an object")
                    .with_details(json!({ "field": "guide.japanese_terms", "index": idx }))
            })?;
            japanese_terms.push(JapaneseTerm {
                kanji: require_str(t, "kanji", 200)?,
                reading: t
                    .get("reading")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                romaji: t
                    .get("romaji")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                english: t
                    .get("english")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                search_query: t
                    .get("search_query")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                counter_phrase: t
                    .get("counter_phrase")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                counter_phrase_english: t
                    .get("counter_phrase_english")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string(),
                translations: t
                    .get("translations")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default(),
            });
        }
    }

    let sec_obj = obj
        .get("sections")
        .and_then(Value::as_object)
        .ok_or_else(|| ApiError::validation("guide.sections must be an object", "guide.sections"))?;

    let national_framework = require_str(sec_obj, "national_framework", 50_000)?;
    let local_lookup_playbook = require_str(sec_obj, "local_lookup_playbook", 50_000)?;

    let mut worked_examples = Vec::new();
    if let Some(we_val) = sec_obj.get("worked_examples") {
        let arr = we_val.as_array().ok_or_else(|| {
            ApiError::validation(
                "guide.sections.worked_examples must be an array",
                "guide.sections.worked_examples",
            )
        })?;
        if arr.len() > 40 {
            return Err(ApiError::validation(
                "guide.sections.worked_examples must contain at most 40 entries",
                "guide.sections.worked_examples",
            ));
        }
        for (idx, item) in arr.iter().enumerate() {
            let ex = item.as_object().ok_or_else(|| {
                ApiError::unprocessable(
                    "VALIDATION_ERROR",
                    "Each worked_examples entry must be an object",
                )
                .with_details(json!({ "field": "guide.sections.worked_examples", "index": idx }))
            })?;
            worked_examples.push(WorkedExample {
                municipality: require_str(ex, "municipality", 200)?,
                details: require_str(ex, "details", 20_000)?,
            });
        }
    }

    let common_traps = normalize_str_array(
        sec_obj.get("common_traps"),
        "guide.sections.common_traps",
        true,
        40,
        2000,
    )?;

    let body_markdown = match sec_obj.get("body_markdown") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.len() > 100_000 {
                return Err(ApiError::validation(
                    "guide.sections.body_markdown exceeds maximum length (100000 characters)",
                    "guide.sections.body_markdown",
                ));
            }
            trimmed.to_string()
        }
        _ => {
            return Err(ApiError::validation(
                "guide.sections.body_markdown must be a string",
                "guide.sections.body_markdown",
            ));
        }
    };

    let last_verified_at = match obj.get("last_verified_at") {
        None | Some(Value::Null) => today_ymd(),
        _ => require_str(obj, "last_verified_at", 64)?,
    };

    validate_prose_urls("guide.summary", &summary)?;
    validate_prose_urls("guide.sections.national_framework", &national_framework)?;
    validate_prose_urls("guide.sections.local_lookup_playbook", &local_lookup_playbook)?;
    validate_prose_urls("guide.sections.body_markdown", &body_markdown)?;
    for trap in &common_traps {
        validate_prose_urls("guide.sections.common_traps", trap)?;
    }
    for ex in &worked_examples {
        validate_prose_urls("guide.sections.worked_examples.details", &ex.details)?;
    }

    Ok(ValidatedGuidePayload {
        title,
        summary,
        category,
        region,
        scope,
        topics,
        japanese_terms,
        sections: GuideSections {
            national_framework,
            local_lookup_playbook,
            worked_examples,
            common_traps,
            body_markdown,
        },
        citations,
        last_verified_at,
    })
}

fn prose_url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i:https?://)[^\s<>"'()\]】）」]+"#).unwrap())
}

fn validate_prose_urls(field: &str, text: &str) -> ApiResult<()> {
    for m in prose_url_regex().find_iter(text) {
        let candidate = m
            .as_str()
            .trim_end_matches(['.', ',', ';', ':', ')', ']', '"', '\'', '!', '?']);
        if !candidate.is_empty() && !crate::citations::is_authoritative_url(candidate) {
            return Err(ApiError::unprocessable(
                "INVALID_CITATION_DOMAIN",
                format!(
                    "{field} contains a non-HTTPS or non-authoritative URL: {candidate}"
                ),
            ));
        }
    }
    Ok(())
}

const SELECT_PROPOSAL_COLS: &str =
    "id, proposal_type, target_slug, base_revision, title, rationale,
     proposed_payload_json, citations_json, status, author_user_id,
     reviewer_user_id, review_note, resulting_revision, created_at, updated_at, reviewed_at";

fn row_to_proposal(row: &rusqlite::Row<'_>) -> rusqlite::Result<Proposal> {
    let payload_str: String = row.get(6)?;
    let citations_str: String = row.get(7)?;
    Ok(Proposal {
        id: row.get(0)?,
        proposal_type: row.get(1)?,
        target_slug: row.get(2)?,
        base_revision: row.get(3)?,
        title: row.get(4)?,
        rationale: row.get(5)?,
        guide: serde_json::from_str(&payload_str).unwrap_or_else(|_| json!({})),
        citations: serde_json::from_str(&citations_str).unwrap_or_default(),
        status: row.get(8)?,
        author_user_id: row.get(9)?,
        reviewer_user_id: row.get(10)?,
        review_note: row.get(11)?,
        resulting_revision: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
        reviewed_at: row.get(15)?,
    })
}

fn assert_target_slug_compat(
    conn: &rusqlite::Connection,
    proposal_type: &str,
    target_slug: &str,
    base_revision: Option<i64>,
) -> ApiResult<()> {
    if proposal_type == "create_guide" {
        let existing: Option<String> = conn
            .query_row(
                "SELECT slug FROM guides WHERE slug = ?1",
                params![target_slug],
                |r| r.get(0),
            )
            .optional()?;
        if existing.is_some() {
            return Err(ApiError::conflict(
                "A guide with this target_slug already exists",
            ));
        }
        return Ok(());
    }

    let current_rev: Option<i64> = conn
        .query_row(
            "SELECT current_revision FROM guides WHERE slug = ?1",
            params![target_slug],
            |r| r.get(0),
        )
        .optional()?;

    let Some(curr) = current_rev else {
        return Err(ApiError::not_found("Target guide not found"));
    };

    if let Some(br) = base_revision {
        if br != curr {
            return Err(ApiError::conflict(
                "base_revision does not match current guide revision",
            ));
        }
    }
    Ok(())
}

pub fn create_proposal(db: &Db, author_user_id: &str, payload: &Value) -> ApiResult<Proposal> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;

    let proposal_type = obj
        .get("proposal_type")
        .and_then(Value::as_str)
        .filter(|s| *s == "create_guide" || *s == "update_guide")
        .ok_or_else(|| {
            ApiError::validation(
                "proposal_type must be create_guide or update_guide",
                "proposal_type",
            )
        })?;

    let target_slug = require_str(obj, "target_slug", 120)?;
    if !slug_regex().is_match(&target_slug) {
        return Err(ApiError::validation(
            "target_slug must be lowercase kebab-case alphanumeric",
            "target_slug",
        ));
    }

    let base_revision = match obj.get("base_revision") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let n = v.as_i64().filter(|n| *n >= 1).ok_or_else(|| {
                ApiError::validation("base_revision must be a positive integer", "base_revision")
            })?;
            Some(n)
        }
    };

    let title = require_str(obj, "title", 200)?;
    let rationale = require_str(obj, "rationale", 5000)?;
    let normalized_guide = validate_guide_payload(obj.get("guide"))?;

    let request_id = match obj.get("request_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        _ => Some(require_str(obj, "request_id", 100)?),
    };

    let id = uuid_v4();
    let now = now_iso8601();
    let guide_json = normalized_guide.to_json_value().to_string();
    let citations_json = serde_json::to_string(&normalized_guide.citations)
        .map_err(|_| ApiError::internal("Failed to serialize citations"))?;

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let pending_count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM change_proposals
         WHERE author_user_id = ?1 AND status IN ('pending_review', 'changes_requested')",
        params![author_user_id],
        |r| r.get(0),
    )?;
    if pending_count >= 50 {
        return Err(ApiError::unprocessable(
            "PROPOSAL_QUOTA_EXCEEDED",
            "Maximum pending proposals per user reached (50)",
        ));
    }

    assert_target_slug_compat(&tx, proposal_type, &target_slug, base_revision)?;

    let author_role: String = tx
        .query_row(
            "SELECT role FROM users WHERE id = ?1",
            params![author_user_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| "member".to_string());

    let mut can_link_now = false;
    if let Some(req_id) = &request_id {
        let req_row: Option<(String, Option<String>, String)> = tx
            .query_row(
                "SELECT status, linked_proposal_id, author_user_id FROM info_requests WHERE id = ?1",
                params![req_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((status, linked_pid, req_author_id)) = req_row else {
            return Err(ApiError::not_found("Referenced info request not found"));
        };
        if !matches!(status.as_str(), "open" | "researching") || linked_pid.is_some() {
            return Err(ApiError::conflict(format!(
                "Cannot link proposal to an info request with status {status}"
            )));
        }
        can_link_now = author_user_id == req_author_id || author_role == "maintainer";
    }

    tx.execute(
        "INSERT INTO change_proposals (
            id, proposal_type, target_slug, base_revision, title, rationale,
            proposed_payload_json, citations_json, status, author_user_id,
            reviewer_user_id, review_note, resulting_revision, created_at, updated_at, reviewed_at,
            request_id
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending_review', ?9, NULL, NULL, NULL, ?10, ?11, NULL, ?12)",
        params![
            id,
            proposal_type,
            target_slug,
            base_revision,
            title,
            rationale,
            guide_json,
            citations_json,
            author_user_id,
            now,
            now,
            request_id
        ],
    )?;

    if can_link_now {
        if let Some(req_id) = &request_id {
            tx.execute(
                "UPDATE info_requests
                 SET status = 'proposal_linked', linked_proposal_id = ?1, updated_at = ?2
                 WHERE id = ?3",
                params![id, now, req_id],
            )?;
        }
    }

    let created = tx.query_row(
        &format!("SELECT {SELECT_PROPOSAL_COLS} FROM change_proposals WHERE id = ?1"),
        params![id],
        row_to_proposal,
    )?;
    tx.commit()?;
    Ok(created)
}

pub fn list_proposals(
    db: &Db,
    status: Option<&str>,
    target_slug: Option<&str>,
    mine: bool,
    auth: Option<&AuthContext>,
) -> ApiResult<Vec<Proposal>> {
    if mine && auth.is_none() {
        return Err(ApiError::unauthorized(
            "Authentication required to list your own proposals",
        ));
    }

    let status_f = status.map(str::trim).filter(|s| !s.is_empty());
    let slug_f = target_slug.map(str::trim).filter(|s| !s.is_empty());

    let mut where_clauses: Vec<String> = Vec::new();
    let mut sql_params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(st) = status_f {
        sql_params.push(rusqlite::types::Value::Text(st.to_string()));
        where_clauses.push(format!("status = ?{}", sql_params.len()));
    }
    if let Some(sl) = slug_f {
        sql_params.push(rusqlite::types::Value::Text(sl.to_string()));
        where_clauses.push(format!("target_slug = ?{}", sql_params.len()));
    }
    if mine {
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

    let order_dir = if status_f == Some("pending_review") {
        "ASC"
    } else {
        "DESC"
    };
    let conn = db.lock();
    let mut stmt = conn.prepare(&format!(
        "SELECT {SELECT_PROPOSAL_COLS} FROM change_proposals {where_sql} ORDER BY created_at {order_dir}, id ASC LIMIT 100"
    ))?;
    let rows = stmt.query_map(rusqlite::params_from_iter(sql_params.iter()), row_to_proposal)?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn get_proposal(db: &Db, id: &str) -> ApiResult<Proposal> {
    let conn = db.lock();
    let prop = conn
        .query_row(
            &format!("SELECT {SELECT_PROPOSAL_COLS} FROM change_proposals WHERE id = ?1"),
            params![id],
            row_to_proposal,
        )
        .optional()?;
    prop.ok_or_else(|| ApiError::not_found("Proposal not found"))
}

pub fn update_proposal(
    db: &Db,
    id: &str,
    user_id: &str,
    payload: &Value,
) -> ApiResult<Proposal> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let existing = tx
        .query_row(
            &format!("SELECT {SELECT_PROPOSAL_COLS} FROM change_proposals WHERE id = ?1"),
            params![id],
            row_to_proposal,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("Proposal not found"))?;

    if existing.author_user_id != user_id {
        return Err(ApiError::forbidden(
            "Only the proposal author can update this proposal",
        ));
    }

    if existing.status != "changes_requested" {
        return Err(ApiError::conflict(
            "Only proposals with changes_requested can be edited",
        ));
    }

    let title = if obj.contains_key("title") {
        require_str(obj, "title", 200)?
    } else {
        existing.title
    };
    let rationale = if obj.contains_key("rationale") {
        require_str(obj, "rationale", 5000)?
    } else {
        existing.rationale
    };
    let base_revision = match obj.get("base_revision") {
        None => existing.base_revision,
        Some(Value::Null) => None,
        Some(v) => Some(v.as_i64().filter(|n| *n >= 1).ok_or_else(|| {
            ApiError::validation("base_revision must be a positive integer", "base_revision")
        })?),
    };

    let next_guide = if let Some(g) = obj.get("guide") {
        validate_guide_payload(Some(g))?
    } else {
        validate_guide_payload(Some(&existing.guide))?
    };

    assert_target_slug_compat(&tx, &existing.proposal_type, &existing.target_slug, base_revision)?;

    let now = now_iso8601();
    let guide_json = next_guide.to_json_value().to_string();
    let citations_json = serde_json::to_string(&next_guide.citations)
        .map_err(|_| ApiError::internal("Failed to serialize citations"))?;

    tx.execute(
        "UPDATE change_proposals
         SET base_revision = ?1, title = ?2, rationale = ?3,
             proposed_payload_json = ?4, citations_json = ?5,
             status = 'pending_review', updated_at = ?6
         WHERE id = ?7",
        params![base_revision, title, rationale, guide_json, citations_json, now, id],
    )?;

    let updated = tx.query_row(
        &format!("SELECT {SELECT_PROPOSAL_COLS} FROM change_proposals WHERE id = ?1"),
        params![id],
        row_to_proposal,
    )?;
    tx.commit()?;
    Ok(updated)
}

pub fn review_proposal(
    db: &Db,
    id: &str,
    reviewer_user_id: &str,
    payload: &Value,
) -> ApiResult<(Proposal, Option<Guide>)> {
    let obj = payload
        .as_object()
        .ok_or_else(|| ApiError::validation("Request body must be an object", "body"))?;

    let action = obj
        .get("action")
        .and_then(Value::as_str)
        .filter(|s| matches!(*s, "approve_and_merge" | "request_changes" | "reject"))
        .ok_or_else(|| {
            ApiError::validation(
                "action must be approve_and_merge, request_changes, or reject",
                "action",
            )
        })?;

    let review_note = match obj.get("review_note") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if s.len() > 2000 {
                return Err(ApiError::validation(
                    "review_note must be a string up to 2000 characters",
                    "review_note",
                ));
            }
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => {
            return Err(ApiError::validation(
                "review_note must be a string up to 2000 characters",
                "review_note",
            ));
        }
    };

    let expected_updated_at = match obj.get("expected_updated_at") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => {
            return Err(ApiError::validation(
                "expected_updated_at must be a string",
                "expected_updated_at",
            ));
        }
    };

    let mut conn = db.lock();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let proposal = tx
        .query_row(
            &format!("SELECT {SELECT_PROPOSAL_COLS} FROM change_proposals WHERE id = ?1"),
            params![id],
            row_to_proposal,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("Proposal not found"))?;

    if let Some(exp) = expected_updated_at {
        if proposal.updated_at != exp {
            return Err(ApiError::conflict(
                "Proposal was modified since you opened it; reload and re-review",
            ));
        }
    }

    if proposal.status == "merged" || proposal.status == "rejected" {
        return Err(ApiError::conflict(format!(
            "Proposal has already been {}",
            proposal.status
        )));
    }

    let now = now_iso8601();

    if action == "reject" || action == "request_changes" {
        let next_status = if action == "reject" {
            "rejected"
        } else {
            "changes_requested"
        };
        tx.execute(
            "UPDATE change_proposals
             SET status = ?1, reviewer_user_id = ?2, review_note = ?3,
                 reviewed_at = ?4, updated_at = ?5
             WHERE id = ?6",
            params![next_status, reviewer_user_id, review_note, now, now, id],
        )?;
        if action == "reject" {
            tx.execute(
                "UPDATE info_requests
                 SET status = 'open', linked_proposal_id = NULL, updated_at = ?1
                 WHERE linked_proposal_id = ?2 AND status = 'proposal_linked'",
                params![now, id],
            )?;
        }
        let updated = tx.query_row(
            &format!("SELECT {SELECT_PROPOSAL_COLS} FROM change_proposals WHERE id = ?1"),
            params![id],
            row_to_proposal,
        )?;
        tx.commit()?;
        return Ok((updated, None));
    }

    // approve_and_merge
    let proposed_guide = validate_guide_payload(Some(&proposal.guide))?;
    let scope_json = serde_json::to_string(&proposed_guide.scope)
        .map_err(|_| ApiError::internal("Failed to serialize scope"))?;
    let topics_json = serde_json::to_string(&proposed_guide.topics)
        .map_err(|_| ApiError::internal("Failed to serialize topics"))?;
    let terms_json = serde_json::to_string(&proposed_guide.japanese_terms)
        .map_err(|_| ApiError::internal("Failed to serialize japanese_terms"))?;
    let sections_json = serde_json::to_string(&proposed_guide.sections)
        .map_err(|_| ApiError::internal("Failed to serialize sections"))?;
    let citations_json = serde_json::to_string(&proposed_guide.citations)
        .map_err(|_| ApiError::internal("Failed to serialize citations"))?;

    let new_revision: i64 = if proposal.proposal_type == "create_guide" {
        let exists: Option<String> = tx
            .query_row(
                "SELECT slug FROM guides WHERE slug = ?1",
                params![proposal.target_slug],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Err(ApiError::conflict("A guide with this slug already exists"));
        }

        tx.execute(
            "INSERT INTO guides (
                slug, title, summary, category, region, scope_json, topics_json,
                japanese_terms_json, sections_json, citations_json,
                last_verified_at, current_revision, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1, ?12, ?13)",
            params![
                proposal.target_slug,
                proposed_guide.title,
                proposed_guide.summary,
                proposed_guide.category,
                proposed_guide.region,
                scope_json,
                topics_json,
                terms_json,
                sections_json,
                citations_json,
                proposed_guide.last_verified_at,
                now,
                now
            ],
        )?;
        1
    } else {
        let curr_rev: Option<i64> = tx
            .query_row(
                "SELECT current_revision FROM guides WHERE slug = ?1",
                params![proposal.target_slug],
                |r| r.get(0),
            )
            .optional()?;
        let Some(curr) = curr_rev else {
            return Err(ApiError::not_found("Target guide not found"));
        };
        if let Some(br) = proposal.base_revision {
            if br != curr {
                return Err(ApiError::conflict(
                    "base_revision does not match current guide revision",
                ));
            }
        }
        let next_rev = curr + 1;
        tx.execute(
            "UPDATE guides
             SET title = ?1, summary = ?2, category = ?3, region = ?4, scope_json = ?5,
                 topics_json = ?6, japanese_terms_json = ?7, sections_json = ?8,
                 citations_json = ?9, last_verified_at = ?10, current_revision = ?11, updated_at = ?12
             WHERE slug = ?13",
            params![
                proposed_guide.title,
                proposed_guide.summary,
                proposed_guide.category,
                proposed_guide.region,
                scope_json,
                topics_json,
                terms_json,
                sections_json,
                citations_json,
                proposed_guide.last_verified_at,
                next_rev,
                now,
                proposal.target_slug
            ],
        )?;
        next_rev
    };

    let snapshot = json!({
        "slug": proposal.target_slug,
        "title": proposed_guide.title,
        "summary": proposed_guide.summary,
        "category": proposed_guide.category,
        "region": proposed_guide.region,
        "scope": proposed_guide.scope,
        "topics": proposed_guide.topics,
        "japanese_terms": proposed_guide.japanese_terms,
        "sections": proposed_guide.sections,
        "citations": proposed_guide.citations,
        "last_verified_at": proposed_guide.last_verified_at,
        "revision": new_revision,
    });

    tx.execute(
        "INSERT INTO guide_revisions (
            id, guide_slug, revision, proposal_id, snapshot_json, merged_by_user_id, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            uuid_v4(),
            proposal.target_slug,
            new_revision,
            proposal.id,
            snapshot.to_string(),
            reviewer_user_id,
            now
        ],
    )?;

    tx.execute(
        "UPDATE change_proposals
         SET status = 'merged', resulting_revision = ?1,
             reviewer_user_id = ?2, review_note = ?3,
             reviewed_at = ?4, updated_at = ?5
         WHERE id = ?6",
        params![new_revision, reviewer_user_id, review_note, now, now, id],
    )?;

    let proposal_request_id: Option<String> = tx
        .query_row(
            "SELECT request_id FROM change_proposals WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();

    tx.execute(
        "UPDATE info_requests
         SET status = 'fulfilled',
             linked_proposal_id = COALESCE(linked_proposal_id, ?3),
             fulfilled_at = ?1,
             updated_at = ?2
         WHERE (
             linked_proposal_id = ?3
             OR (?4 IS NOT NULL AND id = ?4 AND (linked_proposal_id IS NULL OR linked_proposal_id = ?3))
         )
           AND status NOT IN ('fulfilled', 'declined')",
        params![now, now, id, proposal_request_id],
    )?;

    let updated_proposal = tx.query_row(
        &format!("SELECT {SELECT_PROPOSAL_COLS} FROM change_proposals WHERE id = ?1"),
        params![id],
        row_to_proposal,
    )?;

    let merged_guide = tx.query_row(
        "SELECT slug, title, summary, category, region, scope_json, topics_json,
                japanese_terms_json, sections_json, citations_json,
                last_verified_at, current_revision, created_at, updated_at
         FROM guides WHERE slug = ?1",
        params![proposal.target_slug],
        row_to_guide,
    )?;

    tx.commit()?;
    drop(conn);
    db.invalidate_guides_cache();
    Ok((updated_proposal, Some(merged_guide)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_valid_guide(body: &str) -> Value {
        json!({
            "title": "Sample Tax Guide",
            "summary": "Overview of official tax filings.",
            "region": "kanto",
            "category": "finance",
            "topics": ["taxes"],
            "scope": { "regions": ["kanto"] },
            "japanese_terms": [],
            "sections": {
                "national_framework": "Follow NTA instructions carefully.",
                "local_lookup_playbook": "Search city hall tax desk.",
                "worked_examples": [{ "municipality": "Shibuya", "details": "Visit ward tax counter." }],
                "common_traps": ["Deadlines: file before March 15."],
                "body_markdown": body
            },
            "citations": [{
                "url": "https://www.nta.go.jp/english/taxes/individual/incometax.htm",
                "title": "NTA Income Tax",
                "language": "en"
            }],
            "last_verified_at": "2026-12-18"
        })
    }

    #[test]
    fn validate_guide_payload_rejects_bad_prose_urls_and_allows_authoritative_https() {
        let ok = validate_guide_payload(Some(&sample_valid_guide(
            "Verify filing instructions at https://www.nta.go.jp/taxes/.",
        )));
        assert!(ok.is_ok(), "Authoritative HTTPS prose URL should pass: {ok:?}");

        for bad_url in [
            "http://www.nta.go.jp/",
            "https://jaf.or.jp/english",
            "https://evil.example/phish",
        ] {
            let err = validate_guide_payload(Some(&sample_valid_guide(&format!(
                "Check details at {bad_url}."
            ))))
            .expect_err("Expected bad prose URL to fail validation");
            assert_eq!(err.code, "INVALID_CITATION_DOMAIN", "bad_url={bad_url}");
        }

        // Also check summary, traps, and worked_examples
        let mut trap_bad = sample_valid_guide("Valid prose.");
        trap_bad["sections"]["common_traps"] = json!(["Trap: check http://www.nta.go.jp/"]);
        assert_eq!(
            validate_guide_payload(Some(&trap_bad)).unwrap_err().code,
            "INVALID_CITATION_DOMAIN"
        );

        let mut summary_bad = sample_valid_guide("Valid prose.");
        summary_bad["summary"] = json!("See https://evil.example/guide");
        assert_eq!(
            validate_guide_payload(Some(&summary_bad)).unwrap_err().code,
            "INVALID_CITATION_DOMAIN"
        );

        let mut example_bad = sample_valid_guide("Valid prose.");
        example_bad["sections"]["worked_examples"][0]["details"] = json!("See https://jaf.or.jp/x");
        assert_eq!(
            validate_guide_payload(Some(&example_bad)).unwrap_err().code,
            "INVALID_CITATION_DOMAIN"
        );
    }
}

