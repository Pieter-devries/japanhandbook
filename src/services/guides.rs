use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::models::{Citation, Guide, GuideRevisionItem, GuideScope, GuideSections, JapaneseTerm};

const SELECT_GUIDE_COLS: &str =
    "slug, title, summary, category, region, scope_json, topics_json,
     japanese_terms_json, sections_json, citations_json,
     last_verified_at, current_revision, created_at, updated_at";

pub fn row_to_guide(row: &rusqlite::Row<'_>) -> rusqlite::Result<Guide> {
    let scope_json: String = row.get(5)?;
    let topics_json: String = row.get(6)?;
    let terms_json: String = row.get(7)?;
    let sections_json: String = row.get(8)?;
    let citations_json: String = row.get(9)?;

    let scope: GuideScope = serde_json::from_str(&scope_json).unwrap_or(GuideScope {
        country: "JP".to_string(),
        regions: vec![],
        prefectures: vec![],
        municipalities: vec![],
        resident_types: vec![],
        life_stages: vec![],
    });
    let topics: Vec<String> = serde_json::from_str(&topics_json).unwrap_or_default();
    let japanese_terms: Vec<JapaneseTerm> = serde_json::from_str(&terms_json).unwrap_or_default();
    let sections: GuideSections = serde_json::from_str(&sections_json).unwrap_or(GuideSections {
        national_framework: String::new(),
        local_lookup_playbook: String::new(),
        worked_examples: vec![],
        common_traps: vec![],
        body_markdown: String::new(),
    });
    let citations: Vec<Citation> = serde_json::from_str(&citations_json).unwrap_or_default();

    Ok(Guide {
        slug: row.get(0)?,
        title: row.get(1)?,
        summary: row.get(2)?,
        category: row.get(3)?,
        region: row.get(4)?,
        scope,
        topics,
        japanese_terms,
        sections,
        citations,
        last_verified_at: row.get(10)?,
        current_revision: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
    })
}

#[derive(Default, Debug, Clone)]
pub struct GuideFilters {
    pub region: Option<String>,
    pub prefecture: Option<String>,
    pub municipality: Option<String>,
    pub category: Option<String>,
    pub topic: Option<String>,
    pub resident_type: Option<String>,
    pub life_stage: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

fn norm(opt: &Option<String>) -> Option<String> {
    opt.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
}

fn guide_matches_query(guide: &Guide, needle: &str) -> bool {
    let mut parts: Vec<String> = vec![
        guide.slug.clone(),
        guide.title.clone(),
        guide.summary.clone(),
        guide.category.clone(),
        guide.region.clone(),
        guide.sections.national_framework.clone(),
        guide.sections.local_lookup_playbook.clone(),
        guide.sections.body_markdown.clone(),
    ];
    parts.extend(guide.topics.iter().cloned());
    parts.extend(guide.scope.prefectures.iter().cloned());
    parts.extend(guide.scope.municipalities.iter().cloned());
    parts.extend(guide.sections.common_traps.iter().cloned());
    for ex in &guide.sections.worked_examples {
        parts.push(ex.municipality.clone());
        parts.push(ex.details.clone());
    }
    for t in &guide.japanese_terms {
        parts.push(t.kanji.clone());
        parts.push(t.reading.clone());
        parts.push(t.romaji.clone());
        parts.push(t.english.clone());
        parts.push(t.search_query.clone());
        parts.push(t.counter_phrase.clone());
        parts.push(t.counter_phrase_english.clone());
    }
    for c in &guide.citations {
        parts.push(c.title.clone());
        parts.push(c.url.clone());
    }
    if parts.iter().any(|p| p.to_lowercase().contains(needle)) {
        return true;
    }
    if !needle.is_ascii() {
        for lang in [crate::i18n::ReaderLang::ZhHans, crate::i18n::ReaderLang::Ja] {
            if let Some((t, s)) = crate::i18n::localized_guide_title_summary(&guide.slug, lang) {
                if t.to_lowercase().contains(needle) || s.to_lowercase().contains(needle) {
                    return true;
                }
            }
            if let Some(gt) = crate::i18n::localized_guide_content(&guide.slug, lang) {
                if gt.title.to_lowercase().contains(needle)
                    || gt.summary.to_lowercase().contains(needle)
                    || gt.national_framework.to_lowercase().contains(needle)
                    || gt.local_lookup_playbook.to_lowercase().contains(needle)
                    || gt.body_markdown.to_lowercase().contains(needle)
                    || gt
                        .common_traps
                        .iter()
                        .any(|t| t.to_lowercase().contains(needle))
                    || gt.worked_examples.iter().any(|ex| {
                        ex.municipality.to_lowercase().contains(needle)
                            || ex.details.to_lowercase().contains(needle)
                    })
                    || gt
                        .term_meanings
                        .iter()
                        .any(|m| m.to_lowercase().contains(needle))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn guide_query_match_rank(guide: &Guide, needle: &str) -> u8 {
    if guide.title.to_lowercase().contains(needle) || guide.slug.contains(needle) {
        return 0;
    }
    if !needle.is_ascii() {
        for lang in [crate::i18n::ReaderLang::ZhHans, crate::i18n::ReaderLang::Ja] {
            if let Some((t, _)) = crate::i18n::localized_guide_title_summary(&guide.slug, lang) {
                if t.to_lowercase().contains(needle) {
                    return 0;
                }
            }
            if let Some(gt) = crate::i18n::localized_guide_content(&guide.slug, lang) {
                if gt.title.to_lowercase().contains(needle) {
                    return 0;
                }
            }
        }
    }
    if guide.summary.to_lowercase().contains(needle)
        || guide.japanese_terms.iter().any(|t| {
            t.kanji.to_lowercase().contains(needle)
                || t.romaji.to_lowercase().contains(needle)
                || t.english.to_lowercase().contains(needle)
        })
    {
        return 1;
    }
    if !needle.is_ascii() {
        for lang in [crate::i18n::ReaderLang::ZhHans, crate::i18n::ReaderLang::Ja] {
            if let Some((_, s)) = crate::i18n::localized_guide_title_summary(&guide.slug, lang) {
                if s.to_lowercase().contains(needle) {
                    return 1;
                }
            }
            if let Some(gt) = crate::i18n::localized_guide_content(&guide.slug, lang) {
                if gt.summary.to_lowercase().contains(needle) {
                    return 1;
                }
            }
        }
    }
    2
}

pub fn cached_all_guides(db: &Db) -> ApiResult<Arc<Vec<Guide>>> {
    if let Some(cached) = db.cached_guides() {
        return Ok(cached);
    }
    let guides = {
        let conn = db.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {SELECT_GUIDE_COLS} FROM guides ORDER BY category ASC, slug ASC"
        ))?;
        let rows = stmt.query_map([], row_to_guide)?;
        let mut list = Vec::with_capacity(96);
        for r in rows {
            list.push(r?);
        }
        Arc::new(list)
    };
    db.set_cached_guides(Arc::clone(&guides));
    Ok(guides)
}

pub fn list_all_guides(db: &Db) -> ApiResult<Vec<Guide>> {
    Ok((*cached_all_guides(db)?).clone())
}

pub fn list_guides(db: &Db, filters: &GuideFilters) -> ApiResult<Value> {
    let region = norm(&filters.region);
    let prefecture = norm(&filters.prefecture);
    let municipality = norm(&filters.municipality);
    let category = norm(&filters.category);
    let topic = norm(&filters.topic);
    let resident_type = norm(&filters.resident_type);
    let life_stage = norm(&filters.life_stage);
    let q = norm(&filters.q);

    let all = cached_all_guides(db)?;
    let mut matched: Vec<&Guide> = all
        .iter()
        .filter(|g| {
            if let Some(ref rg) = region {
                let in_main = g.region.to_lowercase() == *rg;
                let in_scope = g.scope.regions.iter().any(|r| r.to_lowercase() == *rg);
                if !in_main && !in_scope {
                    return false;
                }
            }
            if let Some(ref pf) = prefecture {
                if !g.scope.prefectures.iter().any(|p| p.to_lowercase() == *pf) {
                    return false;
                }
            }
            if let Some(ref mun) = municipality {
                if !g.scope.municipalities.iter().any(|m| m.to_lowercase() == *mun) {
                    return false;
                }
            }
            if let Some(ref cat) = category {
                if g.category.to_lowercase() != *cat {
                    return false;
                }
            }
            if let Some(ref tp) = topic {
                let hit = g.topics.iter().any(|t| {
                    let tl = t.to_lowercase();
                    tl == *tp || tl.split(['-', '_', ' ']).any(|seg| seg == tp)
                });
                if !hit {
                    return false;
                }
            }
            if let Some(ref rt) = resident_type {
                if !g
                    .scope
                    .resident_types
                    .iter()
                    .any(|r| r.to_lowercase() == *rt)
                {
                    return false;
                }
            }
            if let Some(ref ls) = life_stage {
                if !g.scope.life_stages.iter().any(|l| l.to_lowercase() == *ls) {
                    return false;
                }
            }
            if let Some(ref needle) = q {
                if !guide_matches_query(g, needle) {
                    return false;
                }
            }
            true
        })
        .collect();

    if let Some(ref needle) = q {
        matched.sort_by_key(|g| guide_query_match_rank(g, needle));
    }

    let total = matched.len();
    let offset = filters.offset.unwrap_or(0);
    let paginated: Vec<&Guide> = match filters.limit {
        Some(lim) => matched.into_iter().skip(offset).take(lim).collect(),
        None => matched.into_iter().skip(offset).collect(),
    };

    Ok(json!({
        "guides": paginated,
        "total": total,
        "returned": paginated.len(),
        "filters": {
            "region": region,
            "prefecture": prefecture,
            "municipality": municipality,
            "category": category,
            "topic": topic,
            "resident_type": resident_type,
            "life_stage": life_stage,
            "q": q,
            "limit": filters.limit,
            "offset": filters.offset,
        }
    }))
}

pub fn get_guide_by_slug(db: &Db, slug: &str) -> ApiResult<Guide> {
    let all = cached_all_guides(db)?;
    all.iter()
        .find(|g| g.slug == slug)
        .cloned()
        .ok_or_else(|| ApiError::not_found("Guide not found"))
}

/// Shared search-ranked guide matcher used by both `/guides?q=...` HTML and Markdown views.
pub fn search_guides_matched(db: &Db, q: &str) -> ApiResult<Vec<Guide>> {
    let all = cached_all_guides(db)?;
    let trimmed = q.trim();
    if trimmed.is_empty() {
        return Ok(all.as_ref().clone());
    }
    let limit = all.len().max(25);
    let search_res = crate::services::search::search_guides(db, trimmed, limit)?;
    let by_slug: std::collections::BTreeMap<&str, &Guide> =
        all.iter().map(|g| (g.slug.as_str(), g)).collect();
    let mut matched = Vec::new();
    if let Some(arr) = search_res.get("results").and_then(Value::as_array) {
        for item in arr {
            if let Some(slug) = item.get("slug").and_then(Value::as_str) {
                if let Some(&g) = by_slug.get(slug) {
                    matched.push(g.clone());
                }
            }
        }
    }
    Ok(matched)
}

pub fn get_guide_revisions(db: &Db, slug: &str) -> ApiResult<Value> {
    let conn = db.lock();
    let current_rev: Option<i64> = conn
        .query_row(
            "SELECT current_revision FROM guides WHERE slug = ?1",
            params![slug],
            |r| r.get(0),
        )
        .optional()?;
    let Some(current_revision) = current_rev else {
        return Err(ApiError::not_found("Guide not found"));
    };

    let mut stmt = conn.prepare(
        "SELECT revision, proposal_id, snapshot_json, created_at
         FROM guide_revisions
         WHERE guide_slug = ?1
         ORDER BY revision ASC",
    )?;
    let rows = stmt.query_map(params![slug], |r| {
        let snap_str: String = r.get(2)?;
        let snapshot: Value = serde_json::from_str(&snap_str).unwrap_or_else(|_| json!({}));
        Ok(GuideRevisionItem {
            revision: r.get(0)?,
            proposal_id: r.get(1)?,
            created_at: r.get(3)?,
            snapshot,
        })
    })?;

    let mut revisions = Vec::new();
    for item in rows {
        revisions.push(item?);
    }

    Ok(json!({
        "slug": slug,
        "current_revision": current_revision,
        "revisions": revisions,
    }))
}

pub fn get_taxonomy_and_stats(db: &Db) -> ApiResult<Value> {
    let guides = cached_all_guides(db)?;
    let mut by_category: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_region: BTreeMap<String, usize> = BTreeMap::new();
    let mut prefectures: BTreeSet<String> = BTreeSet::new();
    let mut municipalities: BTreeSet<String> = BTreeSet::new();
    let mut topics: BTreeMap<String, usize> = BTreeMap::new();
    let mut life_stages: BTreeMap<String, usize> = BTreeMap::new();
    let mut resident_types: BTreeMap<String, usize> = BTreeMap::new();
    let mut authority_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_citations = 0usize;
    let mut total_japanese_terms = 0usize;
    let mut oldest_verified: Option<String> = None;
    let mut newest_verified: Option<String> = None;

    for g in guides.iter() {
        *by_category.entry(g.category.clone()).or_insert(0) += 1;
        *by_region.entry(g.region.clone()).or_insert(0) += 1;
        for p in &g.scope.prefectures {
            prefectures.insert(p.clone());
        }
        for m in &g.scope.municipalities {
            municipalities.insert(m.clone());
        }
        for t in &g.topics {
            *topics.entry(t.clone()).or_insert(0) += 1;
        }
        for ls in &g.scope.life_stages {
            *life_stages.entry(ls.clone()).or_insert(0) += 1;
        }
        for rt in &g.scope.resident_types {
            *resident_types.entry(rt.clone()).or_insert(0) += 1;
        }
        total_citations += g.citations.len();
        total_japanese_terms += g.japanese_terms.len();
        for c in &g.citations {
            *authority_counts.entry(c.authority_type.clone()).or_insert(0) += 1;
        }
        if oldest_verified
            .as_ref()
            .map(|o| g.last_verified_at < *o)
            .unwrap_or(true)
        {
            oldest_verified = Some(g.last_verified_at.clone());
        }
        if newest_verified
            .as_ref()
            .map(|n| g.last_verified_at > *n)
            .unwrap_or(true)
        {
            newest_verified = Some(g.last_verified_at.clone());
        }
    }

    let conn = db.lock();
    let open_requests: i64 = conn.query_row(
        "SELECT COUNT(*) FROM info_requests WHERE status IN ('open', 'researching', 'proposal_linked')",
        [],
        |r| r.get(0),
    )?;
    let pending_proposals: i64 = conn.query_row(
        "SELECT COUNT(*) FROM change_proposals WHERE status IN ('pending_review', 'changes_requested')",
        [],
        |r| r.get(0),
    )?;

    Ok(json!({
        "total_guides": guides.len(),
        "total_citations": total_citations,
        "total_japanese_terms": total_japanese_terms,
        "open_info_requests": open_requests,
        "pending_proposals": pending_proposals,
        "oldest_verified_at": oldest_verified,
        "newest_verified_at": newest_verified,
        "categories": by_category,
        "regions": by_region,
        "prefectures": prefectures,
        "municipalities": municipalities,
        "topics": topics,
        "life_stages": life_stages,
        "resident_types": resident_types,
        "citation_authorities": authority_counts,
    }))
}

fn yaml_scalar(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

pub fn render_guide_markdown(guide: &Guide) -> String {
    let mut lines = vec![
        "---".to_string(),
        format!("title: {}", yaml_scalar(&guide.title)),
        format!("slug: {}", yaml_scalar(&guide.slug)),
        format!("category: {}", yaml_scalar(&guide.category)),
        format!("region: {}", yaml_scalar(&guide.region)),
        format!("revision: {}", guide.current_revision),
        format!("last_verified_at: {}", yaml_scalar(&guide.last_verified_at)),
    ];

    if guide.topics.is_empty() {
        lines.push("topics: []".to_string());
    } else {
        lines.push("topics:".to_string());
        for t in &guide.topics {
            lines.push(format!("  - {}", yaml_scalar(t)));
        }
    }

    if guide.japanese_terms.is_empty() {
        lines.push("japanese_terms: []".to_string());
    } else {
        lines.push("japanese_terms:".to_string());
        for term in &guide.japanese_terms {
            lines.push(format!("  - kanji: {}", yaml_scalar(&term.kanji)));
            lines.push(format!("    reading: {}", yaml_scalar(&term.reading)));
            lines.push(format!("    romaji: {}", yaml_scalar(&term.romaji)));
            if !term.english.is_empty() {
                lines.push(format!("    english: {}", yaml_scalar(&term.english)));
            }
            lines.push(format!("    search_query: {}", yaml_scalar(&term.search_query)));
            lines.push(format!("    counter_phrase: {}", yaml_scalar(&term.counter_phrase)));
            if !term.counter_phrase_english.is_empty() {
                lines.push(format!(
                    "    counter_phrase_english: {}",
                    yaml_scalar(&term.counter_phrase_english)
                ));
            }
        }
    }

    if guide.citations.is_empty() {
        lines.push("citations: []".to_string());
    } else {
        lines.push("citations:".to_string());
        for c in &guide.citations {
            lines.push(format!("  - url: {}", yaml_scalar(&c.url)));
            lines.push(format!("    title: {}", yaml_scalar(&c.title)));
            lines.push(format!("    authority_type: {}", yaml_scalar(&c.authority_type)));
            lines.push(format!("    language: {}", yaml_scalar(&c.language)));
        }
    }

    lines.push("---".to_string());
    lines.push(String::new());
    lines.push(format!("# {}", guide.title));
    lines.push(String::new());
    lines.push(guide.summary.clone());
    lines.push(String::new());

    lines.push("## Scope".to_string());
    lines.push(String::new());
    lines.push(format!("- **Country**: {}", guide.scope.country));
    lines.push(format!("- **Category**: {}", guide.category));
    if !guide.scope.regions.is_empty() {
        lines.push(format!("- **Regions**: {}", guide.scope.regions.join(", ")));
    }
    if !guide.scope.prefectures.is_empty() {
        lines.push(format!("- **Prefectures**: {}", guide.scope.prefectures.join(", ")));
    }
    if !guide.scope.municipalities.is_empty() {
        lines.push(format!(
            "- **Municipalities (Worked Examples)**: {}",
            guide.scope.municipalities.join(", ")
        ));
    }
    if !guide.scope.resident_types.is_empty() {
        lines.push(format!(
            "- **Resident Types**: {}",
            guide.scope.resident_types.join(", ")
        ));
    }
    if !guide.scope.life_stages.is_empty() {
        lines.push(format!(
            "- **Life Stages**: {}",
            guide.scope.life_stages.join(", ")
        ));
    }
    lines.push(String::new());

    if !guide.sections.national_framework.is_empty() {
        lines.push("## National Framework".to_string());
        lines.push(String::new());
        lines.push(guide.sections.national_framework.clone());
        lines.push(String::new());
    }

    if !guide.sections.local_lookup_playbook.is_empty() {
        lines.push("## Local Lookup Playbook".to_string());
        lines.push(String::new());
        lines.push(guide.sections.local_lookup_playbook.clone());
        lines.push(String::new());
    }

    if !guide.sections.worked_examples.is_empty() {
        lines.push("## Worked Examples".to_string());
        lines.push(String::new());
        for ex in &guide.sections.worked_examples {
            lines.push(format!("### {}", ex.municipality));
            lines.push(String::new());
            lines.push(ex.details.clone());
            lines.push(String::new());
        }
    }

    if !guide.sections.common_traps.is_empty() {
        lines.push("## Common Traps".to_string());
        lines.push(String::new());
        for trap in &guide.sections.common_traps {
            lines.push(format!("- {trap}"));
        }
        lines.push(String::new());
    }

    if !guide.japanese_terms.is_empty() {
        lines.push("## Japanese Terms & Counter Phrases".to_string());
        lines.push(String::new());
        for term in &guide.japanese_terms {
            let en = if term.english.is_empty() {
                String::new()
            } else {
                format!(" — {}", term.english)
            };
            let phrase_en = if term.counter_phrase_english.is_empty() {
                String::new()
            } else {
                format!(" (\"{}\")", term.counter_phrase_english)
            };
            lines.push(format!(
                "- **{}** ({} / *{}*){} — Search: `{}` — Counter phrase: 「{}」{}",
                term.kanji,
                term.reading,
                term.romaji,
                en,
                term.search_query,
                term.counter_phrase,
                phrase_en
            ));
        }
        lines.push(String::new());
    }

    if !guide.sections.body_markdown.is_empty() {
        lines.push("## Practical Playbook".to_string());
        lines.push(String::new());
        lines.push(guide.sections.body_markdown.clone());
        lines.push(String::new());
    }

    lines.push("## Primary Sources".to_string());
    lines.push(String::new());
    for c in &guide.citations {
        lines.push(format!(
            "- [{}]({}) (`{}`, {})",
            c.title, c.url, c.authority_type, c.language
        ));
    }
    lines.push(String::new());

    lines.join("\n")
}

pub fn render_guides_index_markdown(result: &Value) -> String {
    let total = result.get("total").and_then(Value::as_u64).unwrap_or(0);
    let mut lines = vec![
        "# JapanHandbook — Public Knowledge Base".to_string(),
        String::new(),
        format!("Total matching guides: {total}"),
        String::new(),
        "All guides are backed by authoritative `.go.jp`, `.lg.jp`, or allowlisted statutory primary sources and maintained via a pull-request editorial review workflow.".to_string(),
        String::new(),
        "## Guides".to_string(),
        String::new(),
    ];

    if let Some(guides) = result.get("guides").and_then(Value::as_array) {
        for g in guides {
            let title = g.get("title").and_then(Value::as_str).unwrap_or("");
            let slug = g.get("slug").and_then(Value::as_str).unwrap_or("");
            let category = g.get("category").and_then(Value::as_str).unwrap_or("general");
            let rev = g.get("current_revision").and_then(Value::as_i64).unwrap_or(1);
            let verified = g.get("last_verified_at").and_then(Value::as_str).unwrap_or("");
            let region = g.get("region").and_then(Value::as_str).unwrap_or("");
            let summary = g.get("summary").and_then(Value::as_str).unwrap_or("");
            let topics: Vec<&str> = g
                .get("topics")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();

            lines.push(format!("### {title}"));
            lines.push(format!(
                "- **Slug**: `{slug}` (category: `{category}`, rev {rev}, verified {verified})"
            ));
            lines.push(format!("- **Region**: {region}"));
            lines.push(format!("- **Topics**: {}", topics.join(", ")));
            lines.push(format!("- **Markdown**: `/api/v1/guides/{slug}.md`"));
            lines.push(format!("- **JSON**: `/api/v1/guides/{slug}`"));
            lines.push(format!("- **Summary**: {summary}"));
            lines.push(String::new());
        }
    }

    lines.join("\n")
}

pub fn render_llms_txt(db: &Db) -> ApiResult<String> {
    let guides = cached_all_guides(db)?;
    let mut lines = vec![
        "# JapanHandbook".to_string(),
        String::new(),
        "> Primary-source-backed knowledge base for foreign long-term residents in Japan (Kanto & Kansai; nationwide statutory law).".to_string(),
        "> Editorial model: Pull-request review workflow + Information Request Queue. Published guides change only after maintainer approval and atomic merge.".to_string(),
        "> Privacy & My Number Policy: Strictly zero-knowledge client-encrypted personal vault; Japanese My Number (Individual Number / 個人番号 / マイナンバー) is strictly prohibited in all endpoints and payloads.".to_string(),
        "> Cheap Agent Access Tip: Call `GET /api/v1/agent/fact?q=<question>&format=md` for a single-call, ~200-token verified answer with official `.go.jp`/`.lg.jp` citations, or send `Accept: text/markdown` to any `/guides/:slug`, `/areas/:slug`, or `/packets/:slug` URL, and pass `If-None-Match` for zero-byte `304 Not Modified` checks.".to_string(),
        String::new(),
        "## Public Endpoints (No Authentication Required)".to_string(),
        "- `GET /api/v1/agent/fact`: Ultra-cheap, single-call verified fact & citation endpoint (`?q=`, `?prefecture=tokyo|kanagawa|saitama|chiba|osaka|kyoto|hyogo`, `?format=json|md` or `Accept: text/markdown`)".to_string(),
        "- `GET /llms.txt`: Compact machine-readable index of all endpoints and published guides".to_string(),
        "- `GET /llms-full.txt`: Full concatenated Markdown corpus of every published guide for single-shot agent ingestion".to_string(),
        "- `GET /openapi.json`: OpenAPI 3.1 machine-readable specification".to_string(),
        "- `GET /robots.txt` & `GET /sitemap.xml`: Crawler policy and XML Sitemap 0.9 index".to_string(),
        "- `GET /api/v1/guides`: List/filter published guides (`?region=`, `?prefecture=`, `?municipality=`, `?category=`, `?topic=`, `?resident_type=`, `?life_stage=`, `?q=`, `?format=md`)".to_string(),
        "- `GET /api/v1/guides/:slug`: Get single guide as JSON (or Markdown with `Accept: text/markdown` or `?format=md`)".to_string(),
        "- `GET /api/v1/guides/:slug.md`: Direct Markdown + YAML frontmatter endpoint".to_string(),
        "- `GET /api/v1/guides/:slug/revisions`: Immutable revision history for a guide".to_string(),
        "- `GET /api/v1/meta/taxonomy`: Categories, prefectures, municipalities, topics, life stages, and citation stats".to_string(),
        "- `GET /api/v1/search`: Intent-aware & typo-correcting bilingual search (`?q=`, `?limit=`)".to_string(),
        "- `GET /api/v1/search/suggest`: Typeahead bilingual term & kanji suggestions (`?q=`, `?limit=`)".to_string(),
        "- `GET /api/v1/scam-check/categories`: Supported Japan consumer/contractor scam-check domains & sales channels".to_string(),
        "- `GET /api/v1/scam-check/templates`: Formal Japanese consumer objection & cancellation notice templates".to_string(),
        "- `POST /api/v1/scam-check/analyze`: Evidence-backed red-flag analyzer across 11 consumer, housing, moving, telecom, and employment domains".to_string(),
        "- `GET /api/v1/areas`: List 13 Kanto & Kansai Ward/City Hubs (`?pref=Tokyo|Kanagawa|Saitama|Chiba|Osaka|Kyoto|Hyogo`)".to_string(),
        "- `GET /api/v1/areas/compare`: Compare 2–4 (or `all`) Kanto & Kansai Ward/City Hubs side-by-side (`?slugs=setagaya-ku,minato-ku` or `?a=&b=&c=&d=`)".to_string(),
        "- `GET /api/v1/areas/:slug`: Single Kanto/Kansai Ward/City Hub as JSON (or Markdown via `.md` / `Accept: text/markdown`)".to_string(),
        "- `GET /api/v1/areas/:slug.md`: Compact Markdown Ward/City Hub with official `.lg.jp` sources".to_string(),
        "- `GET /api/v1/packets`: List 16 printable City Hall Counter Visit Packets".to_string(),
        "- `GET /api/v1/packets/:slug`: Single Counter Visit Packet as JSON (or Markdown via `.md` / `Accept: text/markdown`)".to_string(),
        "- `GET /api/v1/packets/:slug.md`: Compact Markdown Counter Visit Packet with checklist & Japanese phrases".to_string(),
        "- `GET /api/v1/tools`: List 10 interactive civic calculators & checkers (`POST /api/v1/tools/pr-points`, `/tax-residency`, `/moveout-cost`, `/loan-finder`, `/take-home`, `/furusato`, `/movein-cost`; `GET|POST /api/v1/tools/mail-decoder`, `/medicine-checker`, `/form-helper`)".to_string(),
        "- `POST /api/v1/tools/pr-points`: Calculate Highly Skilled Professional (HSP) points and PR eligibility".to_string(),
        "- `POST /api/v1/tools/tax-residency`: Check 5-year tax residency, overseas asset reporting, and Exit Tax".to_string(),
        "- `POST /api/v1/tools/moveout-cost`: Estimate fair rental move-out charges with 6-year wallpaper depreciation".to_string(),
        "- `POST /api/v1/tools/loan-finder`: Compare foreigner-eligible Japan loans (house, solar/reform, car, education, business) and amortization savings".to_string(),
        "- `POST /api/v1/tools/take-home`: Estimate FY2025/FY2026 net salary or freelance take-home pay, social insurance, Year-2 Resident Tax lag, and safe Furusato Nozei caps".to_string(),
        "- `POST /api/v1/tools/furusato`: Calculate FY2025/FY2026 Furusato Nozei donation ceilings (Quick Estimate or 4-box Gensen Slip 源泉徴収票), mortgage spillover, medical/iDeCo/RSU adjustments, remaining room, and One-Stop vs. Kakutei Shinkoku rules (including the ¥20M cutoff)".to_string(),
        "- `POST /api/v1/tools/movein-cost`: Estimate apartment move-in upfront cash, Art. 46 brokerage caps, padded fees, and UR '4 Zeros' savings".to_string(),
        "- `GET|POST /api/v1/tools/mail-decoder`: Identify Japanese envelopes, municipal notices, tax/pension bills, and delivery slips (`?q=&category=&urgency=&doc=`)".to_string(),
        "- `GET|POST /api/v1/tools/medicine-checker`: Check 47 overseas prescription & OTC medications against Japan MHLW NCD limits, bans, and Yunyu Kakunin-sho rules (`?q=&category=&verdict=&med=`)".to_string(),
        "- `GET|POST /api/v1/tools/form-helper`: Exact Western/Wareki era converter (1868-2100) and field-by-field guides for 5 recurring Japanese forms (`?western_year=&month=&day=&era=&era_year=&form=`)".to_string(),
        "- `GET /api/v1/phrases`: Search and filter all 463 Japanese civic phrasebook flashcards (`?q=&category=`)".to_string(),
        "- `GET /api/v1/calendar`: Browse verified annual and life-event Japanese civic deadlines (`?category=&kind=&q=`)".to_string(),
        "- `GET /calendar.ics`: Download RFC 5545 iCalendar (`.ics`) feed of annual resident deadlines (`?filter=&year=`)".to_string(),
        "- `GET /calendar/event/:id.ics`: Download single civic deadline `.ics` event (with optional `?date=YYYY-MM-DD` for life-event windows)".to_string(),
        "- `GET|POST /api/v1/checklist`: Build a zero-storage personalized checklist of guides, packets, tools, and urgent deadlines".to_string(),
        "- `GET /api/v1/requests`: Browse public Information Request Queue (`?status=`, `?region=`, `?topic=`, `?sort=votes|recent`)".to_string(),
        "- `GET /api/v1/proposals`: Browse public Pull-Request change proposals (`?status=`, `?target_slug=`)".to_string(),
        "- `GET /api/v1/policy/my-number`: Machine-readable My Number prohibition policy".to_string(),
        String::new(),
        "## JapanHandbook CLI for AI Agents (`japanhandbook`)".to_string(),
        "- `japanhandbook search \"<query>\"`: Intent-aware bilingual search with related Areas, Packets & Tools".to_string(),
        "- `japanhandbook guides list [--category ...] [--topic ...]` / `japanhandbook guides get <slug> --format md|json`".to_string(),
        "- `japanhandbook areas list [--prefecture Tokyo]` / `japanhandbook areas get <slug>` / `japanhandbook areas compare [--slugs setagaya-ku,minato-ku]`".to_string(),
        "- `japanhandbook packets list` / `japanhandbook packets get <slug>`".to_string(),
        "- `japanhandbook tools list`".to_string(),
        "- `japanhandbook tools pr-points --payload-json '{...}'`".to_string(),
        "- `japanhandbook tools tax-residency --payload-json '{...}'`".to_string(),
        "- `japanhandbook tools moveout-cost --payload-json '{...}'`".to_string(),
        "- `japanhandbook tools loan-finder --payload-json '{...}'`".to_string(),
        "- `japanhandbook tools take-home --payload-json '{...}'`".to_string(),
        "- `japanhandbook tools furusato --payload-json '{...}'`".to_string(),
        "- `japanhandbook tools movein-cost --payload-json '{...}'`".to_string(),
        "- `japanhandbook tools mail-decoder [--q ...] [--category ...] [--urgency ...] [--doc ...]`".to_string(),
        "- `japanhandbook tools medicine-checker [--q ...] [--category ...] [--verdict ...] [--med ...]`".to_string(),
        "- `japanhandbook tools form-helper [--western-year ...] [--month ...] [--day ...] [--era ...] [--era-year ...] [--form ...]`".to_string(),
        "- `japanhandbook phrases [--q ...] [--category ...]`".to_string(),
        "- `japanhandbook calendar [--category ...] [--kind ...] [--q ...] [--ics]`".to_string(),
        "- `japanhandbook checklist --profile-json '{...}'`".to_string(),
        "- `japanhandbook scam-check --payload-json '{...}'` / `japanhandbook scam-templates`".to_string(),
        String::new(),
        "## Authenticated & Personal Agent Endpoints (`Authorization: Bearer jh_pat_...` or `X-API-Key`)".to_string(),
        "- `POST /api/v1/requests`: Request new or updated information (`proposals:write`)".to_string(),
        "- `POST /api/v1/requests/:id/vote`: Upvote or remove vote on an info request (`proposals:write`)".to_string(),
        "- `POST /api/v1/proposals`: Submit a cited `create_guide` or `update_guide` proposal (`proposals:write`, optional `request_id`)".to_string(),
        "- `PATCH /api/v1/proposals/:id`: Revise own changes_requested proposal (`proposals:write`)".to_string(),
        "- `POST /api/v1/proposals/:id/review`: Maintainer-only review (`approve_and_merge`, `request_changes`, `reject`; optional `expected_updated_at`; session_only)".to_string(),
        "- `GET/POST/PUT/DELETE /api/v1/vault/items`: Client-side encrypted zero-knowledge PII items (`vault:read`, `vault:write`)".to_string(),
        "- `GET/POST/DELETE /api/v1/vault/documents`: Client-side encrypted zero-knowledge documents (`vault:read`, `vault:write`)".to_string(),
        String::new(),
        format!("## Published Japan Guides — Kanto & Kansai ({})", guides.len()),
    ];

    for g in guides.iter() {
        lines.push(format!(
            "- [{}](/api/v1/guides/{}.md): {} (slug: `{}`, category: `{}`, json: `/api/v1/guides/{}`, rev: {}, topics: {})",
            g.title,
            g.slug,
            g.summary,
            g.slug,
            g.category,
            g.slug,
            g.current_revision,
            g.topics.join(", ")
        ));
        for c in &g.citations {
            lines.push(format!("  - Source ({}): {}", c.language, c.url));
        }
    }
    lines.push(String::new());
    Ok(lines.join("\n"))
}

pub fn render_llms_full_txt(db: &Db) -> ApiResult<String> {
    let guides = cached_all_guides(db)?;
    let mut parts = vec![
        "# JapanHandbook — Complete Corpus (llms-full.txt)".to_string(),
        String::new(),
        format!("Total published guides: {}", guides.len()),
        "Every guide below is backed by official `.go.jp`, `.lg.jp`, or allowlisted statutory primary sources.".to_string(),
        "My Number (個人番号 / マイナンバー) is strictly prohibited on all endpoints.".to_string(),
        String::new(),
    ];

    for g in guides.iter() {
        parts.push("================================================================================".to_string());
        parts.push(render_guide_markdown(g));
    }

    Ok(parts.join("\n"))
}

pub fn render_openapi_spec() -> Value {
    let mut paths = serde_json::Map::new();
    let get_only: &[(&str, &str)] = &[
        ("/health", "Health and My Number prohibition status (rate-limit exempt)"),
        ("/robots.txt", "Crawler policy and AI agent endpoint hints"),
        ("/sitemap.xml", "XML Sitemap 0.9 of all public guides, areas, packets, and tools"),
        ("/llms.txt", "Compact agent index of endpoints and published guides"),
        ("/llms-full.txt", "Full concatenated Markdown corpus of all published guides"),
        ("/openapi.json", "Machine-readable OpenAPI 3.1 specification"),
        ("/api/v1/agent/fact", "Ultra-cheap single-call verified Japan fact lookup (JSON or Markdown with primary .go.jp/.lg.jp citations)"),
        ("/api/v1/policy/my-number", "Machine-readable strict My Number prohibition policy"),
        ("/api/v1/meta/taxonomy", "Guide categories, prefectures, municipalities, topics, life stages, and stats"),
        ("/api/v1/search", "Intent-aware, typo-correcting bilingual search with related entities and suggested terms"),
        ("/api/v1/search/suggest", "Typeahead bilingual word and Japanese kanji suggestions"),
        ("/api/v1/scam-check/categories", "List supported Japan scam-check categories and sales channels"),
        ("/api/v1/scam-check/templates", "List copyable Japanese consumer objection and cooling-off notice templates"),
        ("/api/v1/areas", "List Kanto & Kansai Ward/City Hubs with optional prefecture filter"),
        ("/api/v1/areas/compare", "Compare 2-4 (or all) Kanto & Kansai Ward/City Hubs side-by-side"),
        ("/api/v1/areas/{slug}", "Get a single Kanto/Kansai Ward/City Hub (JSON or Markdown)"),
        ("/api/v1/areas/{slug}.md", "Get a single Kanto/Kansai Ward/City Hub as compact Markdown"),
        ("/api/v1/packets", "List printable City Hall Counter Visit Packets"),
        ("/api/v1/packets/{slug}", "Get a single Counter Visit Packet (JSON or Markdown)"),
        ("/api/v1/packets/{slug}.md", "Get a single Counter Visit Packet as compact Markdown"),
        ("/api/v1/tools", "List interactive civic calculators and checkers"),
        ("/api/v1/phrases", "Search and filter all 463 Japanese civic phrasebook flashcards"),
        ("/api/v1/calendar", "List and filter annual and life-event resident civic deadlines"),
        ("/calendar.ics", "Download RFC 5545 iCalendar (.ics) feed of annual Japanese civic deadlines"),
        ("/calendar/event/{id}.ics", "Download single civic deadline RFC 5545 .ics event (supports ?date=YYYY-MM-DD)"),
        ("/api/v1/guides", "List and filter published guides (JSON or Markdown)"),
        ("/api/v1/guides/{slug}", "Get single guide (JSON or Markdown via Accept / ?format=md)"),
        ("/api/v1/guides/{slug}.md", "Get single guide as Markdown with YAML frontmatter"),
        ("/api/v1/guides/{slug}/revisions", "Get immutable revision snapshots for a guide"),
        ("/api/v1/requests/{id}", "Get a single information request"),
        ("/api/v1/auth/me", "Inspect authenticated user, auth method, and scopes"),
        ("/api/v1/vault/documents/{id}/blob", "Download opaque encrypted document bytes"),
    ];
    for (path, summary) in get_only {
        paths.insert((*path).to_string(), json!({ "get": { "summary": summary } }));
    }

    let post_only: &[(&str, &str)] = &[
        ("/api/v1/scam-check/analyze", "Analyze contractor quotes, solar loans, brokers, movers, telecom, job offers, and clauses for statutory red flags"),
        ("/api/v1/tools/pr-points", "Calculate Highly Skilled Professional (HSP) points and PR eligibility"),
        ("/api/v1/tools/tax-residency", "Check 5-year tax residency, overseas asset reporting, and Exit Tax"),
        ("/api/v1/tools/moveout-cost", "Estimate fair rental move-out charges with 6-year wallpaper depreciation"),
        ("/api/v1/tools/loan-finder", "Compare foreigner-eligible Japan loans (house, solar/reform, car, education, business) and amortization math"),
        ("/api/v1/tools/take-home", "Calculate FY2025/FY2026 take-home pay, social insurance, resident tax, and Furusato Nozei caps"),
        ("/api/v1/tools/furusato", "Calculate FY2025/FY2026 Furusato Nozei donation ceilings (Quick or Gensen Slip), remaining room, and One-Stop vs. Kakutei Shinkoku rules"),
        ("/api/v1/tools/movein-cost", "Estimate apartment move-in upfront costs, Art. 46 brokerage caps, and UR savings"),
        ("/api/v1/requests/{id}/vote", "Upvote or remove vote on an information request"),
        ("/api/v1/requests/{id}/triage", "Maintainer-only triage for an information request (session_only)"),
        ("/api/v1/proposals/{id}/review", "Maintainer-only review: approve_and_merge, request_changes, or reject with optional expected_updated_at concurrency lock (session_only)"),
        ("/api/v1/auth/register", "Register a new member account"),
        ("/api/v1/auth/login", "Log in and create a session token"),
        ("/api/v1/auth/logout", "Revoke active session token (session_only)"),
        ("/api/v1/auth/forgot-password", "Request a single-use password reset email"),
        ("/api/v1/auth/reset-password", "Complete password reset using a single-use token"),
    ];
    for (path, summary) in post_only {
        paths.insert((*path).to_string(), json!({ "post": { "summary": summary } }));
    }

    paths.insert(
        "/api/v1/tools/mail-decoder".to_string(),
        json!({
            "get": { "summary": "Search or decode Japanese envelopes, municipal notices, and delivery slips via query params" },
            "post": { "summary": "Search or decode Japanese envelopes, municipal notices, and delivery slips via JSON body" }
        }),
    );
    paths.insert(
        "/api/v1/tools/medicine-checker".to_string(),
        json!({
            "get": { "summary": "Check overseas Rx & OTC medications against MHLW NCD limits and Yunyu Kakunin-sho rules via query params" },
            "post": { "summary": "Check overseas Rx & OTC medications against MHLW NCD limits and Yunyu Kakunin-sho rules via JSON body" }
        }),
    );
    paths.insert(
        "/api/v1/tools/form-helper".to_string(),
        json!({
            "get": { "summary": "Convert Western/Wareki eras and inspect annotated Japanese paper-form field sheets via query params" },
            "post": { "summary": "Convert Western/Wareki eras and inspect annotated Japanese paper-form field sheets via JSON body" }
        }),
    );
    paths.insert(
        "/api/v1/checklist".to_string(),
        json!({
            "get": { "summary": "Build a zero-storage personalized resident checklist via query params" },
            "post": { "summary": "Build a zero-storage personalized resident checklist via JSON profile" }
        }),
    );
    paths.insert(
        "/api/v1/requests".to_string(),
        json!({
            "get": { "summary": "List public information requests sorted by votes or recency" },
            "post": { "summary": "Submit a structured request for new or updated guide information" }
        }),
    );
    paths.insert(
        "/api/v1/proposals".to_string(),
        json!({
            "get": { "summary": "List public pull-request change proposals" },
            "post": { "summary": "Submit a cited create_guide or update_guide proposal (optionally linking request_id)" }
        }),
    );
    paths.insert(
        "/api/v1/proposals/{id}".to_string(),
        json!({
            "get": { "summary": "Get a single change proposal" },
            "patch": { "summary": "Revise author's own changes_requested proposal" }
        }),
    );
    paths.insert(
        "/api/v1/api-keys".to_string(),
        json!({
            "get": { "summary": "List caller's Personal API Keys (session_only, no secrets leaked)" },
            "post": { "summary": "Create a scoped jh_pat_... Personal API Key (session_only)" }
        }),
    );
    paths.insert(
        "/api/v1/api-keys/{id}".to_string(),
        json!({ "delete": { "summary": "Revoke a Personal API Key (session_only)" } }),
    );
    paths.insert(
        "/api/v1/vault/items".to_string(),
        json!({
            "get": { "summary": "List caller's zero-knowledge encrypted PII items" },
            "post": { "summary": "Store a client-side AES-256-GCM encrypted PII item" }
        }),
    );
    paths.insert(
        "/api/v1/vault/items/{id}".to_string(),
        json!({
            "get": { "summary": "Retrieve an encrypted PII item" },
            "put": { "summary": "Replace an encrypted PII item" },
            "delete": { "summary": "Delete an encrypted PII item" }
        }),
    );
    paths.insert(
        "/api/v1/vault/documents".to_string(),
        json!({
            "get": { "summary": "List caller's zero-knowledge encrypted documents" },
            "post": { "summary": "Upload a client-side encrypted document blob and encrypted metadata" }
        }),
    );
    paths.insert(
        "/api/v1/vault/documents/{id}".to_string(),
        json!({
            "get": { "summary": "Retrieve encrypted document metadata and crypto envelope" },
            "delete": { "summary": "Delete an encrypted document and its disk blob" }
        }),
    );

    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "JapanHandbook API",
            "version": "1.0.0",
            "description": "Primary-source-backed knowledge base, ultra-cheap AI agent fact API, pull-request editorial workflow, info request queue, scam-check analyzer, and zero-knowledge personal vault for foreign long-term residents in Japan (Kanto & Kansai)."
        },
        "components": {
            "securitySchemes": {
                "BearerAuth": { "type": "http", "scheme": "bearer" },
                "ApiKeyHeader": { "type": "apiKey", "in": "header", "name": "X-API-Key" }
            }
        },
        "paths": Value::Object(paths)
    })
}

/// Crawler-friendly `robots.txt` advertising public SEO sitemap and cheap AI agent endpoints.
pub fn render_robots_txt(origin: &str) -> String {
    let base = origin.trim_end_matches('/');
    format!(
        "# JapanHandbook — Verified Civic Facts for Living in Japan (Kanto & Kansai)\n\
         # AI Agents (Claude, Gemini, etc.): For ultra-cheap, low-token verified facts:\n\
         #   GET {base}/api/v1/agent/fact?q=<question>&format=md\n\
         #   GET {base}/llms.txt\n\
         #   Or send `Accept: text/markdown` to any /guides/:slug, /areas/:slug, or /packets/:slug page.\n\
         #   Send `If-None-Match` for zero-byte 304 Not Modified revalidation.\n\
         \n\
         User-agent: *\n\
         Allow: /\n\
         Disallow: /vault\n\
         Disallow: /login\n\
         Disallow: /register\n\
         Disallow: /forgot-password\n\
         Disallow: /reset-password\n\
         Disallow: /account\n\
         Disallow: /contribute\n\
         Disallow: /review\n\
         Disallow: /set-city\n\
         Disallow: /set-lang\n\
         Disallow: /set-theme\n\
         Disallow: /api/v1/auth/\n\
         Disallow: /api/v1/vault/\n\
         \n\
         Sitemap: {base}/sitemap.xml\n"
    )
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Generates a complete XML Sitemap 0.9 of every public guide, topic, journey,
/// Kanto/Kansai area hub, counter packet, calculator, and agent index.
pub fn render_sitemap_xml(db: &Db, origin: &str) -> ApiResult<String> {
    let base = origin.trim_end_matches('/');
    let guides = cached_all_guides(db)?;
    let areas = crate::areas::all_areas();
    let packets = crate::packets::all_packets();

    let mut out = String::with_capacity(96 * 1024);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    out.push('\n');
    out.push_str(
        r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">"#,
    );
    out.push('\n');

    let push_url = |buf: &mut String, path: &str, lastmod: Option<&str>, priority: &str| {
        let abs = format!("{base}{path}");
        let abs_esc = xml_escape(&abs);
        buf.push_str("  <url><loc>");
        buf.push_str(&abs_esc);
        buf.push_str("</loc>");
        if path != "/llms.txt" {
            let ja_esc = xml_escape(&format!("{abs}?lang=ja"));
            let zh_esc = xml_escape(&format!("{abs}?lang=zh-Hans"));
            buf.push_str(&format!(
                r#"<xhtml:link rel="alternate" hreflang="x-default" href="{abs_esc}" /><xhtml:link rel="alternate" hreflang="en" href="{abs_esc}" /><xhtml:link rel="alternate" hreflang="ja" href="{ja_esc}" /><xhtml:link rel="alternate" hreflang="zh-Hans" href="{zh_esc}" />"#
            ));
        }
        if let Some(d) = lastmod.filter(|s| !s.trim().is_empty()) {
            buf.push_str("<lastmod>");
            buf.push_str(&xml_escape(d));
            buf.push_str("</lastmod>");
        }
        buf.push_str("<priority>");
        buf.push_str(priority);
        buf.push_str("</priority></url>\n");
    };

    for (path, prio) in [
        ("/", "1.0"),
        ("/guides", "0.9"),
        ("/areas", "0.9"),
        ("/areas/compare", "0.8"),
        ("/packets", "0.8"),
        ("/tools", "0.9"),
        ("/tools/take-home", "0.8"),
        ("/tools/furusato", "0.8"),
        ("/tools/movein-cost", "0.8"),
        ("/tools/moveout-cost", "0.8"),
        ("/tools/pr-points", "0.8"),
        ("/tools/tax-residency", "0.8"),
        ("/tools/loan-finder", "0.8"),
        ("/tools/mail-decoder", "0.8"),
        ("/tools/medicine-checker", "0.8"),
        ("/tools/form-helper", "0.8"),
        ("/phrases", "0.8"),
        ("/calendar", "0.8"),
        ("/checklist", "0.8"),
        ("/scam-check", "0.8"),
        ("/about", "0.7"),
        ("/developers", "0.6"),
        ("/llms.txt", "0.7"),
    ] {
        push_url(&mut out, path, None, prio);
    }

    for topic in [
        "immigration",
        "housing",
        "finance",
        "healthcare",
        "family",
        "work",
        "mobility",
        "legal-exit",
    ] {
        push_url(&mut out, &format!("/topics/{topic}"), None, "0.8");
    }

    for journey in [
        "just-moved",
        "having-a-baby",
        "buying-or-building",
        "tax-and-money",
        "changing-jobs-or-leaving",
    ] {
        push_url(&mut out, &format!("/journeys/{journey}"), None, "0.8");
    }

    for g in guides.iter() {
        push_url(
            &mut out,
            &format!("/guides/{}", g.slug),
            Some(&g.last_verified_at),
            "0.9",
        );
    }

    for a in areas {
        push_url(
            &mut out,
            &format!("/areas/{}", a.slug),
            Some(&a.last_verified_at),
            "0.8",
        );
    }

    for p in packets {
        push_url(
            &mut out,
            &format!("/packets/{}", p.slug),
            Some(&p.last_verified_at),
            "0.7",
        );
    }

    out.push_str("</urlset>\n");
    Ok(out)
}

/// Ultra-cheap, single-call, primary-cited verified fact endpoint for AI agents
/// (Claude, Gemini, ChatGPT, MCP tools). Uses the exact same Pure-Rust engines as
/// the web UI and returns minimal verified facts + official `.go.jp`/`.lg.jp` citations.
pub fn answer_agent_fact(
    db: &Db,
    query: &str,
    prefecture: Option<&str>,
) -> ApiResult<Value> {
    crate::my_number_guard::assert_no_my_number(
        "",
        &[("q".to_string(), query.to_string())],
        None,
        None,
    )?;
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let stats = get_taxonomy_and_stats(db)?;
        return Ok(json!({
            "kind": "index",
            "query": "",
            "summary": "JapanHandbook verified Japan resident facts API (Kanto & Kansai). Pass ?q=<question> (e.g. ?q=Adderall, ?q=2026, ?q=5m+salary&prefecture=osaka, ?q=Osaka+city+hall, ?q=fuzaihyo, ?q=PR+points).",
            "stats": stats,
            "endpoints": {
                "llms_txt": "/llms.txt",
                "agent_fact": "/api/v1/agent/fact?q=<query>&format=md",
                "guide_markdown": "/api/v1/guides/{slug}.md",
                "area_markdown": "/api/v1/areas/{slug}.md",
                "packet_markdown": "/api/v1/packets/{slug}.md"
            },
            "my_number_policy": "strictly_prohibited"
        }));
    }

    let low = trimmed.to_ascii_lowercase();

    // 1. Emergency numbers
    if matches!(
        low.as_str(),
        "110" | "119" | "188" | "#7119" | "#8000" | "emergency" | "ambulance" | "police" | "救急" | "警察" | "緊急"
    ) {
        return Ok(json!({
            "kind": "emergency",
            "query": trimmed,
            "title": "Japan Emergency & Official Consultation Numbers",
            "facts": [
                {"number": "110", "service": "Police (emergency crimes/accidents)"},
                {"number": "119", "service": "Ambulance & Fire (free public ambulance)"},
                {"number": "#7119", "service": "24/7 Emergency Medical Consultation (Tokyo/Yokohama/Osaka/etc.)"},
                {"number": "#8000", "service": "Pediatric Nighttime Nurse Hotline"},
                {"number": "188", "service": "Consumer Affairs Hotline (scams / cooling-off)"}
            ],
            "canonical_md": "/api/v1/guides/mental-health-emergencies-ambulance-kanto.md",
            "citations": [
                {"title": "FDMA: 119 Ambulance Guide", "url": "https://www.fdma.go.jp/"},
                {"title": "CAA: Consumer Hotline 188", "url": "https://www.caa.go.jp/"}
            ],
            "my_number_policy": "strictly_prohibited"
        }));
    }

    // 2. Medicine import rules (zero-alloc &'static slice lookup)
    if low.len() >= 3 {
        let matched_med = crate::services::medicine_checker::all_medicines()
            .iter()
            .find(|m| {
                m.id.eq_ignore_ascii_case(&low)
                    || m.generic_name.to_ascii_lowercase().contains(&low)
                    || m.japanese_name.contains(trimmed)
                    || m.brand_names
                        .iter()
                        .any(|b| {
                            let bl = b.to_ascii_lowercase();
                            !bl.is_empty() && (bl.contains(&low) || low.contains(&bl))
                        })
            });
        if let Some(m) = matched_med {
            return Ok(json!({
                "kind": "medicine",
                "query": trimmed,
                "title": format!("MHLW Import Rule: {} ({})", m.generic_name, m.brand_names.join(", ")),
                "verdict": m.verdict,
                "verdict_label": m.verdict,
                "max_without_certificate": m.limit_summary,
                "action_required": m.action_required,
                "legal_basis": m.watch_out,
                "official_portal_url": m.official_portal_url,
                "canonical_url": format!("/tools/medicine-checker?med={}", m.id),
                "canonical_md": format!("/api/v1/guides/{}.md", m.related_guide_slug),
                "citations": m.citations,
                "my_number_policy": "strictly_prohibited"
            }));
        }
    }

    // 3. Kanto & Kansai City Hall / Area Hub match
    let matched_area = crate::areas::all_areas().iter().find(|a| {
        let slug_base = a.slug.split('-').next().unwrap_or(&a.slug);
        low == a.slug
            || low == slug_base
            || low.contains(&a.name.to_ascii_lowercase())
            || trimmed.contains(&a.japanese_name)
            || trimmed.contains(a.japanese_name.trim_end_matches(['市', '区']))
            || (low.contains(slug_base)
                && (low.contains("city hall")
                    || low.contains("ward")
                    || low.contains("office")
                    || low.contains("hours")
                    || low.contains("kenpo")
                    || low.contains("desk")
                    || low == format!("{slug_base} city")))
    });
    if let Some(area) = matched_area {
        let (kenpo_emp, kenpo_tot) = area.fy2026_kenpo_rates();
        return Ok(json!({
            "kind": "area",
            "query": trimmed,
            "slug": area.slug,
            "region": area.region(),
            "title": format!("{} ({}) — {} Hub", area.name, area.japanese_name, area.prefecture),
            "summary": area.summary,
            "city_hall": area.city_hall,
            "english_support": area.english_support,
            "fy2026_kyokai_kenpo": {
                "employee_rate": kenpo_emp,
                "combined_rate": kenpo_tot
            },
            "last_verified_at": area.last_verified_at,
            "canonical_md": format!("/api/v1/areas/{}.md", area.slug),
            "citations": area.citations,
            "my_number_policy": "strictly_prohibited"
        }));
    }

    // 4. FY2026 Take-Home Salary calculation (e.g. "5m salary", "800万円", "6000000 yen")
    if let Some(gross_yen) = crate::web_ui::parse_instant_salary_yen_pub(trimmed) {
        let inferred_pref = prefecture
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase)
            .or_else(|| {
                for p in ["osaka", "kyoto", "hyogo", "kanagawa", "saitama", "chiba", "tokyo"] {
                    if low.contains(p) {
                        return Some(p.to_string());
                    }
                }
                None
            })
            .unwrap_or_else(|| "tokyo".to_string());
        if let Ok(calc) = crate::services::salary_tax::calculate_take_home(&json!({
            "annual_gross_yen": gross_yen,
            "prefecture": inferred_pref,
            "employment_mode": "employee",
            "tax_year": 2026
        })) {
            return Ok(json!({
                "kind": "take_home",
                "query": trimmed,
                "title": format!("FY2026 Take-Home Estimate (¥{gross_yen}, {inferred_pref}, Employee)"),
                "summary": calc["summary"],
                "citations": calc["official_sources"],
                "canonical_url": format!("/tools/take-home?annual_gross_yen={gross_yen}&prefecture={inferred_pref}"),
                "canonical_md": "/api/v1/guides/taxes-kakutei-shinkoku-banking-kanto.md",
                "my_number_policy": "strictly_prohibited"
            }));
        }
    }

    // 5. Wareki <-> Western date conversion
    if let Some((western_year, era_name, era_ja, era_year)) =
        crate::web_ui::parse_instant_wareki_pub(trimmed)
    {
        return Ok(json!({
            "kind": "wareki",
            "query": trimmed,
            "title": format!("Wareki Conversion: {western_year} = {era_name} {era_year} ({era_ja})"),
            "western_year": western_year,
            "era": era_name,
            "era_year": era_year,
            "japanese": era_ja,
            "canonical_url": format!("/tools/form-helper?western_year={western_year}"),
            "my_number_policy": "strictly_prohibited"
        }));
    }

    // 6. Mail Decoder exact/strong match (zero-alloc &'static slice)
    if low.len() >= 4 {
        let matched_mail = crate::services::mail_decoder::all_mail_items()
            .iter()
            .find(|m| {
                m.id.eq_ignore_ascii_case(&low)
                    || m.romaji.to_ascii_lowercase().contains(&low)
                    || (!m.japanese_title.is_empty() && trimmed.contains(&m.japanese_title))
                    || m.keywords.iter().any(|k| k.eq_ignore_ascii_case(&low))
            });
        if let Some(mail) = matched_mail {
            return Ok(json!({
                "kind": "mail",
                "query": trimmed,
                "title": format!("{} ({})", mail.title, mail.japanese_title),
                "urgency": mail.urgency_label,
                "what_it_is": mail.summary,
                "action_steps": mail.action_steps,
                "canonical_url": format!("/tools/mail-decoder?doc={}", mail.id),
                "citations": mail.citations,
                "my_number_policy": "strictly_prohibited"
            }));
        }
    }

    // 7. Verified Guide Knowledge Base Lookup (top 3 guides + primary official citations)
    let search_val = crate::services::search::search_guides(db, trimmed, 3)?;
    let all_guides = cached_all_guides(db)?;
    let mut facts = Vec::new();
    if let Some(results) = search_val.get("results").and_then(Value::as_array) {
        for item in results.iter().take(3) {
            let slug = item.get("slug").and_then(Value::as_str).unwrap_or("");
            if let Some(g) = all_guides.iter().find(|x| x.slug == slug) {
                let top_traps: Vec<&str> = g
                    .sections
                    .common_traps
                    .iter()
                    .take(2)
                    .map(String::as_str)
                    .collect();
                let cites: Vec<Value> = g
                    .citations
                    .iter()
                    .map(|c| json!({"title": c.title, "url": c.url, "authority": c.authority_type}))
                    .collect();
                facts.push(json!({
                    "slug": g.slug,
                    "title": g.title,
                    "summary": g.summary,
                    "region": g.region,
                    "last_verified_at": g.last_verified_at,
                    "markdown_url": format!("/api/v1/guides/{}.md", g.slug),
                    "key_traps": top_traps,
                    "citations": cites,
                }));
            }
        }
    }

    Ok(json!({
        "kind": "guides",
        "query": trimmed,
        "total_matches": facts.len(),
        "results": facts,
        "related_areas": search_val.get("related_areas").cloned().unwrap_or_else(|| json!([])),
        "related_tools": search_val.get("related_tools").cloned().unwrap_or_else(|| json!([])),
        "my_number_policy": "strictly_prohibited"
    }))
}

/// Renders an `answer_agent_fact` JSON payload into ultra-compact Markdown (~150-400 tokens).
pub fn render_agent_fact_markdown(val: &Value) -> String {
    let kind = val.get("kind").and_then(Value::as_str).unwrap_or("guides");
    let title = val
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("JapanHandbook Verified Fact");
    let mut lines = vec![format!("# {title}"), String::new()];

    match kind {
        "emergency" => {
            if let Some(arr) = val.get("facts").and_then(Value::as_array) {
                for f in arr {
                    lines.push(format!(
                        "- **{}**: {}",
                        f["number"].as_str().unwrap_or(""),
                        f["service"].as_str().unwrap_or("")
                    ));
                }
            }
        }
        "medicine" => {
            lines.push(format!(
                "- **Verdict**: {} (`{}`)",
                val["verdict_label"].as_str().unwrap_or(""),
                val["verdict"].as_str().unwrap_or("")
            ));
            lines.push(format!(
                "- **Limit without certificate**: {}",
                val["max_without_certificate"].as_str().unwrap_or("")
            ));
            lines.push(format!(
                "- **Action**: {}",
                val["action_required"].as_str().unwrap_or("")
            ));
            lines.push(format!(
                "- **Legal basis**: {}",
                val["legal_basis"].as_str().unwrap_or("")
            ));
        }
        "area" => {
            lines.push(val["summary"].as_str().unwrap_or("").to_string());
            lines.push(String::new());
            lines.push(format!(
                "- **City Hall**: {} | {} | {} | {}",
                val["city_hall"]["name"].as_str().unwrap_or(""),
                val["city_hall"]["address"].as_str().unwrap_or(""),
                val["city_hall"]["hours"].as_str().unwrap_or(""),
                val["city_hall"]["phone"].as_str().unwrap_or("")
            ));
            lines.push(format!(
                "- **English Desk**: {} ({}) — {}",
                val["english_support"]["name"].as_str().unwrap_or(""),
                val["english_support"]["phone"].as_str().unwrap_or(""),
                val["english_support"]["details"].as_str().unwrap_or("")
            ));
            lines.push(format!(
                "- **FY2026 Kyokai Kenpo**: {} ({})",
                val["fy2026_kyokai_kenpo"]["employee_rate"].as_str().unwrap_or(""),
                val["fy2026_kyokai_kenpo"]["combined_rate"].as_str().unwrap_or("")
            ));
        }
        "take_home" => {
            let s = &val["summary"];
            lines.push(format!(
                "- **Monthly net**: ¥{}",
                s["monthly_net_yen"].as_i64().unwrap_or(0)
            ));
            lines.push(format!(
                "- **Annual net**: ¥{}",
                s["annual_net_yen"].as_i64().unwrap_or(0)
            ));
            lines.push(format!(
                "- **Furusato safe cap**: ¥{}",
                s["furusato_safe_cap_yen"].as_i64().unwrap_or(0)
            ));
        }
        "wareki" => {
            lines.push(format!(
                "- **Western**: {} <-> **Wareki**: {} {} ({})",
                val["western_year"].as_i64().unwrap_or(0),
                val["era"].as_str().unwrap_or(""),
                val["era_year"].as_i64().unwrap_or(0),
                val["japanese"].as_str().unwrap_or("")
            ));
        }
        "mail" => {
            lines.push(format!("- **Urgency**: {}", val["urgency"].as_str().unwrap_or("")));
            lines.push(format!("- **What it is**: {}", val["what_it_is"].as_str().unwrap_or("")));
            if let Some(steps) = val["action_steps"].as_array() {
                for st in steps {
                    if let Some(s) = st.as_str() {
                        lines.push(format!("- {s}"));
                    }
                }
            }
        }
        "guides" => {
            if let Some(arr) = val.get("results").and_then(Value::as_array) {
                for (idx, r) in arr.iter().enumerate() {
                    let g_title = r["title"].as_str().unwrap_or("");
                    let md_url = r["markdown_url"].as_str().unwrap_or("");
                    let summary = r["summary"].as_str().unwrap_or("");
                    if idx == 0 {
                        lines.push(format!("## {g_title} (`{md_url}`)"));
                        lines.push(summary.to_string());
                        if let Some(traps) = r["key_traps"].as_array() {
                            for t in traps.iter().take(2) {
                                if let Some(ts) = t.as_str() {
                                    let short: String = ts.chars().take(180).collect();
                                    let suffix = if ts.chars().count() > 180 { "…" } else { "" };
                                    lines.push(format!("- Trap: {short}{suffix}"));
                                }
                            }
                        }
                        if let Some(cites) = r["citations"].as_array() {
                            for c in cites.iter().take(3) {
                                lines.push(format!(
                                    "- Source: [{}]({})",
                                    c["title"].as_str().unwrap_or(""),
                                    c["url"].as_str().unwrap_or("")
                                ));
                            }
                        }
                        lines.push(String::new());
                    } else {
                        if idx == 1 {
                            lines.push("### Related guides".to_string());
                        }
                        let short_sum: String = summary.chars().take(120).collect();
                        let suffix = if summary.chars().count() > 120 { "…" } else { "" };
                        lines.push(format!("- **{g_title}** (`{md_url}`): {short_sum}{suffix}"));
                    }
                }
            }
        }
        _ => {
            lines.push(val["summary"].as_str().unwrap_or("").to_string());
        }
    }

    if let Some(md) = val.get("canonical_md").and_then(Value::as_str) {
        lines.push(String::new());
        lines.push(format!("Full verified Markdown: `{md}`"));
    }
    if let Some(cites) = val.get("citations").and_then(Value::as_array) {
        if !cites.is_empty() {
            lines.push(String::new());
            lines.push("## Official Sources".to_string());
            for c in cites {
                lines.push(format!(
                    "- [{}]({})",
                    c["title"].as_str().unwrap_or(""),
                    c["url"].as_str().unwrap_or("")
                ));
            }
        }
    }
    lines.push(String::new());
    lines.join("\n")
}
