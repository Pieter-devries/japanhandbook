mod common;

use common::TestServer;
use japanhandbook::areas::all_areas;
use japanhandbook::citations::is_authoritative_url;
use japanhandbook::content::read_content_file;
use japanhandbook::rules::try_load_calculator_rules;
use japanhandbook::services::tools::list_tools;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::process::Command;

const LEGACY_BROKEN_SUBSTRINGS: &[&str] = &[
    "hokenryo/gaku/index.html",
    "kokunen/hokenryo/index.html",
    "kisei_shohi_00002",
    "tk3_000001_00057",
    "newimmiact_3_index",
    "jhf.go.jp/loan/yushi/info/",
    "g7/cat330/sb3150",
];

#[test]
fn calculator_rules_loads_and_all_sources_are_authoritative() {
    let rules = try_load_calculator_rules().expect("calculator_rules.json must load cleanly");
    assert!(rules.schema_version >= 1);
    assert_eq!(rules.default_tax_year, 2026);
    assert!(rules.take_home.supported_tax_years.contains(&2025));
    assert!(rules.take_home.supported_tax_years.contains(&2026));

    let sources = rules.all_official_sources();
    assert!(
        sources.len() >= 35,
        "Expected >= 35 centralized official sources, got {}",
        sources.len()
    );
    for (tool, src) in sources {
        assert!(
            is_authoritative_url(&src.url),
            "Non-authoritative source URL in calculator_rules.json ({tool}): {}",
            src.url
        );
        let raw_lower = src.url.to_ascii_lowercase();
        for bad in LEGACY_BROKEN_SUBSTRINGS {
            assert!(
                !raw_lower.contains(bad),
                "Legacy drifted URL fragment '{bad}' found in calculator_rules.json ({tool}): {}",
                src.url
            );
        }
    }
}

#[test]
fn upstream_watches_covers_all_12_tools_with_valid_metadata() {
    let raw = read_content_file("data_sources/upstream_watches.json")
        .expect("read upstream_watches.json");
    let doc: Value = serde_json::from_str(&raw).expect("parse upstream_watches.json");
    assert_eq!(doc["schema_version"].as_u64(), Some(1));
    assert!(doc["verified_at"].as_str().unwrap_or("").len() == 10);

    let mut expected_tools: HashSet<String> = ["scam-check", "calendar"]
        .into_iter()
        .map(str::to_string)
        .collect();
    for item in list_tools()["tools"].as_array().expect("tools list") {
        if let Some(slug) = item["slug"].as_str() {
            expected_tools.insert(slug.to_string());
        }
    }
    assert_eq!(
        expected_tools.len(),
        12,
        "Expected 12 unique JapanHandbook tools, got {:?}",
        expected_tools
    );

    let tracked: HashSet<String> = doc["tracked_tools"]
        .as_array()
        .expect("tracked_tools array")
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    assert_eq!(tracked, expected_tools);

    let watches = doc["watches"].as_array().expect("watches array");
    assert!(watches.len() >= 42);

    let mut seen_ids = HashSet::new();
    let mut covered_tools = HashSet::new();
    for watch in watches {
        let id = watch["id"].as_str().expect("watch id");
        assert!(seen_ids.insert(id.to_string()), "Duplicate watch id: {id}");

        let url = watch["url"].as_str().expect("watch url");
        assert!(
            is_authoritative_url(url),
            "Watch {id} has non-authoritative url: {url}"
        );

        let refs = watch["param_refs"]
            .as_array()
            .expect("param_refs array");
        assert!(!refs.is_empty(), "Watch {id} has empty param_refs");

        let review_by = watch["review_by"].as_str().expect("review_by string");
        assert_eq!(review_by.len(), 10, "Invalid review_by date in {id}: {review_by}");
        assert_eq!(&review_by[4..5], "-");
        assert_eq!(&review_by[7..8], "-");

        for tool in watch["tools"].as_array().expect("watch tools array") {
            let slug = tool.as_str().expect("tool slug");
            assert!(
                expected_tools.contains(slug),
                "Watch {id} references unknown tool '{slug}'"
            );
            covered_tools.insert(slug.to_string());
        }
    }

    assert_eq!(
        covered_tools, expected_tools,
        "Uncovered tools in upstream_watches.json: {:?}",
        expected_tools.difference(&covered_tools).collect::<Vec<_>>()
    );
}

#[test]
fn no_legacy_broken_or_soft404_urls_in_data_sources_or_live_calculator_apis() {
    for rel in [
        "data_sources/calculator_rules.json",
        "data_sources/loans_verified.json",
        "data_sources/mail_decoder.json",
        "data_sources/civic_deadlines.json",
        "data_sources/form_helper.json",
        "data_sources/medicine_import_rules.json",
        "data_sources/upstream_watches.json",
        "packets/permanent-residency-application.json",
        "guides/immigration/visas-permanent-residency-hsp-kanto.json",
        "guides/housing/selling-a-house-capital-gains-30m-deduction-kanto.json",
        "guides/housing/mortgages-home-loans-buying-property-kanto.json",
        "guides/finance/loans-in-japan-house-car-solar-foreigners-kanto.json",
    ] {
        let raw = read_content_file(rel).expect(rel);
        for bad in LEGACY_BROKEN_SUBSTRINGS {
            assert!(
                !raw.contains(bad),
                "Content file {rel} still contains legacy broken/soft-404 URL fragment '{bad}'"
            );
        }
    }

    let srv = TestServer::start();
    let api_calls = [
        (
            "/api/v1/tools/take-home",
            json!({"annual_gross_yen": 6_000_000, "prefecture": "tokyo"}),
        ),
        (
            "/api/v1/tools/furusato",
            json!({"mode": "quick", "annual_salary_yen": 8_000_000, "prefecture": "tokyo"}),
        ),
        (
            "/api/v1/tools/pr-points",
            json!({"track": "technical", "annual_income_jpy": 8_000_000}),
        ),
        (
            "/api/v1/tools/tax-residency",
            json!({"overseas_assets_jpy": 60_000_000, "annual_income_jpy": 12_000_000}),
        ),
        (
            "/api/v1/tools/moveout-cost",
            json!({"deposit_paid_jpy": 200_000}),
        ),
        (
            "/api/v1/tools/movein-cost",
            json!({"monthly_rent_yen": 120_000, "management_fee_yen": 8_000}),
        ),
        (
            "/api/v1/tools/loan-finder",
            json!({"purpose": "house_buy", "visa_status": "pr", "loan_amount_jpy": 45_000_000, "term_years": 35, "quoted_apr_pct": 1.5}),
        ),
        (
            "/api/v1/scam-check/analyze",
            json!({"category": "door_to_door_inspection", "sales_channel": "door_to_door", "signals": ["unsolicited_free_inspection"], "notes": "Free inspection push"}),
        ),
    ];

    for (path, payload) in api_calls {
        let resp = srv.json("POST", path, &[], Some(&payload));
        assert_eq!(resp.status, 200, "POST {path} failed: {}", resp.text());
        let body = resp.text();
        for bad in LEGACY_BROKEN_SUBSTRINGS {
            assert!(
                !body.contains(bad),
                "Response from {path} still contains legacy broken/soft-404 URL '{bad}'"
            );
        }
    }
}

#[test]
fn single_source_of_truth_parity_between_rules_areas_api_and_ssr_ui() {
    let rules = try_load_calculator_rules().expect("calculator_rules.json");

    // 1. AreaHub Kenpo lookup matches centralized calculator_rules.json
    let areas = all_areas();
    assert!(!areas.is_empty());
    for area in areas {
        let (area_emp, area_tot) = area.fy2026_kenpo_rates();
        let (rule_emp, rule_tot) = rules.fy2026_kenpo_rate_labels(&area.prefecture);
        assert_eq!(
            (area_emp, area_tot),
            (rule_emp, rule_tot),
            "Area {} ({}) Kenpo rates drifted from calculator_rules.json",
            area.slug,
            area.prefecture
        );
    }

    // 2. SSR /tools/take-home and /tools/furusato dropdown labels derive dynamically from rules
    let srv = TestServer::start();
    let (tyo_emp, _) = rules.fy2026_kenpo_rate_labels("tokyo");
    let (osa_emp, _) = rules.fy2026_kenpo_rate_labels("osaka");
    let max_basic_k = rules.max_basic_deduction_yen(2026) / 1_000;
    let max_basic_man = rules.max_basic_deduction_yen(2026) / 10_000;

    let th_en = srv.get("/tools/take-home").text();
    assert!(th_en.contains(&format!("Tokyo — Kanto (FY2026: {tyo_emp} health)")));
    assert!(th_en.contains(&format!("Osaka — Kansai (FY2026: {osa_emp} health)")));
    assert!(th_en.contains("¥1,040k Basic Deduction"));
    assert_eq!(max_basic_k, 1_040);

    let fn_en = srv.get("/tools/furusato").text();
    assert!(fn_en.contains(&format!("Tokyo ({tyo_emp})")));
    assert!(fn_en.contains(&format!("Osaka ({osa_emp})")));
    assert!(fn_en.contains("2026 (¥1,040k Basic Ded.)"));

    let fn_ja = srv.get("/tools/furusato?lang=ja").text();
    assert!(fn_ja.contains(&format!("東京都 ({tyo_emp})")));
    assert!(fn_ja.contains(&format!("2026年 (基礎控除{max_basic_man}万円)")));

    let fn_zh = srv.get("/tools/furusato?lang=zh-Hans").text();
    assert!(fn_zh.contains(&format!("东京都 ({tyo_emp})")));
    assert!(fn_zh.contains(&format!("2026 年 (基础扣除 {max_basic_man} 万日元)")));

    // 3. Furusato API follows centralized One-Stop ceiling rule
    let over_ceiling = rules.furusato.one_stop_salary_ceiling_yen + 1_000_000;
    let f_resp = srv
        .json(
            "POST",
            "/api/v1/tools/furusato",
            &[],
            Some(&json!({"mode": "quick", "annual_salary_yen": over_ceiling})),
        )
        .json()
        .expect("furusato json");
    assert_eq!(f_resp["filing"]["salary_over_20m"], true);
    assert_eq!(f_resp["filing"]["one_stop_eligible"], false);

    // 4. Rule parity for pr-points, tax-residency, moveout-cost, movein-cost, and scam-check
    let pr_resp = srv
        .json(
            "POST",
            "/api/v1/tools/pr-points",
            &[],
            Some(&json!({
                "track": "research",
                "education": "doctorate",
                "annual_income_jpy": 8_000_000,
                "jlpt": "n1",
                "top_world_university": true,
                "research_achievements": 1,
                "years_in_japan": 1.0,
                "hsp_points_held_years": 1.0,
                "current_visa_length_years": rules.pr_points.min_visa_length_years
            })),
        )
        .json()
        .expect("pr-points json");
    assert!(
        pr_resp["total_points"].as_u64().unwrap() >= u64::from(rules.pr_points.hsp_fast_track_1y_points),
        "Expected 1y HSP score >= {}, got {}",
        rules.pr_points.hsp_fast_track_1y_points,
        pr_resp
    );
    assert_eq!(
        pr_resp["official_sources"].as_array().unwrap().len(),
        rules.pr_points.official_sources.len()
    );

    let tr_resp = srv
        .json(
            "POST",
            "/api/v1/tools/tax-residency",
            &[],
            Some(&json!({
                "months_in_japan_last_10_years": rules.tax_residency.npr_max_months_in_10y + 1,
                "overseas_assets_jpy": rules.tax_residency.overseas_asset_report_threshold_yen + 1_000_000,
                "annual_income_jpy": 12_000_000
            })),
        )
        .json()
        .expect("tax-residency json");
    assert_eq!(tr_resp["residency_status"], "permanent_tax_resident");
    assert_eq!(
        tr_resp["overseas_asset_report"]["threshold_jpy"],
        rules.tax_residency.overseas_asset_report_threshold_yen
    );
    assert_eq!(tr_resp["overseas_asset_report"]["required"], true);

    let mo_resp = srv
        .json(
            "POST",
            "/api/v1/tools/moveout-cost",
            &[],
            Some(&json!({
                "months_lived": rules.moveout_cost.wallpaper_depreciation_months / 2,
                "deposit_paid_jpy": 200_000
            })),
        )
        .json()
        .expect("moveout-cost json");
    let wp_pct = mo_resp["wallpaper_remaining_pct"].as_f64().unwrap();
    assert!((wp_pct - 50.0).abs() < 0.2, "Expected ~50% wallpaper remaining, got {wp_pct}");

    let mi_resp = srv
        .json(
            "POST",
            "/api/v1/tools/movein-cost",
            &[],
            Some(&json!({
                "lease_type": "standard",
                "monthly_rent_yen": 100_000,
                "brokerage_months": rules.movein_cost.brokerage_max_months_with_consent,
                "brokerage_prior_consent": false
            })),
        )
        .json()
        .expect("movein-cost json");
    assert!(
        mi_resp["negotiation_message_en"]
            .as_str()
            .unwrap()
            .contains("0.5 months + tax"),
        "Expected Art. 46 default brokerage negotiation prompt: {mi_resp}"
    );
    assert_eq!(
        mi_resp["official_sources"].as_array().unwrap().len(),
        rules.movein_cost.official_sources.len()
    );

    let sc_resp = srv
        .json(
            "POST",
            "/api/v1/scam-check/analyze",
            &[],
            Some(&json!({
                "category": "door_to_door_inspection",
                "sales_channel": "door_to_door",
                "signals": ["unsolicited_free_inspection"],
                "notes": "Free inspection"
            })),
        )
        .json()
        .expect("scam-check json");
    assert_eq!(
        sc_resp["cooling_off"]["window_days"],
        rules.scam_check.cooling_off_standard_days
    );
    assert_eq!(
        sc_resp["cooling_off"]["mlm_window_days"],
        rules.scam_check.cooling_off_mlm_business_days
    );
    assert!(
        sc_resp["official_sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["title"].as_str().unwrap_or("").contains("Construction Business License")),
        "door_to_door_inspection must surface Construction Business License Lookup: {sc_resp}"
    );

    // 5. `japanhandbook audit-citations` reports calculator_sources_checked and upstream_watches_checked
    let cli_bin = env!("CARGO_BIN_EXE_japanhandbook");
    let out = Command::new(cli_bin)
        .args(["audit-citations"])
        .output()
        .expect("run japanhandbook audit-citations");
    assert!(
        out.status.success(),
        "audit-citations failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let audit: Value = serde_json::from_slice(&out.stdout).expect("parse audit-citations json");
    assert_eq!(audit["status"], "pass");
    assert!(audit["calculator_sources_checked"].as_u64().unwrap_or(0) >= 35);
    assert!(audit["upstream_watches_checked"].as_u64().unwrap_or(0) >= 42);
}
