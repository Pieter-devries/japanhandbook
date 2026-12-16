mod common;

use common::TestServer;
use japanhandbook::http_client::http_request;
use serde_json::json;

#[test]
fn p0_take_home_number_steps_and_prefecture_handoff_work() {
    let srv = TestServer::start();

    // 1. Every yen currency input on take-home and movein-cost uses zero-JS comma-formatted
    // text+inputmode="numeric" inputs (never broken min=1 + step=100000 HTML5 step validation).
    let th_html = srv.get("/tools/take-home").text();
    assert!(
        th_html.contains(
            r#"name="annual_gross_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="5,000,000""#
        ),
        "annual_gross_yen must render zero-JS comma-formatted numeric input with default 5,000,000"
    );
    assert!(
        !th_html.contains(r#"min="1" max="500000000" step="100000""#),
        "broken min=1 + step=100000 combination must not exist"
    );

    let mi_html = srv.get("/tools/movein-cost").text();
    assert!(mi_html.contains(
        r#"name="monthly_rent_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="120,000""#
    ));
    assert!(mi_html.contains(
        r#"name="monthly_net_income_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen""#
    ));

    // 2. /areas/compare emits ?prefecture=<pref> AND /tools/take-home accepts both prefecture & pref aliases
    let cmp_html = srv.get("/areas/compare?a=yokohama-shi&b=setagaya-ku").text();
    assert!(
        cmp_html.contains("/tools/take-home?prefecture=kanagawa"),
        "Compare page must link to /tools/take-home?prefecture=kanagawa"
    );
    assert!(
        !cmp_html.contains("/tools/take-home?pref="),
        "Compare page must not emit legacy broken ?pref= param"
    );

    let th_prefecture = srv.get("/tools/take-home?prefecture=kanagawa").text();
    assert!(
        th_prefecture.contains(r#"<option value="kanagawa" selected>"#),
        "?prefecture=kanagawa must pre-select Kanagawa in take-home dropdown"
    );
    let th_pref_alias = srv.get("/tools/take-home?pref=kanagawa").text();
    assert!(
        th_pref_alias.contains(r#"<option value="kanagawa" selected>"#),
        "?pref=kanagawa fallback alias must also select Kanagawa in take-home dropdown"
    );
    let api_pref_alias = http_request(
        &srv.base_url,
        "POST",
        "/api/v1/tools/take-home",
        &[("Content-Type", "application/json")],
        Some(json!({"pref": "kanagawa"}).to_string().as_bytes()),
    )
    .unwrap();
    assert_eq!(api_pref_alias.status, 200);
    assert_eq!(api_pref_alias.json().unwrap()["inputs"]["prefecture"], "kanagawa");
}

#[test]
fn p0_calendar_segmented_counts_stay_accurate_under_kind_filter() {
    let srv = TestServer::start();

    let all_json = srv.get("/api/v1/calendar").json().unwrap();
    let expected_ann = all_json["annual_count"].as_u64().unwrap();
    let expected_life = all_json["life_event_count"].as_u64().unwrap();
    let expected_all = all_json["all_kind_count"].as_u64().unwrap();
    assert!(expected_ann >= 12);
    assert!(expected_life >= 12);
    assert_eq!(expected_all, expected_ann + expected_life);

    // Filtering by kind=annual must NOT zero out life_event_count or shrink all_kind_count
    let ann_json = srv.get("/api/v1/calendar?kind=annual").json().unwrap();
    assert_eq!(ann_json["annual_count"].as_u64().unwrap(), expected_ann);
    assert_eq!(ann_json["life_event_count"].as_u64().unwrap(), expected_life);
    assert_eq!(ann_json["all_kind_count"].as_u64().unwrap(), expected_all);

    let ann_html = srv.get("/calendar?kind=annual").text();
    assert!(ann_html.contains(&format!("All ({expected_all})")));
    assert!(ann_html.contains(&format!("Annual ({expected_ann})")));
    assert!(ann_html.contains(&format!("Life events ({expected_life})")));
    assert!(!ann_html.contains("Life events (0)"));
    assert!(ann_html.contains(r#"class="active" aria-current="page" href="/calendar?kind=annual"#));

    let life_html = srv.get("/calendar?kind=life_event").text();
    assert!(life_html.contains("enter a trigger date below for life-event .ics"));
}

#[test]
fn p0_styled_html_errors_and_sticky_post_calculator_validation() {
    let srv = TestServer::start();

    // Browser HTML 404 returns styled HTML error page with HTTP 404 + strict CSP
    let html_404 = http_request(
        &srv.base_url,
        "GET",
        "/no-such-page-anywhere",
        &[("Accept", "text/html,application/xhtml+xml")],
        None,
    )
    .unwrap();
    assert_eq!(html_404.status, 404);
    assert!(html_404.header("content-type").unwrap().contains("text/html"));
    assert!(html_404
        .header("content-security-policy")
        .unwrap()
        .contains("script-src 'none'"));
    let body_404 = html_404.text();
    assert!(body_404.contains("error-page-card"));
    assert!(body_404.contains("Back to home"));

    // API / non-HTML 404 still returns JSON
    let api_404 = srv.get("/api/v1/no-such-route");
    assert_eq!(api_404.status, 404);
    assert_eq!(api_404.json().unwrap()["error"]["code"], "NOT_FOUND");

    // Browser HTML 422 MY_NUMBER_PROHIBITED returns styled HTML with exact 422 status & CSP
    let html_422 = http_request(
        &srv.base_url,
        "GET",
        "/tools/mail-decoder?q=123456789012",
        &[("Accept", "text/html")],
        None,
    )
    .unwrap();
    assert_eq!(html_422.status, 422);
    assert!(html_422.header("content-type").unwrap().contains("text/html"));
    assert!(html_422
        .header("content-security-policy")
        .unwrap()
        .contains("script-src 'none'"));
    assert!(html_422.text().contains("error-page-card"));

    // Programmatic (no Accept: text/html) 422 still returns JSON MY_NUMBER_PROHIBITED
    let json_422 = srv.get("/tools/mail-decoder?q=123456789012");
    assert_eq!(json_422.status, 422);
    assert_eq!(json_422.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");

    // POST calculators render inline error banner + preserve sticky inputs instead of raw JSON
    let bad_pr = http_request(
        &srv.base_url,
        "POST",
        "/tools/pr-points",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html"),
        ],
        Some(b"track=invalid_track&age=35&work_years=8&annual_income_jpy=9500000"),
    )
    .unwrap();
    assert_eq!(bad_pr.status, 200);
    let pr_html = bad_pr.text();
    assert!(pr_html.contains("error-summary"));
    assert!(pr_html.contains(r#"value="9,500,000""#));
    assert!(pr_html.contains(r#"href="/tools/pr-points">Reset</a>"#));

    let ok_pr = http_request(
        &srv.base_url,
        "POST",
        "/tools/pr-points",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"track=technical&education=masters&age=32&work_years=7&annual_income_jpy=9000000&jlpt_level=N1"),
    )
    .unwrap();
    assert_eq!(ok_pr.status, 200);
    let ok_pr_html = ok_pr.text();
    assert!(ok_pr_html.contains(r#"id="result""#));
    assert!(ok_pr_html.contains(r#"id="edit-inputs""#));
    assert!(ok_pr_html.contains(r##"href="#edit-inputs""##));
}

#[test]
fn p0_filter_preservation_wareki_anchor_and_auth_next_redirects() {
    let srv = TestServer::start();

    // 1. Mail decoder preserves q + urgency + category across chips & search form + reset link
    let md_html = srv
        .get("/tools/mail-decoder?category=tax-city-hall&urgency=urgent&q=tax")
        .text();
    assert!(md_html.contains(r#"<input type="hidden" name="category" value="tax-city-hall" />"#));
    assert!(md_html.contains(r#"<input type="hidden" name="urgency" value="urgent" />"#));
    assert!(md_html.contains("filter-reset-link"));
    assert!(
        md_html.contains("urgency=urgent&amp;q=tax") || md_html.contains("q=tax"),
        "Mail decoder chips must preserve active query parameters"
    );

    // 2. Medicine checker preserves verdict + category + q across chips + reset link
    let med_html = srv
        .get("/tools/medicine-checker?verdict=prohibited&q=Adderall")
        .text();
    assert!(med_html.contains("filter-reset-link"));
    assert!(med_html.contains("verdict=prohibited&amp;q=Adderall"));

    // 3. Form helper preserves Wareki conversion params on paper-form tabs and jumps to #conversion-result
    let fh_html = srv
        .get("/tools/form-helper?mode=western_to_wareki&western_year=2019&month=5&day=1")
        .text();
    assert!(fh_html.contains(r#"action="/tools/form-helper#conversion-result""#));
    assert!(
        fh_html.contains("form=tennyu-todoke&amp;mode=western_to_wareki&amp;western_year=2019"),
        "Paper-form tabs must preserve active Wareki parameters"
    );

    // 4. Signed-out /contribute, /requests, /vault propagate ?next= through /login & /register
    assert!(srv.get("/contribute").text().contains("/login?next=%2Fcontribute"));
    assert!(srv.get("/vault").text().contains("/login?next=%2Fvault"));
    let login_next = srv.get("/login?next=%2Fcontribute").text();
    assert!(login_next.contains(r#"<input type="hidden" name="next" value="/contribute" />"#));
    assert!(login_next.contains(r#"href="/register?next=%2Fcontribute""#));
    assert!(login_next.contains(r#"class="nav-account active" aria-current="page""#));

    // Register with ?next=/contribute redirects back to /contribute
    let reg_resp = http_request(
        &srv.base_url,
        "POST",
        "/register",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Sec-Fetch-Site", "same-origin"),
        ],
        Some(b"email=nextflow@example.com&password=strongpassword123&display_name=Tester&next=%2Fcontribute"),
    )
    .unwrap();
    assert_eq!(reg_resp.status, 303);
    assert_eq!(reg_resp.header("location"), Some("/contribute"));

    // Open-redirect attempt in ?next= is rejected and safely falls back to /account
    let evil_login = http_request(
        &srv.base_url,
        "POST",
        "/login",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Sec-Fetch-Site", "same-origin"),
        ],
        Some(b"email=nextflow@example.com&password=strongpassword123&next=%2F%2Fevil.example"),
    )
    .unwrap();
    assert_eq!(evil_login.status, 303);
    assert_eq!(evil_login.header("location"), Some("/account"));
}

#[test]
fn p1_p2_accessibility_landmarks_titles_counts_and_zh_hans_chrome() {
    let srv = TestServer::start();

    // 1. Skip-to-content link & <main id="main-content" tabindex="-1">
    let home = srv.get("/").text();
    assert!(home.contains(r##"<a class="skip-link" href="#main-content">"##));
    assert!(home.contains(r#"<main class="container" id="main-content" tabindex="-1">"#));

    // 2. /checklist separates checkbox <label> from guide <a> and adds top profile bar
    let cl = srv
        .get("/checklist?pref=tokyo&mun=setagaya-ku&yrs=0&interests=moving")
        .text();
    assert!(cl.contains("checklist-profile-bar"));
    assert!(cl.contains(r##"href="#profile-form""##));
    assert!(cl.contains("checklist-item-row"));
    assert!(cl.contains("checklist-check"));
    assert!(cl.contains("checklist-item-body"));
    // Verify no <label>...</label> block nests an interactive <a ...> link
    for chunk in cl.split("<label").skip(1) {
        if let Some((inside_label, _)) = chunk.split_once("</label>") {
            assert!(
                !inside_label.contains("<a "),
                "Checklist must not nest <a> inside <label>: <label{inside_label}</label>"
            );
        }
    }

    // 3. /phrases uses tools nav, has back-link to /tools, passes ?from=phrases, and /counter respects it
    let phrases = srv.get("/phrases").text();
    assert!(phrases.contains(r#"<a class="back-link" href="/tools">"#));
    assert!(phrases.contains(r#"class="nav-link active" aria-current="page" href="/tools""#));
    assert!(phrases.contains("?from=phrases"));

    let counter_from_phrases = srv
        .get("/counter/ward-office-juminhyo-inkan-moving-kanto/0?from=phrases")
        .text();
    assert!(counter_from_phrases.contains(r#"<main class="counter-modal" id="main-content" tabindex="-1">"#));
    assert!(counter_from_phrases.contains(r#"<h1 class="counter-modal-jp""#));
    assert!(counter_from_phrases.contains(r#"href="/phrases">&larr; Back to phrasebook</a>"#));

    // 4. Footer city Clear preserves current path instead of kicking user to /
    let guide_with_city = http_request(
        &srv.base_url,
        "GET",
        "/guides/ward-office-juminhyo-inkan-moving-kanto",
        &[("Cookie", "jp_city=setagaya-ku")],
        None,
    )
    .unwrap()
    .text();
    assert!(guide_with_city.contains(
        "/set-city?city=clear&amp;next=%2Fguides%2Fward-office-juminhyo-inkan-moving-kanto"
    ));

    // 5. /scam-check result preserves answers on "Change my answers"
    let scam_post = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"situation=door-knock&category=door_to_door_inspection&sales_channel=door_to_door&quoted_total_jpy=1500000&signed_status=within_8_days&signal=unsolicited_free_inspection"),
    )
    .unwrap()
    .text();
    assert!(scam_post.contains("situation=door-knock"));
    assert!(scam_post.contains("quoted_total_jpy=1500000"));
    assert!(scam_post.contains("signed_status=within_8_days"));

    // 6. Mail decoder & calendar emit human titles (no raw Guide: slug or duplicate bare >Guide<)
    let md_detail = srv
        .get("/tools/mail-decoder?doc=resident-tax-payment-slips")
        .text();
    assert!(!md_detail.contains("Guide: taxes-kakutei-shinkoku-banking-kanto"));
    let cal_html = srv.get("/calendar").text();
    assert!(!cal_html.contains(r#">Guide</a>"#));
    assert!(!cal_html.contains(r#">City Hall packet</a>"#));

    // 7. Dynamic counts on /developers (32 deadlines, not stale 31)
    let dev_html = srv.get("/developers").text();
    assert!(dev_html.contains("32 annual &amp; life-event civic deadlines"));
    assert!(!dev_html.contains("31 annual &amp; life-event civic deadlines"));

    // 8. zh-Hans chrome localization across tools, phrases, calendar, checklist, scam-check
    let tools_zh = srv.get("/tools?lang=zh-Hans").text();
    assert!(tools_zh.contains("税后到手薪资与故乡纳税计算器"));
    assert!(tools_zh.contains("日本租房初期费用与负担力评估器"));
    assert!(tools_zh.contains("税后薪资、租房初期费用"));

    let phrases_zh = srv.get("/phrases?lang=zh-Hans").text();
    assert!(phrases_zh.contains("实用日语词典与窗口词汇"));
    assert!(phrases_zh.contains("全部工具"));

    let cal_zh = srv.get("/calendar?lang=zh-Hans").text();
    assert!(cal_zh.contains("日本居民法定日历与截止日期"));
    assert!(cal_zh.contains("年度固定"));
    assert!(cal_zh.contains("人生事件"));

    let scam_zh = srv.get("/scam-check?lang=zh-Hans").text();
    assert!(scam_zh.contains("您遇到了什么情况？"));
}

#[test]
fn guides_index_compact_ledger_toc_filter_and_view_toggle() {
    let srv = TestServer::start();

    // 1. Default /guides uses compact editorial ledger + sticky TOC + Most Used strip
    let compact_resp = srv.get("/guides");
    assert_eq!(compact_resp.status, 200);
    let compact_html = compact_resp.text();
    assert!(compact_html.contains("guides-toolbar"));
    assert!(compact_html.contains("guides-directory-layout"));
    assert!(compact_html.contains("guides-toc-rail"));
    assert!(compact_html.contains("guides-featured"));
    assert!(compact_html.contains("guide-ledger-row"));
    assert!(compact_html.contains(r##"href="#topic-housing""##));
    assert!(compact_html.contains(r#"id="topic-housing""#));
    assert!(compact_html.contains("guides-list-bar"));
    assert!(compact_html.contains(r##"href="/guides?view=cards#guides-list""##));
    let feat_pos = compact_html.find(r#"class="guides-featured""#).unwrap();
    let list_bar_pos = compact_html.find(r#"class="guides-list-bar""#).unwrap();
    let first_band_pos = compact_html.find(r#"<section class="topic-band""#).unwrap();
    assert!(
        feat_pos < list_bar_pos && list_bar_pos < first_band_pos,
        "Compact/Summaries toggle must sit directly below Most Used and immediately above the topic bands"
    );
    assert!(
        !compact_html.contains(r#"class="guide-card""#),
        "Default compact /guides should use dense ledger rows rather than verbose guide cards"
    );
    assert!(!compact_html.contains("<script"));
    assert!(!compact_html.contains("style=\""));

    // 2. /guides?view=cards switches to verbose summary cards while keeping sticky TOC
    let cards_resp = srv.get("/guides?view=cards");
    assert_eq!(cards_resp.status, 200);
    let cards_html = cards_resp.text();
    assert!(cards_html.contains(r#"class="guide-card""#));
    assert!(cards_html.contains("guides-toc-rail"));
    assert!(cards_html.contains(r##"href="/guides#guides-list""##));

    // 3. Inline /guides?q=... filter uses shared search engine across HTML & Markdown and localizes cleanly
    let filtered_en = srv.get("/guides?q=deposit");
    assert_eq!(filtered_en.status, 200);
    assert!(filtered_en
        .header("link")
        .unwrap_or("")
        .contains("/guides?q=deposit&format=md"));
    let filtered_en_html = filtered_en.text();
    assert!(filtered_en_html.contains("guides-filter-status"));
    assert!(filtered_en_html.contains("rental-contracts-tenant-rights-disputes-kanto"));
    assert!(filtered_en_html.contains(r#"href="/?q=deposit""#));

    let filtered_md = srv.get("/guides?q=deposit&format=md");
    assert_eq!(filtered_md.status, 200);
    let md_text = filtered_md.text();
    assert!(md_text.contains("rental-contracts-tenant-rights-disputes-kanto"));
    assert!(!md_text.contains("Total matching guides: 0"));

    let ja_index = srv.get("/guides?lang=ja");
    assert_eq!(ja_index.status, 200);
    let ja_html = ja_index.text();
    assert!(ja_html.contains("よく読まれているガイド"));
    assert!(ja_html.contains("テーマ別インデックス"));
    assert!(ja_html.contains("コンパクト"));
    assert!(ja_html.contains("要約付き"));
    assert!(ja_html.contains("表示密度の切り替え"));
    assert!(!ja_html.contains(r#"aria-label="View density""#));

    let ja_filtered = srv.get("/guides?q=deposit&lang=ja");
    assert_eq!(ja_filtered.status, 200);
    assert!(ja_filtered.text().contains("に一致するガイド"));

    let zh_index = srv.get("/guides?lang=zh-Hans");
    assert_eq!(zh_index.status, 200);
    let zh_html = zh_index.text();
    assert!(zh_html.contains("常用指南"));
    assert!(zh_html.contains("主题索引"));
    assert!(zh_html.contains("紧凑列表"));
    assert!(zh_html.contains("摘要视图"));
    assert!(zh_html.contains("视图密度"));
    assert!(!zh_html.contains(r#"aria-label="View density""#));

    let zh_filtered = srv.get("/guides?q=%E6%8A%BC%E9%87%91&lang=zh-Hans");
    assert_eq!(zh_filtered.status, 200);
    let zh_filtered_html = zh_filtered.text();
    assert!(zh_filtered_html.contains("相关的指南"));
    assert!(zh_filtered_html.contains("rental-contracts-tenant-rights-disputes-kanto"));

    let cards_filtered = srv.get("/guides?q=deposit&view=cards");
    assert_eq!(cards_filtered.status, 200);
    assert!(cards_filtered.text().contains(r#"class="guide-card""#));

    let empty_filtered = srv.get("/guides?q=zzzznonexistentquery123");
    assert_eq!(empty_filtered.status, 200);
    assert!(empty_filtered.text().contains("search-empty"));

    // 4. My Number guard remains enforced on /guides?q=...
    let blocked = srv.get("/guides?q=123456789012");
    assert_eq!(blocked.status, 422);
    assert!(blocked.text().contains("MY_NUMBER_PROHIBITED"));

    // 5. Individual /topics/:slug still renders full summary cards
    let topic_html = srv.get("/topics/housing").text();
    assert!(topic_html.contains(r#"class="guide-card""#));
}

#[test]
fn responsive_viewport_matrix_and_guides_directory_density() {
    let css = include_str!("../web/handbook.css");

    // 1. Progressive wide-viewport container scaling + ultra-narrow mobile support
    assert!(css.contains("@media (max-width: 359px)"));
    assert!(css.contains("@media (min-width: 1280px)"));
    assert!(css.contains("--max-width: 1320px;"));
    assert!(css.contains("@media (min-width: 1440px)"));
    assert!(css.contains("--max-width: 1420px;"));
    assert!(css.contains("@media (min-width: 1680px)"));
    assert!(css.contains("--max-width: 1560px;"));

    // 2. Guide-reader quick-jump & right-rail TOC handoff synchronized at 1240px
    assert!(
        !css.contains("@media (min-width: 1024px) {\n  .guide-quick-jump"),
        "1024px breakpoint must not hide .guide-quick-jump before the right-rail TOC activates"
    );
    let toc_handoff_block = css
        .split("@media (min-width: 1240px) {")
        .nth(1)
        .and_then(|s| s.split("@media (min-width: 1280px)").next())
        .expect("@media (min-width: 1240px) block in web/handbook.css");
    assert!(toc_handoff_block.contains(".guide-quick-jump"));
    assert!(toc_handoff_block.contains("display: none;"));
    assert!(toc_handoff_block.contains(".rail-card:has(.toc-list)"));
    assert!(toc_handoff_block.contains("display: block;"));

    // 3. Unfiltered /guides nests Featured strip inside .guides-directory-main next to .guides-toc-rail,
    //    preserves .filter-bar in DOM, and hides redundant desktop filter pills via CSS.
    assert!(css.contains("#guides-top:has(.guides-directory-layout) > .filter-bar"));
    let srv = TestServer::start();
    let html = srv.get("/guides").text();
    assert!(html.contains(r#"class="filter-bar""#));
    assert!(html.contains(r#"class="guides-toc-rail""#));
    let main_pos = html
        .find(r#"<div class="guides-directory-main">"#)
        .expect(".guides-directory-main on /guides");
    let feat_pos = html
        .find(r#"<section class="guides-featured""#)
        .expect(".guides-featured on /guides");
    let band_pos = html
        .find(r#"<section class="topic-band""#)
        .expect(".topic-band on /guides");
    assert!(
        main_pos < feat_pos && feat_pos < band_pos,
        "Most Used strip must sit inside .guides-directory-main before the first topic band"
    );
}

#[test]
fn calculator_split_workspace_and_compare_matrix_ergonomics() {
    let srv = TestServer::start();

    // 1. /tools/take-home: single-column form initially, split workspace when calculated
    let th_init = srv.get("/tools/take-home").text();
    assert!(th_init.contains("calc-shell"));
    assert!(th_init.contains("calc-workspace"));
    assert!(th_init.contains("calc-form-pane"));
    assert!(!th_init.contains("calc-workspace-split"));
    assert!(th_init.contains(r#"action="/tools/take-home""#));

    let th_calc = srv
        .get("/tools/take-home?annual_gross_yen=8000000&prefecture=tokyo")
        .text();
    assert!(th_calc.contains("calc-workspace-split"));
    assert!(th_calc.contains("calc-result-pane"));
    assert!(th_calc.contains(r#"action="/tools/take-home""#));

    // 2. /tools/pr-points: single-column initially, split workspace on POST result
    let pr_init = srv.get("/tools/pr-points").text();
    assert!(pr_init.contains("calc-workspace"));
    assert!(!pr_init.contains("calc-workspace-split"));

    let pr_post = http_request(
        &srv.base_url,
        "POST",
        "/tools/pr-points",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"track=technical&education=masters&age=32&work_years=7&annual_income_jpy=9000000&jlpt_level=N1"),
    )
    .unwrap()
    .text();
    assert!(pr_post.contains("calc-workspace-split"));
    assert!(pr_post.contains("calc-result-pane"));
    assert!(pr_post.contains("calc-edit-jump"));
    assert!(pr_post.contains(r#"id="result""#));
    assert!(pr_post.contains(r#"id="edit-inputs""#));

    // 3. /tools/form-helper & /tools/medicine-checker ergonomic grids
    let fh_html = srv.get("/tools/form-helper").text();
    assert!(fh_html.contains("two-col-even"));

    let med_html = srv
        .get("/tools/medicine-checker?med=concerta-methylphenidate")
        .text();
    assert!(med_html.contains("detail-callout-grid"));

    // 4. CSS rules for split workspace, sticky compare header corner, row hover & compact picker
    let css = include_str!("../web/handbook.css");
    assert!(css.contains(".calc-workspace-split"));
    assert!(css.contains(".compare-table thead th:first-child"));
    assert!(css.contains(".compare-table tbody tr:hover"));
    assert!(css.contains(".compare-picker"));
}

#[test]
fn ultrawide_canvas_three_col_ledger_and_copy_hygiene() {
    let css = include_str!("../web/handbook.css");

    // 1. Ultrawide / QHD container scaling, 3-col .guide-ledger, and 5-col tool shelf
    let uw_1920 = css
        .split("@media (min-width: 1920px) {")
        .nth(1)
        .and_then(|s| s.split("@media (min-width: 2240px)").next())
        .expect("@media (min-width: 1920px) block in web/handbook.css");
    assert!(uw_1920.contains("--max-width: 1800px;"));
    assert!(uw_1920.contains(".guide-ledger"));
    assert!(uw_1920.contains("repeat(3, minmax(0, 1fr))"));
    assert!(uw_1920.contains(".tool-grid:has(> :nth-child(5):last-child)"));
    assert!(uw_1920.contains("repeat(5, minmax(0, 1fr))"));

    let uw_2240 = css
        .split("@media (min-width: 2240px) {")
        .nth(1)
        .and_then(|s| s.split("Accessibility & media preferences").next())
        .expect("@media (min-width: 2240px) block in web/handbook.css");
    assert!(uw_2240.contains("--max-width: 2120px;"));

    // 2. Prose reading canvas capped optically + calc field-row top-aligned
    assert!(css.contains(".handbook-layout {\n    max-width: 1560px;\n    margin-inline: auto;"));
    assert!(css.contains(".calc-form-pane .field-row {\n  align-items: start;"));

    // 3. /guides omits redundant "95 plain-English guides..." lead across EN/JA/zh-Hans
    //    while preserving counts inside .filter-bar and .guides-toc-heading.
    let srv = TestServer::start();
    for (route, expected_all_prefix) in [
        ("/guides", "All ("),
        ("/guides?lang=ja", "すべて ("),
        ("/guides?lang=zh-Hans", "全部 ("),
    ] {
        let html = srv.get(route).text();
        assert!(!html.contains("plain-English guides"));
        let header_block = html
            .split(r#"<div class="page-header">"#)
            .nth(1)
            .and_then(|s| s.split(r#"class="guides-toolbar""#).next())
            .expect("page-header before guides-toolbar");
        assert!(
            !header_block.contains(r#"class="lead""#),
            "/guides page-header should omit redundant lead copy on {route}"
        );
        assert!(
            html.contains(expected_all_prefix),
            "/guides filter-bar should retain total count chip on {route}"
        );
        let toc_head = html
            .split(r#"<div class="guides-toc-heading">"#)
            .nth(1)
            .and_then(|s| s.split("</div>").next())
            .expect(".guides-toc-heading on /guides");
        assert!(
            toc_head.contains(r#"class="guides-toc-count""#),
            "desktop .guides-toc-heading should surface total guide count on {route}"
        );
    }

    // 4. /areas drops stale "Kanto areas" count boilerplate while retaining All (13) chip
    let areas_html = srv.get("/areas").text();
    assert!(!areas_html.contains("Kanto areas."));
    assert!(areas_html.contains("All ("));
}

#[test]
fn topbar_menu_delineation_and_auth_edge_cases() {
    let srv = TestServer::start();

    // 1. Topbar delineates Search, City, and Language into 3 mutually-exclusive zero-JS menus
    let guides_html = srv.get("/guides").text();
    for kind in ["search", "city", "lang"] {
        assert!(
            guides_html.contains(&format!(
                r#"<details class="quick-prefs" name="topbar-menu" data-menu="{kind}">"#
            )),
            "missing delineated topbar menu data-menu={kind}"
        );
    }
    let lang_block = guides_html
        .split(r#"data-menu="lang">"#)
        .nth(1)
        .and_then(|s| s.split("</details>").next())
        .expect("lang dropdown block");
    assert!(lang_block.contains("/set-lang?lang=ja"));
    assert!(
        !lang_block.contains("/set-city?"),
        "language dropdown must not mix city controls"
    );
    assert!(
        !lang_block.contains("quick-prefs-search"),
        "language dropdown must not mix search controls"
    );

    let city_block = guides_html
        .split(r#"data-menu="city">"#)
        .nth(1)
        .and_then(|s| s.split("</details>").next())
        .expect("city dropdown block");
    assert!(city_block.contains("/set-city?city=kamakura-shi"));
    assert!(city_block.contains(r#"class="quick-prefs-city-form" method="GET" action="/set-city""#));
    assert!(city_block.contains(r#"<optgroup label="Tokyo">"#));
    assert!(city_block.contains(r#"class="quick-prefs-city-scroll""#));
    assert!(city_block.contains(r#"class="quick-prefs-pref-group""#));
    assert!(city_block.contains(r#"href="/areas""#));
    assert!(city_block.contains("/areas/compare"));
    assert!(
        !city_block.contains("/set-lang?"),
        "city dropdown must not mix language controls"
    );

    // Active city cookie puts Clear right in the popover header (always visible without scrolling)
    let guides_kamakura = srv
        .get_with_headers("/guides", &[("Cookie", "jp_city=kamakura-shi")])
        .text();
    let city_active_block = guides_kamakura
        .split(r#"data-menu="city">"#)
        .nth(1)
        .and_then(|s| s.split("</details>").next())
        .expect("active city dropdown block");
    assert!(city_active_block.contains(r#"class="quick-prefs-clear""#));
    assert!(city_active_block.contains(r#"value="kamakura-shi" selected"#));

    let areas_html = srv.get("/areas").text();
    assert!(areas_html.contains("Ward &amp; city hubs"));
    assert!(areas_html.contains("Choose city"));
    assert!(!areas_html.contains("Choose Kanto city"));
    assert!(!areas_html.contains("Kanto ward &amp; city hubs"));

    // 2. /contribute?guide=... preserves guide param across sign-in and also accepts legacy ?slug=
    let contrib_signed_out = srv.get("/contribute?guide=daycare-hoikuen-kanto").text();
    assert!(
        contrib_signed_out.contains("/login?next=%2Fcontribute%3Fguide%3Ddaycare-hoikuen-kanto"),
        "signed-out /contribute should propagate ?guide= in ?next="
    );

    // 3. /review signed-out carries ?next=%2Freview; signed-in non-maintainer avoids /login loop
    let rev_out = srv.get("/review").text();
    assert!(rev_out.contains(r#"href="/login?next=%2Freview""#));

    let (_, member_tok) = srv.register_user("member-audit@example.com", "Audit Member");
    let member_cookie = format!("jp_session={member_tok}");

    let rev_member = srv.get_with_headers("/review", &[("Cookie", &member_cookie)]);
    assert_eq!(rev_member.status, 200);
    assert_eq!(
        rev_member.header("cache-control"),
        Some("private, no-store")
    );
    let rev_member_html = rev_member.text();
    assert!(rev_member_html.contains("member-audit@example.com"));
    assert!(rev_member_html.contains(r#"action="/logout""#));
    assert!(
        !rev_member_html.contains(r#"href="/login""#),
        "signed-in non-maintainer must not be sent into a /login redirect loop"
    );

    // 4. Signed-in /contribute?slug= also preselects target guide
    let contrib_legacy = srv
        .get_with_headers(
            "/contribute?slug=daycare-hoikuen-kanto",
            &[("Cookie", &member_cookie)],
        )
        .text();
    assert!(contrib_legacy.contains(r#"value="daycare-hoikuen-kanto" selected"#));

    // 5. Logged-in /requests gets Cache-Control: private, no-store (contains CSRF token)
    //    and supports toggling an upvote off via action=remove
    let reqs_authed = srv.get_with_headers("/requests", &[("Cookie", &member_cookie)]);
    assert_eq!(reqs_authed.status, 200);
    assert_eq!(
        reqs_authed.header("cache-control"),
        Some("private, no-store")
    );

    // 6. /account displays granted API key scopes and localizes cleanly for JA & zh-Hans
    let acct_en = srv.get_with_headers("/account", &[("Cookie", &member_cookie)]).text();
    let csrf = acct_en
        .split(r#"name="csrf_token" value=""#)
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("csrf token on /account")
        .to_string();

    let create_req_form = format!("csrf_token={csrf}&title=Unvote+Test+Topic&question=Testing+unvote+toggle+via+SSR+form");
    let created_req = http_request(
        &srv.base_url,
        "POST",
        "/requests",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &member_cookie),
        ],
        Some(create_req_form.as_bytes()),
    )
    .unwrap();
    assert_eq!(created_req.status, 200);
    assert!(created_req.text().contains(r#"name="action" value="remove""#));
    let req_list = srv.get("/api/v1/requests").json().unwrap();
    let req_id = req_list["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["title"].as_str() == Some("Unvote Test Topic"))
        .and_then(|r| r["id"].as_str())
        .expect("created request id")
        .to_string();
    let unvote_form = format!("csrf_token={csrf}&action=remove");
    let unvoted = http_request(
        &srv.base_url,
        "POST",
        &format!("/requests/{req_id}/vote"),
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &member_cookie),
        ],
        Some(unvote_form.as_bytes()),
    )
    .unwrap();
    assert_eq!(unvoted.status, 303);
    let after_unvote = srv
        .get_with_headers("/requests", &[("Cookie", &member_cookie)])
        .text();
    assert!(
        after_unvote.contains(r#"name="action" value="upvote""#),
        "removing upvote via SSR form must reset button action to upvote"
    );
    let key_form = format!("csrf_token={csrf}&name=Scoped+Audit+Key&scopes=public%3Aread&scopes=vault%3Aread");
    let minted = http_request(
        &srv.base_url,
        "POST",
        "/account/api-keys",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &member_cookie),
        ],
        Some(key_form.as_bytes()),
    )
    .unwrap();
    assert_eq!(minted.status, 200);
    let minted_html = minted.text();
    assert!(minted_html.contains(r#"class="key-scopes""#));
    assert!(minted_html.contains(r#"<span class="pill">vault:read</span>"#));

    let acct_ja = srv
        .get_with_headers("/account?lang=ja", &[("Cookie", &member_cookie)])
        .text();
    assert!(acct_ja.contains("個人用 API キー"));
    assert!(acct_ja.contains("ログアウト"));
    let acct_zh = srv
        .get_with_headers("/account?lang=zh-Hans", &[("Cookie", &member_cookie)])
        .text();
    assert!(acct_zh.contains("个人 API 密钥"));
    assert!(acct_zh.contains("退出登录"));

    // 7. 401 HTML error page exposes a Sign in CTA
    let unauth_vote = http_request(
        &srv.base_url,
        "POST",
        "/requests/nonexistent/vote",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html"),
        ],
        Some(b"csrf_token=stale"),
    )
    .unwrap();
    assert_eq!(unauth_vote.status, 401);
    assert!(unauth_vote.text().contains(r#"href="/login""#));

    // 8. Double POST /logout (already signed out) clears cookie & redirects 303 cleanly (same-origin),
    //    while cross-origin POST /logout is still rejected 403.
    let logout_form = format!("csrf_token={csrf}");
    let first_logout = http_request(
        &srv.base_url,
        "POST",
        "/logout",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &member_cookie),
        ],
        Some(logout_form.as_bytes()),
    )
    .unwrap();
    assert_eq!(first_logout.status, 303);

    let second_logout = http_request(
        &srv.base_url,
        "POST",
        "/logout",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Cookie", &member_cookie),
        ],
        Some(logout_form.as_bytes()),
    )
    .unwrap();
    assert_eq!(second_logout.status, 303);
    assert_eq!(second_logout.header("location"), Some("/"));
    assert!(second_logout
        .header("set-cookie")
        .unwrap()
        .contains("Max-Age=0"));

    let cross_origin_logout = http_request(
        &srv.base_url,
        "POST",
        "/logout",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Origin", "https://evil.example"),
        ],
        Some(b"csrf_token=anything"),
    )
    .unwrap();
    assert_eq!(cross_origin_logout.status, 403);
}

#[test]
fn zh_hans_term_and_counter_cards_omit_romaji_and_english_fallbacks() {
    let srv = TestServer::start();

    // 1. Guide page "Words to know" in zh-Hans keeps kana reading & Chinese meaning,
    //    omitting romaji and English counter-phrase fallbacks.
    let guide_zh = srv
        .get("/guides/residence-card-renewal-parent-family-proxy-kanto?lang=zh-Hans")
        .text();
    assert!(guide_zh.contains("永住者"));
    assert!(guide_zh.contains("ざいりゅうかーどのゆうこうきかんのこうしんしんせい"));
    assert!(!guide_zh.contains("zairyu card"));
    assert!(!guide_zh.contains(r#"class="term-phrase-en""#));
    assert!(!guide_zh.contains("I would like to apply as a proxy"));

    // 2. Opened Counter card in zh-Hans resolves localized Chinese term explanation,
    //    keeping kana reading while omitting romaji and English fallbacks.
    let counter_zh = srv
        .get("/counter/residence-card-renewal-parent-family-proxy-kanto/0?lang=zh-Hans")
        .text();
    assert!(counter_zh.contains("永住者"));
    assert!(counter_zh.contains("ざいりゅうかーどのゆうこうきかんのこうしんしんせい"));
    assert!(!counter_zh.contains(r#"class="counter-ref-romaji""#));
    assert!(!counter_zh.contains("zairyu card"));
    assert!(!counter_zh.contains("Residence Card validity renewal"));
    assert!(!counter_zh.contains("I would like to apply as a proxy"));

    // 3. Opened Counter card in English retains romaji & English phrase reference.
    let counter_en = srv
        .get("/counter/residence-card-renewal-parent-family-proxy-kanto/0?lang=en")
        .text();
    assert!(counter_en.contains(r#"class="counter-ref-romaji""#));
    assert!(counter_en.contains("I would like to apply as a proxy"));

    // 4. Phrasebook in zh-Hans omits romaji and English counter-phrase fallbacks.
    let phrases_zh = srv.get("/phrases?q=%E6%8A%BC%E9%87%91&lang=zh-Hans").text();
    assert!(!phrases_zh.contains(r#"class="term-phrase-en""#));
    assert!(!phrases_zh.contains("shikikin"));

    // 5. Counter packets and Mail Decoder in zh-Hans omit romaji and English fallbacks.
    let packet_zh = srv
        .get("/packets/moving-in-ward-office?lang=zh-Hans")
        .text();
    assert!(!packet_zh.contains(r#"class="phrase-romaji""#));

    let mail_zh = srv
        .get("/tools/mail-decoder?doc=missed-delivery-fuzaihyo&lang=zh-Hans")
        .text();
    assert!(!mail_zh.contains(r#"class="phrase-romaji""#));
    assert!(!mail_zh.contains("gofuzai renrakuhyo"));
}

#[test]
fn tools_index_no_badge_clutter_and_compact_comma_calculators() {
    let srv = TestServer::start();

    // 1. /tools index cards drop noisy jargon/internal-count badge pills
    let tools_html = srv.get("/tools").text();
    assert!(!tools_html.contains("tool-badges"));
    for noisy in ["70 / 80 pts", "11 situations", "Art. 46 audit", "47 meds"] {
        assert!(
            !tools_html.contains(noisy),
            "/tools should not display noisy badge pill '{noisy}'"
        );
    }

    // 2. /tools/pr-points uses compact pill groups, 4-col numeric row, compact bonus grid, and comma yen input
    let pr_init = srv.get("/tools/pr-points").text();
    assert!(pr_init.contains("choice-pill-group"));
    assert!(pr_init.contains("field-row-4"));
    assert!(pr_init.contains("calc-check-grid"));
    assert!(pr_init.contains("input-yen"));
    assert!(pr_init.contains(r#"value="9,000,000""#));

    // 3. Comma-formatted yen submissions work across PR points, Take-Home, and Move-In Cost
    let pr_post = http_request(
        &srv.base_url,
        "POST",
        "/tools/pr-points",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(b"track=technical&education=masters&age=32&work_years=7&annual_income_jpy=9%2C000%2C000&jlpt_level=N1"),
    )
    .unwrap();
    assert_eq!(pr_post.status, 200);
    let pr_post_html = pr_post.text();
    assert!(pr_post_html.contains("calc-workspace-split"));
    assert!(pr_post_html.contains(r#"value="9,000,000""#));

    let th_resp = srv.get("/tools/take-home?annual_gross_yen=8,000,000&prefecture=tokyo");
    assert_eq!(th_resp.status, 200);
    let th_html = th_resp.text();
    assert!(th_html.contains("calc-workspace-split"));
    assert!(th_html.contains(r#"value="8,000,000""#));

    let mi_resp = srv.get("/tools/movein-cost?monthly_rent_yen=150,000&management_fee_yen=10,000");
    assert_eq!(mi_resp.status, 200);
    let mi_html = mi_resp.text();
    assert!(mi_html.contains("calc-workspace-split"));
    assert!(mi_html.contains(r#"value="150,000""#));
    assert!(mi_html.contains(r#"value="10,000""#));

    // 4. Negative/invalid/underscore yen inputs render styled error banners and preserve sticky inputs across all calculators
    let th_bad = srv.get("/tools/take-home?annual_gross_yen=-500").text();
    assert!(th_bad.contains("error-summary"));
    assert!(th_bad.contains(r#"value="-500""#));

    let th_underscore = srv.get("/tools/take-home?annual_gross_yen=5_000_000").text();
    assert!(th_underscore.contains("error-summary"));
    assert!(th_underscore.contains(r#"value="5_000_000""#));

    for (path, payload, sticky_val) in [
        (
            "/tools/pr-points",
            "track=technical&education=bachelors&age=32&work_years=7&annual_income_jpy=-500&jlpt_level=none",
            r#"value="-500""#,
        ),
        (
            "/tools/tax-residency",
            "years_in_japan_last_10_years=4&visa_table=table_1&overseas_assets_jpy=6000%E4%B8%87%E5%86%86",
            "6000万円",
        ),
        (
            "/tools/moveout-cost",
            "years_lived=4&claimed_wallpaper_jpy=abc",
            r#"value="abc""#,
        ),
        (
            "/tools/loan-finder",
            "purpose=house_buy&visa_status=work_visa_3plus&japanese_ability=english_needed&loan_amount_jpy=-100",
            r#"value="-100""#,
        ),
    ] {
        let resp = http_request(
            &srv.base_url,
            "POST",
            path,
            &[("Content-Type", "application/x-www-form-urlencoded")],
            Some(payload.as_bytes()),
        )
        .unwrap();
        assert_eq!(resp.status, 200, "{path} should render HTML error banner");
        let html = resp.text();
        assert!(html.contains("error-summary"), "{path} must reject invalid yen input");
        assert!(html.contains(sticky_val), "{path} must preserve sticky invalid input");
    }
}

#[test]
fn compact_footer_and_editorial_copy_hygiene() {
    let srv = TestServer::start();

    // 1. Compact 3-tier global footer renders across pages
    let home_html = srv.get("/").text();
    for cls in ["footer-main", "footer-meta", "footer-prefs", "footer-about", "footer-dev"] {
        assert!(home_html.contains(cls), "Missing compact footer class '{cls}'");
    }

    // 2. Conversational/defensive filler does not appear across EN routes
    for path in [
        "/",
        "/tools",
        "/scam-check",
        "/tools/pr-points",
        "/tools/take-home",
        "/tools/movein-cost",
        "/tools/form-helper",
        "/checklist",
    ] {
        let html = srv.get(path).text();
        for slop in [
            "It takes about 2 minutes",
            "nothing you type is saved",
            "Nothing you enter is saved",
            "5 scariest",
            "Bookmark the URL after calculating",
        ] {
            assert!(!html.contains(slop), "Found unwanted filler '{slop}' on {path}");
        }
    }

    // 3. Localized JA / zh-Hans routes also omit duration/storage filler
    for path in ["/scam-check?lang=ja", "/tools?lang=ja"] {
        let html = srv.get(path).text();
        for slop in ["約2分", "入力内容は保存されません", "入力データは一切保存されません"] {
            assert!(!html.contains(slop), "Found unwanted JA filler '{slop}' on {path}");
        }
    }
    for path in ["/scam-check?lang=zh-Hans", "/tools?lang=zh-Hans"] {
        let html = srv.get(path).text();
        for slop in ["约需 2 分钟", "所有输入均不会保存"] {
            assert!(!html.contains(slop), "Found unwanted zh-Hans filler '{slop}' on {path}");
        }
    }
}
