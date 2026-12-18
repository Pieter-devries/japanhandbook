mod common;

use common::TestServer;
use japanhandbook::http_client::{http_request, ClientResponse};
use regex::Regex;
use rusqlite::Connection;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;

fn pct_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn defined_css_classes() -> HashSet<String> {
    let css = include_str!("../web/handbook.css");
    let comment_re = Regex::new(r"(?s)/\*.*?\*/").unwrap();
    let stripped = comment_re.replace_all(css, "");
    let header_re = Regex::new(r"([^{}]+)\{").unwrap();
    let cls_re = Regex::new(r"\.([a-zA-Z_][a-zA-Z0-9_-]*)").unwrap();

    let mut classes = HashSet::new();
    for cap in header_re.captures_iter(&stripped) {
        let sel = &cap[1];
        for m in cls_re.captures_iter(sel) {
            classes.insert(m[1].to_string());
        }
    }
    classes
}

fn assert_ssr_hygiene(resp: &ClientResponse, defined_classes: &HashSet<String>, label: &str) {
    assert_eq!(
        resp.status,
        200,
        "Expected HTTP 200 for {label}, got {}: {}",
        resp.status,
        resp.text()
    );
    let csp = resp
        .header("content-security-policy")
        .unwrap_or_else(|| panic!("Missing CSP header on {label}"));
    assert!(
        csp.contains("script-src 'none'"),
        "Expected script-src 'none' on {label}, got {csp}"
    );
    assert_eq!(
        resp.header("x-my-number-policy"),
        Some("prohibited"),
        "Missing X-My-Number-Policy header on {label}"
    );

    let html = resp.text();
    let lower = html.to_lowercase();
    assert!(!lower.contains("<script"), "Forbidden <script> in {label}");

    let event_re = Regex::new(r#"(?i)\bon(?:click|change|input|submit|load|error)\s*="#).unwrap();
    assert!(
        !event_re.is_match(&html),
        "Forbidden inline JS event attribute in {label}"
    );
    assert!(
        !lower.contains("style=\""),
        "Forbidden inline style=\"...\" in {label}"
    );

    let class_re = Regex::new(r#"class="([^"]+)""#).unwrap();
    for cap in class_re.captures_iter(&html) {
        for cls in cap[1].split_whitespace() {
            assert!(
                defined_classes.contains(cls),
                "CSS class '{cls}' emitted by {label} is missing from web/handbook.css"
            );
        }
    }
}

fn post_form(srv: &TestServer, path: &str, body: &str) -> ClientResponse {
    http_request(
        &srv.base_url,
        "POST",
        path,
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(body.as_bytes()),
    )
    .expect("POST form request")
}

fn run_cli(srv: &TestServer, args: &[&str]) -> String {
    let bin = env!("CARGO_BIN_EXE_japanhandbook");
    let mut full_args = vec!["--url", &srv.base_url];
    full_args.extend_from_slice(args);
    let out = Command::new(bin)
        .args(&full_args)
        .output()
        .expect("execute japanhandbook CLI");
    assert!(
        out.status.success(),
        "CLI {:?} failed (status {:?}): stderr={}",
        args,
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("CLI stdout UTF-8")
}

fn db_table_counts(db_path: &Path) -> BTreeMap<String, i64> {
    let conn = Connection::open(db_path).expect("open sqlite db");
    let tables = [
        "users",
        "sessions",
        "api_keys",
        "guides",
        "guide_revisions",
        "change_proposals",
        "info_requests",
        "info_request_votes",
        "vault_items",
        "vault_documents",
    ];
    let mut counts = BTreeMap::new();
    for tbl in tables {
        let sql = format!("SELECT COUNT(*) FROM {tbl}");
        let n: i64 = conn.query_row(&sql, [], |r| r.get(0)).unwrap();
        counts.insert(tbl.to_string(), n);
    }
    counts
}

#[test]
fn cohesive_ssr_pages_csp_zero_js_zero_inline_styles_and_css_class_coverage() {
    let srv = TestServer::start();
    let css_classes = defined_css_classes();
    assert!(
        css_classes.len() >= 300,
        "Expected rich handbook.css class dictionary"
    );

    let get_paths = [
        "/",
        "/tools",
        "/areas",
        "/tools/take-home",
        "/tools/take-home?annual_gross_yen=6000000&prefecture=kanagawa&tax_year=2025&age_40_to_64=true",
        "/tools/take-home?annual_gross_yen=6000000&employment_mode=freelancer&blue_return_650k=true&ideco_monthly_yen=68000",
        "/tools/movein-cost",
        "/tools/movein-cost?monthly_rent_yen=120000&management_fee_yen=8000&brokerage_months=1.0&disinfection_fee_yen=22000&monthly_net_income_yen=327000",
        "/tools/movein-cost?monthly_rent_yen=140000&lease_type=ur",
        "/tools/mail-decoder",
        "/tools/mail-decoder?q=red+envelope",
        "/tools/mail-decoder?doc=missed-delivery-fuzaihyo",
        "/tools/mail-decoder?category=tax-city-hall&urgency=urgent",
        "/phrases",
        "/phrases?q=juminhyo&category=ward-office",
        "/calendar",
        "/calendar?filter=taxes&kind=annual&event_date=2026-12-10",
        "/checklist",
        "/checklist?pref=tokyo&mun=setagaya-ku&rt=work_visa&yrs=6&interests=daycare&interests=solar&child_ages=2&child_ages=8&planning_solar_or_renovation=true",
        "/areas/compare",
        "/areas/compare?a=setagaya-ku&b=yokohama-shi&c=minato-ku",
        "/areas/compare?slugs=all",
    ];

    for path in get_paths {
        let resp = srv.get(path);
        assert_ssr_hygiene(&resp, &css_classes, &format!("GET {path}"));
    }

    // POST SSR form submissions on take-home & movein-cost
    let post_th = post_form(
        &srv,
        "/tools/take-home",
        "annual_gross_yen=8000000&prefecture=saitama&first_year_in_japan=true&has_spouse=true",
    );
    assert_ssr_hygiene(&post_th, &css_classes, "POST /tools/take-home");
    let th_html = post_th.text();
    assert!(th_html.contains("Saitama"));
    assert!(th_html.contains("/tools/movein-cost?monthly_net_income_yen="));

    let post_mi = post_form(
        &srv,
        "/tools/movein-cost",
        "monthly_rent_yen=150000&management_fee_yen=10000&lease_type=standard&brokerage_months=1.0&document_fee_yen=11000&monthly_net_income_yen=400000",
    );
    assert_ssr_hygiene(&post_mi, &css_classes, "POST /tools/movein-cost");
    let mi_html = post_mi.text();
    assert!(mi_html.contains("宅地建物取引業法第46条"));
    assert!(mi_html.contains("Affordability check"));

    // Cross-linking cohesion checks on /, /tools, and /areas
    let home_html = srv.get("/").text();
    for link in [
        "/checklist",
        "/tools/take-home",
        "/tools/mail-decoder",
        "/phrases",
        "/areas/compare",
        "/calendar",
    ] {
        assert!(home_html.contains(link), "Homepage missing link to {link}");
    }

    let tools_html = srv.get("/tools").text();
    for link in [
        "/tools/take-home",
        "/tools/movein-cost",
        "/tools/mail-decoder",
        "/checklist",
        "/calendar",
        "/phrases",
    ] {
        assert!(tools_html.contains(link), "/tools missing link to {link}");
    }

    let areas_html = srv.get("/areas").text();
    assert!(areas_html.contains("/areas/compare"));
}

#[test]
fn cohesive_my_number_prohibition_422_across_all_new_routes_forms_and_apis() {
    let srv = TestServer::start();
    let fw_blocked = pct_encode("１２３４ー５６７８ー９０１２");
    let ja_kw = pct_encode("マイナンバー");

    let blocked_gets = [
        "/tools/take-home?annual_gross_yen=5000000&my_number=123456789012".to_string(),
        "/tools/movein-cost?monthly_rent_yen=120000&note=1234-5678-9012".to_string(),
        "/tools/mail-decoder?q=123456789012".to_string(),
        format!("/tools/mail-decoder?q={ja_kw}"),
        "/api/v1/tools/mail-decoder?q=123456789012".to_string(),
        format!("/phrases?q={fw_blocked}"),
        "/api/v1/phrases?q=123456789012".to_string(),
        "/calendar?q=123456789012".to_string(),
        "/calendar.ics?filter=123456789012".to_string(),
        format!("/api/v1/calendar?q={ja_kw}"),
        "/checklist?neighborhood=123456789012".to_string(),
        format!("/api/v1/checklist?neighborhood={ja_kw}"),
        "/areas/compare?a=123456789012".to_string(),
        "/api/v1/areas/compare?slugs=123456789012".to_string(),
    ];

    let mut responses = Vec::new();
    for path in &blocked_gets {
        responses.push((path.clone(), srv.get(path)));
    }

    responses.push((
        "POST /tools/take-home".to_string(),
        post_form(
            &srv,
            "/tools/take-home",
            "annual_gross_yen=5000000&note=123456789012",
        ),
    ));
    responses.push((
        "POST /tools/movein-cost".to_string(),
        post_form(
            &srv,
            "/tools/movein-cost",
            &format!("monthly_rent_yen=120000&note={ja_kw}"),
        ),
    ));

    let blocked_posts = [
        (
            "/api/v1/tools/take-home",
            json!({"annual_gross_yen": 5_000_000, "my_number": "123456789012"}),
        ),
        (
            "/api/v1/tools/movein-cost",
            json!({"monthly_rent_yen": 120_000, "個人番号": "123456789012"}),
        ),
        (
            "/api/v1/tools/mail-decoder",
            json!({"q": "個人番号 123456789012"}),
        ),
        ("/api/v1/checklist", json!({"neighborhood": "123456789012"})),
    ];

    for (path, payload) in blocked_posts {
        responses.push((
            format!("POST {path}"),
            srv.json("POST", path, &[], Some(&payload)),
        ));
    }

    for (label, resp) in responses {
        assert_eq!(
            resp.status,
            422,
            "Expected 422 MY_NUMBER_PROHIBITED for {label}, got {}: {}",
            resp.status,
            resp.text()
        );
        let body = resp.json().expect("422 error JSON");
        assert_eq!(body["error"]["code"], "MY_NUMBER_PROHIBITED");
        assert!(!resp.text().contains("123456789012"));
    }

    let logs = srv.captured_logs_string();
    assert!(!logs.contains("123456789012"));
    assert!(!logs.contains("１２３４"));
}

#[test]
fn cohesive_take_home_and_movein_cost_functional_rules() {
    let srv = TestServer::start();

    // 1. Take-home: FY2026 vs FY2025
    let fy26 = srv
        .json(
            "POST",
            "/api/v1/tools/take-home",
            &[],
            Some(&json!({"annual_gross_yen": 5_000_000, "tax_year": 2026})),
        )
        .json()
        .unwrap();
    let fy25 = srv
        .json(
            "POST",
            "/api/v1/tools/take-home",
            &[],
            Some(&json!({"annual_gross_yen": 5_000_000, "tax_year": 2025})),
        )
        .json()
        .unwrap();
    assert_eq!(
        fy26["deductions_applied"]["basic_deduction_it_yen"],
        1_040_000
    );
    assert_eq!(
        fy25["deductions_applied"]["basic_deduction_it_yen"],
        680_000
    );
    assert!(
        fy26["summary"]["income_tax_yen"].as_u64().unwrap()
            < fy25["summary"]["income_tax_yen"].as_u64().unwrap()
    );
    assert!(fy26["breakdown"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["label"] == "Child & Childcare Support"));
    assert!(!fy25["breakdown"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["label"] == "Child & Childcare Support"));
    assert_eq!(fy26["summary"]["furusato_net_cost_yen"], 2_000);
    assert!(
        fy26["summary"]["furusato_safe_cap_yen"].as_u64().unwrap()
            <= fy26["summary"]["furusato_hard_cap_yen"].as_u64().unwrap()
    );

    // 2. Kanto prefecture Kyokai Kenpo ordering: Saitama < Chiba < Tokyo < Kanagawa
    let pref_social = |pref: &str| -> u64 {
        srv.json(
            "POST",
            "/api/v1/tools/take-home",
            &[],
            Some(&json!({"annual_gross_yen": 6_000_000, "prefecture": pref, "tax_year": 2026})),
        )
        .json()
        .unwrap()["summary"]["social_insurance_yen"]
            .as_u64()
            .unwrap()
    };
    let sai = pref_social("saitama");
    let chb = pref_social("chiba");
    let tyo = pref_social("tokyo");
    let kng = pref_social("kanagawa");
    assert!(sai < chb && chb < tyo && tyo < kng);

    // 3. Age 40-64 Kaigo + Freelancer mode
    let kaigo = srv
        .json(
            "POST",
            "/api/v1/tools/take-home",
            &[],
            Some(&json!({"annual_gross_yen": 6_000_000, "age_40_to_64": true})),
        )
        .json()
        .unwrap();
    assert!(kaigo["breakdown"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["label"].as_str().unwrap().contains("Nursing Care")));
    assert!(kaigo["summary"]["social_insurance_yen"].as_u64().unwrap() > tyo);

    let free = srv
        .json(
            "POST",
            "/api/v1/tools/take-home",
            &[],
            Some(&json!({
                "annual_gross_yen": 6_000_000,
                "employment_mode": "freelancer",
                "blue_return_650k": true,
                "ideco_monthly_yen": 68_000
            })),
        )
        .json()
        .unwrap();
    assert_eq!(
        free["deductions_applied"]["earned_income_deduction_yen"],
        650_000
    );
    assert_eq!(free["deductions_applied"]["ideco_annual_yen"], 816_000);
    assert!(free["warnings"].as_array().unwrap().iter().any(|w| w
        .as_str()
        .unwrap()
        .contains("verify exact municipal NHI/tax rates")));

    // 4. Move-in cost: Art. 46 cap, padded fees, UR savings, and affordability
    let padded = srv
        .json(
            "POST",
            "/api/v1/tools/movein-cost",
            &[],
            Some(&json!({
                "monthly_rent_yen": 120_000,
                "management_fee_yen": 8_000,
                "brokerage_months": 1.0,
                "brokerage_prior_consent": false,
                "disinfection_fee_yen": 22_000,
                "support_24h_yen": 16_500,
                "document_fee_yen": 11_000,
                "monthly_net_income_yen": 300_000
            })),
        )
        .json()
        .unwrap();
    let flag_codes: Vec<&str> = padded["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["code"].as_str())
        .collect();
    assert!(flag_codes.contains(&"UNCONSENTED_BROKERAGE_OVER_HALF"));
    assert!(flag_codes.contains(&"DISINFECTION_UPSELL"));
    assert!(flag_codes.contains(&"SUPPORT_24H_UPSELL"));
    assert!(flag_codes.contains(&"DOCUMENT_FEE_DISALLOWED"));
    assert_eq!(padded["summary"]["padded_fees_yen"], 49_500);
    assert_eq!(padded["affordability"]["status"], "strained");
    assert!(padded["negotiation_message_ja"]
        .as_str()
        .unwrap()
        .contains("宅地建物取引業法第46条"));

    let ur = srv
        .json(
            "POST",
            "/api/v1/tools/movein-cost",
            &[],
            Some(&json!({
                "monthly_rent_yen": 90_000,
                "management_fee_yen": 10_000,
                "lease_type": "ur",
                "monthly_net_income_yen": 400_000
            })),
        )
        .json()
        .unwrap();
    assert_eq!(ur["summary"]["ur_four_zeros_savings_yen"], 0);
    assert_eq!(ur["summary"]["refundable_yen"], 180_000);
    assert_eq!(ur["summary"]["sunk_fees_yen"], 18_000);
    assert_eq!(ur["affordability"]["status"], "comfortable");
}

#[test]
fn cohesive_mail_decoder_calendar_ics_phrases_checklist_and_area_compare() {
    let srv = TestServer::start();

    // 1. Mail Decoder: >= 24 items, 5 categories, Japanese & English search
    let mail_all = srv.get("/api/v1/tools/mail-decoder").json().unwrap();
    assert!(mail_all["total_catalog"].as_u64().unwrap() >= 24);
    assert_eq!(mail_all["categories"].as_array().unwrap().len(), 5);

    let fuzai = srv
        .get(&format!(
            "/api/v1/tools/mail-decoder?q={}",
            pct_encode("ご不在連絡票")
        ))
        .json()
        .unwrap();
    assert!(fuzai["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "missed-delivery-fuzaihyo"));

    let toku = srv
        .get(&format!(
            "/api/v1/tools/mail-decoder?q={}",
            pct_encode("督促状")
        ))
        .json()
        .unwrap();
    assert!(toku["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "resident-tax-direct-bill"));

    let red = srv
        .get("/api/v1/tools/mail-decoder?q=red+envelope")
        .json()
        .unwrap();
    assert!(red["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "resident-tax-direct-bill"));

    let mail_ssr = srv
        .get("/tools/mail-decoder?doc=missed-delivery-fuzaihyo")
        .text();
    assert!(mail_ssr.contains("id=\"decoded\""));
    assert!(mail_ssr.contains("再配達"));

    // 2. Calendar: >= 24 items, /calendar.ics RFC 5545 + RRULE + VALARM, relative .ics
    let cal_all = srv.get("/api/v1/calendar").json().unwrap();
    assert!(cal_all["total_catalog"].as_u64().unwrap() >= 24);
    assert!(cal_all["annual_count"].as_u64().unwrap() >= 12);
    assert!(cal_all["life_event_count"].as_u64().unwrap() >= 12);

    let ics_resp = srv.get("/calendar.ics");
    assert_eq!(ics_resp.status, 200);
    assert!(ics_resp
        .header("content-type")
        .unwrap()
        .starts_with("text/calendar"));
    let ics = ics_resp.text();
    assert!(ics.contains("BEGIN:VCALENDAR\r\n"));
    assert!(ics.contains("END:VCALENDAR\r\n"));
    assert!(ics.contains("RRULE:FREQ=YEARLY\r\n"));
    assert!(ics.contains("BEGIN:VALARM\r\n"));
    assert!(ics.contains("TRIGGER:-P7D\r\n"));
    for raw_line in ics.split("\r\n") {
        assert!(
            raw_line.len() <= 75,
            "ICS line exceeded 75 octets: {raw_line}"
        );
    }

    let rel_resp = srv.get("/calendar/event/within-14-days-move-in-ward.ics?date=2026-12-10");
    assert_eq!(rel_resp.status, 200);
    let rel_ics = rel_resp.text();
    assert!(rel_ics.contains("BEGIN:VCALENDAR\r\n"));
    assert!(rel_ics.contains("DTSTART;VALUE=DATE:20261224\r\n"));
    assert!(rel_ics.contains("BEGIN:VALARM\r\n"));
    assert!(!rel_ics.contains("RRULE:FREQ=YEARLY"));

    // 3. Phrases: >=463 cards + search + /counter/ links
    let expected_phrases = japanhandbook::services::phrases::all_phrases().len();
    assert!(expected_phrases >= 463);
    let phrases_all = srv.get("/api/v1/phrases").json().unwrap();
    assert_eq!(phrases_all["total"], expected_phrases);
    assert_eq!(
        phrases_all["phrases"].as_array().unwrap().len(),
        expected_phrases
    );

    let phrases_html = srv.get("/phrases").text();
    assert_eq!(
        phrases_html.matches("class=\"term-card\"").count(),
        expected_phrases
    );
    assert!(phrases_html.contains("/counter/"));

    let phrases_filtered = srv.get("/phrases?q=juminhyo&category=ward-office").text();
    assert!(phrases_filtered.contains("住民票"));
    assert!(phrases_filtered.contains("/counter/ward-office-juminhyo-inkan-moving-kanto/"));

    // 4. Checklist: statelessness (0 DB writes) + repeated query params + alerts/packets/hub/deadlines
    let db_path = srv.data_dir.join("japanhandbook.db");
    let before_counts = db_table_counts(&db_path);
    let before_files: usize = fs::read_dir(&srv.data_dir).unwrap().count();

    let cl_api = srv
        .get("/api/v1/checklist?pref=tokyo&mun=setagaya-ku&rt=work_visa&yrs=6&child_ages=2&child_ages=8&interests=daycare&interests=solar&planning_solar_or_renovation=true")
        .json()
        .unwrap();
    let _cl_post = srv
        .json(
            "POST",
            "/api/v1/checklist",
            &[],
            Some(&json!({
                "prefecture": "tokyo",
                "municipality": "setagaya-ku",
                "resident_type": "work_visa",
                "years_in_japan": 6,
                "child_ages": [2, 8],
                "planning_solar_or_renovation": true,
                "interests": ["daycare", "solar"]
            })),
        )
        .json()
        .unwrap();
    assert_eq!(cl_api["has_profile"], true);
    assert_eq!(cl_api["profile"]["child_ages"], json!([2, 8]));
    assert_eq!(cl_api["profile"]["interests"], json!(["daycare", "solar"]));
    assert_eq!(cl_api["local_area_hub"]["slug"], "setagaya-ku");
    assert!(cl_api["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a.as_str().unwrap().contains("Year 6+")));
    assert!(cl_api["recommended_packets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["slug"] == "applying-for-daycare-hoikuen"));
    assert!(cl_api["urgent_deadlines"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == "before-solar-contract-subsidy-approval"));

    let cl_ssr = srv
        .get("/checklist?pref=tokyo&mun=setagaya-ku&rt=work_visa&yrs=6&child_ages=2&child_ages=8&interests=daycare&interests=solar&planning_solar_or_renovation=true")
        .text();
    assert!(cl_ssr.contains("Setagaya"));
    assert!(cl_ssr.contains("/packets/applying-for-daycare-hoikuen"));
    assert!(cl_ssr.contains("Priority alert:"));

    let after_counts = db_table_counts(&db_path);
    let after_files: usize = fs::read_dir(&srv.data_dir).unwrap().count();
    assert_eq!(
        before_counts, after_counts,
        "Stateless /checklist must perform 0 SQLite writes"
    );
    assert_eq!(before_files, after_files);

    // 5. Areas Compare: defaults, multi-select, all, and 404 on unknown slug
    let cmp_def = srv.get("/api/v1/areas/compare").json().unwrap();
    assert_eq!(
        cmp_def["selected_slugs"],
        json!(["setagaya-ku", "minato-ku"])
    );

    let cmp_multi = srv
        .get("/api/v1/areas/compare?a=shibuya-ku&b=yokohama-shi&c=kamakura-shi")
        .json()
        .unwrap();
    assert_eq!(
        cmp_multi["selected_slugs"],
        json!(["shibuya-ku", "yokohama-shi", "kamakura-shi"])
    );

    let cmp_all = srv.get("/api/v1/areas/compare?slugs=all").json().unwrap();
    assert_eq!(cmp_all["areas"].as_array().unwrap().len(), 13);

    let cmp_404 = srv.get("/api/v1/areas/compare?slugs=nonexistent-ward");
    assert_eq!(cmp_404.status, 404);
}

#[test]
fn cohesive_cli_exercises_all_new_subcommands_end_to_end() {
    let srv = TestServer::start();

    let th: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &[
            "tools",
            "take-home",
            "--payload-json",
            r#"{"annual_gross_yen":6000000,"prefecture":"tokyo","tax_year":2026}"#,
        ],
    ))
    .unwrap();
    assert_eq!(th["tool"], "take-home");
    assert_eq!(th["summary"]["annual_gross_yen"], 6_000_000);

    let mi: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &[
            "tools",
            "movein-cost",
            "--payload-json",
            r#"{"monthly_rent_yen":120000,"brokerage_months":1.0,"disinfection_fee_yen":22000}"#,
        ],
    ))
    .unwrap();
    assert_eq!(mi["tool"], "movein-cost");
    assert_eq!(mi["summary"]["padded_fees_yen"], 22_000);

    let md: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &[
            "tools",
            "mail-decoder",
            "--q",
            "red envelope",
            "--category",
            "tax-city-hall",
        ],
    ))
    .unwrap();
    assert!(md["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "resident-tax-direct-bill"));

    let ph: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &["phrases", "--q", "juminhyo", "--category", "ward-office"],
    ))
    .unwrap();
    let expected_phrases = japanhandbook::services::phrases::all_phrases().len();
    assert!(expected_phrases >= 463);
    assert_eq!(ph["total"], expected_phrases);
    assert!(ph["filtered_total"].as_u64().unwrap() >= 1);

    let cal: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &["calendar", "--category", "taxes", "--kind", "annual"],
    ))
    .unwrap();
    assert!(cal["total"].as_u64().unwrap() >= 1);

    let cal_ics = run_cli(&srv, &["calendar", "--category", "taxes", "--ics"]);
    assert!(cal_ics.contains("BEGIN:VCALENDAR\r\n"));
    assert!(cal_ics.contains("RRULE:FREQ=YEARLY\r\n"));
    assert!(cal_ics.contains("BEGIN:VALARM\r\n"));

    let cl: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &[
            "checklist",
            "--profile-json",
            r#"{"prefecture":"tokyo","municipality":"setagaya-ku","years_in_japan":6,"child_ages":[2],"planning_solar_or_renovation":true,"interests":["daycare","solar"]}"#,
        ],
    ))
    .unwrap();
    assert_eq!(cl["has_profile"], true);
    assert_eq!(cl["local_area_hub"]["slug"], "setagaya-ku");

    let cmp: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &[
            "areas",
            "compare",
            "--slugs",
            "setagaya-ku,minato-ku,yokohama-shi",
        ],
    ))
    .unwrap();
    assert_eq!(
        cmp["selected_slugs"],
        json!(["setagaya-ku", "minato-ku", "yokohama-shi"])
    );
}

#[test]
fn cohesive_review_regression_guards() {
    let srv = TestServer::start();
    let css_classes = defined_css_classes();

    // 1. Reverse-countdown .ics, Day-1 inclusive window, and missing ?date= 400 guard
    let rev_ics_resp =
        srv.get("/calendar/event/within-3-months-visa-maina-renewal.ics?date=2026-12-10");
    assert_eq!(rev_ics_resp.status, 200);
    let rev_ics = rev_ics_resp.text();
    assert!(rev_ics.contains("BEGIN:VCALENDAR\r\n"));
    assert!(rev_ics.contains("DTSTART;VALUE=DATE:20260911\r\n"));
    assert!(rev_ics.contains("BEGIN:VALARM\r\n"));
    let dtstart_re = Regex::new(r"DTSTART;VALUE=DATE:(\d{8})").unwrap();
    let rev_date = &dtstart_re
        .captures(&rev_ics)
        .expect("DTSTART in reverse .ics")[1];
    assert!(
        rev_date < "20261210",
        "Expected reverse-countdown DTSTART before 20261210, got {rev_date}"
    );

    let day1_resp = srv.get("/calendar/event/within-14-days-newborn-birth.ics?date=2026-12-01");
    assert_eq!(day1_resp.status, 200);
    assert!(
        day1_resp.text().contains("DTSTART;VALUE=DATE:20261214\r\n"),
        "Expected Day-14 inclusive DTSTART 20261214, got:\n{}",
        day1_resp.text()
    );

    let missing_date_resp = srv.get("/calendar/event/within-3-months-visa-maina-renewal.ics");
    assert_eq!(
        missing_date_resp.status,
        400,
        "Expected 400 without ?date=, got {}: {}",
        missing_date_resp.status,
        missing_date_resp.text()
    );

    // 2. chiba-shi weekend_or_evening_counter flag in API & /areas/compare HTML
    let cmp_chiba_api = srv
        .get("/api/v1/areas/compare?a=setagaya-ku&b=chiba-shi")
        .json()
        .unwrap();
    let cmp_areas = cmp_chiba_api["areas"].as_array().unwrap();
    assert_eq!(cmp_areas.len(), 2);
    assert_eq!(cmp_areas[0]["slug"], "setagaya-ku");
    assert_eq!(cmp_areas[0]["weekend_or_evening_counter"], true);
    assert_eq!(cmp_areas[1]["slug"], "chiba-shi");
    assert_eq!(cmp_areas[1]["weekend_or_evening_counter"], false);

    let cmp_chiba_resp = srv.get("/areas/compare?a=setagaya-ku&b=chiba-shi");
    assert_ssr_hygiene(
        &cmp_chiba_resp,
        &css_classes,
        "GET /areas/compare?a=setagaya-ku&b=chiba-shi",
    );
    let cmp_chiba_html = cmp_chiba_resp.text();
    let wk_row_start = cmp_chiba_html
        .find("<tr><th scope=\"row\">Weekend / evening counter</th>")
        .expect("Weekend / evening counter row in desktop compare table");
    let wk_row_end = cmp_chiba_html[wk_row_start..]
        .find("</tr>")
        .map(|off| wk_row_start + off)
        .expect("Closing </tr> on Weekend / evening counter row");
    let wk_row = &cmp_chiba_html[wk_row_start..wk_row_end];
    let td_cells: Vec<&str> = wk_row.split("<td>").skip(1).collect();
    assert_eq!(td_cells.len(), 2);
    assert!(td_cells[0].contains("Weekend / evening hours"));
    assert!(!td_cells[1].contains("Weekend / evening"));
    assert!(td_cells[1].contains("Weekdays only"));

    let hall_start = cmp_chiba_html
        .find("City hall &amp; weekend/evening hours</h2>")
        .expect("Mobile city hall card");
    let hall_end = cmp_chiba_html[hall_start..]
        .find("English consultation desk</h2>")
        .map(|off| hall_start + off)
        .expect("Next card after mobile city hall card");
    let hall_section = &cmp_chiba_html[hall_start..hall_end];
    let chiba_mobile_start = hall_section
        .find("<strong>Chiba City</strong>")
        .expect("Chiba City cell in mobile city hall card");
    let chiba_mobile_slice = &hall_section[chiba_mobile_start..];
    assert!(!chiba_mobile_slice.contains("Weekend / evening"));
    assert!(chiba_mobile_slice.contains("Weekdays only"));

    let chiba_only_html = srv.get("/areas/compare?slugs=chiba-shi").text();
    assert!(!chiba_only_html.contains("Weekend / evening hours"));
    assert!(!chiba_only_html.contains("Weekend / evening counter</span>"));
    assert!(!chiba_only_html.contains("pill-sage"));
    assert!(chiba_only_html.contains(r#"<span class="pill">Weekdays only</span>"#));
    assert!(
        chiba_only_html.contains("/guides/daycare-hoikuen-kanto?city=chiba-shi"),
        "Dense compare matrix must link directly to city-personalized full guides"
    );
    assert!(
        chiba_only_html.contains("/guides/solar-panels-subsidies-kanto?city=chiba-shi"),
        "Dense compare matrix must link directly to city-personalized solar guide"
    );
    assert!(
        chiba_only_html.contains("/tools/take-home?prefecture=chiba"),
        "Dense compare matrix must link directly to prefecture take-home calculator"
    );

    // 3. Mail Decoder Scam Check deep links: every non-null scam_check_situation opens Step 2
    let mail_json: serde_json::Value =
        serde_json::from_str(include_str!("../data_sources/mail_decoder.json")).unwrap();
    let situations: BTreeSet<String> = mail_json["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["scam_check_situation"].as_str().map(String::from))
        .collect();
    assert!(
        !situations.is_empty(),
        "Expected non-null scam_check_situation entries in data_sources/mail_decoder.json"
    );
    for sit in &situations {
        let path = format!("/scam-check?situation={}", pct_encode(sit));
        let resp = srv.get(&path);
        assert_ssr_hygiene(&resp, &css_classes, &format!("GET {path}"));
        let html = resp.text();
        assert!(
            html.contains(r#"<form method="POST" action="/scam-check""#),
            "Expected Step 2 POST form for situation '{sit}'"
        );
        assert!(
            html.contains("Step 2 of 2")
                && (html.contains(r#"type="radio""#) || html.contains(r#"type="checkbox""#)),
            "Expected Step 2 question inputs for situation '{sit}'"
        );
    }

    // 4. Negative-string validation & employee iDeCo cap + negative checklist yrs guard
    for (label, payload) in [
        (
            "negative ideco string",
            json!({"ideco_monthly_yen": "-20000"}),
        ),
        ("negative dependents string", json!({"dependents": "-3"})),
        (
            "employee ideco over 23k cap",
            json!({"employment_mode": "employee", "ideco_monthly_yen": 68000}),
        ),
    ] {
        let resp = srv.json("POST", "/api/v1/tools/take-home", &[], Some(&payload));
        assert_eq!(
            resp.status,
            400,
            "Expected HTTP 400 for {label}, got {}: {}",
            resp.status,
            resp.text()
        );
    }

    let neg_cl_resp = srv.get("/api/v1/checklist?yrs=-5");
    assert_eq!(neg_cl_resp.status, 200);
    let neg_cl = neg_cl_resp.json().unwrap();
    assert!(neg_cl["profile"]["years_in_japan"].is_null());
    assert!(
        !neg_cl["alerts"].as_array().unwrap().iter().any(|a| {
            let msg = a.as_str().unwrap_or("");
            msg.contains("Year 5") || msg.contains("Year 6")
        }),
        "Negative ?yrs=-5 must not trigger Year-5/6 tax alert: {:?}",
        neg_cl["alerts"]
    );

    // 5. Invalid filter values & CLI --event-id / --date / --year
    assert_eq!(srv.get("/api/v1/calendar?kind=bogus").status, 400);
    assert_eq!(
        srv.get("/api/v1/tools/mail-decoder?urgency=bogus").status,
        400
    );

    let cli_rel_ics = run_cli(
        &srv,
        &[
            "calendar",
            "--event-id",
            "within-3-months-visa-maina-renewal",
            "--date",
            "2026-12-10",
            "--ics",
        ],
    );
    assert!(cli_rel_ics.contains("BEGIN:VCALENDAR\r\n"));
    assert!(cli_rel_ics.contains("DTSTART;VALUE=DATE:20260911\r\n"));

    let cli_year_ics = run_cli(&srv, &["calendar", "--ics", "--year", "2027"]);
    assert!(cli_year_ics.contains("BEGIN:VCALENDAR\r\n"));
    assert!(cli_year_ics.contains("DTSTART;VALUE=DATE:20270110\r\n"));

    // 6. Zero indoor-baseball jargon on consumer pages
    for path in ["/tools", "/tools/mail-decoder", "/checklist"] {
        let html = srv.get(path).text();
        let lower = html.to_lowercase();
        for forbidden in ["Zero-PII", "Stateless", "without sharing PII"] {
            assert!(
                !html.contains(forbidden) && !lower.contains(&forbidden.to_lowercase()),
                "Indoor-baseball phrase '{forbidden}' leaked on {path}"
            );
        }
    }
}

#[test]
fn checklist_mobile_wrapping_and_zero_js_prefecture_city_cross_filter() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. Mobile overflow & Pure-CSS cross-filter stylesheet checks
    let css = include_str!("../web/handbook.css");
    let mono_chip_block = css
        .split(".mono-chip {")
        .nth(1)
        .and_then(|s| s.split('}').next())
        .expect(".mono-chip rule in handbook.css");
    assert!(
        mono_chip_block.contains("white-space: normal;")
            && mono_chip_block.contains("overflow-wrap: anywhere;"),
        ".mono-chip must wrap long Japanese city-hall hints on mobile"
    );
    assert!(
        css.contains("overflow-x: clip;"),
        "html/body must prevent mobile horizontal panning without breaking sticky headers"
    );
    for pref in ["tokyo", "kanagawa", "saitama", "chiba", "osaka", "kyoto", "hyogo"] {
        assert!(
            css.contains(&format!(
                r#".checklist-form:has(input[name="pref"][value="{pref}"]:checked) .mun-opt:not(.mun-opt-{pref}):not(.mun-opt-any)"#
            )),
            "Missing Pure-CSS cross-filter rule for {pref}"
        );
    }

    // 2. SSR /checklist renders Pure-CSS radio pill groups + valid classes
    let form_resp = srv.get("/checklist");
    assert_ssr_hygiene(&form_resp, &defined, "GET /checklist (cross-filter form)");
    let form_html = form_resp.text();
    for needle in [
        "checklist-form",
        "choice-pill-group",
        "mun-opt-any",
        "mun-opt-tokyo",
        "mun-opt-kanagawa",
        "mun-opt-saitama",
        "mun-opt-chiba",
    ] {
        assert!(form_html.contains(needle), "/checklist missing '{needle}'");
    }

    // 3. Mismatched pref + city clears leftover city hub on both API & SSR
    let mismatch_api = srv
        .get("/api/v1/checklist?pref=kanagawa&mun=setagaya-ku")
        .json()
        .unwrap();
    assert_eq!(mismatch_api["has_profile"], true);
    assert_eq!(mismatch_api["profile"]["prefecture"], "kanagawa");
    assert!(mismatch_api["profile"]["municipality"].is_null());
    assert!(mismatch_api["local_area_hub"].is_null());

    let mismatch_ssr = srv.get("/checklist?pref=kanagawa&mun=setagaya-ku");
    assert_ssr_hygiene(&mismatch_ssr, &defined, "GET /checklist mismatched pref/mun");
    let mismatch_html = mismatch_ssr.text();
    assert!(
        !mismatch_html.contains("Your local office &middot; Tokyo"),
        "Mismatched Setagaya ward office must not render under Kanagawa"
    );

    // 4. Valid pair retains hub, and city-only auto-aligns prefecture
    let valid_api = srv
        .get("/api/v1/checklist?pref=kanagawa&mun=yokohama-shi")
        .json()
        .unwrap();
    assert_eq!(valid_api["local_area_hub"]["slug"], "yokohama-shi");

    let city_only_api = srv
        .get("/api/v1/checklist?mun=kamakura-shi")
        .json()
        .unwrap();
    assert_eq!(city_only_api["profile"]["prefecture"], "kanagawa");
    assert_eq!(city_only_api["local_area_hub"]["slug"], "kamakura-shi");
}

#[test]
fn guide_pages_render_scannable_prose_and_pass_css_hygiene() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // Narrative guide (buying land): lead + scannable rule cards + local playbook card
    let land_resp = srv.get("/guides/buying-land-hazard-maps-ground-surveys-kanto");
    assert_ssr_hygiene(&land_resp, &defined, "GET /guides/buying-land");
    let land_html = land_resp.text();
    assert!(land_html.contains(r#"class="prose-lead""#));
    assert!(land_html.contains(r#"class="rule-list""#));
    assert!(land_html.contains(r#"class="rule-item""#));
    assert!(land_html.contains(r#"class="local-playbook-card""#));
    assert!(land_html.contains(r#"class="example-body""#));

    // Numbered framework guide (loans): ordered numbered cards with extracted bold titles
    let loans_resp = srv.get("/guides/loans-in-japan-house-car-solar-foreigners-kanto");
    assert_ssr_hygiene(&loans_resp, &defined, "GET /guides/loans");
    let loans_html = loans_resp.text();
    assert!(loans_html.contains(r#"class="rule-list rule-list-numbered""#));
    assert!(loans_html.contains(r#"class="rule-num""#));
    assert!(loans_html.contains(r#"<strong class="rule-title">Housing Loans (Jutaku Ron)</strong>"#));
    assert!(loans_html.contains(r#"<strong class="rule-title">Car Loans (Bank My Car vs. Dealer &amp; Zan-kure)</strong>"#));

    // Local playbook with Japanese search terms: clickable links, official portals & subtitles
    let tax_resp = srv.get("/guides/taxes-kakutei-shinkoku-banking-kanto");
    assert_ssr_hygiene(&tax_resp, &defined, "GET /guides/taxes");
    assert_eq!(tax_resp.header("content-language"), Some("en"));
    let tax_html = tax_resp.text();
    assert!(tax_html.contains(r#"<html lang="en" data-reader-lang="en">"#));
    assert!(tax_html.contains(r#"class="local-queries""#));
    assert!(tax_html.contains(r#"class="query-inline" href="https://www.google.com/search?q="#));
    assert!(tax_html.contains(r#"class="search-chip" href="https://www.google.com/search?q="#));
    assert!(tax_html.contains("National Tax Agency (NTA)"));
    assert!(tax_html.contains("国税庁 税務署 管轄"));

    // Exterior contractor guide: practical copy + clickable MLIT ETSURAN2 portal + subtitle
    let build_resp = srv.get("/guides/building-a-house-exterior-gaiko-kanto");
    assert_ssr_hygiene(&build_resp, &defined, "GET /guides/building-a-house");
    let build_html = build_resp.text();
    assert!(build_html.contains(r#"class="inline-portal-link" href="https://etsuran2.mlit.go.jp/TAKKEN/""#));
    assert!(build_html.contains(r#"class="local-portals""#));
    assert!(build_html.contains("Building confirmation, landscape ordinance &amp; greening rules"));

    // Checklist search hints: clickable with Japanese city name & reader-language subtitle
    let cl_kamakura = srv.get("/checklist?pref=kanagawa&mun=kamakura-shi&planning_solar_or_renovation=true");
    assert_ssr_hygiene(&cl_kamakura, &defined, "GET /checklist Kamakura search chips");
    let cl_html = cl_kamakura.text();
    assert!(cl_html.contains(r#"class="search-chip" href="https://www.google.com/search?q="#));
    assert!(cl_html.contains("鎌倉市"));
    assert!(cl_html.contains(r#"class="search-chip-sub""#));

    // New Medications/ADHD & Mental Disability Certificate guides + Counter Packet #16
    let adhd_resp = srv.get("/guides/medications-prescriptions-adhd-controlled-drugs-kanto");
    assert_ssr_hygiene(&adhd_resp, &defined, "GET /guides/medications-adhd");
    let adhd_html = adhd_resp.text();
    assert!(adhd_html.contains("Concerta"));
    assert!(adhd_html.contains("Patient Card"));
    assert!(adhd_html.contains(r#"class="rule-list rule-list-numbered""#));
    assert!(adhd_html.contains(r#"class="local-portals""#));

    let dis_resp = srv.get("/guides/disability-certificate-mental-health-benefits-kanto");
    assert_ssr_hygiene(&dis_resp, &defined, "GET /guides/disability-certificate");
    let dis_html = dis_resp.text();
    assert!(dis_html.contains("Jiritsu Shien Iryo"));
    assert!(dis_html.contains("April 1, 2025"));
    assert!(dis_html.contains("¥270,000"));
    assert!(dis_html.contains("/packets/applying-mental-health-support-disability-certificate"));

    let pkt_resp = srv.get("/packets/applying-mental-health-support-disability-certificate");
    assert_ssr_hygiene(&pkt_resp, &defined, "GET /packets/mental-health-disability");
    assert!(pkt_resp.text().contains("同時申請"));
}

#[test]
fn my_city_cookie_set_clear_open_redirect_guards_and_sitewide_personalization() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. /set-city sets jp_city cookie with 302 redirect to safe relative next
    let set_resp = srv.get("/set-city?city=kamakura-shi&next=/guides/building-a-house-exterior-gaiko-kanto");
    assert_eq!(set_resp.status, 302);
    assert_eq!(
        set_resp.header("location"),
        Some("/guides/building-a-house-exterior-gaiko-kanto")
    );
    let set_cookie = set_resp
        .header("set-cookie")
        .expect("Set-Cookie header on /set-city");
    assert!(set_cookie.starts_with("jp_city=kamakura-shi; SameSite=Lax; Path=/; Max-Age=15552000"));
    assert!(!set_cookie.contains("; Secure"));

    // Forwarded HTTPS appends ; Secure only when trust_proxy = true
    let untrusted_https = http_request(
        &srv.base_url,
        "GET",
        "/set-city?city=kamakura-shi&next=/areas/kamakura-shi",
        &[("X-Forwarded-Proto", "https")],
        None,
    )
    .expect("untrusted HTTPS forwarded /set-city");
    assert_eq!(untrusted_https.status, 302);
    assert!(!untrusted_https.header("set-cookie").unwrap().contains("; Secure"));

    let trusted_srv = TestServer::start_with(|cfg| cfg.trust_proxy = true);
    let https_resp = http_request(
        &trusted_srv.base_url,
        "GET",
        "/set-city?city=kamakura-shi&next=/areas/kamakura-shi",
        &[("X-Forwarded-Proto", "https")],
        None,
    )
    .expect("HTTPS forwarded /set-city");
    assert_eq!(https_resp.status, 302);
    assert!(https_resp
        .header("set-cookie")
        .unwrap()
        .ends_with("; Secure"));

    // 2. Open-redirect guards reject absolute, protocol-relative, backslash, and control-char next
    for bad_next in [
        "https://evil.example/phish",
        "//evil.example/phish",
        "/\\evil.example",
        "%2F%5Cevil.example",
        "/areas%0D%0ASet-Cookie:%20evil=1",
    ] {
        let resp = srv.get(&format!("/set-city?city=kamakura-shi&next={bad_next}"));
        assert_eq!(resp.status, 302, "Expected 302 for bad next '{bad_next}'");
        assert_eq!(
            resp.header("location"),
            Some("/"),
            "Open redirect guard failed for '{bad_next}'"
        );
    }

    // 3. Invalid or clear city clears jp_city cookie and never echoes untrusted value
    for bad_city in ["../../etc/passwd", "nonexistent-ward", "clear", ""] {
        let resp = srv.get(&format!(
            "/set-city?city={}&next=/areas",
            pct_encode(bad_city)
        ));
        assert_eq!(resp.status, 302);
        assert_eq!(resp.header("location"), Some("/areas"));
        let sc = resp.header("set-cookie").expect("clear Set-Cookie");
        assert!(
            sc.starts_with("jp_city=; SameSite=Lax; Path=/; Max-Age=0"),
            "Expected cleared cookie for '{bad_city}', got {sc}"
        );
        assert!(!sc.contains("etc/passwd"));
        assert!(!sc.contains("nonexistent"));
    }

    // My Number guard still blocks /set-city
    let mn_resp = srv.get("/set-city?city=123456789012&next=/");
    assert_eq!(mn_resp.status, 422);
    assert_eq!(mn_resp.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");

    // 4. Guide page with Cookie: jp_city=kamakura-shi personalizes search chips & City Hall desk
    let guide_resp = http_request(
        &srv.base_url,
        "GET",
        "/guides/building-a-house-exterior-gaiko-kanto",
        &[("Cookie", "jp_city=kamakura-shi")],
        None,
    )
    .expect("GET guide with jp_city cookie");
    assert_ssr_hygiene(
        &guide_resp,
        &defined,
        "GET /guides/building-a-house (jp_city=kamakura-shi)",
    );
    let guide_html = guide_resp.text();
    assert!(guide_html.contains(r#"class="local-city-desk""#));
    assert!(guide_html.contains("Kamakura City Hall"));
    assert!(guide_html.contains("鎌倉市 建築確認申請 景観条例 緑化"));
    assert!(guide_html.contains("href=\"tel:"));
    assert!(guide_html.contains(r#"class="footer-city"><strong>Kamakura City</strong>"#));
    assert!(!guide_html.contains("Set your city to fill in local search terms automatically"));

    // Arbitrary untrusted cookie is silently ignored and never echoed
    let bad_cookie_guide = http_request(
        &srv.base_url,
        "GET",
        "/guides/building-a-house-exterior-gaiko-kanto",
        &[("Cookie", "jp_city=<script>alert(1)</script>")],
        None,
    )
    .expect("GET guide with untrusted jp_city cookie");
    assert_ssr_hygiene(&bad_cookie_guide, &defined, "GET guide untrusted jp_city");
    let bad_html = bad_cookie_guide.text();
    assert!(!bad_html.contains("alert(1)"));
    assert!(bad_html.contains(r#"class="footer-city"><a href="/areas">Choose city</a></div>"#));

    // 5. /areas & /areas/kamakura-shi show saved-city status & zero nested anchors
    let areas_saved = http_request(
        &srv.base_url,
        "GET",
        "/areas",
        &[("Cookie", "jp_city=kamakura-shi")],
        None,
    )
    .expect("GET /areas with jp_city");
    assert_ssr_hygiene(&areas_saved, &defined, "GET /areas (jp_city=kamakura-shi)");
    let areas_html = areas_saved.text();
    assert!(areas_html.contains("Your saved city is <strong>Kamakura City</strong>"));
    assert!(areas_html.contains("/set-city?city=clear&amp;next=%2Fareas"));
    assert!(areas_html.contains("/set-city?city=setagaya-ku&amp;next=%2Fareas"));

    let detail_saved = http_request(
        &srv.base_url,
        "GET",
        "/areas/kamakura-shi",
        &[("Cookie", "jp_city=kamakura-shi")],
        None,
    )
    .expect("GET /areas/kamakura-shi with jp_city");
    assert_ssr_hygiene(
        &detail_saved,
        &defined,
        "GET /areas/kamakura-shi (saved)",
    );
    let detail_saved_html = detail_saved.text();
    assert!(detail_saved_html.contains("Your saved city"));
    assert!(detail_saved_html.contains("/set-city?city=clear&amp;next=%2Fareas%2Fkamakura-shi"));

    let detail_other = http_request(
        &srv.base_url,
        "GET",
        "/areas/setagaya-ku",
        &[("Cookie", "jp_city=kamakura-shi")],
        None,
    )
    .expect("GET /areas/setagaya-ku with jp_city=kamakura-shi");
    assert_ssr_hygiene(&detail_other, &defined, "GET /areas/setagaya-ku (unsaved)");
    assert!(detail_other
        .text()
        .contains("/set-city?city=setagaya-ku&amp;next=%2Fareas%2Fsetagaya-ku"));

    // 6. /tools/take-home pre-selects Kanagawa when jp_city=kamakura-shi & no query params
    let th_resp = http_request(
        &srv.base_url,
        "GET",
        "/tools/take-home",
        &[("Cookie", "jp_city=kamakura-shi")],
        None,
    )
    .expect("GET /tools/take-home with jp_city");
    assert_ssr_hygiene(&th_resp, &defined, "GET /tools/take-home (jp_city=kamakura-shi)");
    let th_html = th_resp.text();
    assert!(th_html.contains(r#"<option value="kanagawa" selected>"#));
    assert!(!th_html.contains(r#"<option value="tokyo" selected>"#));

    // Explicit query param overrides saved city
    let th_explicit = http_request(
        &srv.base_url,
        "GET",
        "/tools/take-home?annual_gross_yen=5000000&prefecture=tokyo",
        &[("Cookie", "jp_city=kamakura-shi")],
        None,
    )
    .expect("GET /tools/take-home explicit prefecture");
    assert!(th_explicit.text().contains(r#"<option value="tokyo" selected>"#));

    // 7. /checklist pre-checks Kanagawa & Kamakura when jp_city=kamakura-shi (with 0 DB writes)
    let db_path = srv.data_dir.join("japanhandbook.db");
    let before_counts = db_table_counts(&db_path);
    let cl_resp = http_request(
        &srv.base_url,
        "GET",
        "/checklist",
        &[("Cookie", "jp_city=kamakura-shi")],
        None,
    )
    .expect("GET /checklist with jp_city");
    assert_ssr_hygiene(&cl_resp, &defined, "GET /checklist (jp_city=kamakura-shi)");
    let cl_html = cl_resp.text();
    assert!(cl_html.contains(r#"<input type="radio" name="pref" value="kanagawa" checked />"#));
    assert!(cl_html.contains(r#"<input type="radio" name="mun" value="kamakura-shi" checked />"#));
    assert_eq!(
        before_counts,
        db_table_counts(&db_path),
        "Pre-filled /checklist must still perform 0 SQLite writes"
    );
}

#[test]
fn medicine_checker_and_form_helper_e2e_ssr_api_cli_validation_and_guard() {
    let srv = TestServer::start();
    let css_classes = defined_css_classes();

    // 1. SSR hygiene + 100% CSS class coverage across all states
    for path in [
        "/tools",
        "/developers",
        "/tools/medicine-checker",
        "/tools/medicine-checker?q=Concerta",
        "/tools/medicine-checker?med=adderall-amphetamine",
        "/tools/medicine-checker?verdict=prohibited",
        "/tools/medicine-checker?category=adhd",
        "/tools/medicine-checker?verdict=bogus_filter",
        "/tools/form-helper",
        "/tools/form-helper?western_year=2019&month=4&day=30",
        "/tools/form-helper?western_year=2019&month=5&day=1",
        "/tools/form-helper?western_year=1989",
        "/tools/form-helper?era=heisei&era_year=2",
        "/tools/form-helper?form=tennyu-todoke",
        "/tools/form-helper?form=mental-health-support",
        "/tools/form-helper?western_year=1800",
    ] {
        let resp = srv.get(path);
        assert_ssr_hygiene(&resp, &css_classes, &format!("GET {path}"));
    }

    let post_fh = post_form(
        &srv,
        "/tools/form-helper",
        "mode=wareki_to_western&era=showa&era_year=64&form=tax-certificate",
    );
    assert_ssr_hygiene(&post_fh, &css_classes, "POST /tools/form-helper");
    assert!(post_fh.text().contains("昭和64年 = 1989"));

    // 2. Tools index, /llms.txt, /openapi.json, and guide right-rail cross-links
    let tools_html = srv.get("/tools").text();
    assert!(tools_html.contains("/tools/furusato"));
    assert!(tools_html.contains("/tools/medicine-checker"));
    assert!(tools_html.contains("/tools/form-helper"));

    let tools_api = srv.get("/api/v1/tools").json().unwrap();
    assert_eq!(tools_api["tools"].as_array().unwrap().len(), 10);

    let llms = srv.get("/llms.txt").text();
    assert!(llms.contains("/api/v1/tools/medicine-checker"));
    assert!(llms.contains("/api/v1/tools/form-helper"));
    assert!(llms.contains("japanhandbook tools medicine-checker"));
    assert!(llms.contains("japanhandbook tools form-helper"));
    assert!(!llms.to_ascii_lowercase().contains("japanpass"));

    let openapi = srv.get("/openapi.json").json().unwrap();
    assert!(openapi["paths"]["/api/v1/tools/medicine-checker"]["get"].is_object());
    assert!(openapi["paths"]["/api/v1/tools/medicine-checker"]["post"].is_object());
    assert!(openapi["paths"]["/api/v1/tools/form-helper"]["get"].is_object());
    assert!(openapi["paths"]["/api/v1/tools/form-helper"]["post"].is_object());

    let adhd_guide = srv
        .get("/guides/medications-prescriptions-adhd-controlled-drugs-kanto")
        .text();
    assert!(adhd_guide.contains("/tools/medicine-checker"));

    let mh_guide = srv
        .get("/guides/disability-certificate-mental-health-benefits-kanto")
        .text();
    assert!(mh_guide.contains("/tools/form-helper?form=mental-health-support"));

    // 3. Medicine Checker functional API rules (GET & POST) + 400 validation
    let med_all = srv.get("/api/v1/tools/medicine-checker").json().unwrap();
    assert!(med_all["total_catalog"].as_u64().unwrap() >= 40);

    let adderall = srv
        .get("/api/v1/tools/medicine-checker?q=Adderall")
        .json()
        .unwrap();
    assert_eq!(adderall["entries"][0]["verdict"], "prohibited");

    let vyvanse = srv
        .json(
            "POST",
            "/api/v1/tools/medicine-checker",
            &[],
            Some(&json!({"q": "Vyvanse"})),
        )
        .json()
        .unwrap();
    assert_eq!(vyvanse["entries"][0]["verdict"], "advance_permit_required");

    let concerta = srv
        .get("/api/v1/tools/medicine-checker?q=Concerta")
        .json()
        .unwrap();
    assert_eq!(concerta["entries"][0]["verdict"], "psychotropic_limit");
    assert!(concerta["entries"][0]["limit_summary"]
        .as_str()
        .unwrap()
        .contains("2.16 g"));

    let strattera = srv
        .get("/api/v1/tools/medicine-checker?q=Strattera")
        .json()
        .unwrap();
    assert_eq!(strattera["entries"][0]["verdict"], "general_rx_one_month");

    assert_eq!(
        srv.get("/api/v1/tools/medicine-checker?verdict=invalid")
            .status,
        400
    );
    assert_eq!(
        srv.get("/api/v1/tools/medicine-checker?category=invalid")
            .status,
        400
    );
    assert_eq!(
        srv.get("/api/v1/tools/medicine-checker?med=missing").status,
        404
    );

    // 4. Form Helper Wareki boundary dates, reverse mode, 5 forms, and 400 validation
    let h31 = srv
        .get("/api/v1/tools/form-helper?western_year=2019&month=4&day=30")
        .json()
        .unwrap();
    assert_eq!(h31["conversion"]["era"], "heisei");
    assert_eq!(h31["conversion"]["era_year"], 31);

    let r1 = srv
        .get("/api/v1/tools/form-helper?western_year=2019&month=5&day=1")
        .json()
        .unwrap();
    assert_eq!(r1["conversion"]["era"], "reiwa");
    assert_eq!(r1["conversion"]["era_year"], 1);
    assert_eq!(r1["conversion"]["is_gannen"], true);

    let rev = srv
        .json(
            "POST",
            "/api/v1/tools/form-helper",
            &[],
            Some(&json!({"era": "heisei", "era_year": 2, "form": "furusato-one-stop"})),
        )
        .json()
        .unwrap();
    assert_eq!(rev["conversion"]["western_year"], 1990);
    assert_eq!(rev["forms"].as_array().unwrap().len(), 1);
    assert_eq!(rev["forms"][0]["id"], "furusato-one-stop");

    let all_forms = srv.get("/api/v1/tools/form-helper").json().unwrap();
    assert_eq!(all_forms["total_forms"], 5);

    assert_eq!(
        srv.get("/api/v1/tools/form-helper?western_year=1850").status,
        400
    );
    assert_eq!(
        srv.get("/api/v1/tools/form-helper?era=heisei&era_year=32")
            .status,
        400
    );
    assert_eq!(
        srv.get("/api/v1/tools/form-helper?form=unknown-form")
            .status,
        400
    );

    // 5. Strict 422 My Number prohibition across Web & API routes
    let ja_kw = pct_encode("マイナンバー");
    for blocked_path in [
        "/tools/medicine-checker?q=123456789012".to_string(),
        format!("/tools/medicine-checker?q={ja_kw}"),
        "/api/v1/tools/medicine-checker?q=1234-5678-9012".to_string(),
        "/tools/form-helper?form=123456789012".to_string(),
        format!("/api/v1/tools/form-helper?form={ja_kw}"),
    ] {
        let r = srv.get(&blocked_path);
        assert_eq!(r.status, 422, "Expected 422 for {blocked_path}");
        assert_eq!(r.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");
    }
    for (api_path, body) in [
        (
            "/api/v1/tools/medicine-checker",
            json!({"q": "123456789012"}),
        ),
        (
            "/api/v1/tools/form-helper",
            json!({"form": "個人番号 123456789012"}),
        ),
    ] {
        let r = srv.json("POST", api_path, &[], Some(&body));
        assert_eq!(r.status, 422, "Expected 422 for POST {api_path}");
        assert_eq!(r.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");
    }

    // 6. CLI parity
    let cli_med: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &["tools", "medicine-checker", "--q", "Concerta"],
    ))
    .unwrap();
    assert_eq!(cli_med["entries"][0]["id"], "concerta-methylphenidate");
    assert_eq!(cli_med["entries"][0]["verdict"], "psychotropic_limit");

    let cli_fh: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &[
            "tools",
            "form-helper",
            "--western-year",
            "2019",
            "--month",
            "5",
            "--day",
            "1",
            "--form",
            "tennyu-todoke",
        ],
    ))
    .unwrap();
    assert_eq!(cli_fh["conversion"]["era"], "reiwa");
    assert_eq!(cli_fh["conversion"]["era_year"], 1);
    assert_eq!(cli_fh["forms"][0]["id"], "tennyu-todoke");

    let cli_fh_rev: serde_json::Value = serde_json::from_str(&run_cli(
        &srv,
        &["tools", "form-helper", "--era", "heisei", "--era-year", "2"],
    ))
    .unwrap();
    assert_eq!(cli_fh_rev["conversion"]["western_year"], 1990);
}

#[test]
fn zh_hans_reader_language_set_lang_cookie_accept_language_and_overlays() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. Default English behavior remains 100% unchanged (with Vary header and footer switcher)
    let home_en = srv.get("/");
    assert_ssr_hygiene(&home_en, &defined, "GET / (en default)");
    assert_eq!(home_en.header("content-language"), Some("en"));
    assert_eq!(
        home_en.header("vary"),
        Some("Accept, Accept-Language, Cookie, Accept-Encoding")
    );
    let home_en_html = home_en.text();
    assert!(home_en_html.contains(r#"<html lang="en" data-reader-lang="en">"#));
    assert!(home_en_html.contains("Life in Japan, explained clearly."));
    assert!(home_en_html.contains(r#"href="/set-lang?lang=zh-Hans&amp;next=/""#));
    assert!(home_en_html.contains("简体中文"));

    let guide_en = srv.get("/guides/building-a-house-exterior-gaiko-kanto");
    assert_ssr_hygiene(&guide_en, &defined, "GET /guides/building-a-house (en default)");
    assert_eq!(guide_en.header("content-language"), Some("en"));
    assert_eq!(
        guide_en.header("vary"),
        Some("Accept, Accept-Language, Cookie, Accept-Encoding")
    );
    let guide_en_html = guide_en.text();
    assert!(guide_en_html.contains("How it works in Japan"));
    assert!(!guide_en_html.contains("简体中文模式已开启"));
    assert!(guide_en_html.contains(
        r#"href="/set-lang?lang=zh-Hans&amp;next=%2Fguides%2Fbuilding-a-house-exterior-gaiko-kanto""#
    ));

    // 2. GET /set-lang sets cookie, preserves safe relative next, blocks open redirects & enforces 422 My Number
    let set_zh = srv.get("/set-lang?lang=zh-Hans&next=/guides/building-a-house-exterior-gaiko-kanto");
    assert_eq!(set_zh.status, 302);
    assert_eq!(
        set_zh.header("location"),
        Some("/guides/building-a-house-exterior-gaiko-kanto")
    );
    let set_cookie = set_zh.header("set-cookie").expect("Set-Cookie header");
    assert!(set_cookie.contains("jp_lang=zh-Hans"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(set_cookie.contains("Path=/"));
    assert!(set_cookie.contains("Max-Age=15552000"));
    assert!(!set_cookie.contains("Secure"));

    // Conditional Secure attribute when forwarded via trusted HTTPS proxy
    let untrusted_zh_https = http_request(
        &srv.base_url,
        "GET",
        "/set-lang?lang=zh-CN&next=/tools",
        &[("X-Forwarded-Proto", "https")],
        None,
    )
    .expect("untrusted https set-lang");
    assert_eq!(untrusted_zh_https.status, 302);
    assert!(!untrusted_zh_https.header("set-cookie").unwrap().contains("; Secure"));

    let trusted_lang_srv = TestServer::start_with(|cfg| cfg.trust_proxy = true);
    let set_zh_https = http_request(
        &trusted_lang_srv.base_url,
        "GET",
        "/set-lang?lang=zh-CN&next=/tools",
        &[("X-Forwarded-Proto", "https")],
        None,
    )
    .expect("https set-lang");
    assert_eq!(set_zh_https.status, 302);
    assert_eq!(set_zh_https.header("location"), Some("/tools"));
    let https_cookie = set_zh_https.header("set-cookie").expect("https Set-Cookie");
    assert!(https_cookie.contains("jp_lang=zh-Hans"));
    assert!(https_cookie.contains("; Secure"));

    // Clear / unknown lang resets cookie cleanly
    let clear_lang = srv.get("/set-lang?lang=clear&next=/guides");
    assert_eq!(clear_lang.status, 302);
    assert_eq!(clear_lang.header("location"), Some("/guides"));
    assert!(clear_lang
        .header("set-cookie")
        .unwrap_or("")
        .contains("jp_lang=; SameSite=Lax; Path=/; Max-Age=0"));

    // Open-redirect guard blocks external URLs, protocol-relative URLs, and backslashes
    for bad_next in [
        "https://evil.example/phish",
        "//evil.example/phish",
        "/\\evil.example",
    ] {
        let r = srv.get(&format!("/set-lang?lang=zh-Hans&next={}", pct_encode(bad_next)));
        assert_eq!(r.status, 302);
        assert_eq!(
            r.header("location"),
            Some("/"),
            "Expected open redirect '{bad_next}' to fall back to '/'"
        );
    }

    // My Number guard strictly enforced on /set-lang
    let blocked = srv.get("/set-lang?lang=zh-Hans&next=/guides/123456789012");
    assert_eq!(blocked.status, 422);
    assert_eq!(blocked.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");

    // 3. Guide page under Cookie: jp_lang=zh-Hans AND under Accept-Language: zh-CN,zh;q=0.9
    for (label, headers) in [
        ("Cookie jp_lang=zh-Hans", vec![("Cookie", "jp_lang=zh-Hans")]),
        (
            "Accept-Language zh-CN",
            vec![("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")],
        ),
    ] {
        let resp = http_request(
            &srv.base_url,
            "GET",
            "/guides/building-a-house-exterior-gaiko-kanto",
            &headers,
            None,
        )
        .expect("guide zh-Hans request");
        assert_ssr_hygiene(&resp, &defined, label);
        assert_eq!(resp.header("content-language"), Some("zh-Hans"));
        assert!(resp
            .header("vary")
            .unwrap_or("")
            .contains("Accept-Language, Cookie"));
        let html = resp.text();
        assert!(html.contains(r#"<html lang="zh-Hans" data-reader-lang="zh-Hans">"#));
        assert!(html.contains("日本全国规则说明"));
        assert!(html.contains("查询所在市区规则"));
        assert!(html.contains("关东地区实务案例"));
        assert!(html.contains("注意事项与常见坑"));
        assert!(html.contains("实用日语词汇"));
        assert!(html.contains("分步办理流程"));
        assert!(
            !html.contains("简体中文模式已开启"),
            "Fallback bilingual notice must be suppressed once full zh-Hans body is loaded"
        );
        assert!(
            !html.contains("Custom home construction (chumon jutaku)"),
            "Full zh-Hans guide body must not leak English national_framework prose"
        );
        assert!(html.contains("建设业许可"));
        assert!(html.contains("租房、购房与建房"));
        assert!(html.contains("您所在市区 · 建筑确认申请、景观条例与绿化规定"));
    }

    // Combining jp_lang=zh-Hans + jp_city=kamakura-shi personalizes Chinese subtitles cleanly
    let zh_city = http_request(
        &srv.base_url,
        "GET",
        "/guides/building-a-house-exterior-gaiko-kanto",
        &[("Cookie", "jp_lang=zh-Hans; jp_city=kamakura-shi")],
        None,
    )
    .expect("guide zh-Hans + kamakura");
    assert_ssr_hygiene(&zh_city, &defined, "guide zh-Hans + kamakura-shi");
    let zh_city_html = zh_city.text();
    assert!(zh_city_html.contains("已保存的城市"));
    assert!(zh_city_html.contains("鎌倉市 · 建筑确认申请、景观条例与绿化规定"));
    assert!(!zh_city_html.contains("您所在市区 · 建筑确认申请"));

    // 4. Home, /guides, /tools, and /packets render localized zh-Hans labels & pass SSR hygiene
    for (path, expected_snippets) in [
        (
            "/",
            vec![
                "日本生活指南，清晰明了。",
                "新生儿 30 天签证",
                "刚搬到关东",
                "迎接新生儿",
                "针对人生重要节点的分步指南清单",
                "生成我的清单",
                "担心报价单、租房合同",
                "租房、购房与建房",
                "签证、永住与役所手续",
                "按主题浏览",
                "篇指南，均附日本官方来源链接",
                "查看全部",
                "选择城市",
                "开发者:",
                "居民法定日历",
                "消费者热线",
                "Apache-2.0 / CC BY-SA 4.0",
            ],
        ),
        (
            "/journeys/just-moved",
            vec![
                "刚搬到关东",
                "分步指南",
                "返回首页",
                "把本次搬家生成专属待办清单",
                "关东搬家迁入、住民票与实印登记指南",
            ],
        ),
        (
            "/guides",
            vec![
                "全部指南",
                "租房、购房与建房",
                "关东搬家迁入、住民票与实印登记指南",
            ],
        ),
        (
            "/tools",
            vec![
                "实用计算器与查询工具",
                "税后到手薪资与故乡纳税计算器",
                "日本入境携带药品与处方药合规查询",
                "和历年份换算与日本官方表格填写助手",
            ],
        ),
        (
            "/packets",
            vec![
                "役所窗口办事清单",
                "迁入新市区役所办理转入登记（14 天内）",
            ],
        ),
    ] {
        let resp = http_request(
            &srv.base_url,
            "GET",
            path,
            &[("Cookie", "jp_lang=zh-Hans")],
            None,
        )
        .expect("zh-Hans page request");
        assert_ssr_hygiene(&resp, &defined, &format!("GET {path} (zh-Hans)"));
        assert_eq!(resp.header("content-language"), Some("zh-Hans"));
        assert!(resp
            .header("vary")
            .unwrap_or("")
            .contains("Accept-Language, Cookie"));
        let html = resp.text();
        assert!(html.contains(r#"<html lang="zh-Hans" data-reader-lang="zh-Hans">"#));
        for snippet in expected_snippets {
            assert!(
                html.contains(snippet),
                "Expected '{snippet}' on {path} (zh-Hans)"
            );
        }
        if path == "/" {
            for leaked_en in [
                "Just moved to Kanto",
                "Having a baby",
                "Newborn 30-day visa",
                "Step-by-step guide lists for major life events",
                "Build my checklist",
                "Worried about a quote",
                "Resident calendar",
                "For developers &amp; AI agents:",
            ] {
                assert!(
                    !html.contains(leaked_en),
                    "Unexpected English string '{leaked_en}' leaked onto zh-Hans homepage"
                );
            }
        }
    }
}

#[test]
fn japanese_reader_language_set_lang_cookie_overlay_and_city_personalization() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. Footer switcher exposes Japanese alongside English and Simplified Chinese
    let home_en = srv.get("/");
    let home_en_html = home_en.text();
    assert!(home_en_html.contains(r#"href="/set-lang?lang=ja&amp;next=/""#));
    assert!(home_en_html.contains("日本語"));

    // 2. GET /set-lang?lang=ja sets jp_lang=ja cookie and redirects safely
    let set_ja = srv.get("/set-lang?lang=ja&next=/guides/building-a-house-exterior-gaiko-kanto");
    assert_eq!(set_ja.status, 302);
    assert_eq!(
        set_ja.header("location"),
        Some("/guides/building-a-house-exterior-gaiko-kanto")
    );
    let set_cookie = set_ja.header("set-cookie").expect("set-cookie header");
    assert!(set_cookie.contains("jp_lang=ja"));
    assert!(set_cookie.contains("SameSite=Lax"));

    // 3. Guide page under Cookie: jp_lang=ja AND under Accept-Language: ja-JP,ja;q=0.9
    for (label, hdrs) in [
        ("Cookie jp_lang=ja", vec![("Cookie", "jp_lang=ja")]),
        (
            "Accept-Language ja-JP",
            vec![("Accept-Language", "ja-JP,ja;q=0.9,en;q=0.8")],
        ),
    ] {
        let resp = http_request(
            &srv.base_url,
            "GET",
            "/guides/building-a-house-exterior-gaiko-kanto",
            &hdrs,
            None,
        )
        .expect("guide ja request");
        assert_ssr_hygiene(&resp, &defined, &format!("guide ({label})"));
        assert_eq!(resp.header("content-language"), Some("ja"));
        assert!(resp
            .header("vary")
            .unwrap_or("")
            .contains("Accept-Language, Cookie"));
        let html = resp.text();
        assert!(html.contains(r#"<html lang="ja" data-reader-lang="ja">"#));
        assert!(html.contains("関東の注文住宅・外構工事の契約注意点と500万円建設業許可"));
        assert!(!html.contains("日本語UIモード"));
        assert!(html.contains("お住まいの市区町村ルールを調べる"));
        assert!(html.contains("建設業法"));
        assert!(html.contains("詐欺診断"));
        assert!(!html.contains("Under this law, any specialty construction"));
        assert!(!html.contains("You do not need to hunt through government databases"));
        assert!(!html.contains("Commission-driven contractor matching portals"));
    }

    // 4. Combining jp_lang=ja + jp_city=kamakura-shi personalizes Japanese subtitles
    let ja_city = http_request(
        &srv.base_url,
        "GET",
        "/guides/building-a-house-exterior-gaiko-kanto",
        &[("Cookie", "jp_lang=ja; jp_city=kamakura-shi")],
        None,
    )
    .expect("guide ja + kamakura");
    assert_ssr_hygiene(&ja_city, &defined, "guide ja + kamakura-shi");
    let ja_city_html = ja_city.text();
    assert!(ja_city_html.contains("設定中の市区町村"));
    assert!(ja_city_html.contains("鎌倉市 ・ 建築確認申請・景観条例・緑化基準"));
    assert!(!ja_city_html.contains("お住まいの市区町村 ・ 建築確認申請"));

    // 5. Key consumer routes render clean Japanese chrome & zero English leaks on /
    for (path, expected_snippets) in [
        (
            "/",
            vec![
                "日本の暮らし手続きを、わかりやすく。",
                "新生児の30日ビザ",
                "関東へ引っ越したばかり",
                "妊娠・出産・子育て",
                "マイチェックリスト作成",
                "見積もり・賃貸・引越し・求人・不審メッセージに不安がありますか？",
                "賃貸・マイホーム・注文住宅",
                "ビザ・永住権・役所手続き",
                "件のガイド・すべて公式出典リンク付き",
                "すべてのガイド",
                "市区町村を選ぶ",
                "開発者:",
                "消費者ホットライン",
                "Apache-2.0 / CC BY-SA 4.0",
            ],
        ),
        (
            "/journeys/just-moved",
            vec![
                "関東へ引っ越したばかり",
                "ステップ別ガイド",
                "ホームへ戻る",
                "この引越しからマイチェックリストを作成",
                "関東での転出・転入届、住民票、印鑑登録ガイド",
            ],
        ),
        (
            "/guides",
            vec![
                "すべてのガイド",
                "賃貸・マイホーム・注文住宅",
                "関東での転出・転入届、住民票、印鑑登録ガイド",
            ],
        ),
        (
            "/tools",
            vec![
                "シミュレーター＆確認ツール",
                "手取り給与・ふるさと納税シミュレーター",
                "海外処方薬・市販薬の日本持ち込みチェッカー",
                "西暦・和暦変換＆日本の役所書類記入ガイド",
                "永住権・高度専門職（HSP）ポイント計算機",
            ],
        ),
        (
            "/packets",
            vec![
                "役所窓口へ持参するシート",
                "新しい市区町村への転入届の手続き",
            ],
        ),
        (
            "/calendar",
            vec![
                "日本の法定手続きカレンダー・締切一覧",
                "毎年固定",
                "ライフイベント",
            ],
        ),
        (
            "/scam-check",
            vec!["どのような状況ですか？", "診断する"],
        ),
    ] {
        let resp = http_request(
            &srv.base_url,
            "GET",
            path,
            &[("Cookie", "jp_lang=ja")],
            None,
        )
        .expect("ja page request");
        assert_ssr_hygiene(&resp, &defined, &format!("GET {path} (ja)"));
        assert_eq!(resp.header("content-language"), Some("ja"));
        assert!(resp
            .header("vary")
            .unwrap_or("")
            .contains("Accept-Language, Cookie"));
        let html = resp.text();
        assert!(html.contains(r#"<html lang="ja" data-reader-lang="ja">"#));
        for snippet in expected_snippets {
            assert!(
                html.contains(snippet),
                "Expected '{snippet}' on {path} (ja)"
            );
        }
        if path == "/" {
            for leaked_en in [
                "Just moved to Kanto",
                "Having a baby",
                "Newborn 30-day visa",
                "Step-by-step guide lists for major life events",
                "Build my checklist",
                "Worried about a quote",
                "Resident calendar",
                "For developers &amp; AI agents:",
            ] {
                assert!(
                    !html.contains(leaked_en),
                    "Unexpected English string '{leaked_en}' leaked onto ja homepage"
                );
            }
        }
    }
}

#[test]
fn japanese_full_content_renders_natively_across_guides_areas_packets_and_tools() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            "/guides/building-a-house-exterior-gaiko-kanto?lang=ja",
            &[
                "建設業法",
                "500万円以上",
                "紹介手数料ビジネスの「一括見積もりサイト」を過信すること",
                "国土交通省：建設業の許可とは",
                "詐欺診断",
            ],
            &[
                "日本語UIモード",
                "Under this law, any specialty construction",
                "You do not need to hunt",
                "Commission-driven contractor matching portals",
            ],
        ),
        (
            "/areas/kamakura-shi?lang=ja",
            &["鎌倉市役所", "神奈川県", "保育園・一時預かり", "鎌倉市公式ホームページ"],
            &["A historic coastal city in Kanagawa", "Bring a printable checklist"],
        ),
        (
            "/areas/compare?a=kamakura-shi&b=chiba-shi&lang=ja",
            &["要点比較", "本庁＋4支所", "有料指定ごみ袋", "津波", "2026年度 健康保険料率"],
            &["At a glance", "Detailed local notes &amp; guide links"],
        ),
        (
            "/packets/moving-in-ward-office?lang=ja",
            &[
                "新しい市区町村への転入届の手続き",
                "転入する家族全員分の在留カード",
                "14日以内の法定期限を過ぎないよう注意してください",
            ],
            &[
                "Tip: Use your browser&rsquo;s Print",
                "See complete rules, Kanto worked examples",
            ],
        ),
        (
            "/calendar?lang=ja",
            &[
                "毎年の法定カレンダー（1月〜12月）",
                "ライフイベント基準の法定締切",
                "住民税 賦課期日（1月1日現在の住所地）",
            ],
            &["Annual statutory calendar", "Life-event trigger deadlines"],
        ),
        (
            "/tools/mail-decoder?doc=resident-tax-direct-bill&lang=ja",
            &[
                "住民税 納税通知書・納付書（普通徴収）／督促状",
                "書類のチェックポイント（項目別）",
                "取るべき対応ステップ",
            ],
            &["Paper anatomy: fields to check", "Step-by-step action"],
        ),
        (
            "/tools/medicine-checker?med=concerta-methylphenidate&lang=ja",
            &[
                "向精神薬の総量上限あり",
                "第一種向精神薬：有効成分の総量が2.16 g",
                "渡航前に行うべき手続き：",
                "厚生労働省・麻薬取締部（NCD）公式ポータル",
            ],
            &["What to do before flying:", "Official MHLW &amp; NCD portals"],
        ),
        (
            "/tools/form-helper?form=tennyu-todoke&lang=ja",
            &[
                "転入届（住民異動届）",
                "提出先：",
                "記入例：",
                "日本の主要公的申請書 5種類の記入項目ガイド",
            ],
            &["Where to file:", "Japan&rsquo;s 5 scariest forms"],
        ),
    ];

    for (path, must_have, must_not_have) in cases {
        let resp = srv.get(path);
        assert_ssr_hygiene(&resp, &defined, path);
        assert_eq!(resp.header("content-language"), Some("ja"));
        let html = resp.text();
        for needle in *must_have {
            assert!(
                html.contains(needle),
                "Expected '{needle}' on {path} (full ja mode)"
            );
        }
        for forbidden in *must_not_have {
            assert!(
                !html.contains(forbidden),
                "Unexpected English/fallback '{forbidden}' leaked on {path} (full ja mode)"
            );
        }
    }
}

#[test]
fn speed_to_answer_instant_cards_topbar_prefs_datalist_and_quick_jump() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. Topbar quick-prefs switcher + global datalist present on every SSR page
    let home = srv.get("/");
    assert_ssr_hygiene(&home, &defined, "GET /");
    let home_html = home.text();
    assert!(home_html.contains(r#"class="quick-prefs""#));
    assert!(home_html.contains(r#"id="jp-quick-suggest""#));
    assert!(home_html.contains(r#"list="jp-quick-suggest""#));
    assert!(home_html.contains(r#"/set-lang?lang=ja"#));
    assert!(home_html.contains(r#"/set-city?city=kamakura-shi"#));

    // 2. Mobile guide quick-jump strip on guide pages
    let guide = srv.get("/guides/building-a-house-exterior-gaiko-kanto?lang=ja");
    assert_ssr_hygiene(&guide, &defined, "GET guide ja quick-jump");
    let guide_html = guide.text();
    assert!(guide_html.contains(r#"class="guide-quick-jump no-print""#));
    assert!(guide_html.contains(r##"href="#watch-out-for""##));
    assert!(guide_html.contains(r##"href="#step-by-step""##));

    // 3. Dedicated zero-JS datalists on Medicine Checker & Mail Decoder
    let med = srv.get("/tools/medicine-checker");
    assert_ssr_hygiene(&med, &defined, "GET /tools/medicine-checker");
    assert!(med.text().contains(r#"id="med-suggest""#));
    let mail = srv.get("/tools/mail-decoder");
    assert_ssr_hygiene(&mail, &defined, "GET /tools/mail-decoder");
    assert!(mail.text().contains(r#"id="mail-suggest""#));

    // 4. All 6 Instant Answer Card types on /?q=... (EN + JA)
    let instant_cases: &[(&str, &[&str])] = &[
        ("/?q=119", &["instant-answer-critical", "href=\"tel:119\"", "href=\"tel:188\""]),
        ("/?q=2026", &["instant-answer-sage", "令和8年", "/tools/form-helper"]),
        ("/?q=%E4%BB%A4%E5%92%8C8%E5%B9%B4&lang=ja", &["instant-answer-sage", "2026", "クイック回答"]),
        ("/?q=5m+salary", &["instant-answer-sage", "/tools/take-home?annual_gross_yen=5000000"]),
        ("/?q=800%E4%B8%87%E5%86%86&lang=ja", &["instant-answer-sage", "額面年収", "月間手取り目安"]),
        ("/?q=Adderall", &["instant-answer-critical", "Strictly prohibited", "/tools/medicine-checker?med=adderall-amphetamine"]),
        ("/?q=%E3%82%B3%E3%83%B3%E3%82%B5%E3%83%BC%E3%82%BF&lang=ja", &["instant-answer-amber", "向精神薬の総量上限あり"]),
        ("/?q=fuzaihyo", &["instant-answer", "/tools/mail-decoder?doc="]),
        ("/?q=Kamakura", &["instant-answer-sage", "Kamakura City Hall", "/set-city?city=kamakura-shi"]),
        ("/?q=%E9%8E%8C%E5%80%89&lang=ja", &["instant-answer-sage", "鎌倉市役所", "/set-city?city=kamakura-shi"]),
    ];
    for (path, expected) in instant_cases {
        let resp = srv.get(path);
        assert_ssr_hygiene(&resp, &defined, path);
        let html = resp.text();
        for needle in *expected {
            assert!(
                html.contains(needle),
                "Expected instant answer snippet '{needle}' on {path}"
            );
        }
    }
}

#[test]
fn quiet_japanese_craft_motion_motifs_hanko_and_display_type() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. Stylesheet primitives: @view-transition, @starting-style, scroll-driven animations,
    //    system Mincho display token, zero data:image/svg+xml URLs (CSP-safe), reduced-motion guard
    let tokens = include_str!("../web/tokens.css");
    let css = include_str!("../web/handbook.css");
    assert!(tokens.contains("--font-display:"));
    assert!(tokens.contains("--ease-spring:"));
    assert!(tokens.contains("--hero-glow-indigo:"));
    assert!(tokens.contains("--hanko-border:"));

    assert!(css.contains("@media (prefers-reduced-motion: no-preference)"));
    assert!(css.contains("@view-transition"));
    assert!(css.contains("interpolate-size: allow-keywords;"));
    assert!(css.contains("@starting-style"));
    assert!(css.contains("animation-timeline: scroll(root);"));
    assert!(css.contains("animation-timeline: view();"));
    assert!(css.contains("z-index: 49;"));
    assert!(css.contains("translate: 0 10px;"));
    assert!(css.contains("font-variant-numeric: tabular-nums;"));
    assert!(
        !css.contains("data:image/svg+xml"),
        "CSS must not embed data:image/svg+xml URLs (blocked by default-src 'self' CSP)"
    );

    // 2. Homepage renders both distinct inline SVG seigaiha motifs (hero & footer) with zero inline style
    let home = srv.get("/");
    assert_ssr_hygiene(&home, &defined, "GET / (Quiet Japanese Craft)");
    let home_html = home.text();
    assert!(home_html.contains(r#"class="motif-seigaiha motif-seigaiha-hero no-print""#));
    assert!(home_html.contains(r#"id="jp-seigaiha-hero""#));
    assert!(home_html.contains(r#"class="motif-seigaiha motif-seigaiha-footer no-print""#));
    assert!(home_html.contains(r#"id="jp-seigaiha-footer""#));
    assert!(!home_html.contains(r#"class="reading-progress"#));

    // 3. Guide detail page renders 2px reading progress bar + hanko verification/official seals
    let guide = srv.get("/guides/lost-stolen-residence-card-passport-kanto");
    assert_ssr_hygiene(&guide, &defined, "GET guide (Quiet Japanese Craft)");
    let guide_html = guide.text();
    assert!(guide_html.contains(r#"class="reading-progress no-print""#));
    assert!(guide_html.contains(r#"<span class="hanko-seal" aria-hidden="true">済</span>"#));
    assert!(guide_html.contains(r#"<span class="hanko-seal hanko-seal-indigo" aria-hidden="true">公</span>"#));

    // 4. Counter-ready modal renders hanko stamp & display Japanese phrase class
    let counter = srv.get("/counter/lost-stolen-residence-card-passport-kanto/0");
    assert_ssr_hygiene(&counter, &defined, "GET counter (Quiet Japanese Craft)");
    let counter_html = counter.text();
    assert!(counter_html.contains(r#"<span class="hanko-seal" aria-hidden="true">窓口</span>"#));
    assert!(counter_html.contains(r#"class="counter-modal-jp""#));
}

#[test]
fn kansai_areas_kenpo_rates_checklist_compare_and_instant_search() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. All 3 Kansai area hubs render cleanly in EN & JA with official .lg.jp citations
    for (slug, jp_name, phone) in [
        ("osaka-shi", "大阪市", "06-6208-8181"),
        ("kyoto-shi", "京都市", "075-222-3111"),
        ("kobe-shi", "神戸市", "078-331-8181"),
    ] {
        let resp = srv.get(&format!("/areas/{slug}"));
        assert_ssr_hygiene(&resp, &defined, &format!("GET /areas/{slug}"));
        let html = resp.text();
        assert!(html.contains(jp_name), "Missing {jp_name} on /areas/{slug}");
        assert!(html.contains(phone), "Missing {phone} on /areas/{slug}");

        let resp_ja = srv.get(&format!("/areas/{slug}?lang=ja"));
        assert_ssr_hygiene(&resp_ja, &defined, &format!("GET /areas/{slug}?lang=ja"));
        assert!(resp_ja.text().contains(jp_name));
    }

    // 2. Kansai compare matrix & Osaka/Kyoto/Hyogo FY2026 Kyokai Kenpo rates
    let cmp = srv.get("/areas/compare?a=osaka-shi&b=kyoto-shi&c=kobe-shi");
    assert_ssr_hygiene(&cmp, &defined, "GET /areas/compare Kansai");
    let cmp_html = cmp.text();
    assert!(cmp_html.contains("5.065%"));
    assert!(cmp_html.contains("4.945%"));
    assert!(cmp_html.contains("5.060%"));
    assert!(cmp_html.contains("/tools/take-home?prefecture=osaka"));
    assert!(cmp_html.contains("/tools/take-home?prefecture=kyoto"));
    assert!(cmp_html.contains("/tools/take-home?prefecture=hyogo"));

    // 3. Instant Answer Card resolves Osaka/Kyoto/Kobe city desks & Kansai take-home pay
    let osa_q = srv.get("/?q=Osaka");
    assert_ssr_hygiene(&osa_q, &defined, "GET /?q=Osaka");
    assert!(osa_q.text().contains("06-6208-8181"));
    assert!(osa_q.text().contains("/set-city?city=osaka-shi"));

    let kyo_ja = srv.get("/?q=%E4%BA%AC%E9%83%BD&lang=ja");
    assert_ssr_hygiene(&kyo_ja, &defined, "GET /?q=京都&lang=ja");
    assert!(kyo_ja.text().contains("075-222-3111"));

    // 4. Take-home calculator & Checklist accept Osaka, Kyoto, and Hyogo
    for (pref, label) in [("osaka", "Osaka"), ("kyoto", "Kyoto"), ("hyogo", "Hyogo")] {
        let th = srv.get(&format!("/tools/take-home?annual_gross_yen=6000000&prefecture={pref}"));
        assert_ssr_hygiene(&th, &defined, &format!("GET /tools/take-home {pref}"));
        let th_html = th.text();
        assert!(th_html.contains(label), "Missing {label} in /tools/take-home");
        assert!(
            th_html.contains("/tools/movein-cost?monthly_net_income_yen="),
            "Missing take-home calculation result handoff for {pref}"
        );

        let cl = srv.get(&format!("/checklist?pref={pref}"));
        assert_ssr_hygiene(&cl, &defined, &format!("GET /checklist?pref={pref}"));
        assert!(cl.text().contains(&format!("mun-opt-{pref}")));
    }
}

#[test]
fn seo_sitemap_robots_markdown_negotiation_and_cheap_agent_fact_api() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. /robots.txt & /sitemap.xml with ETag/304 support
    let robots = srv.get("/robots.txt");
    assert_eq!(robots.status, 200);
    let rtxt = robots.text();
    assert!(rtxt.contains("User-agent: *"));
    assert!(rtxt.contains("Disallow: /vault"));
    assert!(rtxt.contains("Sitemap:"));
    assert!(rtxt.contains("/api/v1/agent/fact"));

    let sitemap = srv.get("/sitemap.xml");
    assert_eq!(sitemap.status, 200);
    let xml = sitemap.text();
    assert!(xml.contains(
        r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">"#
    ));
    assert!(xml.contains(r#"<xhtml:link rel="alternate" hreflang="ja""#));
    assert!(xml.contains(r#"<xhtml:link rel="alternate" hreflang="zh-Hans""#));
    assert!(xml.contains("/guides/moving-living-kansai-osaka-kyoto-kobe"));
    assert!(xml.contains("/areas/osaka-shi"));
    assert!(xml.contains("/areas/kyoto-shi"));
    assert!(xml.contains("/areas/kobe-shi"));
    let sm_etag = sitemap.header("etag").expect("sitemap ETag").to_string();
    let sm_304 = srv.get_with_headers("/sitemap.xml", &[("If-None-Match", &sm_etag)]);
    assert_eq!(sm_304.status, 304);
    assert!(sm_304.body.is_empty());

    // 2. Zero-script SEO metadata (description, OG, hreflang, alternate text/markdown, Schema.org Microdata)
    let guide_html_resp = srv.get("/guides/moving-living-kansai-osaka-kyoto-kobe");
    assert_ssr_hygiene(&guide_html_resp, &defined, "GET Kansai guide SEO");
    let ghtml = guide_html_resp.text();
    assert!(ghtml.contains(r#"<meta name="description""#));
    assert!(ghtml.contains(r#"property="og:title""#));
    assert!(ghtml.contains(r#"hreflang="ja""#));
    assert!(ghtml.contains(r#"hreflang="zh-Hans""#));
    assert!(ghtml.contains(r#"rel="alternate" type="text/markdown" href="/api/v1/guides/moving-living-kansai-osaka-kyoto-kobe.md""#));
    assert!(ghtml.contains(r#"itemtype="https://schema.org/Article""#));
    assert!(!ghtml.to_ascii_lowercase().contains("<script"));
    assert!(guide_html_resp
        .header("link")
        .unwrap_or("")
        .contains("text/markdown"));

    // Private page gets noindex and uses japanhandbook CLI branding without exposing --api-key on argv
    let vault_html = srv.get("/vault").text();
    assert!(vault_html.contains(r#"content="noindex, nofollow""#));
    assert!(vault_html.contains("JAPANHANDBOOK_API_KEY="));
    assert!(vault_html.contains("japanhandbook --url https://japanhandbook.jp vault put-item"));
    assert!(!vault_html.contains("--api-key YOUR_API_KEY"));
    assert!(!vault_html.to_ascii_lowercase().contains("japanpass"));

    let devs_html = srv.get("/developers").text();
    assert!(devs_html.contains("japanhandbook search"));
    assert!(!devs_html.to_ascii_lowercase().contains("japanpass"));

    // 3. Accept: text/markdown negotiation on public pages (token-minimal vs HTML)
    let guide_md = srv.get_with_headers(
        "/guides/moving-living-kansai-osaka-kyoto-kobe",
        &[("Accept", "text/markdown")],
    );
    assert_eq!(guide_md.status, 200);
    assert!(guide_md.header("content-type").unwrap_or("").contains("text/markdown"));
    assert!(guide_md.header("x-japanhandbook-tokens-est").is_some());
    assert!(guide_md.header("x-japanpass-tokens-est").is_none());
    assert!(guide_md.body.len() < guide_html_resp.body.len());
    assert!(guide_md.text().contains("mlit.go.jp"));

    let area_md = srv.get("/api/v1/areas/osaka-shi.md");
    assert_eq!(area_md.status, 200);
    assert!(area_md.text().contains("06-6208-8181"));
    assert!(area_md.text().contains("city.osaka.lg.jp"));

    let area_neg = srv.get_with_headers("/areas/kyoto-shi", &[("Accept", "text/markdown")]);
    assert_eq!(area_neg.status, 200);
    assert!(area_neg.text().contains("075-222-3111"));

    let pkt_md = srv.get("/api/v1/packets/applying-for-daycare-hoikuen.md");
    assert_eq!(pkt_md.status, 200);
    assert!(pkt_md.text().contains("## Primary Sources"));

    // 4. Ultra-cheap /api/v1/agent/fact (JSON + Markdown + ETag 304 + My Number 422 guard)
    let f_osa = srv.get("/api/v1/agent/fact?q=Osaka").json().unwrap();
    assert_eq!(f_osa["kind"], "area");
    assert_eq!(f_osa["slug"], "osaka-shi");
    assert_eq!(f_osa["fy2026_kyokai_kenpo"]["employee_rate"], "5.065%");

    let f_med = srv.get("/api/v1/agent/fact?q=Adderall&format=md");
    assert_eq!(f_med.status, 200);
    assert!(f_med.header("content-type").unwrap_or("").contains("text/markdown"));
    assert!(f_med.text().contains("mhlw.go.jp"));
    let f_etag = f_med.header("etag").expect("agent fact ETag").to_string();
    assert_eq!(
        srv.get_with_headers("/api/v1/agent/fact?q=Adderall&format=md", &[("If-None-Match", &f_etag)]).status,
        304
    );

    let f_sal = srv.get("/api/v1/agent/fact?q=6m+salary&prefecture=osaka").json().unwrap();
    assert_eq!(f_sal["kind"], "take_home");
    assert!(f_sal["summary"]["annual_net_yen"].as_u64().unwrap() > 4_000_000);
    assert!(
        f_sal["citations"].as_array().is_some_and(|a| !a.is_empty()),
        "take_home agent/fact must return primary official_sources citations"
    );
    let f_sal_md = srv.get("/api/v1/agent/fact?q=6m+salary&prefecture=osaka&format=md");
    assert_eq!(f_sal_md.status, 200);
    let f_sal_md_text = f_sal_md.text();
    assert!(f_sal_md_text.contains("https://www.nta.go.jp/"));
    assert!(f_sal_md_text.contains("/api/v1/guides/taxes-kakutei-shinkoku-banking-kanto.md"));
    assert_eq!(
        srv.get("/api/v1/guides/taxes-kakutei-shinkoku-banking-kanto.md")
            .status,
        200
    );

    let f_guide = srv.get("/api/v1/agent/fact?q=shikibiki").json().unwrap();
    assert_eq!(f_guide["kind"], "guides");
    assert!(f_guide["total_matches"].as_u64().unwrap() >= 1);

    let f_guide_md = srv.get("/api/v1/agent/fact?q=Osaka+moving+first+14+days&format=md");
    assert_eq!(f_guide_md.status, 200);
    assert!(f_guide_md.header("x-japanpass-tokens-est").is_none());
    let guide_tokens: usize = f_guide_md
        .header("x-japanhandbook-tokens-est")
        .unwrap_or("9999")
        .parse()
        .unwrap_or(9999);
    assert!(
        guide_tokens <= 700,
        "Expected compact agent/fact guide markdown <= 700 tokens, got {guide_tokens}"
    );

    let f_mynum = srv.get("/api/v1/agent/fact?q=mynumber+123456789012");
    assert_eq!(f_mynum.status, 422);

    // 5. Security & CDN Cache-Key Guards:
    //    - Reject CRLF/control characters in percent-encoded paths (zero Link header injection)
    //    - Verify Vary: Accept on negotiated HTML & JSON routes and canonical Vary: Accept-Encoding on robots/sitemap
    //    - Verify EVERY <loc> path in /sitemap.xml resolves to 200 OK (zero 404s!)
    assert_eq!(srv.get("/areas/%0D%0Aosaka-shi").status, 400);
    assert_eq!(
        srv.get("/packets/applying-for-daycare-hoikuen%0D%0AX-Evil:1").status,
        400
    );
    assert_eq!(
        guide_html_resp.header("vary"),
        Some("Accept, Accept-Language, Cookie, Accept-Encoding")
    );
    assert_eq!(
        robots.header("vary"),
        Some("Accept-Encoding")
    );
    assert_eq!(
        sitemap.header("vary"),
        Some("Accept-Encoding")
    );
    let f_osa_resp = srv.get("/api/v1/agent/fact?q=Osaka");
    assert_eq!(f_osa_resp.header("vary"), Some("Accept, Accept-Encoding"));

    let mut checked_locs = 0usize;
    for chunk in xml.split("<loc>").skip(1) {
        let loc = chunk.split("</loc>").next().unwrap_or("");
        let path_start = loc
            .find("://")
            .and_then(|i| loc[i + 3..].find('/').map(|j| i + 3 + j))
            .expect("valid sitemap URL");
        let path = &loc[path_start..];
        let r = srv.get(path);
        assert_eq!(
            r.status, 200,
            "Sitemap URL '{path}' returned HTTP {} instead of 200",
            r.status
        );
        checked_locs += 1;
    }
    assert!(
        checked_locs >= 140,
        "Expected >=140 live 200-OK URLs in /sitemap.xml, verified {checked_locs}"
    );
}

#[test]
fn zh_hans_full_content_renders_natively_across_guides_areas_packets_and_tools() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. Kansai guide & Kanto guide render native Simplified Chinese prose with zero English leaks
    for path in [
        "/guides/moving-living-kansai-osaka-kyoto-kobe?lang=zh-Hans",
        "/guides/building-a-house-exterior-gaiko-kanto?lang=zh-Hans",
    ] {
        let resp = srv.get(path);
        assert_ssr_hygiene(&resp, &defined, path);
        let html = resp.text();
        assert!(!html.contains("简体中文模式已开启"));
        assert!(!html.contains("Almost all major legal systems in Japan"));
        assert!(!html.contains("Custom home construction (chumon jutaku)"));
    }

    // 2. Kansai area hubs, compare, counter packets, and datasets render native Simplified Chinese
    for (path, forbidden_en) in [
        ("/areas/osaka-shi?lang=zh-Hans", "Kansai's economic hub"),
        ("/areas/kyoto-shi?lang=zh-Hans", "Japan's historic cultural capital"),
        ("/areas/kobe-shi?lang=zh-Hans", "An international port city"),
        (
            "/areas/compare?a=osaka-shi&b=kyoto-shi&c=kobe-shi&lang=zh-Hans",
            "Local Ward Office (not Main City Hall)",
        ),
        (
            "/packets/applying-for-daycare-hoikuen?lang=zh-Hans",
            "Completed Childcare Application",
        ),
        ("/calendar?lang=zh-Hans", "Furusato Nozei One-Stop"),
        ("/tools/mail-decoder?lang=zh-Hans", "Special Collection Resident Tax Notice"),
        ("/tools/medicine-checker?lang=zh-Hans", "Stimulants Control Act"),
        ("/tools/form-helper?lang=zh-Hans", "Moving-In Notification"),
    ] {
        let resp = srv.get(path);
        assert_ssr_hygiene(&resp, &defined, path);
        let html = resp.text();
        assert!(
            !html.contains(forbidden_en),
            "English phrase '{forbidden_en}' leaked on {path}"
        );
    }
}

#[test]
fn search_result_cards_and_city_pills_localize_in_zh_hans_and_ja() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. zh-Hans search for 在留カード with Kamakura city saved: zero English leaks in cards or city pill
    let zh_resp = http_request(
        &srv.base_url,
        "GET",
        "/?q=%E5%9C%A8%E7%95%99%E3%82%AB%E3%83%BC%E3%83%89",
        &[("Cookie", "jp_lang=zh-Hans; jp_city=kamakura-shi")],
        None,
    )
    .expect("zh-Hans search request");
    assert_ssr_hygiene(&zh_resp, &defined, "GET /?q=在留カード (zh-Hans)");
    let zh_html = zh_resp.text();
    assert!(
        zh_html.contains(r#"<span class="quick-prefs-city-label">镰仓市</span>"#),
        "Topbar city pill must use Simplified Chinese"
    );
    assert!(
        !zh_html.contains(r#"<span class="quick-prefs-city-label">Kamakura</span>"#),
        "English city name leaked in topbar pill"
    );
    assert!(zh_html.contains("日语单据解读"), "Mail decoder badge must be localized in zh-Hans");
    assert!(zh_html.contains("常用日语"), "Phrase badge must be localized in zh-Hans");
    for leaked in [
        "Immigration Residence Card Pickup Postcard",
        ">Mail decoder<",
        ">Phrase<",
        "Your visa renewal, status change",
        "Returning a Residence Card (within 14 days)",
        "My family member passed away",
        "I would like to apply for reissuance",
        "What families and executors must do immediately",
    ] {
        assert!(
            !zh_html.contains(leaked),
            "English text '{leaked}' leaked into zh-Hans search cards"
        );
    }

    // 2. Japanese search for 在留カード with Kamakura city saved: zero English leaks in cards
    let ja_resp = http_request(
        &srv.base_url,
        "GET",
        "/?q=%E5%9C%A8%E7%95%99%E3%82%AB%E3%83%BC%E3%83%89",
        &[("Cookie", "jp_lang=ja; jp_city=kamakura-shi")],
        None,
    )
    .expect("ja search request");
    assert_ssr_hygiene(&ja_resp, &defined, "GET /?q=在留カード (ja)");
    let ja_html = ja_resp.text();
    assert!(ja_html.contains(r#"<span class="quick-prefs-city-label">鎌倉市</span>"#));
    assert!(ja_html.contains("郵便・通知解読"));
    assert!(ja_html.contains("フレーズ"));
    for leaked in [
        "Immigration Residence Card Pickup Postcard",
        ">Mail decoder<",
        ">Phrase<",
        "Your visa renewal, status change",
        "What families and executors must do immediately",
    ] {
        assert!(
            !ja_html.contains(leaked),
            "English text '{leaked}' leaked into ja search cards"
        );
    }

    // 3. Tool quick-preset chips & checklist form labels localize cleanly in zh-Hans
    for (path, expected_zh, leaked_en) in [
        ("/tools/mail-decoder?lang=zh-Hans", "红黄催缴信封（督促状）", "Red / yellow notice"),
        ("/tools/take-home?lang=zh-Hans", "年薪 500 万日元・东京・上班族", "¥5M Tokyo employee"),
        ("/tools/movein-cost?lang=zh-Hans", "普通租赁 1LDK（月租 15 万）", "Standard 1LDK"),
        ("/tools/medicine-checker?lang=zh-Hans", "阿德拉 Adderall（严禁入境）", "Adderall (Banned)"),
        ("/tools/form-helper?lang=zh-Hans", "1989 年（改元年）", "1989 transition year"),
        ("/checklist?lang=zh-Hans", "刚搬到世田谷区", "Just moved to Setagaya"),
        ("/checklist?lang=zh-Hans", "请选择在留资格", "Select visa status"),
        (
            "/areas/compare?a=osaka-shi&b=kyoto-shi&lang=zh-Hans",
            "（劳资合计）",
            "10.13% total",
        ),
    ] {
        let resp = srv.get(path);
        assert_ssr_hygiene(&resp, &defined, path);
        let html = resp.text();
        assert!(
            html.contains(expected_zh),
            "Expected zh-Hans text '{expected_zh}' on {path}"
        );
        assert!(
            !html.contains(leaked_en),
            "English text '{leaked_en}' leaked on {path}"
        );
    }
}

#[test]
fn tier1_seo_assets_early_hints_and_speculation_rules_e2e() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. Public pages emit absolute canonical, self-matching hreflang, OG social card, favicons,
    //    render-blocking expect hint, Early Hints CSS Link preloads, and HTTP Speculation-Rules header
    let home = srv.get("/");
    assert_ssr_hygiene(&home, &defined, "GET / Tier 1");
    let home_html = home.text();
    assert!(home_html.contains(r##"<meta name="theme-color" content="#f7f4ed""##));
    assert!(home_html.contains(r#"<link rel="icon" type="image/svg+xml" href="/favicon.svg""#));
    assert!(home_html.contains(r#"<link rel="icon" href="/favicon.ico" sizes="any""#));
    assert!(home_html.contains(r#"<link rel="canonical" href="https://japanhandbook.jp/""#));
    assert!(home_html.contains(r#"<meta property="og:url" content="https://japanhandbook.jp/""#));
    assert!(home_html.contains(r#"<meta property="og:image" content="https://japanhandbook.jp/og-card.png""#));
    assert!(home_html.contains(r#"<meta property="og:image:width" content="1200""#));
    assert!(home_html.contains(r#"<meta property="og:image:height" content="630""#));
    assert!(home_html.contains(r#"<meta name="twitter:card" content="summary_large_image""#));
    assert!(home_html.contains(r#"<meta name="twitter:image" content="https://japanhandbook.jp/og-card.png""#));
    assert!(home_html.contains(r#"hreflang="x-default" href="https://japanhandbook.jp/""#));
    assert!(home_html.contains(r#"hreflang="en" href="https://japanhandbook.jp/""#));
    assert!(home_html.contains(r#"hreflang="ja" href="https://japanhandbook.jp/?lang=ja""#));
    assert!(home_html.contains(r#"hreflang="zh-Hans" href="https://japanhandbook.jp/?lang=zh-Hans""#));
    assert!(home_html.contains(r##"<link rel="expect" href="#main-content" blocking="render""##));
    assert!(!home_html.to_ascii_lowercase().contains("<script"));

    let home_link = home.header("link").unwrap_or("");
    assert!(home_link.contains("/tokens.css?v="), "missing tokens.css preload in Link: {home_link}");
    assert!(home_link.contains("/handbook.css?v="), "missing handbook.css preload in Link: {home_link}");
    assert!(home_link.contains("rel=preload; as=style"), "missing rel=preload in Link: {home_link}");
    assert!(home_link.contains(r#"rel="alternate"; type="text/markdown""#), "missing alt md in Link: {home_link}");
    assert_eq!(
        home.header("speculation-rules"),
        Some("\"/speculation-rules.json\"")
    );

    // Localized guide self-canonicalizes to its ?lang= URL matching hreflang
    let guide_ja = srv.get("/guides/moving-living-kansai-osaka-kyoto-kobe?lang=ja");
    assert_ssr_hygiene(&guide_ja, &defined, "GET guide ?lang=ja Tier 1");
    let gja = guide_ja.text();
    assert!(gja.contains(
        r#"<link rel="canonical" href="https://japanhandbook.jp/guides/moving-living-kansai-osaka-kyoto-kobe?lang=ja""#
    ));
    assert!(gja.contains(
        r#"<meta property="og:url" content="https://japanhandbook.jp/guides/moving-living-kansai-osaka-kyoto-kobe?lang=ja""#
    ));
    assert!(gja.contains(
        r#"hreflang="ja" href="https://japanhandbook.jp/guides/moving-living-kansai-osaka-kyoto-kobe?lang=ja""#
    ));

    // Private/noindex and 404 error pages omit canonical, hreflang, and og:url
    let login = srv.get("/login");
    assert_ssr_hygiene(&login, &defined, "GET /login Tier 1");
    let login_html = login.text();
    assert!(login_html.contains(r#"content="noindex, nofollow""#));
    assert!(!login_html.contains(r#"rel="canonical""#));
    assert!(!login_html.contains(r#"hreflang=""#));
    assert!(!login_html.contains(r#"property="og:url""#));
    assert!(login.header("link").unwrap_or("").contains("rel=preload; as=style"));

    // Trailing-slash and duplicate-slash paths normalize to canonical paths (preserving noindex on /login/)
    let login_slash = srv.get("/login/");
    assert_eq!(login_slash.status, 200);
    let login_slash_html = login_slash.text();
    assert!(login_slash_html.contains(r#"content="noindex, nofollow""#));
    assert!(!login_slash_html.contains(r#"rel="canonical""#));
    assert!(!login_slash_html.contains(r#"hreflang=""#));

    let guide_slash = srv.get("/guides/moving-living-kansai-osaka-kyoto-kobe/");
    assert_eq!(guide_slash.status, 200);
    assert!(guide_slash.text().contains(
        r#"<link rel="canonical" href="https://japanhandbook.jp/guides/moving-living-kansai-osaka-kyoto-kobe""#
    ));

    // HEAD preserves canonical request path so ETag and Content-Length match GET identically
    let guide_get = srv.get("/guides/moving-living-kansai-osaka-kyoto-kobe");
    let guide_head = http_request(
        &srv.base_url,
        "HEAD",
        "/guides/moving-living-kansai-osaka-kyoto-kobe",
        &[],
        None,
    )
    .expect("HEAD guide request");
    assert_eq!(guide_head.status, 200);
    assert!(guide_head.body.is_empty());
    assert_eq!(guide_head.header("etag"), guide_get.header("etag"));
    assert_eq!(
        guide_head.header("content-length"),
        guide_get.header("content-length")
    );

    let err_404 = srv.get_with_headers("/does-not-exist-tier1", &[("Accept", "text/html")]);
    assert_eq!(err_404.status, 404);
    let err_html = err_404.text();
    assert!(err_html.contains(r#"content="noindex, nofollow""#));
    assert!(!err_html.contains(r#"rel="canonical""#));
    assert!(!err_html.contains(r#"hreflang=""#));

    // 2. Static brand assets: /favicon.svg, /favicon.ico, /og-card.png (with ETag/304)
    let fav_svg = srv.get("/favicon.svg");
    assert_eq!(fav_svg.status, 200);
    assert_eq!(fav_svg.header("content-type"), Some("image/svg+xml"));
    assert!(fav_svg.header("cache-control").unwrap_or("").contains("max-age=86400"));
    assert!(fav_svg.header("content-security-policy").unwrap_or("").contains("sandbox"));
    assert!(fav_svg.text().contains("<svg"));
    let svg_etag = fav_svg.header("etag").expect("favicon.svg etag").to_string();
    let svg_304 = srv.get_with_headers("/favicon.svg", &[("If-None-Match", &svg_etag)]);
    assert_eq!(svg_304.status, 304);

    let fav_ico = srv.get("/favicon.ico");
    assert_eq!(fav_ico.status, 200);
    assert_eq!(fav_ico.header("content-type"), Some("image/x-icon"));
    assert!(fav_ico.body.len() > 22 && &fav_ico.body[..4] == b"\x00\x00\x01\x00");

    let og_png = srv.get("/og-card.png");
    assert_eq!(og_png.status, 200);
    assert_eq!(og_png.header("content-type"), Some("image/png"));
    assert!(og_png.body.len() > 1000 && &og_png.body[..8] == b"\x89PNG\r\n\x1a\n");

    // 3. HTTP-delivered Speculation Rules (zero <script> tags, safe stateful & bulk-file exclusions)
    let spec = srv.get("/speculation-rules.json");
    assert_eq!(spec.status, 200);
    assert_eq!(
        spec.header("content-type"),
        Some("application/speculationrules+json; charset=utf-8")
    );
    assert!(spec.header("cache-control").unwrap_or("").contains("max-age=3600"));
    let spec_json = spec.json().expect("valid speculation-rules json");
    let prefetch = spec_json["prefetch"].as_array().expect("prefetch rules array");
    assert_eq!(prefetch.len(), 1);
    assert_eq!(prefetch[0]["eagerness"], "moderate");
    let spec_text = spec.text();
    for excluded in [
        "/logout",
        "/login",
        "/register",
        "/set-lang",
        "/set-city",
        "/account",
        "/vault",
        "/contribute",
        "/review",
        "/requests",
        "/calendar.ics",
        "/calendar/event/*",
        "/llms.txt",
        "/llms-full.txt",
        "/openapi.json",
        "/sitemap.xml",
        "/robots.txt",
        "/*.md",
        "/*.ics",
        "/api/*",
        "[rel~=nofollow]",
    ] {
        assert!(
            spec_text.contains(excluded),
            "speculation-rules.json missing exclusion for {excluded}"
        );
    }
    let spec_etag = spec.header("etag").expect("speculation-rules etag").to_string();
    let spec_304 = srv.get_with_headers("/speculation-rules.json", &[("If-None-Match", &spec_etag)]);
    assert_eq!(spec_304.status, 304);
}

#[test]
fn seo_crawl_trap_guards_robots_headers_and_nofollow_links() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. /robots.txt explicitly blocks /set-city and /set-lang crawl traps
    let robots = srv.get("/robots.txt");
    assert_eq!(robots.status, 200);
    let rtxt = robots.text();
    assert!(rtxt.contains("Disallow: /set-city"), "robots.txt missing /set-city disallow");
    assert!(rtxt.contains("Disallow: /set-lang"), "robots.txt missing /set-lang disallow");

    // 2. /set-city and /set-lang 302 responses emit X-Robots-Tag: noindex, nofollow
    for path in ["/set-city?city=kamakura-shi&next=/", "/set-lang?lang=ja&next=/"] {
        let resp = srv.get(path);
        assert_eq!(resp.status, 302, "{path} should redirect 302");
        let xrobots = resp
            .header("x-robots-tag")
            .unwrap_or_else(|| panic!("{path} missing X-Robots-Tag header"));
        assert!(
            xrobots.eq_ignore_ascii_case("noindex, nofollow"),
            "{path} unexpected X-Robots-Tag: {xrobots}"
        );
    }

    // Helper: every <a ... href="/set-city..."> or <a ... href="/set-lang..."> tag carries rel="nofollow"
    let assert_all_switcher_links_nofollow = |html: &str, page: &str| {
        for needle in ["href=\"/set-city?", "href=\"/set-lang?"] {
            let mut offset = 0usize;
            let mut count = 0usize;
            while let Some(pos) = html[offset..].find(needle) {
                let abs = offset + pos;
                let tag_start = html[..abs].rfind('<').unwrap_or(abs);
                let tag_end = html[abs..].find('>').map(|e| abs + e).unwrap_or(html.len());
                let tag = &html[tag_start..=tag_end.min(html.len().saturating_sub(1))];
                assert!(
                    tag.contains(r#"rel="nofollow""#),
                    "Missing rel=\"nofollow\" on {needle} tag in {page}: {tag}"
                );
                count += 1;
                offset = abs + needle.len();
            }
            assert!(count > 0, "Expected at least one {needle} link on {page}");
        }
    };

    // 3. Rendered HTML on /, /areas, /areas/kamakura-shi, and /areas/compare marks all switcher links nofollow
    //    while preserving <link rel="alternate" hreflang="..."> in <head>
    let home = srv.get("/");
    assert_ssr_hygiene(&home, &defined, "GET / nofollow check");
    let home_html = home.text();
    assert!(home_html.contains(r#"rel="alternate" hreflang="ja""#));
    assert_all_switcher_links_nofollow(&home_html, "/");

    for page in ["/areas", "/areas/kamakura-shi", "/areas/compare?a=kamakura-shi&b=setagaya-ku"] {
        let resp = srv.get(page);
        assert_ssr_hygiene(&resp, &defined, page);
        assert_all_switcher_links_nofollow(&resp.text(), page);
    }

    // With an active jp_city cookie, clear links on /, /areas, and /areas/kamakura-shi also carry rel="nofollow"
    for page in ["/", "/areas", "/areas/kamakura-shi"] {
        let resp = srv.get_with_headers(page, &[("Cookie", "jp_city=kamakura-shi")]);
        assert_ssr_hygiene(&resp, &defined, page);
        let html = resp.text();
        assert!(html.contains("/set-city?city=clear"));
        assert_all_switcher_links_nofollow(&html, page);
    }

    // 4. Tool filter/card query permutations on /tools/medicine-checker and /tools/mail-decoder carry rel="nofollow"
    //    while preserving self-referencing <link rel="canonical">
    for (page, card_prefix, query_chip) in [
        (
            "/tools/medicine-checker",
            r#"href="/tools/medicine-checker?med="#,
            r#"href="/tools/medicine-checker?verdict="#,
        ),
        (
            "/tools/mail-decoder",
            r#"href="/tools/mail-decoder?doc="#,
            r#"href="/tools/mail-decoder?category="#,
        ),
    ] {
        let resp = srv.get(page);
        assert_ssr_hygiene(&resp, &defined, page);
        let html = resp.text();
        assert!(
            html.contains(&format!(r#"<link rel="canonical" href="https://japanhandbook.jp{page}""#)),
            "Missing canonical link on {page}"
        );
        for needle in [card_prefix, query_chip] {
            let pos = html
                .find(needle)
                .unwrap_or_else(|| panic!("Expected {needle} on {page}"));
            let tag_end = html[pos..].find('>').map(|e| pos + e).unwrap_or(html.len());
            let tag = &html[pos..=tag_end.min(html.len().saturating_sub(1))];
            assert!(
                tag.contains(r#"rel="nofollow""#),
                "Expected rel=\"nofollow\" on {needle} in {page}: {tag}"
            );
        }
        // Quick suggestion chips with ?q= or ?category= carry rel="nofollow"
        let chip_pos = html.find(r#"class="chip" href=""#).expect("suggestion chip");
        let chip_end = html[chip_pos..].find('>').map(|e| chip_pos + e).unwrap_or(html.len());
        let chip_tag = &html[chip_pos..=chip_end.min(html.len().saturating_sub(1))];
        assert!(
            chip_tag.contains(r#"rel="nofollow""#),
            "Expected rel=\"nofollow\" on query suggestion chip in {page}: {chip_tag}"
        );
    }

    // 5. Filtered query+filter reset links (`clear_q_link`) and instant-answer `/set-city` + tool CTAs carry rel="nofollow"
    for filtered_page in [
        "/tools/medicine-checker?q=Concerta&verdict=conditional_permit",
        "/tools/mail-decoder?q=envelope&category=tax-city-hall",
    ] {
        let resp = srv.get(filtered_page);
        assert_ssr_hygiene(&resp, &defined, filtered_page);
        let html = resp.text();
        let mut checked = 0usize;
        for marker in [r#"class="filter-chip"#, r#"class="filter-reset-link""#] {
            let mut offset = 0usize;
            while let Some(pos) = html[offset..].find(marker) {
                let abs = offset + pos;
                let end = html[abs..].find('>').map(|e| abs + e).unwrap_or(html.len());
                let tag = &html[abs..=end.min(html.len().saturating_sub(1))];
                if tag.contains('?') {
                    assert!(
                        tag.contains(r#"rel="nofollow""#),
                        "Missing rel=\"nofollow\" on query link in {filtered_page}: {tag}"
                    );
                    checked += 1;
                }
                offset = end + 1;
            }
        }
        assert!(checked >= 3, "Expected >=3 query filter/reset links on {filtered_page}");
    }

    let kamakura_q = srv.get("/?q=Kamakura");
    assert_ssr_hygiene(&kamakura_q, &defined, "GET /?q=Kamakura nofollow check");
    assert_all_switcher_links_nofollow(&kamakura_q.text(), "/?q=Kamakura");
    let concerta_q = srv.get("/?q=Concerta");
    assert_ssr_hygiene(&concerta_q, &defined, "GET /?q=Concerta nofollow check");
    assert!(concerta_q.text().contains(r#"href="/tools/medicine-checker?med="#));
    let med_cta_pos = concerta_q.text().find(r#"href="/tools/medicine-checker?med="#).unwrap();
    let concerta_html = concerta_q.text();
    let med_cta_end = concerta_html[med_cta_pos..].find('>').unwrap() + med_cta_pos;
    assert!(concerta_html[med_cta_pos..=med_cta_end].contains(r#"rel="nofollow""#));
}

