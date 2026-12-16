use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

use crate::areas::{all_areas, find_area, AreaHub};
use crate::client::local_matcher::{match_guides_locally, LocalHouseholdProfile};
use crate::db::Db;
use crate::error::ApiResult;
use crate::i18n::{self, ReaderLang};
use crate::models::Guide;
use crate::my_number_guard::assert_no_my_number;
use crate::packets::{find_packet, find_packets_for_guide, CounterPacket};
use crate::services::calendar::{all_deadlines, CivicDeadline};
use crate::services::guides::cached_all_guides;
use crate::services::tools::list_tools;
use crate::web_ui::google_search_url_for_query;

fn first_str<'a>(body: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for k in keys {
        if let Some(s) = body.get(*k).and_then(Value::as_str).map(str::trim) {
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn parse_bool_any(body: &Value, keys: &[&str]) -> bool {
    for k in keys {
        match body.get(*k) {
            Some(Value::Bool(b)) => return *b,
            Some(Value::Number(n)) => return n.as_i64().unwrap_or(0) != 0,
            Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" | "y" => return true,
                "false" | "0" | "no" | "off" | "n" | "" => return false,
                _ => {}
            },
            _ => {}
        }
    }
    false
}

fn parse_u32_any(body: &Value, keys: &[&str]) -> Option<u32> {
    for k in keys {
        match body.get(*k) {
            Some(Value::Number(n)) => {
                if n.as_f64().is_some_and(|f| f < 0.0) {
                    return None;
                }
                if let Some(v) = n.as_u64().and_then(|x| u32::try_from(x).ok()) {
                    return Some(v);
                }
            }
            Some(Value::String(s)) => {
                let trimmed = s.trim();
                if trimmed.is_empty()
                    || trimmed.starts_with('-')
                    || !trimmed
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == ',' || c == ' ')
                {
                    return None;
                }
                let digits: String = trimmed.chars().filter(char::is_ascii_digit).collect();
                if let Ok(v) = digits.parse::<u32>() {
                    return Some(v);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_age_token(tok: &str, out: &mut Vec<u32>) {
    let low = tok.trim().to_ascii_lowercase();
    if low.is_empty() {
        return;
    }
    match low.as_str() {
        "baby" | "infant" | "newborn" => out.push(0),
        "preschool" | "toddler" | "hoikuen" => out.push(2),
        "school" | "school_age" | "school-age" | "elementary" => out.push(8),
        _ => {
            if let Ok(age) = low.parse::<u32>() {
                if age <= 25 {
                    out.push(age);
                }
            }
        }
    }
}

fn parse_child_ages(body: &Value) -> Vec<u32> {
    let mut ages = Vec::new();
    for key in ["child_ages", "child", "children_ages"] {
        match body.get(key) {
            Some(Value::Number(n)) => {
                if let Some(age) = n.as_u64().and_then(|v| u32::try_from(v).ok()) {
                    if age <= 25 {
                        ages.push(age);
                    }
                }
            }
            Some(Value::String(s)) => {
                for tok in s.split(|c: char| c == ',' || c.is_whitespace()) {
                    parse_age_token(tok, &mut ages);
                }
            }
            Some(Value::Array(arr)) => {
                for item in arr {
                    if let Some(n) = item.as_u64().and_then(|v| u32::try_from(v).ok()) {
                        if n <= 25 {
                            ages.push(n);
                        }
                    } else if let Some(s) = item.as_str() {
                        for tok in s.split(|c: char| c == ',' || c.is_whitespace()) {
                            parse_age_token(tok, &mut ages);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    ages.sort_unstable();
    ages.dedup();
    ages
}

fn push_interest_tokens(raw: &str, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    for tok in raw.split(',') {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            continue;
        }
        let low = trimmed.to_ascii_lowercase();
        if seen.insert(low.clone()) {
            out.push(low);
        }
    }
}

fn parse_interests(body: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for key in ["interests", "interest"] {
        match body.get(key) {
            Some(Value::String(s)) => push_interest_tokens(s, &mut out, &mut seen),
            Some(Value::Array(arr)) => {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        push_interest_tokens(s, &mut out, &mut seen);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_profile(body: &Value) -> (LocalHouseholdProfile, bool) {
    let mut profile = LocalHouseholdProfile {
        prefecture: first_str(body, &["prefecture", "pref"]).map(|s| s.to_ascii_lowercase()),
        municipality: first_str(body, &["municipality", "mun"]).map(|s| s.to_ascii_lowercase()),
        neighborhood: first_str(body, &["neighborhood"]).map(ToString::to_string),
        resident_type: first_str(body, &["resident_type", "rt"]).map(|s| s.to_ascii_lowercase()),
        years_in_japan: parse_u32_any(body, &["years_in_japan", "yrs"]).map(|y| y.min(80)),
        child_ages: parse_child_ages(body),
        expecting_child: parse_bool_any(body, &["expecting_child", "expecting"]),
        homeowner: parse_bool_any(body, &["homeowner"]),
        planning_solar_or_renovation: parse_bool_any(
            body,
            &["planning_solar_or_renovation", "solar"],
        ),
        freelance_or_business: parse_bool_any(body, &["freelance_or_business", "freelance"]),
        owns_car_or_converting_license: parse_bool_any(
            body,
            &["owns_car_or_converting_license", "car"],
        ),
        planning_to_leave_japan: parse_bool_any(body, &["planning_to_leave_japan", "leaving"]),
        interests: parse_interests(body),
    };

    // Keep prefecture and hub city consistent when pure-CSS cross-filtering leaves a hidden
    // radio from another prefecture checked, or when a user selects only a city.
    if let Some(area) = profile.municipality.as_deref().and_then(resolve_area) {
        let area_pref = area.prefecture.to_ascii_lowercase();
        match profile.prefecture.as_deref() {
            Some(pref) if !pref.eq_ignore_ascii_case(&area_pref) => {
                profile.municipality = None;
            }
            Some(_) => {
                profile.municipality = Some(area.slug.clone());
            }
            None => {
                profile.prefecture = Some(area_pref);
                profile.municipality = Some(area.slug.clone());
            }
        }
    }

    let has_profile = profile.prefecture.is_some()
        || profile.municipality.is_some()
        || profile.neighborhood.is_some()
        || profile.resident_type.is_some()
        || profile.years_in_japan.is_some()
        || !profile.child_ages.is_empty()
        || profile.expecting_child
        || profile.homeowner
        || profile.planning_solar_or_renovation
        || profile.freelance_or_business
        || profile.owns_car_or_converting_license
        || profile.planning_to_leave_japan
        || !profile.interests.is_empty();

    (profile, has_profile)
}

fn resolve_area(raw: &str) -> Option<&'static AreaHub> {
    if let Some(exact) = find_area(raw) {
        return Some(exact);
    }
    let needle = raw.trim().to_ascii_lowercase();
    if needle.is_ascii() && needle.chars().count() < 3 {
        return None;
    }
    all_areas()
        .iter()
        .find(|a| a.slug.starts_with(&needle) || a.name.to_ascii_lowercase().contains(&needle))
}

fn packet_to_json(p: &CounterPacket) -> Value {
    json!({
        "slug": p.slug,
        "title": p.title,
        "japanese_title": p.japanese_title,
        "where_to_go": p.where_to_go,
        "deadline": p.deadline,
        "typical_fee": p.typical_fee,
        "related_guide_slug": p.related_guide_slug,
        "url": format!("/packets/{}", p.slug),
    })
}

fn collect_recommended_packets(
    profile: &LocalHouseholdProfile,
    matched_slugs: &[String],
) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for slug in matched_slugs {
        for p in find_packets_for_guide(slug) {
            if seen.insert(p.slug.as_str()) {
                out.push(packet_to_json(p));
            }
        }
    }

    let mut fallback_slugs: Vec<&'static str> = Vec::new();
    if profile.expecting_child {
        fallback_slugs.push("registering-newborn-baby");
    }
    if profile.child_ages.iter().any(|&a| a <= 5) {
        fallback_slugs.push("applying-for-daycare-hoikuen");
    }
    if profile.owns_car_or_converting_license {
        fallback_slugs.push("converting-drivers-license");
    }
    if profile.planning_to_leave_japan {
        fallback_slugs.push("moving-out-leaving-japan");
    }
    if profile.freelance_or_business {
        fallback_slugs.push("filing-kakutei-shinkoku");
    }
    if profile
        .interests
        .iter()
        .any(|i| matches!(i.as_str(), "moving" | "just-moved" | "arrival" | "banking"))
    {
        fallback_slugs.extend([
            "moving-in-ward-office",
            "opening-japanese-bank-account",
            "maina-card-renewal",
        ]);
    }
    if profile.years_in_japan.unwrap_or(0) >= 3
        || profile
            .interests
            .iter()
            .any(|i| i.contains("pr") || i.contains("visa"))
    {
        fallback_slugs.extend([
            "permanent-residency-application",
            "getting-tax-certificates",
        ]);
    }

    for slug in fallback_slugs {
        if let Some(p) = find_packet(slug) {
            if seen.insert(p.slug.as_str()) {
                out.push(packet_to_json(p));
            }
        }
    }
    out
}

fn has_profile_interest(profile: &LocalHouseholdProfile, needles: &[&str]) -> bool {
    profile
        .interests
        .iter()
        .any(|i| needles.iter().any(|n| i.contains(n)))
}

fn tool_candidates(profile: &LocalHouseholdProfile) -> Vec<(&'static str, &'static str)> {
    let mut picks = Vec::new();
    let rt = profile.resident_type.as_deref().unwrap_or("");
    let tax_focus = profile.years_in_japan.unwrap_or(0) >= 5
        || matches!(rt, "permanent_resident" | "spouse_visa")
        || profile.planning_to_leave_japan
        || has_profile_interest(profile, &["tax", "asset", "exit", "overseas"]);

    if tax_focus {
        picks.push((
            "tax-residency",
            "Check 5-year Permanent Tax Resident status, ¥50M Overseas Asset Report, and Exit Tax.",
        ));
    }
    if profile.freelance_or_business
        || profile.years_in_japan.is_some()
        || has_profile_interest(profile, &["tax", "salary", "furusato", "finance", "income"])
    {
        picks.push((
            "take-home",
            "Estimate FY2026 net salary, Year-2 Resident Tax drop, and safe Furusato Nozei limit.",
        ));
    }
    if matches!(
        rt,
        "work_visa" | "hsp_visa" | "student_visa" | "long_term_resident"
    ) || has_profile_interest(profile, &["pr", "visa", "immigration", "points"])
    {
        picks.push((
            "pr-points",
            "Score your 70/80-point HSP fast-track pathway toward Permanent Residency.",
        ));
    }
    if profile.homeowner
        || profile.planning_solar_or_renovation
        || profile.owns_car_or_converting_license
        || profile.freelance_or_business
        || has_profile_interest(profile, &["loan", "mortgage", "solar", "car", "business"])
    {
        picks.push((
            "loan-finder",
            "Compare verified PR and non-PR lenders for mortgages, solar, car, or startup loans.",
        ));
    }
    if !profile.homeowner
        || profile.planning_to_leave_japan
        || has_profile_interest(profile, &["rent", "moving", "housing", "deposit"])
    {
        picks.push((
            "movein-cost",
            "Audit apartment move-in cash, 0.5-month brokerage fee cap, and UR savings.",
        ));
        picks.push((
            "moveout-cost",
            "Check landlord move-out deductions against MLIT 6-year wallpaper depreciation.",
        ));
    }
    if profile.years_in_japan.unwrap_or(1) <= 2
        || has_profile_interest(profile, &["mail", "bill", "letter"])
    {
        picks.push((
            "mail-decoder",
            "Decode Japanese municipal letters, tax bills, and delivery slips safely.",
        ));
    }
    if picks.is_empty() {
        picks.push((
            "pr-points",
            "Check your Permanent Residency and HSP fast-track point eligibility.",
        ));
        picks.push((
            "tax-residency",
            "Verify your 5-year tax residency and overseas reporting obligations.",
        ));
    }
    picks
}

fn collect_recommended_tools(profile: &LocalHouseholdProfile) -> Vec<Value> {
    let tools_val = list_tools();
    let Some(catalog) = tools_val.get("tools").and_then(Value::as_array) else {
        return Vec::new();
    };
    let by_slug: HashMap<&str, &Value> = catalog
        .iter()
        .filter_map(|t| t.get("slug").and_then(Value::as_str).map(|s| (s, t)))
        .collect();

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (slug, reason) in tool_candidates(profile) {
        if !seen.insert(slug) {
            continue;
        }
        if let Some(tool) = by_slug.get(slug) {
            out.push(json!({
                "slug": slug,
                "path": tool.get("path").and_then(Value::as_str).unwrap_or("/tools"),
                "title": tool.get("title").and_then(Value::as_str).unwrap_or(slug),
                "japanese_title": tool.get("japanese_title").and_then(Value::as_str).unwrap_or(""),
                "summary": tool.get("summary").and_then(Value::as_str).unwrap_or(""),
                "reason": reason,
            }));
        }
    }
    out
}

fn score_life_event_deadlines(id: &str, profile: &LocalHouseholdProfile) -> u32 {
    let mut score = 0u32;
    let is_newcomer = profile.years_in_japan.unwrap_or(9) <= 1
        || has_profile_interest(profile, &["moving", "just-moved", "arrival"]);

    if profile.planning_solar_or_renovation && id == "before-solar-contract-subsidy-approval" {
        score += 100;
    }
    if profile.expecting_child
        && matches!(
            id,
            "within-14-days-newborn-birth" | "within-30-days-newborn-visa"
        )
    {
        score += 95;
    }
    if profile.planning_to_leave_japan
        && matches!(
            id,
            "before-departure-tax-agent-and-pension" | "before-move-out-tenshutsu"
        )
    {
        score += 95;
    }
    if profile.freelance_or_business && id == "within-2-months-blue-return" {
        score += 85;
    }
    if profile.owns_car_or_converting_license && id == "within-2-months-shaken-and-license" {
        score += 80;
    }
    if is_newcomer
        && matches!(
            id,
            "within-14-days-move-in-ward"
                | "within-14-days-nhi-pension-switch"
                | "before-move-out-tenshutsu"
        )
    {
        score += 75;
    }
    if profile.resident_type.is_some()
        && matches!(
            id,
            "within-3-months-visa-maina-renewal" | "within-14-days-isa-org-change"
        )
    {
        score += 65;
    }
    if profile.resident_type.as_deref() == Some("spouse_visa")
        && id == "within-14-days-isa-spouse-change"
    {
        score += 55;
    }
    score
}

fn score_annual_deadlines(id: &str, profile: &LocalHouseholdProfile) -> u32 {
    let mut score = 0u32;
    let has_preschool = profile.child_ages.iter().any(|&a| a <= 5);
    let is_newcomer = profile.years_in_japan.unwrap_or(9) <= 1
        || has_profile_interest(profile, &["moving", "just-moved", "arrival"]);

    if has_preschool && id == "oct-15-hoikuen-april-round" {
        score += 90;
    }
    if profile.years_in_japan.unwrap_or(0) >= 5 && id == "jun-30-overseas-asset-report" {
        score += 90;
    }
    if profile.freelance_or_business
        && matches!(
            id,
            "feb-16-mar-15-kakutei-shinkoku" | "mar-31-consumption-tax-fy-cutoff"
        )
    {
        score += 85;
    }
    if profile.owns_car_or_converting_license
        && matches!(
            id,
            "apr-01-vehicle-tax-snapshot" | "may-31-vehicle-tax-payment"
        )
    {
        score += 80;
    }
    if profile.homeowner
        && matches!(
            id,
            "apr-01-fixed-asset-valuation-review" | "sep-01-disaster-prevention-day"
        )
    {
        score += 70;
    }
    if is_newcomer && id == "jan-01-juminhyo-resident-tax-snapshot" {
        score += 75;
    }
    if has_profile_interest(profile, &["tax", "furusato", "finance"])
        && matches!(
            id,
            "jan-10-furusato-one-stop"
                | "feb-16-mar-15-kakutei-shinkoku"
                | "jun-30-resident-tax-and-nhi-notices"
                | "dec-31-furusato-nisa-cutoff"
        )
    {
        score += 60;
    }
    score
}

fn collect_urgent_deadlines(profile: &LocalHouseholdProfile) -> Vec<Value> {
    let mut scored: Vec<(u32, bool, &'static CivicDeadline)> = all_deadlines()
        .iter()
        .filter_map(|d| {
            let s =
                score_life_event_deadlines(&d.id, profile) + score_annual_deadlines(&d.id, profile);
            (s > 0).then_some((s, d.kind == "life_event", d))
        })
        .collect();

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.id.cmp(&b.2.id))
    });

    scored
        .into_iter()
        .take(10)
        .map(|(_, _, d)| {
            json!({
                "id": d.id,
                "kind": d.kind,
                "category": d.category,
                "title": d.title,
                "japanese_title": d.japanese_title,
                "date_label": d.date_label,
                "window_days": d.window_days,
                "trigger": d.trigger,
                "summary": d.summary,
                "watch_out": d.watch_out,
                "calendar_url": format!("/calendar?filter={}#{}", d.category, d.id),
                "ics_url": format!("/calendar/event/{}.ics", d.id),
            })
        })
        .collect()
}

fn enrich_matched_guides(
    matched: &[crate::client::local_matcher::MatchedGuide],
    guides: &[Guide],
    area_hub: Option<&AreaHub>,
    profile: &LocalHouseholdProfile,
    lang: ReaderLang,
) -> (Vec<Value>, Vec<String>) {
    let guide_map: HashMap<&str, &Guide> = guides.iter().map(|g| (g.slug.as_str(), g)).collect();
    let city_prefix = area_hub
        .map(|a| a.japanese_name.as_str())
        .or(profile.neighborhood.as_deref())
        .or(profile.municipality.as_deref())
        .unwrap_or("[市区町村名]");
    let mut items = Vec::new();
    let mut slugs = Vec::new();
    for m in matched.iter().take(18) {
        let guide_opt = guide_map.get(m.slug.as_str()).copied();
        let summary = guide_opt.map_or("", |g| g.summary.as_str());
        let search_items: Vec<Value> = guide_opt
            .map(|g| {
                g.japanese_terms
                    .iter()
                    .take(3)
                    .map(|t| {
                        let query = format!("{city_prefix} {}", t.search_query);
                        let subtitle = t.meaning(lang);
                        json!({
                            "query": query,
                            "subtitle": subtitle,
                            "search_url": google_search_url_for_query(&query),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let packets: Vec<Value> = find_packets_for_guide(&m.slug)
            .into_iter()
            .map(|p| json!({ "slug": p.slug, "title": p.title, "url": format!("/packets/{}", p.slug) }))
            .collect();
        slugs.push(m.slug.clone());
        items.push(json!({
            "slug": m.slug,
            "title": m.title,
            "category": m.category,
            "score": m.score,
            "reasons": m.reasons,
            "local_search_hints": m.local_search_hints,
            "local_search_items": search_items,
            "summary": summary,
            "url": format!("/guides/{}", m.slug),
            "packets": packets,
        }));
    }
    (items, slugs)
}

pub fn build_checklist(db: &Db, body: &Value) -> ApiResult<Value> {
    assert_no_my_number("/api/v1/checklist", &[], None, Some(body))?;
    let (profile, has_profile) = parse_profile(body);
    if !has_profile {
        return Ok(json!({
            "has_profile": false,
            "profile": profile,
            "alerts": [],
            "matched_guides": [],
            "recommended_packets": [],
            "recommended_tools": [],
            "local_area_hub": null,
            "urgent_deadlines": [],
        }));
    }

    let area_hub = profile.municipality.as_deref().and_then(resolve_area);
    let mut match_profile = profile.clone();
    if let Some(area) = area_hub {
        match_profile.municipality = Some(area.slug.clone());
    }

    let guides = cached_all_guides(db)?;
    let report = match_guides_locally(&match_profile, &guides);
    let lang = i18n::current_reader_lang();
    let (matched_guides, matched_slugs) =
        enrich_matched_guides(&report.matched_guides, &guides, area_hub, &match_profile, lang);

    let local_area_hub = area_hub.map(|a| {
        json!({
            "slug": a.slug,
            "name": a.name,
            "japanese_name": a.japanese_name,
            "prefecture": a.prefecture,
            "summary": a.summary,
            "city_hall": a.city_hall,
            "english_support": a.english_support,
            "url": format!("/areas/{}", a.slug),
            "compare_url": format!("/areas/compare?a={}", a.slug),
        })
    });

    Ok(json!({
        "has_profile": true,
        "profile": profile,
        "alerts": report.alerts,
        "matched_guides": matched_guides,
        "recommended_packets": collect_recommended_packets(&match_profile, &matched_slugs),
        "recommended_tools": collect_recommended_tools(&match_profile),
        "local_area_hub": local_area_hub,
        "urgent_deadlines": collect_urgent_deadlines(&match_profile),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seeds::all_kanto_guides;

    fn test_db() -> Db {
        let db = Db::open_in_memory().unwrap();
        db.migrate().unwrap();
        db.seed_guides(&all_kanto_guides()).unwrap();
        db
    }

    #[test]
    fn checklist_empty_profile_returns_clean_unconfigured_state() {
        let db = test_db();
        let res = build_checklist(&db, &json!({})).unwrap();
        assert_eq!(res["has_profile"], false);
        assert!(res["matched_guides"].as_array().unwrap().is_empty());
        assert!(res["local_area_hub"].is_null());
    }

    #[test]
    fn checklist_supports_comma_and_array_inputs_and_integrates_all_services() {
        let db = test_db();
        let res = build_checklist(
            &db,
            &json!({
                "pref": "tokyo",
                "mun": "setagaya-ku",
                "rt": "work_visa",
                "yrs": "6",
                "child_ages": "2, 8",
                "planning_solar_or_renovation": "on",
                "interests": ["daycare, solar", "taxes"]
            }),
        )
        .unwrap();

        assert_eq!(res["has_profile"], true);
        assert_eq!(res["local_area_hub"]["slug"], "setagaya-ku");
        assert!(res["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a.as_str().unwrap().contains("Year 6+")));
        assert!(res["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a.as_str().unwrap().contains("Kofu Kettei Mae Chakko")));
        assert!(res["matched_guides"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["slug"] == "daycare-hoikuen-kanto"));
        assert!(res["recommended_packets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["slug"] == "applying-for-daycare-hoikuen"));
        assert!(res["recommended_tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["slug"] == "tax-residency"));
        assert!(res["urgent_deadlines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "before-solar-contract-subsidy-approval"));

        let neg_yrs = build_checklist(&db, &json!({ "yrs": "-5" })).unwrap();
        assert_eq!(neg_yrs["has_profile"], false);
        assert!(neg_yrs["profile"]["years_in_japan"].is_null());

        let neg_num =
            build_checklist(&db, &json!({ "years_in_japan": -5, "pref": "tokyo" })).unwrap();
        assert_eq!(neg_num["has_profile"], true);
        assert!(neg_num["profile"]["years_in_japan"].is_null());
    }

    #[test]
    fn checklist_reconciles_prefecture_and_municipality_cross_filter() {
        let db = test_db();

        // Mismatched pref + hub city clears the leftover city hub cleanly.
        let mismatched =
            build_checklist(&db, &json!({ "pref": "kanagawa", "mun": "setagaya-ku" })).unwrap();
        assert_eq!(mismatched["has_profile"], true);
        assert_eq!(mismatched["profile"]["prefecture"], "kanagawa");
        assert!(mismatched["profile"]["municipality"].is_null());
        assert!(mismatched["local_area_hub"].is_null());

        // City-only selection auto-populates its Kanto prefecture.
        let city_only = build_checklist(&db, &json!({ "mun": "yokohama-shi" })).unwrap();
        assert_eq!(city_only["has_profile"], true);
        assert_eq!(city_only["profile"]["prefecture"], "kanagawa");
        assert_eq!(city_only["profile"]["municipality"], "yokohama-shi");
        assert_eq!(city_only["local_area_hub"]["slug"], "yokohama-shi");

        // Non-hub custom municipality under a prefecture is preserved.
        let non_hub =
            build_checklist(&db, &json!({ "pref": "tokyo", "mun": "nerima-ku" })).unwrap();
        assert_eq!(non_hub["profile"]["prefecture"], "tokyo");
        assert_eq!(non_hub["profile"]["municipality"], "nerima-ku");
        assert!(non_hub["local_area_hub"].is_null());
    }
}
