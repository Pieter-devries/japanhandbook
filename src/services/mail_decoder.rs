use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::citations::validate_citations_slice;
use crate::error::{ApiError, ApiResult};
use crate::models::Citation;
use crate::my_number_guard::assert_no_my_number;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailCategoryMeta {
    pub id: String,
    pub label: String,
    pub japanese_label: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PaperField {
    pub japanese: String,
    pub reading: String,
    pub english: String,
    pub what_to_check: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailItem {
    pub id: String,
    pub category: String,
    pub title: String,
    pub japanese_title: String,
    pub reading: String,
    pub romaji: String,
    pub sender: String,
    pub envelope_clues: String,
    pub urgency: String,
    pub urgency_label: String,
    pub typical_deadline: String,
    pub summary: String,
    pub verification_rule: String,
    #[serde(default)]
    pub paper_anatomy: Vec<PaperField>,
    #[serde(default)]
    pub action_steps: Vec<String>,
    #[serde(default)]
    pub watch_out: Vec<String>,
    pub counter_phrase_ja: String,
    pub counter_phrase_reading: String,
    pub counter_phrase_en: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub related_guide_slugs: Vec<String>,
    #[serde(default)]
    pub related_packet_slugs: Vec<String>,
    #[serde(default)]
    pub scam_check_situation: Option<String>,
    #[serde(default)]
    pub related_calendar_filter: Option<String>,
    #[serde(default)]
    pub citations: Vec<Citation>,
    pub last_verified_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailDecoderDataset {
    pub schema_version: String,
    pub verified_at: String,
    pub safety_notice: String,
    pub categories: Vec<MailCategoryMeta>,
    pub items: Vec<MailItem>,
}

pub fn try_mail_decoder_dataset() -> ApiResult<&'static MailDecoderDataset> {
    static DATASET: OnceLock<Result<MailDecoderDataset, String>> = OnceLock::new();
    let res = DATASET.get_or_init(|| {
        let raw = crate::content::read_content_file("data_sources/mail_decoder.json")
            .map_err(|e| format!("Failed to load data_sources/mail_decoder.json: {e}"))?;
        let ds: MailDecoderDataset = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid data_sources/mail_decoder.json: {e}"))?;
        for item in &ds.items {
            validate_citations_slice(&item.citations)
                .map_err(|e| format!("Invalid citations in mail_decoder item {}: {e}", item.id))?;
        }
        Ok(ds)
    });
    res.as_ref().map_err(|e| ApiError::internal(e.clone()))
}

pub fn mail_categories() -> &'static [MailCategoryMeta] {
    match try_mail_decoder_dataset() {
        Ok(ds) => &ds.categories,
        Err(_) => &[],
    }
}

pub fn all_mail_items() -> &'static [MailItem] {
    match try_mail_decoder_dataset() {
        Ok(ds) => &ds.items,
        Err(_) => &[],
    }
}

pub fn find_mail_item(id: &str) -> Option<&'static MailItem> {
    let needle = id.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    all_mail_items().iter().find(|item| item.id == needle)
}

fn urgency_rank(urgency: &str) -> u8 {
    match urgency {
        "critical" => 4,
        "high" => 3,
        "elevated" => 2,
        _ => 1,
    }
}

fn is_stopword(tok: &str) -> bool {
    matches!(
        tok,
        "a" | "an"
            | "the"
            | "from"
            | "my"
            | "in"
            | "of"
            | "for"
            | "to"
            | "is"
            | "it"
            | "about"
            | "with"
            | "got"
            | "letter"
            | "mail"
            | "notice"
    )
}

fn tokenize_query(raw: &str) -> (String, Vec<String>) {
    let full = raw.trim().to_lowercase();
    let mut tokens: Vec<String> = full
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '/' | '(' | ')'))
        .map(str::trim)
        .filter(|t| !t.is_empty() && !is_stopword(t))
        .map(ToString::to_string)
        .collect();
    if tokens.is_empty() && !full.is_empty() {
        tokens.push(full.clone());
    }
    (full, tokens)
}

fn item_matches_category_and_urgency(
    item: &MailItem,
    category: Option<&str>,
    urgency: Option<&str>,
) -> bool {
    let cat_norm = category
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let mut urg_norm = urgency
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    if let Some(ref cat) = cat_norm {
        if cat == "urgent" {
            urg_norm = Some("urgent".to_string());
        } else if cat != "all" && item.category != *cat {
            return false;
        }
    }

    if let Some(ref urg) = urg_norm {
        if urg == "urgent" {
            if !matches!(item.urgency.as_str(), "critical" | "high") {
                return false;
            }
        } else if urg == "routine" {
            if item.urgency != "low" {
                return false;
            }
        } else if urg != "all" && item.urgency != *urg {
            return false;
        }
    }

    true
}

fn score_mail_item(item: &MailItem, full_query: &str, tokens: &[String]) -> u32 {
    let id_low = item.id.to_ascii_lowercase();
    let title_low = item.title.to_lowercase();
    let ja_low = item.japanese_title.to_lowercase();
    let reading_low = item.reading.to_lowercase();
    let romaji_low = item.romaji.to_lowercase();
    let sender_low = item.sender.to_lowercase();
    let clues_low = item.envelope_clues.to_lowercase();
    let summary_low = item.summary.to_lowercase();
    let kw_low: Vec<String> = item.keywords.iter().map(|k| k.to_lowercase()).collect();

    let has_non_ascii = !full_query.is_ascii();
    let mut loc_title_low = String::new();
    let mut loc_body_low = String::new();
    if has_non_ascii {
        for lang in [crate::i18n::ReaderLang::ZhHans, crate::i18n::ReaderLang::Ja] {
            if let Some(tr) = crate::i18n::localized_mail_dataset(lang).and_then(|d| d.items.get(&item.id)) {
                loc_title_low.push_str(&tr.title.to_lowercase());
                loc_title_low.push(' ');
                loc_body_low.push_str(&tr.sender.to_lowercase());
                loc_body_low.push(' ');
                loc_body_low.push_str(&tr.envelope_clues.join(" ").to_lowercase());
                loc_body_low.push(' ');
                loc_body_low.push_str(&tr.summary.to_lowercase());
                loc_body_low.push(' ');
                for pa in &tr.paper_anatomy {
                    loc_body_low.push_str(&pa.label.to_lowercase());
                    loc_body_low.push(' ');
                    loc_body_low.push_str(&pa.meaning.to_lowercase());
                    loc_body_low.push(' ');
                }
            }
        }
    }

    let mut score: u32 = 0;
    if id_low == full_query || ja_low == full_query {
        score += 120;
    } else if ja_low.contains(full_query)
        || title_low.contains(full_query)
        || (has_non_ascii && loc_title_low.contains(full_query))
    {
        score += 75;
    } else if has_non_ascii && loc_body_low.contains(full_query) {
        score += 40;
    }
    if kw_low.iter().any(|k| k == full_query) {
        score += 90;
    }

    for tok in tokens {
        let mut hit = 0u32;
        if kw_low.iter().any(|k| k == tok) {
            hit = hit.max(60);
        } else if kw_low.iter().any(|k| k.contains(tok.as_str())) {
            hit = hit.max(40);
        }
        if ja_low.contains(tok.as_str())
            || reading_low.contains(tok.as_str())
            || romaji_low.contains(tok.as_str())
        {
            hit = hit.max(50);
        }
        if title_low.contains(tok.as_str())
            || id_low.contains(tok.as_str())
            || (has_non_ascii && loc_title_low.contains(tok.as_str()))
        {
            hit = hit.max(45);
        }
        if sender_low.contains(tok.as_str()) || clues_low.contains(tok.as_str()) {
            hit = hit.max(30);
        }
        if summary_low.contains(tok.as_str())
            || (has_non_ascii && loc_body_low.contains(tok.as_str()))
            || item.paper_anatomy.iter().any(|f| {
                f.japanese.contains(tok.as_str()) || f.english.to_lowercase().contains(tok.as_str())
            })
        {
            hit = hit.max(20);
        }
        score += hit;
    }
    if has_non_ascii {
        for bi in crate::services::search::extract_cjk_bigrams(tokens) {
            if loc_title_low.contains(bi.as_str()) || ja_low.contains(bi.as_str()) {
                score += 24;
            } else if loc_body_low.contains(bi.as_str()) {
                score += 10;
            }
        }
    }

    score
}

pub fn filter_mail_items(
    category: Option<&str>,
    urgency: Option<&str>,
    q: Option<&str>,
) -> Vec<&'static MailItem> {
    let base: Vec<&'static MailItem> = all_mail_items()
        .iter()
        .filter(|item| item_matches_category_and_urgency(item, category, urgency))
        .collect();

    let Some(raw_q) = q.map(str::trim).filter(|s| !s.is_empty()) else {
        return base;
    };

    let (full, tokens) = tokenize_query(raw_q);
    let mut scored: Vec<(u32, &'static MailItem)> = base
        .into_iter()
        .filter_map(|item| {
            let s = score_mail_item(item, &full, &tokens);
            (s > 0).then_some((s, item))
        })
        .collect();

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| urgency_rank(&b.1.urgency).cmp(&urgency_rank(&a.1.urgency)))
            .then_with(|| a.1.id.cmp(&b.1.id))
    });
    scored.into_iter().map(|(_, item)| item).collect()
}

fn opt_body_str<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn decode_mail_query(body: &Value) -> ApiResult<Value> {
    assert_no_my_number("/api/v1/mail-decoder", &[], None, Some(body))?;

    let ds = try_mail_decoder_dataset()?;
    let doc_id = opt_body_str(body, "doc").or_else(|| opt_body_str(body, "id"));
    let category = opt_body_str(body, "category");
    let urgency = opt_body_str(body, "urgency");
    let q = opt_body_str(body, "q");

    if let Some(cat) = category {
        let cat_low = cat.to_ascii_lowercase();
        let known = cat_low == "all"
            || cat_low == "urgent"
            || ds.categories.iter().any(|c| c.id == cat_low);
        if !known {
            return Err(ApiError::bad_request(
                "Invalid mail decoder category. Use tax-city-hall, health-pension, deliveries-utilities, housing-bank-nhk, or immigration-licensing.",
            ));
        }
    }

    if let Some(urg) = urgency {
        let urg_low = urg.to_ascii_lowercase();
        let known = matches!(
            urg_low.as_str(),
            "all" | "urgent" | "critical" | "high" | "elevated" | "low" | "routine"
        );
        if !known {
            return Err(ApiError::bad_request(
                "Invalid urgency filter. Use all, urgent, critical, high, elevated, low, or routine.",
            ));
        }
    }

    let selected_item =
        match doc_id {
            Some(id) => Some(find_mail_item(id).ok_or_else(|| {
                ApiError::not_found(format!("Mail decoder entry '{id}' not found."))
            })?),
            None => None,
        };

    let items = filter_mail_items(category, urgency, q);
    let mut cat_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for item in &ds.items {
        *cat_counts.entry(item.category.as_str()).or_insert(0) += 1;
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

    Ok(json!({
        "safety_notice": ds.safety_notice,
        "verified_at": ds.verified_at,
        "query": q.unwrap_or(""),
        "category": category.unwrap_or("all"),
        "urgency": urgency.unwrap_or("all"),
        "selected_item": selected_item,
        "total": items.len(),
        "total_catalog": ds.items.len(),
        "categories": categories_json,
        "items": items,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::all_packets;
    use crate::seeds::all_kanto_guides;
    use std::collections::HashSet;

    #[test]
    fn mail_decoder_dataset_is_rich_valid_and_guard_safe() {
        let ds = try_mail_decoder_dataset().unwrap();
        assert!(ds.items.len() >= 24);
        assert_eq!(ds.categories.len(), 5);

        let guide_slugs: HashSet<String> = all_kanto_guides().into_iter().map(|g| g.slug).collect();
        let packet_slugs: HashSet<&str> = all_packets().iter().map(|p| p.slug.as_str()).collect();

        for item in &ds.items {
            assert!(!item.japanese_title.trim().is_empty());
            assert!(!item.reading.trim().is_empty());
            assert!(!item.romaji.trim().is_empty());
            assert!(!item.paper_anatomy.is_empty());
            assert!(!item.action_steps.is_empty());
            assert!(validate_citations_slice(&item.citations).is_ok());

            for slug in &item.related_guide_slugs {
                assert!(guide_slugs.contains(slug), "Missing guide slug {slug}");
            }
            for slug in &item.related_packet_slugs {
                assert!(
                    packet_slugs.contains(slug.as_str()),
                    "Missing packet {slug}"
                );
            }

            // Verify IDs and keywords never trip My Number Guard
            let probe = json!({ "doc": item.id, "q": item.keywords.join(" ") });
            assert!(
                assert_no_my_number("/api/v1/mail-decoder", &[], None, Some(&probe)).is_ok(),
                "Item {} tripped my_number_guard",
                item.id
            );
        }
    }

    #[test]
    fn mail_decoder_queries_rank_relevant_notices_and_reject_my_number() {
        let red = decode_mail_query(&json!({ "q": "red envelope" })).unwrap();
        assert!(red["total"].as_u64().unwrap() >= 1);
        assert_eq!(
            red["items"][0]["id"].as_str().unwrap(),
            "resident-tax-direct-bill"
        );

        let slip = decode_mail_query(&json!({ "q": "fuzaihyo" })).unwrap();
        assert_eq!(
            slip["items"][0]["id"].as_str().unwrap(),
            "missed-delivery-fuzaihyo"
        );

        let nhk = decode_mail_query(&json!({ "q": "NHK" })).unwrap();
        assert_eq!(
            nhk["items"][0]["id"].as_str().unwrap(),
            "nhk-broadcast-contract-bill"
        );

        let maina = decode_mail_query(&json!({ "doc": "maina-card-envelope-notice" })).unwrap();
        assert_eq!(
            maina["selected_item"]["id"].as_str().unwrap(),
            "maina-card-envelope-notice"
        );

        let blocked = decode_mail_query(&json!({ "q": "1234-5678-9012" }));
        assert!(blocked.is_err());
        assert_eq!(blocked.unwrap_err().code, "MY_NUMBER_PROHIBITED");

        // Urgency filter validation & routine alias
        let urgent = decode_mail_query(&json!({ "urgency": "urgent" })).unwrap();
        assert!(urgent["total"].as_u64().unwrap() >= 1);
        assert!(urgent["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| matches!(i["urgency"].as_str(), Some("critical" | "high"))));

        let routine = decode_mail_query(&json!({ "urgency": "routine" })).unwrap();
        assert!(routine["total"].as_u64().unwrap() >= 1);
        assert!(routine["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["urgency"] == "low"));

        let bad_urg = decode_mail_query(&json!({ "urgency": "invalid_level" }));
        assert!(bad_urg.is_err());
        assert_eq!(bad_urg.unwrap_err().status, 400);

        // Statutory content & renamed child medical card ID checks
        let isa = find_mail_item("isa-residence-card-postcard").unwrap();
        assert!(isa.verification_rule.contains("200,000"));
        assert!(isa.verification_rule.contains("33,000"));
        assert!(isa.verification_rule.contains("27,000"));

        let hw = find_mail_item("hello-work-employment-notice").unwrap();
        assert!(hw.summary.contains("1-month"));
        assert!(hw.summary.contains("April 1, 2025"));

        let car = find_mail_item("vehicle-tax-shaken-traffic-ticket").unwrap();
        assert!(car.watch_out.join(" ").contains("抹消登録"));

        assert!(find_mail_item("child-medical-card-tuition-notice").is_some());
        assert!(find_mail_item("student-scholarship-tuition-notice").is_none());
    }
}
