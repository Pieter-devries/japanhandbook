use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::citations::validate_citations_slice;
use crate::error::{ApiError, ApiResult};
use crate::models::Citation;
use crate::my_number_guard::assert_no_my_number;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MedicinePortals {
    pub ncd_url: String,
    pub ncd_label: String,
    pub yunyu_url: String,
    pub yunyu_label: String,
    pub mhlw_guide_url: String,
    pub mhlw_guide_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MedicineCategoryMeta {
    pub id: String,
    pub label: String,
    pub japanese_label: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MedicineVerdictMeta {
    pub id: String,
    pub label: String,
    pub tone: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MedicineEntry {
    pub id: String,
    pub generic_name: String,
    #[serde(default)]
    pub brand_names: Vec<String>,
    pub japanese_name: String,
    pub category: String,
    pub verdict: String,
    pub limit_summary: String,
    pub action_required: String,
    pub watch_out: String,
    pub official_portal_url: String,
    pub related_guide_slug: String,
    #[serde(default)]
    pub citations: Vec<Citation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MedicineImportDataset {
    pub schema_version: String,
    pub verified_at: String,
    pub disclaimer: String,
    pub portals: MedicinePortals,
    pub categories: Vec<MedicineCategoryMeta>,
    pub verdicts: Vec<MedicineVerdictMeta>,
    pub entries: Vec<MedicineEntry>,
}

pub fn try_medicine_dataset() -> ApiResult<&'static MedicineImportDataset> {
    static DATASET: OnceLock<Result<MedicineImportDataset, String>> = OnceLock::new();
    let res = DATASET.get_or_init(|| {
        let raw = crate::content::read_content_file("data_sources/medicine_import_rules.json")
            .map_err(|e| {
                format!("Failed to load data_sources/medicine_import_rules.json: {e}")
            })?;
        let ds: MedicineImportDataset = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid data_sources/medicine_import_rules.json: {e}"))?;
        for entry in &ds.entries {
            validate_citations_slice(&entry.citations).map_err(|e| {
                format!(
                    "Invalid citations in medicine_import_rules entry {}: {e}",
                    entry.id
                )
            })?;
        }
        Ok(ds)
    });
    res.as_ref().map_err(|e| ApiError::internal(e.clone()))
}

pub fn all_medicines() -> &'static [MedicineEntry] {
    match try_medicine_dataset() {
        Ok(ds) => &ds.entries,
        Err(_) => &[],
    }
}

pub fn find_medicine(id: &str) -> Option<&'static MedicineEntry> {
    let needle = id.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    all_medicines().iter().find(|e| e.id == needle)
}

fn verdict_severity_rank(verdict: &str) -> u8 {
    match verdict {
        "prohibited" => 5,
        "advance_permit_required" => 4,
        "psychotropic_limit" => 3,
        "general_rx_one_month" => 2,
        "otc_two_months" => 1,
        _ => 0,
    }
}

fn is_stopword(tok: &str) -> bool {
    matches!(
        tok,
        "a" | "an"
            | "the"
            | "can"
            | "i"
            | "bring"
            | "into"
            | "japan"
            | "to"
            | "for"
            | "my"
            | "in"
            | "of"
            | "with"
            | "is"
            | "are"
            | "medicine"
            | "medication"
            | "drug"
            | "pills"
            | "tablets"
    )
}

fn tokenize_query(raw: &str) -> (String, Vec<String>) {
    let full = raw.trim().to_lowercase();
    let mut tokens: Vec<String> = full
        .split(|c: char| {
            c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '/' | '(' | ')' | '+')
        })
        .map(str::trim)
        .filter(|t| !t.is_empty() && !is_stopword(t))
        .map(ToString::to_string)
        .collect();
    if tokens.is_empty() && !full.is_empty() {
        tokens.push(full.clone());
    }
    (full, tokens)
}

fn score_medicine_entry(entry: &MedicineEntry, full_query: &str, tokens: &[String]) -> u32 {
    let id_low = entry.id.to_ascii_lowercase();
    let gen_low = entry.generic_name.to_lowercase();
    let jp_low = entry.japanese_name.to_lowercase();
    let brands_low: Vec<String> = entry.brand_names.iter().map(|b| b.to_lowercase()).collect();
    let limit_low = entry.limit_summary.to_lowercase();
    let action_low = entry.action_required.to_lowercase();
    let watch_low = entry.watch_out.to_lowercase();
    let cat_low = entry.category.to_lowercase();

    let mut score: u32 = 0;
    let has_non_ascii = !full_query.is_ascii();
    let mut loc_body_low = String::new();
    let mut loc_cat_low = String::new();
    if has_non_ascii {
        for lang in [crate::i18n::ReaderLang::ZhHans, crate::i18n::ReaderLang::Ja] {
            if let Some(ds) = crate::i18n::localized_medicine_dataset(lang) {
                if let Some(tr) = ds.entries.get(&entry.id) {
                    loc_body_low.push_str(&tr.limit_summary.to_lowercase());
                    loc_body_low.push(' ');
                    loc_body_low.push_str(&tr.action_required.to_lowercase());
                    loc_body_low.push(' ');
                    loc_body_low.push_str(&tr.watch_out.to_lowercase());
                    loc_body_low.push(' ');
                }
                if let Some(cat_tr) = ds.categories.get(&entry.category) {
                    loc_cat_low.push_str(&cat_tr.label.to_lowercase());
                    loc_cat_low.push(' ');
                    loc_cat_low.push_str(&cat_tr.description.to_lowercase());
                    loc_cat_low.push(' ');
                }
            }
        }
    }

    // Exact brand / generic / ID / Japanese match always ranks first
    if id_low == full_query || gen_low == full_query || jp_low == full_query {
        score += 220;
    }
    if brands_low.iter().any(|b| b == full_query) {
        score += 240;
    } else if brands_low.iter().any(|b| b.starts_with(full_query))
        || gen_low.starts_with(full_query)
    {
        score += 150;
    } else if brands_low.iter().any(|b| b.contains(full_query))
        || gen_low.contains(full_query)
        || jp_low.contains(full_query)
    {
        score += 110;
    } else if has_non_ascii && (loc_cat_low.contains(full_query) || loc_body_low.contains(full_query))
    {
        score += 45;
    }

    for tok in tokens {
        let mut hit = 0u32;
        if brands_low.iter().any(|b| b == tok) {
            hit = hit.max(120);
        } else if brands_low.iter().any(|b| {
            b.split(|c: char| !c.is_alphanumeric())
                .any(|part| part == tok)
        }) {
            hit = hit.max(95);
        } else if brands_low.iter().any(|b| b.contains(tok.as_str())) {
            hit = hit.max(70);
        }

        if gen_low
            .split(|c: char| !c.is_alphanumeric())
            .any(|part| part == tok)
            || id_low.split('-').any(|part| part == tok)
        {
            hit = hit.max(100);
        } else if gen_low.contains(tok.as_str()) || id_low.contains(tok.as_str()) {
            hit = hit.max(65);
        }

        if jp_low.contains(tok.as_str()) {
            hit = hit.max(95);
        }
        if cat_low == *tok
            || cat_low.contains(tok.as_str())
            || (has_non_ascii && loc_cat_low.contains(tok.as_str()))
        {
            hit = hit.max(40);
        }
        if limit_low.contains(tok.as_str()) {
            hit = hit.max(30);
        }
        if action_low.contains(tok.as_str())
            || watch_low.contains(tok.as_str())
            || (has_non_ascii && loc_body_low.contains(tok.as_str()))
        {
            hit = hit.max(20);
        }
        score += hit;
    }
    if has_non_ascii {
        for bi in crate::services::search::extract_cjk_bigrams(tokens) {
            if jp_low.contains(bi.as_str()) || loc_cat_low.contains(bi.as_str()) {
                score += 24;
            } else if loc_body_low.contains(bi.as_str()) {
                score += 12;
            }
        }
    }

    // Combo modifier terms (-D, Cold, Sinus, Codeine, #3 / 3) must promote restricted
    // active-ingredient warnings ahead of plain mild OTC watch_out mentions.
    let has_combo_indicator = full_query.ends_with("-d")
        || full_query.contains("-d ")
        || tokens.iter().any(|t| {
            matches!(
                t.as_str(),
                "d" | "cold" | "sinus" | "codeine" | "3" | "#3"
            )
        });
    if has_combo_indicator && score > 0 {
        let sev = verdict_severity_rank(&entry.verdict);
        if sev >= 3 {
            score += 120 + u32::from(sev) * 10;
        }
    }

    score
}

fn opt_body_str<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn check_medicine_query(body: &Value) -> ApiResult<Value> {
    assert_no_my_number("/api/v1/tools/medicine-checker", &[], None, Some(body))?;

    let ds = try_medicine_dataset()?;
    let q = opt_body_str(body, "q");
    let category = opt_body_str(body, "category");
    let verdict = opt_body_str(body, "verdict");
    let selected_id = opt_body_str(body, "med").or_else(|| opt_body_str(body, "id"));

    let cat_norm = if let Some(cat) = category {
        let low = cat.to_ascii_lowercase();
        let valid = low == "all" || ds.categories.iter().any(|c| c.id == low);
        if !valid {
            return Err(ApiError::bad_request(
                "Invalid category filter. Use all, adhd, sleep-anxiety, pain-cold, mental-chronic, allergy-gi, or devices-other.",
            ));
        }
        low
    } else {
        "all".to_string()
    };

    let verdict_norm = if let Some(v) = verdict {
        let low = v.to_ascii_lowercase();
        let valid = low == "all" || ds.verdicts.iter().any(|m| m.id == low);
        if !valid {
            return Err(ApiError::bad_request(
                "Invalid verdict filter. Use all, prohibited, advance_permit_required, psychotropic_limit, general_rx_one_month, or otc_two_months.",
            ));
        }
        low
    } else {
        "all".to_string()
    };

    let selected_entry = match selected_id {
        Some(id) => Some(find_medicine(id).ok_or_else(|| {
            ApiError::not_found(format!("Medicine entry '{id}' not found."))
        })?),
        None => None,
    };

    let filtered_base: Vec<&'static MedicineEntry> = ds
        .entries
        .iter()
        .filter(|e| cat_norm == "all" || e.category == cat_norm)
        .filter(|e| verdict_norm == "all" || e.verdict == verdict_norm)
        .collect();

    let entries: Vec<&'static MedicineEntry> = if let Some(raw_q) = q {
        let (full, tokens) = tokenize_query(raw_q);
        let mut scored: Vec<(u32, &'static MedicineEntry)> = filtered_base
            .into_iter()
            .filter_map(|e| {
                let s = score_medicine_entry(e, &full, &tokens);
                (s > 0).then_some((s, e))
            })
            .collect();
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| {
                    verdict_severity_rank(&b.1.verdict).cmp(&verdict_severity_rank(&a.1.verdict))
                })
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        scored.into_iter().map(|(_, e)| e).collect()
    } else {
        let mut list = filtered_base;
        list.sort_by(|a, b| {
            verdict_severity_rank(&b.verdict)
                .cmp(&verdict_severity_rank(&a.verdict))
                .then_with(|| a.id.cmp(&b.id))
        });
        list
    };

    let mut cat_counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut verdict_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for e in &ds.entries {
        *cat_counts.entry(e.category.as_str()).or_insert(0) += 1;
        *verdict_counts.entry(e.verdict.as_str()).or_insert(0) += 1;
    }

    let mut matched_verdict_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for v in &ds.verdicts {
        matched_verdict_counts.insert(v.id.as_str(), 0);
    }
    for e in &entries {
        *matched_verdict_counts.entry(e.verdict.as_str()).or_insert(0) += 1;
    }

    let categories_json: Vec<Value> = ds
        .categories
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "label": c.label,
                "japanese_label": c.japanese_label,
                "description": c.description,
                "count": cat_counts.get(c.id.as_str()).copied().unwrap_or(0),
            })
        })
        .collect();

    let verdicts_json: Vec<Value> = ds
        .verdicts
        .iter()
        .map(|v| {
            json!({
                "id": v.id,
                "label": v.label,
                "tone": v.tone,
                "summary": v.summary,
                "count": verdict_counts.get(v.id.as_str()).copied().unwrap_or(0),
                "matched_count": matched_verdict_counts.get(v.id.as_str()).copied().unwrap_or(0),
            })
        })
        .collect();

    Ok(json!({
        "tool": "medicine-checker",
        "verified_at": ds.verified_at,
        "disclaimer": ds.disclaimer,
        "portals": ds.portals,
        "query": q.unwrap_or(""),
        "category": cat_norm,
        "verdict": verdict_norm,
        "selected_entry": selected_entry,
        "total": entries.len(),
        "total_catalog": ds.entries.len(),
        "verdict_counts": matched_verdict_counts,
        "catalog_verdict_counts": verdict_counts,
        "categories": categories_json,
        "verdicts": verdicts_json,
        "entries": entries,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::citations::is_authoritative_url;
    use crate::seeds::all_kanto_guides;
    use std::collections::HashSet;

    #[test]
    fn medicine_dataset_is_rich_valid_cited_and_guard_safe() {
        let ds = try_medicine_dataset().unwrap();
        assert!(
            ds.entries.len() >= 40,
            "Expected >= 40 medicine entries, got {}",
            ds.entries.len()
        );
        assert_eq!(ds.categories.len(), 6);
        assert_eq!(ds.verdicts.len(), 5);

        let cat_ids: HashSet<&str> = ds.categories.iter().map(|c| c.id.as_str()).collect();
        let verdict_ids: HashSet<&str> = ds.verdicts.iter().map(|v| v.id.as_str()).collect();
        let guide_slugs: HashSet<String> = all_kanto_guides().into_iter().map(|g| g.slug).collect();
        let mut seen_ids = HashSet::new();

        for e in &ds.entries {
            assert!(seen_ids.insert(e.id.as_str()), "Duplicate id {}", e.id);
            assert!(
                cat_ids.contains(e.category.as_str()),
                "Unknown category {} on {}",
                e.category,
                e.id
            );
            assert!(
                verdict_ids.contains(e.verdict.as_str()),
                "Unknown verdict {} on {}",
                e.verdict,
                e.id
            );
            assert!(
                guide_slugs.contains(&e.related_guide_slug),
                "Missing related guide slug {} on {}",
                e.related_guide_slug,
                e.id
            );
            assert!(
                is_authoritative_url(&e.official_portal_url),
                "Non-authoritative portal URL {} on {}",
                e.official_portal_url,
                e.id
            );
            assert!(
                validate_citations_slice(&e.citations).is_ok(),
                "Invalid citations on {}",
                e.id
            );
            let probe = json!({
                "q": format!("{} {} {}", e.generic_name, e.brand_names.join(" "), e.japanese_name),
                "id": e.id,
            });
            assert!(
                assert_no_my_number("/api/v1/tools/medicine-checker", &[], None, Some(&probe))
                    .is_ok(),
                "Medicine entry {} tripped my_number_guard",
                e.id
            );
        }
    }

    #[test]
    fn medicine_checker_verdicts_ranking_validation_and_my_number_guard() {
        let adderall = check_medicine_query(&json!({ "q": "Adderall" })).unwrap();
        assert_eq!(adderall["entries"][0]["id"], "adderall-amphetamine");
        assert_eq!(adderall["entries"][0]["verdict"], "prohibited");

        let vyvanse = check_medicine_query(&json!({ "q": "Vyvanse" })).unwrap();
        assert_eq!(vyvanse["entries"][0]["id"], "vyvanse-lisdexamfetamine");
        assert_eq!(vyvanse["entries"][0]["verdict"], "advance_permit_required");

        let concerta = check_medicine_query(&json!({ "q": "Concerta" })).unwrap();
        assert_eq!(concerta["entries"][0]["id"], "concerta-methylphenidate");
        assert_eq!(concerta["entries"][0]["verdict"], "psychotropic_limit");
        assert!(concerta["entries"][0]["limit_summary"]
            .as_str()
            .unwrap()
            .contains("2.16 g"));

        let strattera = check_medicine_query(&json!({ "q": "Strattera" })).unwrap();
        assert_eq!(strattera["entries"][0]["id"], "strattera-atomoxetine");
        assert_eq!(strattera["entries"][0]["verdict"], "general_rx_one_month");

        let tylenol = check_medicine_query(&json!({ "q": "Tylenol" })).unwrap();
        assert_eq!(tylenol["entries"][0]["id"], "tylenol-acetaminophen");
        assert_eq!(tylenol["entries"][0]["verdict"], "otc_two_months");

        // Japanese lookup works too
        let ja_ambien = check_medicine_query(&json!({ "q": "マイスリー" })).unwrap();
        assert_eq!(ja_ambien["entries"][0]["id"], "ambien-zolpidem");
        assert!(ja_ambien["entries"][0]["limit_summary"]
            .as_str()
            .unwrap()
            .contains("300 mg"));

        // Invalid category & verdict -> 400
        let bad_cat = check_medicine_query(&json!({ "category": "bogus_cat" })).unwrap_err();
        assert_eq!(bad_cat.status, 400);

        let bad_verdict = check_medicine_query(&json!({ "verdict": "maybe_ok" })).unwrap_err();
        assert_eq!(bad_verdict.status, 400);

        // Unknown med id -> 404
        let bad_id = check_medicine_query(&json!({ "med": "does-not-exist" })).unwrap_err();
        assert_eq!(bad_id.status, 404);

        // My Number guard -> 422
        let blocked = check_medicine_query(&json!({ "q": "1234-5678-9012" })).unwrap_err();
        assert_eq!(blocked.status, 422);
        assert_eq!(blocked.code, "MY_NUMBER_PROHIBITED");
    }
}
