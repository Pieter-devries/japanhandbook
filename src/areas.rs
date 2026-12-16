use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use crate::citations::validate_citations_slice;
use crate::content::read_content_dir_json;
use crate::error::{ApiError, ApiResult};
use crate::models::Citation;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CityHallInfo {
    pub name: String,
    pub address: String,
    pub hours: String,
    pub phone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EnglishSupportInfo {
    pub name: String,
    pub details: String,
    pub phone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AreaHighlight {
    pub topic: String,
    pub summary: String,
    pub guide_slug: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AreaCompareFacts {
    #[serde(default)]
    pub structure: String,
    #[serde(default)]
    pub registration_office: String,
    #[serde(default)]
    pub weekday_hours: String,
    #[serde(default)]
    pub extra_hours: String,
    #[serde(default)]
    pub english_tier: String,
    #[serde(default)]
    pub english_schedule: String,
    #[serde(default)]
    pub daycare_tags: Vec<String>,
    #[serde(default)]
    pub daycare_note: String,
    #[serde(default)]
    pub solar_stacking: String,
    #[serde(default)]
    pub solar_items: String,
    #[serde(default)]
    pub trash_bags: String,
    #[serde(default)]
    pub trash_note: String,
    #[serde(default)]
    pub hazards: Vec<String>,
    #[serde(default)]
    pub hazard_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AreaHub {
    pub slug: String,
    pub name: String,
    pub japanese_name: String,
    pub prefecture: String,
    pub summary: String,
    pub city_hall: CityHallInfo,
    pub english_support: EnglishSupportInfo,
    #[serde(default)]
    pub compare_facts: AreaCompareFacts,
    #[serde(default)]
    pub highlights: Vec<AreaHighlight>,
    #[serde(default)]
    pub citations: Vec<Citation>,
    pub last_verified_at: String,
}

impl AreaHub {
    /// Returns the macro-region (`"Kanto"` or `"Kansai"`) for this area hub.
    pub fn region(&self) -> &'static str {
        match self.prefecture.as_str() {
            "Osaka" | "Kyoto" | "Hyogo" => "Kansai",
            _ => "Kanto",
        }
    }

    /// Returns the Japanese prefecture name for this area hub.
    pub fn prefecture_ja(&self) -> &'static str {
        match self.prefecture.as_str() {
            "Tokyo" => "東京都",
            "Kanagawa" => "神奈川県",
            "Saitama" => "埼玉県",
            "Chiba" => "千葉県",
            "Osaka" => "大阪府",
            "Kyoto" => "京都府",
            "Hyogo" => "兵庫県",
            _ => "",
        }
    }

    /// Returns the Japanese prefectural police department name for local search substitution.
    pub fn police_ja(&self) -> &'static str {
        match self.prefecture.as_str() {
            "Tokyo" => "警視庁",
            "Kanagawa" => "神奈川県警察",
            "Saitama" => "埼玉県警察",
            "Chiba" => "千葉県警察",
            "Osaka" => "大阪府警察",
            "Kyoto" => "京都府警察",
            "Hyogo" => "兵庫県警察",
            _ => "警察",
        }
    }

    /// Verified FY2026 Kyokai Kenpo health insurance rate (employee share, combined total)
    /// aligned with `src/services/salary_tax.rs`.
    pub fn fy2026_kenpo_rates(&self) -> (&'static str, &'static str) {
        match self.prefecture.as_str() {
            "Tokyo" => ("4.925%", "9.85% total"),
            "Kanagawa" => ("4.960%", "9.92% total"),
            "Saitama" => ("4.835%", "9.67% total"),
            "Chiba" => ("4.865%", "9.73% total"),
            "Osaka" => ("5.065%", "10.13% total"),
            "Kyoto" => ("4.945%", "9.89% total"),
            "Hyogo" => ("5.060%", "10.12% total"),
            _ => ("—", ""),
        }
    }
}

thread_local! {
    static ACTIVE_READER_CITY: Cell<Option<&'static AreaHub>> = const { Cell::new(None) };
}

struct CityResetGuard(Option<&'static AreaHub>);

impl Drop for CityResetGuard {
    fn drop(&mut self) {
        ACTIVE_READER_CITY.with(|cell| cell.set(self.0));
    }
}

/// Runs `f` with the thread-local active [`AreaHub`] set for the duration of an HTTP request.
pub fn with_reader_city<R>(city: Option<&'static AreaHub>, f: impl FnOnce() -> R) -> R {
    let prev = ACTIVE_READER_CITY.with(|cell| {
        let old = cell.get();
        cell.set(city);
        old
    });
    let _guard = CityResetGuard(prev);
    f()
}

/// Returns the active [`AreaHub`] for the current synchronous request (defaults to `None`).
pub fn current_reader_city() -> Option<&'static AreaHub> {
    ACTIVE_READER_CITY.with(Cell::get)
}

pub fn all_areas() -> &'static [AreaHub] {
    static AREAS: OnceLock<Vec<AreaHub>> = OnceLock::new();
    AREAS.get_or_init(|| {
        let entries = read_content_dir_json("areas")
            .unwrap_or_else(|e| panic!("Failed to load areas from CONTENT_DIR: {e}"));
        assert!(
            !entries.is_empty(),
            "No area JSON files found under CONTENT_DIR/areas"
        );
        let mut seen_slugs = HashSet::with_capacity(entries.len());
        entries
            .into_iter()
            .map(|(path, raw)| {
                let expected_slug = Path::new(&path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_else(|| panic!("Invalid area JSON filename: {path}"));
                let area: AreaHub = serde_json::from_str(&raw)
                    .unwrap_or_else(|e| panic!("Invalid area JSON for {path}: {e}"));
                assert_eq!(
                    area.slug, expected_slug,
                    "Area JSON slug mismatch in {path}: expected {expected_slug}, got {}",
                    area.slug
                );
                assert!(
                    seen_slugs.insert(area.slug.clone()),
                    "Duplicate area slug '{}' in {path}",
                    area.slug
                );
                validate_citations_slice(&area.citations)
                    .unwrap_or_else(|e| panic!("Invalid citations in area {path}: {e}"));
                area
            })
            .collect()
    })
}

pub fn find_area(slug: &str) -> Option<&'static AreaHub> {
    let needle = slug.trim().to_ascii_lowercase();
    all_areas().iter().find(|a| a.slug == needle)
}

pub fn list_areas_by_prefecture(prefecture: Option<&str>) -> Vec<&'static AreaHub> {
    match prefecture.map(str::trim).filter(|s| !s.is_empty()) {
        None => all_areas().iter().collect(),
        Some(pref) => {
            let p_low = pref.to_ascii_lowercase();
            all_areas()
                .iter()
                .filter(|a| a.prefecture.to_ascii_lowercase() == p_low)
                .collect()
        }
    }
}

pub fn area_prefectures() -> &'static [&'static str] {
    &[
        "Tokyo", "Kanagawa", "Saitama", "Chiba", "Osaka", "Kyoto", "Hyogo",
    ]
}

fn has_weekend_or_evening_counter(hours: &str) -> bool {
    let low = hours
        .to_ascii_lowercase()
        .replace("closed weekends", "")
        .replace("closed weekend", "");
    ["saturday", "sunday", "19:00", "20:00", "weekend", "evening"]
        .iter()
        .any(|pat| low.contains(pat))
}

pub fn compare_areas(slugs: &[&str]) -> ApiResult<Value> {
    let requested: Vec<String> = slugs
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let candidates: Vec<&str> = if requested.is_empty() {
        vec!["setagaya-ku", "minato-ku"]
    } else {
        requested.iter().map(String::as_str).collect()
    };

    let mut includes_all = false;
    let mut resolved: Vec<&'static AreaHub> = Vec::new();
    let mut seen: HashSet<&'static str> = HashSet::new();

    for raw in candidates {
        if raw == "all" {
            includes_all = true;
            continue;
        }
        let area =
            find_area(raw).ok_or_else(|| ApiError::not_found(format!("Area '{raw}' not found")))?;
        if seen.insert(area.slug.as_str()) && resolved.len() < 4 {
            resolved.push(area);
        }
    }

    let selected: Vec<&'static AreaHub> = if includes_all {
        all_areas().iter().collect()
    } else {
        resolved
    };

    let areas_json: Vec<Value> = selected
        .iter()
        .map(|area| {
            let mut val = serde_json::to_value(area).unwrap_or_else(|_| json!({}));
            let (kenpo_emp, kenpo_tot) = area.fy2026_kenpo_rates();
            if let Some(map) = val.as_object_mut() {
                map.insert(
                    "region".to_string(),
                    Value::String(area.region().to_string()),
                );
                map.insert(
                    "weekend_or_evening_counter".to_string(),
                    Value::Bool(has_weekend_or_evening_counter(&area.city_hall.hours)),
                );
                map.insert(
                    "fy2026_kenpo_employee_pct".to_string(),
                    Value::String(kenpo_emp.to_string()),
                );
                map.insert(
                    "fy2026_kenpo_total_pct".to_string(),
                    Value::String(kenpo_tot.to_string()),
                );
            }
            val
        })
        .collect();

    let all_areas_options: Vec<Value> = all_areas()
        .iter()
        .map(|a| {
            json!({
                "slug": a.slug,
                "name": a.name,
                "japanese_name": a.japanese_name,
                "prefecture": a.prefecture,
            })
        })
        .collect();

    let selected_slugs: Vec<&str> = selected.iter().map(|a| a.slug.as_str()).collect();

    Ok(json!({
        "areas": areas_json,
        "all_areas_options": all_areas_options,
        "selected_slugs": selected_slugs,
    }))
}

/// Compact, token-minimal Markdown representation of a Kanto/Kansai Area Hub for AI agents.
pub fn render_area_markdown(area: &AreaHub) -> String {
    let (kenpo_emp, kenpo_tot) = area.fy2026_kenpo_rates();
    let mut lines = vec![
        "---".to_string(),
        format!("slug: {}", area.slug),
        format!("name: {}", area.name),
        format!("japanese_name: {}", area.japanese_name),
        format!("region: {}", area.region()),
        format!("prefecture: {} ({})", area.prefecture, area.prefecture_ja()),
        format!("fy2026_kyokai_kenpo_employee: {kenpo_emp}"),
        format!("last_verified_at: {}", area.last_verified_at),
        "---".to_string(),
        String::new(),
        format!("# {} ({}) — {} Hub", area.name, area.japanese_name, area.region()),
        String::new(),
        area.summary.clone(),
        String::new(),
        "## City Hall & Resident Counter".to_string(),
        format!("- **Office**: {}", area.city_hall.name),
        format!("- **Address**: {}", area.city_hall.address),
        format!("- **Hours**: {}", area.city_hall.hours),
        format!("- **Phone**: {}", area.city_hall.phone),
        format!("- **FY2026 Kyokai Kenpo Health Rate**: {kenpo_emp} employee ({kenpo_tot})"),
        String::new(),
        "## Multilingual / English Support".to_string(),
        format!("- **Desk**: {}", area.english_support.name),
        format!("- **Phone**: {}", area.english_support.phone),
        format!("- **Details**: {}", area.english_support.details),
        String::new(),
    ];
    if !area.highlights.is_empty() {
        lines.push("## Local Rules & Highlights".to_string());
        for h in &area.highlights {
            lines.push(format!(
                "- **{}**: {} (Guide: `/api/v1/guides/{}.md`)",
                h.topic, h.summary, h.guide_slug
            ));
        }
        lines.push(String::new());
    }
    lines.push("## Primary Sources".to_string());
    for c in &area.citations {
        lines.push(format!("- [{}]({}) (`{}`, {})", c.title, c.url, c.authority_type, c.language));
    }
    lines.push(String::new());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_areas_defaults_dedups_supports_all_and_flags_unknown() {
        let def = compare_areas(&[]).unwrap();
        assert_eq!(def["selected_slugs"], json!(["setagaya-ku", "minato-ku"]));
        assert_eq!(def["areas"].as_array().unwrap().len(), 2);
        assert_eq!(def["areas"][0]["weekend_or_evening_counter"], true);
        assert_eq!(def["areas"][1]["weekend_or_evening_counter"], true);
        assert_eq!(def["all_areas_options"].as_array().unwrap().len(), 13);

        let all = compare_areas(&["all"]).unwrap();
        let all_arr = all["areas"].as_array().unwrap();
        assert_eq!(all_arr.len(), 13);
        for item in all_arr {
            let slug = item["slug"].as_str().unwrap();
            let cf = &item["compare_facts"];
            assert!(!cf["structure"].as_str().unwrap_or("").is_empty(), "Missing structure for {slug}");
            assert!(!cf["weekday_hours"].as_str().unwrap_or("").is_empty(), "Missing weekday_hours for {slug}");
            assert!(!cf["english_tier"].as_str().unwrap_or("").is_empty(), "Missing english_tier for {slug}");
            assert!(!cf["solar_stacking"].as_str().unwrap_or("").is_empty(), "Missing solar_stacking for {slug}");
            assert!(!cf["trash_bags"].as_str().unwrap_or("").is_empty(), "Missing trash_bags for {slug}");
            assert!(
                !cf["hazards"].as_array().map(Vec::is_empty).unwrap_or(true),
                "Missing hazards for {slug}"
            );
            assert!(
                item["fy2026_kenpo_employee_pct"].as_str().unwrap_or("").ends_with('%'),
                "Missing FY2026 Kenpo rate for {slug}"
            );
        }

        let dedup_cap = compare_areas(&[
            "setagaya-ku",
            "setagaya-ku",
            "minato-ku",
            "shibuya-ku",
            "shinjuku-ku",
            "meguro-ku",
        ])
        .unwrap();
        assert_eq!(
            dedup_cap["selected_slugs"],
            json!(["setagaya-ku", "minato-ku", "shibuya-ku", "shinjuku-ku"])
        );

        let missing = compare_areas(&["setagaya-ku", "unknown-ward"]);
        assert!(missing.is_err());
        assert_eq!(missing.unwrap_err().status, 404);

        let chiba_cmp = compare_areas(&["chiba-shi", "setagaya-ku", "minato-ku"]).unwrap();
        assert_eq!(chiba_cmp["areas"][0]["slug"], "chiba-shi");
        assert_eq!(chiba_cmp["areas"][0]["weekend_or_evening_counter"], false);
        assert_eq!(chiba_cmp["areas"][1]["weekend_or_evening_counter"], true);
        assert_eq!(chiba_cmp["areas"][2]["weekend_or_evening_counter"], true);
    }

    #[test]
    fn area_prefecture_ja_police_ja_and_panic_safe_reader_city_context() {
        let setagaya = find_area("setagaya-ku").expect("setagaya-ku");
        let kamakura = find_area("kamakura-shi").expect("kamakura-shi");
        let saitama = find_area("saitama-shi").expect("saitama-shi");
        let chiba = find_area("chiba-shi").expect("chiba-shi");

        assert_eq!(setagaya.prefecture_ja(), "東京都");
        assert_eq!(setagaya.police_ja(), "警視庁");
        assert_eq!(kamakura.prefecture_ja(), "神奈川県");
        assert_eq!(kamakura.police_ja(), "神奈川県警察");
        assert_eq!(saitama.prefecture_ja(), "埼玉県");
        assert_eq!(saitama.police_ja(), "埼玉県警察");
        assert_eq!(chiba.prefecture_ja(), "千葉県");
        assert_eq!(chiba.police_ja(), "千葉県警察");
        let osaka = find_area("osaka-shi").expect("osaka-shi");
        let kyoto = find_area("kyoto-shi").expect("kyoto-shi");
        let kobe = find_area("kobe-shi").expect("kobe-shi");
        assert_eq!(osaka.region(), "Kansai");
        assert_eq!(osaka.prefecture_ja(), "大阪府");
        assert_eq!(osaka.police_ja(), "大阪府警察");
        assert_eq!(kyoto.region(), "Kansai");
        assert_eq!(kyoto.prefecture_ja(), "京都府");
        assert_eq!(kyoto.police_ja(), "京都府警察");
        assert_eq!(kobe.region(), "Kansai");
        assert_eq!(kobe.prefecture_ja(), "兵庫県");
        assert_eq!(kobe.police_ja(), "兵庫県警察");

        assert!(current_reader_city().is_none());
        let nested = with_reader_city(Some(kamakura), || {
            assert_eq!(current_reader_city().map(|a| a.slug.as_str()), Some("kamakura-shi"));
            with_reader_city(Some(setagaya), || {
                assert_eq!(current_reader_city().map(|a| a.slug.as_str()), Some("setagaya-ku"));
            });
            assert_eq!(current_reader_city().map(|a| a.slug.as_str()), Some("kamakura-shi"));
            true
        });
        assert!(nested);
        assert!(current_reader_city().is_none());

        let panicked = std::panic::catch_unwind(|| {
            with_reader_city(Some(kamakura), || {
                assert_eq!(current_reader_city().map(|a| a.slug.as_str()), Some("kamakura-shi"));
                panic!("simulated handler panic");
            });
        });
        assert!(panicked.is_err());
        assert!(
            current_reader_city().is_none(),
            "RAII guard must reset ACTIVE_READER_CITY after panic"
        );
    }
}
