mod common;

use common::TestServer;
use japanhandbook::http_client::{http_request, ClientResponse};
use regex::Regex;
use serde_json::json;
use std::collections::HashSet;
use std::process::Command;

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

fn post_json(srv: &TestServer, path: &str, payload: &serde_json::Value) -> ClientResponse {
    http_request(
        &srv.base_url,
        "POST",
        path,
        &[("Content-Type", "application/json")],
        Some(payload.to_string().as_bytes()),
    )
    .expect("POST json request")
}

#[test]
fn furusato_calculator_ssr_initial_gensen_and_drawer_hygiene() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // /tools index lists dedicated Furusato calculator
    let tools_page = srv.get("/tools");
    assert_ssr_hygiene(&tools_page, &defined, "GET /tools");
    assert!(
        tools_page.text().contains(r#"href="/tools/furusato""#),
        "/tools page must link to /tools/furusato"
    );

    // Initial GET /tools/furusato renders clean single-column form (no split workspace, no error)
    let init = srv.get("/tools/furusato");
    assert_ssr_hygiene(&init, &defined, "GET /tools/furusato");
    let init_html = init.text();
    assert!(!init_html.contains("calc-workspace-split"));
    assert!(!init_html.contains("error-summary"));
    assert!(init_html.contains(r#"action="/tools/furusato#result""#));
    assert!(
        init_html.contains(r#"id="fn-ideco" name="ideco_monthly_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="0""#),
        "iDeCo monthly input must default to 0"
    );

    // Drawer summary has explicit Show/Hide toggle and NO stray iDeCo/Optional badge on RHS
    let toggle_start = init_html
        .find(r#"class="fn-drawer-toggle""#)
        .expect("drawer toggle present");
    let toggle_end = init_html[toggle_start..]
        .find("</summary>")
        .expect("closing summary");
    let rhs_slice = &init_html[toggle_start..toggle_start + toggle_end];
    assert!(rhs_slice.contains("Show"));
    assert!(rhs_slice.contains("Hide"));
    assert!(
        !rhs_slice.to_lowercase().contains("ideco") && !rhs_slice.contains("Optional"),
        "Drawer RHS toggle must not display iDeCo or Optional badge: {rhs_slice}"
    );

    // GET /tools/furusato?mode=gensen switches cleanly without validation errors and renders Box-Finder
    let gensen_init = srv.get("/tools/furusato?mode=gensen");
    assert_ssr_hygiene(&gensen_init, &defined, "GET /tools/furusato?mode=gensen");
    let g_html = gensen_init.text();
    assert!(
        !g_html.contains("error-summary"),
        "Mode tab switch to ?mode=gensen must not trigger missing-input error banner"
    );
    assert!(!g_html.contains("calc-workspace-split"));
    assert!(g_html.contains("fn-slip-map"));
    assert!(g_html.contains("支払金額"));
    assert!(g_html.contains("給与所得控除後の金額"));
    assert!(g_html.contains("所得控除の額の合計額"));
    assert!(g_html.contains("住宅借入金等特別控除の額"));
    assert!(g_html.contains(r#"<input type="hidden" name="mode" value="gensen""#));
    assert!(g_html.contains(r#"id="fn-year""#));

    // Zero double-escaped query parameters (&amp;amp;) in chips, mode tabs, or reset links across langs
    for url in [
        "/tools/furusato",
        "/tools/furusato?mode=gensen&lang=ja",
        "/tools/furusato?mode=gensen&lang=zh-Hans",
        "/tools/furusato?mode=gensen&city=setagaya-ku",
    ] {
        let resp = srv.get(url);
        assert_ssr_hygiene(&resp, &defined, url);
        let html = resp.text();
        assert!(
            !html.contains("&amp;amp;"),
            "Must never emit double-escaped &amp;amp; in {url}"
        );
        assert!(
            !html.contains("error-summary"),
            "Expected clean page with no error banner for {url}"
        );
    }

    // Follow an extracted quick-pick chip URL directly to verify multi-param query string works
    let chip_re = Regex::new(r#"href="(/tools/furusato\?mode=gensen&amp;slip_gross_yen=[^"]+)""#).unwrap();
    let chip_href = chip_re
        .captures(&init_html)
        .expect("Gensen chip link present")[1]
        .replace("&amp;", "&");
    let chip_resp = srv.get(&chip_href);
    assert_ssr_hygiene(&chip_resp, &defined, "followed Gensen quick chip");
    assert!(chip_resp.text().contains("calc-workspace-split"));
    assert!(!chip_resp.text().contains("error-summary"));
}

#[test]
fn furusato_calculator_quick_gensen_over_20m_and_modifiers() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. POST Quick Estimate with comma-formatted yen and remaining room tracking
    let quick_post = post_form(
        &srv,
        "/tools/furusato",
        "mode=quick&annual_salary_yen=7%2C500%2C000&bonus_annual_yen=2%2C000%2C000&already_donated_yen=50%2C000&municipalities_count=3",
    );
    assert_ssr_hygiene(&quick_post, &defined, "POST /tools/furusato quick");
    let q_html = quick_post.text();
    assert!(q_html.contains("calc-workspace-split"));
    assert!(q_html.contains(r#"class="fn-meter-progress""#));
    assert!(q_html.contains("fn-verdict-sage"));
    assert!(q_html.contains("One-Stop Exception OK"));
    assert!(q_html.contains("2 of 5 towns left"));
    assert!(q_html.contains(r#"value="7,500,000""#));
    assert!(q_html.contains(r#"value="2,000,000""#));
    assert!(q_html.contains(r#"value="50,000""#));

    // 2. High salary > ¥20,000,000 disqualifies One-Stop in BOTH Quick and Gensen modes
    let over20_ssr = post_form(
        &srv,
        "/tools/furusato",
        "mode=quick&annual_salary_yen=18%2C000%2C000&bonus_annual_yen=6%2C000%2C000&municipalities_count=2",
    );
    assert_ssr_hygiene(&over20_ssr, &defined, "POST /tools/furusato >20M quick");
    let o20_html = over20_ssr.text();
    assert!(o20_html.contains("fn-verdict-amber"));
    assert!(o20_html.contains("Kakutei Shinkoku required"));
    assert!(o20_html.contains("20,000,000"));

    let over20_quick_api = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &json!({
            "mode": "quick",
            "annual_salary_yen": "18,000,000",
            "bonus_annual_yen": "6,000,000",
            "municipalities_count": 2
        }),
    );
    assert_eq!(over20_quick_api.status, 200);
    let q_json = over20_quick_api.json().unwrap();
    assert_eq!(q_json["filing"]["one_stop_eligible"], false);
    assert_eq!(q_json["filing"]["path"], "kakutei_required");
    assert_eq!(q_json["filing"]["salary_over_20m"], true);
    assert!(q_json["filing"]["reason_codes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "salary_over_20m"));

    let over20_gensen_api = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &json!({
            "mode": "gensen",
            "slip_gross_yen": "24,000,000",
            "slip_after_earned_yen": "22,050,000",
            "slip_total_deductions_yen": "2,100,000",
            "municipalities_count": 1
        }),
    );
    assert_eq!(over20_gensen_api.status, 200);
    let g_json = over20_gensen_api.json().unwrap();
    assert_eq!(g_json["filing"]["one_stop_eligible"], false);
    assert_eq!(g_json["filing"]["salary_over_20m"], true);

    // 3. Gensen + mortgage spillover reduces cap and year-1 mortgage triggers Kakutei
    let gensen_base = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &json!({
            "mode": "gensen",
            "slip_gross_yen": 5_500_000,
            "slip_after_earned_yen": 3_960_000,
            "slip_total_deductions_yen": 1_400_000
        }),
    )
    .json()
    .unwrap();
    let gensen_mort = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &json!({
            "mode": "gensen",
            "slip_gross_yen": 5_500_000,
            "slip_after_earned_yen": 3_960_000,
            "slip_total_deductions_yen": 1_400_000,
            "slip_mortgage_credit_yen": 300_000,
            "mortgage_year_1": true
        }),
    )
    .json()
    .unwrap();
    assert!(
        gensen_mort["summary"]["rt_mortgage_reduction_yen"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(
        gensen_mort["summary"]["safe_cap_yen"].as_u64().unwrap()
            < gensen_base["summary"]["safe_cap_yen"].as_u64().unwrap()
    );
    assert_eq!(gensen_mort["filing"]["one_stop_eligible"], false);
    assert!(gensen_mort["filing"]["reason_codes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "mortgage_year_1"));

    // 3b. Gensen reconciliation: Box 3 basic deduction tier cliff on large other_income_yen & Box 3 > Box 2 signed math
    let gensen_cliff = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &json!({
            "mode": "gensen",
            "slip_gross_yen": 6_000_000,
            "slip_after_earned_yen": 4_360_000,
            "slip_total_deductions_yen": 1_900_000,
            "other_income_yen": 3_500_000
        }),
    )
    .json()
    .unwrap();
    // total_inc = 7.86M (FY2026 basic ded 620k vs Box 3 1.04M => +420k cliff add back)
    // it_net = 4_360_000 - 1_900_000 + 3_500_000 + 420_000 = 6_380_000
    assert_eq!(gensen_cliff["summary"]["taxable_income_it_yen"], 6_380_000);

    let gensen_neg = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &json!({
            "mode": "gensen",
            "slip_after_earned_yen": 1_500_000,
            "slip_total_deductions_yen": 1_700_000
        }),
    )
    .json()
    .unwrap();
    assert_eq!(gensen_neg["inputs"]["slip_gross_yen"], serde_json::Value::Null);
    // -200k + (1_040_000 - 430_000) = 410_000 raw RT taxable -> levy 41_000 (not 61_000!)
    assert_eq!(gensen_neg["summary"]["raw_resident_income_levy_yen"], 41_000);

    let omitted_box1_ssr = post_form(
        &srv,
        "/tools/furusato",
        "mode=gensen&slip_after_earned_yen=4%2C500%2C000&slip_total_deductions_yen=1%2C600%2C000",
    );
    assert_ssr_hygiene(&omitted_box1_ssr, &defined, "POST omitted Box 1");
    assert!(
        omitted_box1_ssr
            .text()
            .contains(r#"id="fn-box1" name="slip_gross_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="""#),
        "Omitted Box 1 must stay blank on SSR sticky re-render"
    );

    // 4. Medical expenses, RSUs, 6+ towns, and over-ceiling donations
    let med_rsu = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &json!({
            "mode": "quick",
            "annual_salary_yen": 9_000_000,
            "medical_expenses_yen": 280_000,
            "other_income_yen": 3_500_000,
            "municipalities_count": "6+"
        }),
    )
    .json()
    .unwrap();
    let codes: Vec<&str> = med_rsu["filing"]["reason_codes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(codes.contains(&"medical_deduction"));
    assert!(codes.contains(&"other_income_over_200k"));
    assert!(codes.contains(&"over_5_towns"));

    let over_cap_ssr = post_form(
        &srv,
        "/tools/furusato",
        "mode=quick&annual_salary_yen=5%2C000%2C000&already_donated_yen=5%2C000%2C000&municipalities_count=2",
    );
    assert_ssr_hygiene(&over_cap_ssr, &defined, "POST /tools/furusato over cap");
    let over_html = over_cap_ssr.text();
    assert!(over_html.contains("fn-verdict-vermilion"));
    assert!(over_html.contains("Over statutory ceiling by"));
}

#[test]
fn furusato_calculator_validation_my_number_and_localization() {
    let srv = TestServer::start();
    let defined = defined_css_classes();

    // 1. Negative, underscore, and invalid mode inputs render inline error banner cleanly
    let neg = srv.get("/tools/furusato?annual_salary_yen=-500");
    assert_ssr_hygiene(&neg, &defined, "GET /tools/furusato negative");
    let neg_html = neg.text();
    assert!(neg_html.contains("error-summary"));
    assert!(neg_html.contains(r#"value="-500""#));

    let bad_mode = srv.get("/tools/furusato?mode=bogus");
    assert_ssr_hygiene(&bad_mode, &defined, "GET /tools/furusato?mode=bogus");
    assert!(bad_mode.text().contains("error-summary"));

    let under = post_form(&srv, "/tools/furusato", "annual_salary_yen=5_000_000");
    assert_ssr_hygiene(&under, &defined, "POST /tools/furusato underscore");
    let under_html = under.text();
    assert!(under_html.contains("error-summary"));
    assert!(under_html.contains(r#"value="5_000_000""#));

    // 2. Strict My Number 422 guard across GET SSR, POST SSR, and POST JSON API
    let get_mn = srv.get("/tools/furusato?annual_salary_yen=5000000&my_number=123456789012");
    assert_eq!(get_mn.status, 422);
    let post_mn = post_form(
        &srv,
        "/tools/furusato",
        "annual_salary_yen=5000000&my_number=123456789012",
    );
    assert_eq!(post_mn.status, 422);
    let api_mn = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &json!({
            "annual_salary_yen": 5_000_000,
            "my_number": "123456789012"
        }),
    );
    assert_eq!(api_mn.status, 422);
    assert_eq!(api_mn.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");

    // 3. EN / JA / zh-Hans localization & >¥20M Kakutei verdict without English leaks
    let ja_calc = srv.get("/tools/furusato?annual_salary_yen=18000000&bonus_annual_yen=6000000&lang=ja");
    assert_ssr_hygiene(&ja_calc, &defined, "GET /tools/furusato?lang=ja");
    let ja_html = ja_calc.text();
    assert!(ja_html.contains("確定申告が必要"));
    assert!(ja_html.contains("年収が2,000万円を超えているため"));
    assert!(ja_html.contains("給与・世帯の基本上限"));
    assert!(ja_html.contains("所得税率"));
    assert!(ja_html.contains("東京都 (4.925%)"));
    assert!(ja_html.contains("入力を修正"));
    assert!(ja_html.contains("/tools/form-helper?form=furusato-one-stop&amp;lang=ja"));
    assert!(ja_html.contains("/tools/take-home?lang=ja"));
    assert!(!ja_html.contains("&amp;amp;"));
    assert!(!ja_html.contains("Annual salary exceeds"));
    assert!(!ja_html.contains("Kakutei Shinkoku required"));
    assert!(!ja_html.contains("Triggered by:"));
    assert!(!ja_html.contains("Base salary &amp; household"));
    assert!(!ja_html.contains("Edit inputs"));

    let zh_calc = srv.get(
        "/tools/furusato?annual_salary_yen=18000000&bonus_annual_yen=6000000&lang=zh-Hans",
    );
    assert_ssr_hygiene(&zh_calc, &defined, "GET /tools/furusato?lang=zh-Hans");
    let zh_html = zh_calc.text();
    assert!(zh_html.contains("必须办理确定申告"));
    assert!(zh_html.contains("年薪超过 2,000 万日元"));
    assert!(zh_html.contains("薪资与家庭基础上限"));
    assert!(zh_html.contains("所得税率"));
    assert!(zh_html.contains("东京都 (4.925%)"));
    assert!(zh_html.contains("修改输入"));
    assert!(zh_html.contains("/tools/form-helper?form=furusato-one-stop&amp;lang=zh-Hans"));
    assert!(zh_html.contains("/tools/take-home?lang=zh-Hans"));
    assert!(!zh_html.contains("&amp;amp;"));
    assert!(!zh_html.contains("Annual salary exceeds"));
    assert!(!zh_html.contains("Kakutei Shinkoku required"));
    assert!(!zh_html.contains("Triggered by:"));
    assert!(!zh_html.contains("Base salary &amp; household"));
    assert!(!zh_html.contains("Edit inputs"));
}

#[test]
fn furusato_calculator_discovery_search_and_cli_parity() {
    let srv = TestServer::start();

    let tools_json = srv.get("/api/v1/tools").json().unwrap();
    assert!(tools_json["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["slug"] == "furusato" && t["api_path"] == "/api/v1/tools/furusato"));

    let openapi = srv.get("/openapi.json").json().unwrap();
    assert!(openapi["paths"]["/api/v1/tools/furusato"]["post"].is_object());

    let sitemap = srv.get("/sitemap.xml").text();
    assert!(sitemap.contains("/tools/furusato</loc>"));

    let llms = srv.get("/llms.txt").text();
    assert!(llms.contains("/api/v1/tools/furusato"));
    assert!(llms.contains("japanhandbook tools furusato"));

    for q in [
        "furusato+nozei",
        "%E6%BA%90%E6%B3%89%E5%BE%B4%E5%8F%8E%E7%A5%A8",
        "%E6%95%85%E4%B9%A1%E7%BA%B3%E7%A8%8E",
    ] {
        let sr = srv.get(&format!("/api/v1/search?q={q}")).json().unwrap();
        assert!(
            sr["related_entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "tool" && e["slug"] == "furusato"),
            "Expected furusato tool in search results for {q}: {:?}",
            sr["related_entities"]
        );
    }

    // Existing cross-entity expectation: take home pay furusato still surfaces take-home tool
    let th_sr = srv
        .get("/api/v1/search?q=take+home+pay+furusato")
        .json()
        .unwrap();
    assert!(
        th_sr["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "tool" && e["slug"] == "take-home"),
        "Existing take-home tool expectation must remain intact: {:?}",
        th_sr["related_entities"]
    );

    // CLI parity against /api/v1/tools/furusato
    let payload = r#"{"mode":"quick","annual_salary_yen":7500000,"bonus_annual_yen":2000000,"already_donated_yen":50000,"municipalities_count":3}"#;
    let api_val = post_json(
        &srv,
        "/api/v1/tools/furusato",
        &serde_json::from_str(payload).unwrap(),
    )
    .json()
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_japanhandbook"))
        .args(["--url", &srv.base_url, "tools", "furusato", "--payload-json", payload])
        .output()
        .expect("run japanhandbook CLI");
    assert!(
        out.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cli_val: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(cli_val, api_val);
}
