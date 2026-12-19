mod common;

use common::TestServer;
use japanhandbook::http_client::http_request;
use serde_json::json;

#[test]
fn smart_search_typo_correction_intent_expansion_and_suggestions() {
    let srv = TestServer::start();

    // 1. Typo correction for Japanese romaji + neighborhood
    let r1 = srv.get("/api/v1/search?q=hoiken+sangenjaya").json().unwrap();
    assert_eq!(r1["typo_corrected"], true);
    assert!(r1["corrected_query"].as_str().unwrap().contains("hoikuen"));
    assert_eq!(r1["results"][0]["slug"], "daycare-hoikuen-kanto");

    // 2. Typo correction for mortgage
    let r2 = srv.get("/api/v1/search?q=morgage+flat35").json().unwrap();
    assert_eq!(r2["typo_corrected"], true);
    assert_eq!(
        r2["results"][0]["slug"],
        "mortgages-home-loans-buying-property-kanto"
    );

    // 3. Plain-English intent without knowing Japanese statutory words ("having a baby")
    let r3 = srv.get("/api/v1/search?q=having+a+baby").json().unwrap();
    assert_eq!(
        r3["results"][0]["slug"],
        "pregnancy-childbirth-allowances-kanto"
    );

    // 4. Plain-English scam / honeypot intent
    let r4 = srv.get("/api/v1/search?q=am+i+being+scammed+honeypot").json().unwrap();
    let slugs: Vec<&str> = r4["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["slug"].as_str())
        .collect();
    assert!(slugs.contains(&"scam-detection-contractor-contract-traps-kanto"));

    // 5. Typeahead bilingual suggestions endpoint
    let sug = srv.get("/api/v1/search/suggest?q=soler").json().unwrap();
    assert!(!sug["suggestions"].as_array().unwrap().is_empty());
    assert!(sug["did_you_mean"].as_array().unwrap().iter().any(|v| v == "solar"));
}

#[test]
fn scam_check_cooling_off_rental_moveout_and_my_number_rejection() {
    let srv = TestServer::start();

    // 1. Categories endpoint
    let cats = srv.get("/api/v1/scam-check/categories");
    assert_eq!(cats.status, 200);
    let cj = cats.json().unwrap();
    assert!(cj["categories"].as_array().unwrap().len() >= 7);
    assert!(cj["sales_channels"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["id"] == "referral_portal"));

    // 2. Door-to-door free roof inspection scam triggers 8-day Cooling-Off
    let d2d = srv
        .json(
            "POST",
            "/api/v1/scam-check/analyze",
            &[],
            Some(&json!({
                "category": "door_to_door_inspection",
                "sales_channel": "door_to_door",
                "signals": ["unsolicited_free_inspection", "same_day_sign_pressure"],
                "notes": "Knocked on door offering free roof inspection and pushed today-only contract."
            })),
        )
        .json()
        .unwrap();
    assert_eq!(d2d["cooling_off"]["eligible"], true);
    assert_eq!(d2d["cooling_off"]["window_days"], 8);
    assert_eq!(d2d["risk_level"], "critical");

    // 3. Rental move-out wallpaper overcharge triggers MLIT Genjo Kaifuku flag
    let rent = srv
        .json(
            "POST",
            "/api/v1/scam-check/analyze",
            &[],
            Some(&json!({
                "category": "rental_moveout",
                "sales_channel": "direct",
                "signals": ["full_wallpaper_charge_normal_wear"],
                "notes": "Landlord keeping full deposit for sun-faded wallpaper after 5 years."
            })),
        )
        .json()
        .unwrap();
    assert!(rent["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["code"] == "MLIT_GENJO_KAIFUKU_VIOLATION"));

    // 4. My Number guard must block 12-digit My Number on both JSON API and HTML SSR form
    let bad_json = srv.json(
        "POST",
        "/api/v1/scam-check/analyze",
        &[],
        Some(&json!({
            "category": "tax_payment_phishing",
            "notes": "my_number 1234-5678-9012"
        })),
    );
    assert_eq!(bad_json.status, 422);
    assert_eq!(bad_json.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");

    let bad_form = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"category=tax_payment_phishing&notes=%E3%83%9E%E3%82%A4%E3%83%8A%E3%83%B3%E3%83%90%E3%83%BC+123456789012"),
    )
    .unwrap();
    assert_eq!(bad_form.status, 422);
    assert_eq!(bad_form.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");
}

#[test]
fn progressive_scam_flow_anonymous_requests_head_and_zero_indoor_baseball() {
    let srv = TestServer::start();

    // 1. Step 1: GET /scam-check shows 7 situation cards + free-text box, no solar kW dump
    let step1 = srv.get("/scam-check");
    assert_eq!(step1.status, 200);
    assert!(step1.header("content-security-policy").unwrap().contains("script-src 'none'"));
    let s1_html = step1.text();
    assert!(s1_html.contains("What&rsquo;s happening?"));
    assert!(s1_html.contains("situation=door-knock"));
    assert!(s1_html.contains("situation=deposit"));
    assert!(s1_html.contains("Other situation: describe what happened"));
    assert!(!s1_html.contains("solar_kw"));

    // 2. Step 2: scenario-specific form only (rental deposit has zero solar/battery fields)
    let step2_dep = srv.get("/scam-check?situation=deposit");
    assert_eq!(step2_dep.status, 200);
    let s2_html = step2_dep.text();
    assert!(s2_html.contains("My landlord is keeping my deposit"));
    assert!(s2_html.contains("Replacing all wallpaper or flooring"));
    assert!(!s2_html.contains("solar_kw"));
    assert!(!s2_html.contains("loan_apr_pct"));

    // 3. Step 2 POST with signal_* radios (solar clawback check)
    let solar_post = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"situation=solar&category=solar_battery&sales_channel=door_to_door&quoted_total_jpy=3200000&solar_kw=6.5&signal_subsidy=using_subsidy&signal_move=moving_or_selling_soon"),
    )
    .unwrap();
    assert_eq!(solar_post.status, 200);
    let sol_html = solar_post.text();
    assert!(sol_html.contains("verdict-critical"));
    assert!(sol_html.contains("Send this in Japanese"));
    assert!(sol_html.contains("財産処分承認申請"));
    assert!(!sol_html.contains("/100"));

    // 4. Free-text situation=describe routes roof knock to door-knock and offers sharper check link
    let desc_post = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"situation=describe&notes=Someone+knocked+on+my+door+offering+a+free+roof+inspection+today+only"),
    )
    .unwrap();
    assert_eq!(desc_post.status, 200);
    let desc_html = desc_post.text();
    assert!(desc_html.contains("verdict-critical"));
    assert!(desc_html.contains("/scam-check?situation=door-knock"));
    assert!(desc_html.contains("クーリング・オフ"));

    // 5. Anonymous POST /requests works and My Number guard still blocks with 422
    let req_post = http_request(
        &srv.base_url,
        "POST",
        "/requests",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"title=Kamakura+solar+rules&question=How+do+local+subsidies+work+for+moving?&city=Kamakura-shi"),
    )
    .unwrap();
    assert_eq!(req_post.status, 200);
    let req_html = req_post.text();
    assert!(req_html.contains("Kamakura solar rules"));
    assert!(req_html.contains("added your question"));

    let req_bad_mn = http_request(
        &srv.base_url,
        "POST",
        "/requests",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"title=Tax+help&question=My+number+is+1234-5678-9012"),
    )
    .unwrap();
    assert_eq!(req_bad_mn.status, 422);
    assert_eq!(req_bad_mn.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");

    // 6. HEAD requests work properly on public GET routes with empty body and Content-Length
    for path in [
        "/",
        "/scam-check",
        "/guides/building-a-house-exterior-gaiko-kanto",
        "/requests",
        "/vault",
        "/tokens.css",
        "/health",
    ] {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        let host_port = srv.base_url.trim_start_matches("http://");
        let mut stream = TcpStream::connect(host_port).unwrap();
        let req = format!("HEAD {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8_lossy(&raw);
        let (head, body) = text.split_once("\r\n\r\n").expect("valid HTTP response");
        assert!(head.starts_with("HTTP/1.1 200 OK"), "HEAD {path} got: {head}");
        assert!(head.to_lowercase().contains("content-length:"), "HEAD {path} missing Content-Length");
        assert!(body.is_empty(), "HEAD {path} must have empty body");
    }

    // 7. Keep technical jargon off user-facing pages
    for path in [
        "/",
        "/guides/building-a-house-exterior-gaiko-kanto",
        "/scam-check",
        "/requests",
        "/vault",
    ] {
        let page = srv.get(path);
        assert_eq!(page.status, 200);
        let html = page.text();
        assert!(!html.contains("Pure Rust"), "{path} leaked 'Pure Rust'");
        assert!(!html.contains("Zero Browser JS"), "{path} leaked 'Zero Browser JS'");
        assert!(!html.contains("script-src"), "{path} leaked 'script-src'");
        assert!(!html.contains("Non-wiki"), "{path} leaked 'Non-wiki'");
        assert!(!html.contains("Rev 1"), "{path} leaked 'Rev 1'");
        assert!(!html.contains("Open JSON"), "{path} leaked 'Open JSON'");
        assert!(!html.contains("typo test"), "{path} leaked 'typo test'");
        assert!(!html.contains("style=\""), "{path} had inline style attribute");
        assert!(!html.to_lowercase().contains("<script"), "{path} had <script tag");
    }
}

#[test]
fn phase2_48_guides_browse_topics_journeys_consumability_and_answer_first_search() {
    let srv = TestServer::start();

    // 1. Home page shows Life-Situation Journeys and links topics to /topics/:cat and /guides
    let home = srv.get("/");
    assert_eq!(home.status, 200);
    let home_html = home.text();
    assert!(home_html.contains("Start with your situation"));
    assert!(home_html.contains("/journeys/just-moved"));
    assert!(home_html.contains("/journeys/having-a-baby"));
    assert!(home_html.contains("/topics/housing"));
    assert!(home_html.contains("href=\"/guides\""));

    // 2. All Guides index (/guides) renders all seeded guides with topic filter bar
    let expected_total = japanhandbook::seeds::all_kanto_guides().len();
    let guides_idx = srv.get("/guides");
    assert_eq!(guides_idx.status, 200);
    let idx_html = guides_idx.text();
    assert!(idx_html.contains(&format!("All ({expected_total})")));
    assert!(idx_html.contains("filter-bar"));
    assert!(idx_html.contains("topic-band"));
    assert!(idx_html.contains("bicycles-registration-insurance-traffic-fines-kanto"));
    assert!(idx_html.contains("maina-card-mynaportal-health-insurance-kanto"));
    assert!(!idx_html.contains("style=\""));

    // 3. Topic Hub (/topics/:category) + 404 on unknown category
    let housing_hub = srv.get("/topics/housing");
    assert_eq!(housing_hub.status, 200);
    let hub_html = housing_hub.text();
    assert!(hub_html.contains("Home, renting &amp; building"));
    assert!(hub_html.contains("20 guides"));
    assert!(hub_html.contains("filter-chip active"));
    assert!(hub_html.contains("pets-dogs-registration-rabies-quarantine-kanto"));
    assert_eq!(srv.get("/topics/nonexistent-topic").status, 404);

    // 4. All 5 Life-Situation Journeys (/journeys/:slug) + 404 on unknown slug
    for jslug in [
        "just-moved",
        "having-a-baby",
        "buying-or-building",
        "tax-and-money",
        "changing-jobs-or-leaving",
    ] {
        let jresp = srv.get(&format!("/journeys/{jslug}"));
        assert_eq!(jresp.status, 200, "Journey {jslug} should return 200");
        let jhtml = jresp.text();
        assert!(jhtml.contains("journey-steps"));
        assert!(jhtml.contains("journey-step-card"));
        assert!(!jhtml.contains("style=\""));
    }
    assert_eq!(srv.get("/journeys/nonexistent").status, 404);

    // 5. Guide reader consumability: breadcrumb, scalable sidebar, At-a-Glance, Related guides
    let gpage = srv.get("/guides/maina-card-mynaportal-health-insurance-kanto");
    assert_eq!(gpage.status, 200);
    let ghtml = gpage.text();
    assert!(ghtml.contains("breadcrumb"));
    assert!(ghtml.contains("at-a-glance"));
    assert!(ghtml.contains("sidebar-topics"));
    assert!(ghtml.contains("What to read next"));
    assert!(ghtml.contains("related-card"));
    assert!(!ghtml.contains("style=\""));

    // 6. Answer-first search snippets & new 24-guide discoverability
    for (query, expected_slug) in [
        ("newborn 30 day visa", "registering-newborn-baby-30-day-visa-kanto"),
        ("bicycle fines insurance", "bicycles-registration-insurance-traffic-fines-kanto"),
        ("opening a bank account", "opening-bank-account-credit-cards-cashless-kanto"),
        ("importing medicine prescription", "dentists-prescriptions-checkups-importing-medicine-kanto"),
        ("naturalization kika citizenship", "naturalization-kika-vs-permanent-residency-kanto"),
    ] {
        let api_res = srv.get(&format!("/api/v1/search?q={}", query.replace(' ', "+"))).json().unwrap();
        let top_slugs: Vec<&str> = api_res["results"]
            .as_array()
            .unwrap()
            .iter()
            .take(3)
            .filter_map(|r| r["slug"].as_str())
            .collect();
        assert!(
            top_slugs.contains(&expected_slug),
            "Query '{query}' expected '{expected_slug}' in top 3, got {top_slugs:?}"
        );
        assert!(api_res["results"][0]["snippet"].is_string());
    }

    // Search UI highlights hits with <mark class="search-hit"> and hides journeys while results show
    let search_ui = srv.get("/?q=bicycle+fines");
    assert_eq!(search_ui.status, 200);
    let sui_html = search_ui.text();
    assert!(sui_html.contains("search-hit"));
    assert!(!sui_html.contains("Start with your situation"));

    // 7. HEAD support on new Phase 2 routes
    for path in ["/guides", "/topics/housing", "/journeys/just-moved"] {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        let host_port = srv.base_url.trim_start_matches("http://");
        let mut stream = TcpStream::connect(host_port).unwrap();
        let req = format!("HEAD {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8_lossy(&raw);
        let (head, body) = text.split_once("\r\n\r\n").expect("valid HTTP response");
        assert!(head.starts_with("HTTP/1.1 200 OK"), "HEAD {path} got: {head}");
        assert!(body.is_empty(), "HEAD {path} must have empty body");
    }
}

fn extract_cookie_pair(set_cookie: &str) -> String {
    set_cookie
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn extract_csrf_from_html(html: &str) -> String {
    let marker = r#"name="csrf_token" value=""#;
    let start = html.find(marker).expect("csrf_token hidden input in HTML") + marker.len();
    let end = html[start..].find('"').expect("closing quote for csrf_token");
    html[start..start + end].to_string()
}

#[test]
fn phase3_areas_packets_tools_scam_templates_cookie_auth_csrf_and_cli() {
    let srv = TestServer::start();

    // 1. Areas SSR + API + 404
    let areas_idx = srv.get("/areas");
    assert_eq!(areas_idx.status, 200);
    assert!(areas_idx.text().contains("Setagaya"));
    assert!(areas_idx.text().contains("Kamakura"));

    let areas_tokyo = srv.get("/areas?pref=Tokyo");
    assert_eq!(areas_tokyo.status, 200);
    assert!(areas_tokyo.text().contains("Setagaya"));
    assert!(!areas_tokyo.text().contains("/areas/kamakura-shi"));

    let area_detail = srv.get("/areas/setagaya-ku");
    assert_eq!(area_detail.status, 200);
    assert!(area_detail.text().contains("世田谷区"));
    assert_eq!(srv.get("/areas/no-such-ward").status, 404);

    let areas_api = srv.get("/api/v1/areas").json().unwrap();
    assert_eq!(areas_api["total"], 13);
    assert_eq!(srv.get("/api/v1/areas/setagaya-ku").status, 200);

    // 2. Counter Packets SSR + API + 404
    let pkts_idx = srv.get("/packets");
    assert_eq!(pkts_idx.status, 200);
    assert!(pkts_idx.text().contains("moving-in-ward-office"));

    let pkt_detail = srv.get("/packets/moving-in-ward-office");
    assert_eq!(pkt_detail.status, 200);
    assert!(pkt_detail.text().contains("bring-list"));
    assert!(pkt_detail.text().contains("phrase-card"));
    assert_eq!(srv.get("/packets/no-such-packet").status, 404);

    let pkts_api = srv.get("/api/v1/packets").json().unwrap();
    assert_eq!(pkts_api["total"], 16);
    assert_eq!(srv.get("/api/v1/packets/moving-in-ward-office").status, 200);

    // 3. Tools SSR + POST + API
    let tools_idx = srv.get("/tools");
    assert_eq!(tools_idx.status, 200);
    assert!(tools_idx.text().contains("/tools/pr-points"));
    assert!(tools_idx.text().contains("/tools/tax-residency"));
    assert!(tools_idx.text().contains("/tools/moveout-cost"));
    assert!(tools_idx.text().contains("/tools/loan-finder"));

    let pr_post = http_request(
        &srv.base_url,
        "POST",
        "/tools/pr-points",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"education=masters&experience_years=7&annual_income_jpy=9000000&age=34&jlpt=n1"),
    )
    .unwrap();
    assert_eq!(pr_post.status, 200);
    assert!(pr_post.text().contains("calc-stat-grid"));

    let tax_post = http_request(
        &srv.base_url,
        "POST",
        "/tools/tax-residency",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"years_in_japan_last_10_years=6&visa_table=table_2&overseas_assets_jpy=60000000"),
    )
    .unwrap();
    assert_eq!(tax_post.status, 200);
    assert!(tax_post.text().contains("calc-stat-grid"));

    let mo_post = http_request(
        &srv.base_url,
        "POST",
        "/tools/moveout-cost",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"years_lived=5&claimed_wallpaper_jpy=120000&wallpaper_damage_cause=normal_wear"),
    )
    .unwrap();
    assert_eq!(mo_post.status, 200);
    assert!(mo_post.text().contains("notice-template"));

    let loan_post = http_request(
        &srv.base_url,
        "POST",
        "/tools/loan-finder",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"purpose=house_buy&visa_status=work_visa_3plus&japanese_ability=english_needed&loan_amount_jpy=50000000&term_years=35&quoted_apr_pct=2.8&down_payment_pct=10"),
    )
    .unwrap();
    assert_eq!(loan_post.status, 200);
    let loan_html = loan_post.text();
    assert!(loan_html.contains("PRESTIA"));
    assert!(loan_html.contains("Repayment &amp; total interest math"));
    assert!(!loan_html.contains("style=\""));

    let loan_api = srv.json(
        "POST",
        "/api/v1/tools/loan-finder",
        &[],
        Some(&json!({
            "purpose": "solar_reform",
            "visa_status": "pr",
            "japanese_ability": "fluent",
            "loan_amount_jpy": 3000000,
            "term_years": 10,
            "quoted_apr_pct": 4.9
        })),
    );
    assert_eq!(loan_api.status, 200);
    assert!(loan_api.json().unwrap()["amortization_comparison"]["interest_difference_jpy"].as_i64().unwrap() > 0);

    // 4. 11-situation Scam Check + Notice Templates
    let s1 = srv.get("/scam-check").text();
    for sit in ["real-estate-fees", "moving-quotes", "telecom-nhk", "job-offer"] {
        assert!(s1.contains(&format!("situation={sit}")), "Missing {sit} card");
        let s2 = srv.get(&format!("/scam-check?situation={sit}"));
        assert_eq!(s2.status, 200, "Step 2 for {sit} should return 200");
    }
    let broker_post = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"situation=real-estate-fees&category=real_estate_fees&sales_channel=direct&signal_broker_cap=brokerage_over_half_month_without_consent"),
    )
    .unwrap();
    assert_eq!(broker_post.status, 200);
    assert!(broker_post.text().contains("notice-template"));

    let tpl_api = srv.get("/api/v1/scam-check/templates").json().unwrap();
    assert!(tpl_api["templates"].as_array().unwrap().len() >= 4);

    // 5. Cross-entity search UI on /
    let search_area = srv.get("/?q=setagaya");
    assert_eq!(search_area.status, 200);
    assert!(search_area.text().contains("Area hub"));
    assert!(search_area.text().contains("/areas/setagaya-ku"));

    let search_calc = srv.get("/?q=pr+points+calculator");
    assert_eq!(search_calc.status, 200);
    assert!(search_calc.text().contains("Calculator"));
    assert!(search_calc.text().contains("/tools/pr-points"));

    // 6. Zero-JS Cookie Auth + CSRF + API Keys + Upvote + Contribute + Maintainer Review + Logout
    let reg = http_request(
        &srv.base_url,
        "POST",
        "/register",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("X-Forwarded-Proto", "https"),
        ],
        Some(b"email=ssr-member%40example.com&display_name=SSR+Member&password=StrongPassword123!"),
    )
    .unwrap();
    assert_eq!(reg.status, 303);
    assert_eq!(reg.header("location"), Some("/account"));
    let set_cookie = reg.header("set-cookie").expect("Set-Cookie header on /register");
    assert!(set_cookie.contains("jp_session="));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(!set_cookie.contains("Secure"));
    let cookie_hdr = extract_cookie_pair(set_cookie);

    // When trust_proxy=true, forwarded HTTPS enforces __Host-jp_session + ; Secure
    let trusted_srv = TestServer::start_with(|cfg| cfg.trust_proxy = true);
    let trusted_reg = http_request(
        &trusted_srv.base_url,
        "POST",
        "/register",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("X-Forwarded-Proto", "https"),
        ],
        Some(b"email=ssr-trusted%40example.com&display_name=Trusted&password=StrongPassword123!"),
    )
    .unwrap();
    assert_eq!(trusted_reg.status, 303);
    let trusted_cookie = trusted_reg.header("set-cookie").unwrap();
    assert!(trusted_cookie.contains("__Host-jp_session="));
    assert!(trusted_cookie.contains("; Secure"));

    let acct = srv.get_with_headers("/account", &[("Cookie", &cookie_hdr)]);
    assert_eq!(acct.status, 200);
    let acct_html = acct.text();
    assert!(acct_html.contains("SSR Member"));
    let csrf = extract_csrf_from_html(&acct_html);

    // Missing/bad CSRF rejected with 403
    let bad_csrf = http_request(
        &srv.base_url,
        "POST",
        "/account/api-keys",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &cookie_hdr),
        ],
        Some(b"csrf_token=wrong&name=MyKey&scopes=guides%3Aread"),
    )
    .unwrap();
    assert_eq!(bad_csrf.status, 403);

    // Valid CSRF mints a real Personal API Key
    let key_form = format!("csrf_token={csrf}&name=CLI+Agent&scopes=guides%3Aread");
    let mint = http_request(
        &srv.base_url,
        "POST",
        "/account/api-keys",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &cookie_hdr),
        ],
        Some(key_form.as_bytes()),
    )
    .unwrap();
    assert_eq!(mint.status, 200);
    assert!(mint.text().contains("jh_pat_"));

    // Signed-in CSRF upvote on /requests
    let req_body = format!(
        "csrf_token={csrf}&title=Shibuya+parking+permit&question=How+does+shako+shomeisho+work+in+Shibuya?"
    );
    let req_create = http_request(
        &srv.base_url,
        "POST",
        "/requests",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &cookie_hdr),
        ],
        Some(req_body.as_bytes()),
    )
    .unwrap();
    assert_eq!(req_create.status, 200);
    let req_list = srv.get("/api/v1/requests").json().unwrap();
    let req_id = req_list["requests"][0]["id"].as_str().unwrap();
    let vote_body = format!("csrf_token={csrf}");
    let vote_resp = http_request(
        &srv.base_url,
        "POST",
        &format!("/requests/{req_id}/vote"),
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &cookie_hdr),
        ],
        Some(vote_body.as_bytes()),
    )
    .unwrap();
    assert_eq!(vote_resp.status, 303);

    // Signed-in /contribute creates real update_guide proposal
    let contrib_body = format!(
        "csrf_token={csrf}&target_slug=daycare-hoikuen-kanto&title=Add+2026+Setagaya+window&details=Setagaya+opens+primary+applications+in+October.&citation_url=https%3A%2F%2Fwww.city.setagaya.lg.jp%2F&citation_title=Setagaya+City+Official"
    );
    let contrib_resp = http_request(
        &srv.base_url,
        "POST",
        "/contribute",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &cookie_hdr),
        ],
        Some(contrib_body.as_bytes()),
    )
    .unwrap();
    assert_eq!(contrib_resp.status, 200);
    assert!(contrib_resp.text().contains("review queue"));

    // Maintainer logs in via /login and merges proposal via /review/:id
    japanhandbook::services::auth::bootstrap_maintainer(
        &srv.server.state.db,
        "ssr-maint@example.com",
        "MaintPass123!",
        Some("SSR Maintainer"),
    )
    .unwrap();
    let m_login = http_request(
        &srv.base_url,
        "POST",
        "/login",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"email=ssr-maint%40example.com&password=MaintPass123!"),
    )
    .unwrap();
    assert_eq!(m_login.status, 303);
    let m_cookie = extract_cookie_pair(m_login.header("set-cookie").unwrap());
    let rev_page = srv.get_with_headers("/review", &[("Cookie", &m_cookie)]);
    assert_eq!(rev_page.status, 200);
    let rev_html = rev_page.text();
    assert!(rev_html.contains("Add 2026 Setagaya window"));
    let m_csrf = extract_csrf_from_html(&rev_html);

    let props = srv.get("/api/v1/proposals?status=pending_review").json().unwrap();
    let prop_id = props["proposals"][0]["id"].as_str().unwrap();
    let merge_body = format!("csrf_token={m_csrf}&action=approve_and_merge");
    let merge_resp = http_request(
        &srv.base_url,
        "POST",
        &format!("/review/{prop_id}"),
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &m_cookie),
        ],
        Some(merge_body.as_bytes()),
    )
    .unwrap();
    assert_eq!(merge_resp.status, 303);
    let merged_guide = srv.get("/api/v1/guides/daycare-hoikuen-kanto").json().unwrap();
    assert_eq!(merged_guide["current_revision"], 2);

    // Logout clears session cookie
    let logout_body = format!("csrf_token={csrf}");
    let logout_resp = http_request(
        &srv.base_url,
        "POST",
        "/logout",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &cookie_hdr),
        ],
        Some(logout_body.as_bytes()),
    )
    .unwrap();
    assert_eq!(logout_resp.status, 303);
    assert!(logout_resp.header("set-cookie").unwrap().contains("Max-Age=0"));

    // 7. /developers + zero inline style / zero <script + HEAD on all Phase 3 routes
    for path in [
        "/areas",
        "/areas/setagaya-ku",
        "/packets",
        "/packets/moving-in-ward-office",
        "/tools",
        "/tools/pr-points",
        "/tools/tax-residency",
        "/tools/moveout-cost",
        "/tools/loan-finder",
        "/login",
        "/register",
        "/contribute",
        "/developers",
    ] {
        let p = srv.get(path);
        assert_eq!(p.status, 200, "GET {path} failed");
        let html = p.text();
        assert!(!html.contains("style=\""), "{path} had inline style=");
        assert!(!html.to_lowercase().contains("<script"), "{path} had <script");
    }

    for path in ["/areas", "/packets", "/tools", "/tools/loan-finder", "/developers"] {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        let host_port = srv.base_url.trim_start_matches("http://");
        let mut stream = TcpStream::connect(host_port).unwrap();
        let req = format!("HEAD {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8_lossy(&raw);
        let (head, body) = text.split_once("\r\n\r\n").expect("valid HTTP response");
        assert!(head.starts_with("HTTP/1.1 200 OK"), "HEAD {path} got: {head}");
        assert!(body.is_empty(), "HEAD {path} must have empty body");
    }

    // 8. Real japanhandbook CLI subcommands for AI agents
    let cli_bin = env!("CARGO_BIN_EXE_japanhandbook");
    let run_cli = |args: &[&str]| -> serde_json::Value {
        let out = std::process::Command::new(cli_bin)
            .arg("--url")
            .arg(&srv.base_url)
            .args(args)
            .output()
            .expect("run japanhandbook cli");
        assert!(
            out.status.success(),
            "CLI {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("CLI JSON stdout")
    };

    assert_eq!(run_cli(&["areas", "list"])["total"], 13);
    assert_eq!(run_cli(&["areas", "get", "setagaya-ku"])["slug"], "setagaya-ku");
    assert_eq!(run_cli(&["packets", "list"])["total"], 16);
    assert_eq!(
        run_cli(&["packets", "get", "moving-in-ward-office"])["slug"],
        "moving-in-ward-office"
    );
    assert!(run_cli(&["tools", "list"])["tools"].as_array().unwrap().len() >= 3);
    assert!(
        run_cli(&[
            "tools",
            "pr-points",
            "--payload-json",
            r#"{"education":"masters","work_years":7,"annual_income_jpy":9000000,"age":34,"jlpt_level":"N1"}"#
        ])["total_points"]
            .as_i64()
            .unwrap()
            >= 80
    );
    assert_eq!(
        run_cli(&[
            "tools",
            "tax-residency",
            "--payload-json",
            r#"{"years_in_japan_last_10_years":6,"visa_table":"table_2","overseas_assets_jpy":60000000}"#
        ])["overseas_asset_report"]["required"],
        true
    );
    assert!(
        run_cli(&[
            "tools",
            "moveout-cost",
            "--payload-json",
            r#"{"years_lived":5,"claimed_wallpaper_jpy":120000,"wallpaper_damage_cause":"normal_wear"}"#
        ])["potential_overcharge_jpy"]
            .as_u64()
            .unwrap()
            > 0
    );
    let cli_loans = run_cli(&[
        "tools",
        "loan-finder",
        "--payload-json",
        r#"{"purpose":"house_buy","visa_status":"work_visa_3plus","japanese_ability":"english_needed","loan_amount_jpy":50000000,"term_years":35,"quoted_apr_pct":2.8}"#,
    ]);
    assert_eq!(cli_loans["tool"], "loan-finder");
    assert!(!cli_loans["eligible_lenders"].as_array().unwrap().is_empty());
    assert!(run_cli(&["scam-templates"])["templates"].as_array().unwrap().len() >= 4);
}
