use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::seeds::all_kanto_guides;

const DOMAIN_ORDER: &[(&str, &str, &str)] = &[
    ("housing", "Home, renting & building", "住宅・賃貸・外構"),
    (
        "legal-exit",
        "Contracts, rights & leaving Japan",
        "契約・消費者・出国",
    ),
    ("finance", "Taxes, banking & transfers", "税金・銀行・送金"),
    ("family", "Family & childcare", "子育て・保育園"),
    ("immigration", "Visas & city hall", "在留資格・役所"),
    ("healthcare", "Healthcare & emergencies", "医療・救急"),
    ("work", "Work & business", "労働法・起業"),
    ("mobility", "Driving & cars", "運転免許・車"),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PhraseEntry {
    pub id: String,
    pub guide_slug: String,
    pub guide_title: String,
    pub category: String,
    pub category_label: String,
    pub category_japanese: String,
    pub term_index: usize,
    pub counter_url: String,
    pub guide_url: String,
    pub kanji: String,
    pub reading: String,
    pub romaji: String,
    pub english: String,
    pub search_query: String,
    pub counter_phrase: String,
    pub counter_phrase_english: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, crate::models::TermTranslation>,
    pub topics: Vec<String>,
}

fn domain_labels(cat: &str) -> (&'static str, &'static str) {
    DOMAIN_ORDER
        .iter()
        .find(|(id, _, _)| *id == cat)
        .map_or(("General", "一般"), |(_, en, ja)| (*en, *ja))
}

pub fn all_phrases() -> &'static [PhraseEntry] {
    static PHRASES: OnceLock<Vec<PhraseEntry>> = OnceLock::new();
    PHRASES.get_or_init(|| {
        let mut out = Vec::with_capacity(460);
        for guide in all_kanto_guides() {
            let (cat_en, cat_ja) = domain_labels(&guide.category);
            for (idx, term) in guide.japanese_terms.into_iter().enumerate() {
                out.push(PhraseEntry {
                    id: format!("{}-{}", guide.slug, idx),
                    guide_slug: guide.slug.clone(),
                    guide_title: guide.title.clone(),
                    category: guide.category.clone(),
                    category_label: cat_en.to_string(),
                    category_japanese: cat_ja.to_string(),
                    term_index: idx,
                    counter_url: format!("/counter/{}/{idx}", guide.slug),
                    guide_url: format!("/guides/{}#words", guide.slug),
                    kanji: term.kanji,
                    reading: term.reading,
                    romaji: term.romaji,
                    english: term.english,
                    search_query: term.search_query,
                    counter_phrase: term.counter_phrase,
                    counter_phrase_english: term.counter_phrase_english,
                    translations: term.translations,
                    topics: guide.topics.clone(),
                });
            }
        }
        out
    })
}

fn matches_situation(entry: &PhraseEntry, situation: &str) -> bool {
    match situation {
        "ward-office" => {
            matches!(entry.category.as_str(), "immigration" | "family")
                || entry.topics.iter().any(|t| {
                    matches!(
                        t.as_str(),
                        "ward-office" | "residence-card" | "moving" | "daycare" | "maina-card"
                    )
                })
        }
        "clinic" => entry.category == "healthcare",
        "bank" => entry.category == "finance",
        "landlord" => entry.category == "housing",
        _ => true,
    }
}

fn matches_category_filter(entry: &PhraseEntry, cat: &str) -> bool {
    match cat {
        "" | "all" => true,
        "ward-office" | "clinic" | "bank" | "landlord" => matches_situation(entry, cat),
        _ => entry.category == cat,
    }
}

fn score_phrase(entry: &PhraseEntry, full_q: &str, tokens: &[String]) -> u32 {
    let en_low = entry.english.to_lowercase();
    let kanji_low = entry.kanji.to_lowercase();
    let read_low = entry.reading.to_lowercase();
    let romaji_low = entry.romaji.to_lowercase();
    let cp_ja_low = entry.counter_phrase.to_lowercase();
    let cp_en_low = entry.counter_phrase_english.to_lowercase();
    let title_low = entry.guide_title.to_lowercase();
    let sq_low = entry.search_query.to_lowercase();

    let has_non_ascii = !full_q.is_ascii();
    let mut loc_meaning_low = String::new();
    let mut loc_title_low = String::new();
    if has_non_ascii {
        for lang in [crate::i18n::ReaderLang::ZhHans, crate::i18n::ReaderLang::Ja] {
            if let Some(gt) = crate::i18n::localized_guide_content(&entry.guide_slug, lang) {
                if let Some(m) = gt.term_meanings.get(entry.term_index) {
                    loc_meaning_low.push_str(&m.to_lowercase());
                    loc_meaning_low.push(' ');
                }
                loc_title_low.push_str(&gt.title.to_lowercase());
                loc_title_low.push(' ');
            }
            if let Some(tr) = entry.translations.get(lang.code()) {
                loc_meaning_low.push_str(&tr.meaning.to_lowercase());
                loc_meaning_low.push(' ');
            }
        }
    }

    let mut bigram_bonus: u32 = 0;
    for tok in tokens {
        let mut hit_any = en_low.contains(tok.as_str())
            || kanji_low.contains(tok.as_str())
            || read_low.contains(tok.as_str())
            || romaji_low.contains(tok.as_str())
            || cp_ja_low.contains(tok.as_str())
            || cp_en_low.contains(tok.as_str())
            || title_low.contains(tok.as_str())
            || sq_low.contains(tok.as_str())
            || entry.guide_slug.contains(tok.as_str())
            || entry
                .topics
                .iter()
                .any(|t| t.to_lowercase().contains(tok.as_str()))
            || (has_non_ascii
                && (loc_meaning_low.contains(tok.as_str())
                    || loc_title_low.contains(tok.as_str())));
        if !hit_any && has_non_ascii && tok.chars().count() >= 3 {
            let bigrams = crate::services::search::extract_cjk_bigrams(std::slice::from_ref(tok));
            let bi_hits = bigrams
                .iter()
                .filter(|bi| {
                    kanji_low.contains(bi.as_str())
                        || loc_meaning_low.contains(bi.as_str())
                        || loc_title_low.contains(bi.as_str())
                })
                .count();
            if bi_hits > 0 {
                hit_any = true;
                bigram_bonus += (bi_hits as u32) * 18;
            }
        }
        if !hit_any {
            return 0;
        }
    }

    let mut score: u32 = 20 + bigram_bonus;
    if en_low == full_q || kanji_low == full_q || romaji_low == full_q || read_low == full_q {
        score += 120;
    } else if en_low.starts_with(full_q) || romaji_low.starts_with(full_q) {
        score += 75;
    } else if en_low.contains(full_q)
        || kanji_low.contains(full_q)
        || romaji_low.contains(full_q)
        || (has_non_ascii && loc_meaning_low.contains(full_q))
    {
        score += 55;
    }
    if cp_en_low.contains(full_q)
        || cp_ja_low.contains(full_q)
        || (has_non_ascii && loc_title_low.contains(full_q))
    {
        score += 25;
    }
    score
}

fn build_phrase_facets(entries: &[PhraseEntry]) -> (Vec<Value>, Vec<Value>) {
    let mut cat_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for e in entries {
        *cat_counts.entry(e.category.as_str()).or_insert(0) += 1;
    }

    let categories_json: Vec<Value> = DOMAIN_ORDER
        .iter()
        .map(|(id, label, ja)| {
            json!({
                "id": id,
                "label": label,
                "japanese_label": ja,
                "count": cat_counts.get(id).copied().unwrap_or(0),
            })
        })
        .collect();

    let situations_json = [
        ("ward-office", "At Ward Office"),
        ("clinic", "At Clinic"),
        ("bank", "At Bank"),
        ("landlord", "With Landlord"),
    ]
    .iter()
    .map(|(id, label)| {
        json!({
            "id": id,
            "label": label,
            "count": entries.iter().filter(|e| matches_situation(e, id)).count(),
        })
    })
    .collect();

    (categories_json, situations_json)
}

pub fn filter_phrases(q: Option<&str>, category: Option<&str>) -> Value {
    let entries = all_phrases();
    let cat_norm = category
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "all".to_string());
    let q_raw = q.map(str::trim).unwrap_or("");
    let q_capped = match q_raw.char_indices().nth(256) {
        Some((idx, _)) => &q_raw[..idx],
        None => q_raw,
    };
    let q_low = q_capped.to_lowercase();
    let tokens: Vec<String> = q_low
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '/' | '(' | ')'))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .take(16)
        .map(ToString::to_string)
        .collect();

    let mut matched: Vec<(u32, &'static PhraseEntry)> = entries
        .iter()
        .filter(|e| matches_category_filter(e, &cat_norm))
        .filter_map(|e| {
            if tokens.is_empty() {
                Some((1, e))
            } else {
                let s = score_phrase(e, &q_low, &tokens);
                (s > 0).then_some((s, e))
            }
        })
        .collect();

    if !tokens.is_empty() {
        matched.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.guide_slug.cmp(&b.1.guide_slug))
                .then_with(|| a.1.term_index.cmp(&b.1.term_index))
        });
    }

    let all_query_count = if tokens.is_empty() {
        entries.len()
    } else {
        entries
            .iter()
            .filter(|e| score_phrase(e, &q_low, &tokens) > 0)
            .count()
    };

    let phrases_out: Vec<&'static PhraseEntry> = matched.into_iter().map(|(_, e)| e).collect();
    let (categories_json, situations_json) = build_phrase_facets(entries);

    json!({
        "total": entries.len(),
        "all_query_count": all_query_count,
        "filtered_total": phrases_out.len(),
        "query": q_raw,
        "category": cat_norm,
        "categories": categories_json,
        "situations": situations_json,
        "phrases": phrases_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_index_exposes_all_458_flashcards_with_counter_links() {
        let all = all_phrases();
        let total = all.len();
        assert!(total >= 463, "Expected >=463 phrases, got {total}");

        let unfiltered = filter_phrases(None, None);
        assert_eq!(unfiltered["total"], total);
        assert_eq!(unfiltered["filtered_total"], total);
        assert_eq!(unfiltered["categories"].as_array().unwrap().len(), 8);

        let sum_cats: u64 = unfiltered["categories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["count"].as_u64().unwrap())
            .sum();
        assert_eq!(sum_cats, total as u64);

        let first = &unfiltered["phrases"][0];
        assert!(first["counter_url"]
            .as_str()
            .unwrap()
            .starts_with("/counter/"));
        assert!(first["guide_url"].as_str().unwrap().starts_with("/guides/"));
    }

    #[test]
    fn phrases_filter_supports_english_kanji_romaji_and_category_counts() {
        let jumin = filter_phrases(Some("juminhyo"), None);
        assert!(jumin["filtered_total"].as_u64().unwrap() >= 1);
        assert!(jumin["phrases"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["kanji"].as_str().unwrap().contains("住民票")));

        let housing = filter_phrases(Some("deposit"), Some("housing"));
        assert!(housing["filtered_total"].as_u64().unwrap() >= 1);
        for item in housing["phrases"].as_array().unwrap() {
            assert_eq!(item["category"], "housing");
        }
    }
}
