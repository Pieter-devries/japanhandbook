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

    // Filtering by kind=annual must not zero out life_event_count or shrink all_kind_count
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

    // 3. Inline /guides?q=... filter uses shared search engine across HTML & Markdown and localizes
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
    assert!(fh_html.contains("wareki-card") && fh_html.contains("wareki-forms"));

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

    // 6. /account displays granted API key scopes and localizes for JA & zh-Hans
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

    // 8. Double POST /logout (already signed out) clears cookie & redirects 303 (same-origin),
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

#[test]
fn pr2_calculators_a11y_seo_and_empty_inputs() {
    let srv = TestServer::start();

    // C01: Move-out flooring cause toggle (normal_wear = ¥0 fair vs tenant_fault = 100% ceiling pending m² invoice) + SSR radio buttons
    let mo_ssr = srv.get("/tools/moveout-cost").text();
    assert!(
        mo_ssr.contains(r#"name="flooring_damage_cause" value="normal_wear""#)
            && mo_ssr.contains(r#"name="flooring_damage_cause" value="tenant_fault""#),
        "Move-out SSR must expose flooring_damage_cause radio options"
    );
    let mo_normal = srv
        .json(
            "POST",
            "/api/v1/tools/moveout-cost",
            &[],
            Some(&json!({
                "years_lived": 4,
                "claimed_flooring_jpy": 80_000,
                "flooring_damage_cause": "normal_wear"
            })),
        )
        .json()
        .unwrap();
    assert_eq!(mo_normal["estimated_fair_tenant_share_jpy"], 0);
    assert_eq!(mo_normal["line_items"][0]["estimated_fair_jpy"], 0);

    let mo_fault = srv
        .json(
            "POST",
            "/api/v1/tools/moveout-cost",
            &[],
            Some(&json!({
                "years_lived": 4,
                "claimed_flooring_jpy": 80_000,
                "flooring_damage_cause": "tenant_fault"
            })),
        )
        .json()
        .unwrap();
    assert_eq!(mo_fault["estimated_fair_tenant_share_jpy"], 80_000);
    let floor_rule = mo_fault["line_items"][0]["rule_explanation"]
        .as_str()
        .unwrap_or("");
    assert!(
        floor_rule.contains("worst-case ceiling") && floor_rule.contains("m²"),
        "Expected 100% ceiling explanation pending itemized m² invoice, got: {floor_rule}"
    );

    // C02: Empty Scam Check returns insufficient_data + neutral verdict-elevated banner (never "Looking clear")
    let empty_scam_api = srv.json("POST", "/api/v1/scam-check/analyze", &[], Some(&json!({})));
    assert_eq!(empty_scam_api.status, 200);
    assert_eq!(
        empty_scam_api.json().unwrap()["risk_level"],
        "insufficient_data"
    );
    let empty_scam_ssr = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html"),
        ],
        Some(b""),
    )
    .unwrap();
    assert_eq!(empty_scam_ssr.status, 200);
    let scam_html = empty_scam_ssr.text();
    assert!(scam_html.contains("More details needed"));
    assert!(scam_html.contains("verdict-elevated"));
    assert!(!scam_html.contains("Looking clear"));
    assert!(!scam_html.contains("verdict-insufficient_data"));

    // C03: Tax residency non-resident & zero-year Table 2 branches report clear non-triggered OAR & Exit Tax guidance
    let nonres_tax = srv
        .json(
            "POST",
            "/api/v1/tools/tax-residency",
            &[],
            Some(&json!({
                "currently_living_in_japan": false,
                "years_in_japan_last_10_years": 0,
                "visa_table": "table_2",
                "overseas_assets_jpy": 60_000_000,
                "exit_tax_securities_jpy": 120_000_000
            })),
        )
        .json()
        .unwrap();
    assert_eq!(nonres_tax["residency_status"], "non_resident");
    assert_eq!(nonres_tax["overseas_asset_report"]["required"], false);
    assert!(nonres_tax["overseas_asset_report"]["detail"]
        .as_str()
        .unwrap()
        .contains("Not required while you are a Non-Resident"));
    assert!(nonres_tax["exit_tax"]["detail"]
        .as_str()
        .unwrap()
        .contains("NOT APPLICABLE WHILE NON-RESIDENT"));

    let zero_yr_resident = srv
        .json(
            "POST",
            "/api/v1/tools/tax-residency",
            &[],
            Some(&json!({
                "years_in_japan_last_10_years": 0,
                "visa_table": "table_2",
                "overseas_assets_jpy": 60_000_000,
                "exit_tax_securities_jpy": 120_000_000
            })),
        )
        .json()
        .unwrap();
    assert_eq!(zero_yr_resident["residency_status"], "non_permanent_resident");
    assert_eq!(zero_yr_resident["overseas_asset_report"]["required"], false);
    assert_eq!(zero_yr_resident["exit_tax"]["at_risk"], false);

    // C04: Extreme/negative calculator & scam-check inputs return clean 400 validation errors
    for (path, payload) in [
        (
            "/api/v1/tools/loan-finder",
            json!({"purpose": "house_buy", "visa_status": "pr", "term_years": 999}),
        ),
        (
            "/api/v1/tools/loan-finder",
            json!({"purpose": "house_buy", "visa_status": "pr", "quoted_apr_pct": 999.0}),
        ),
        (
            "/api/v1/tools/moveout-cost",
            json!({"months_lived": 10_000, "claimed_wallpaper_jpy": 50_000}),
        ),
        (
            "/api/v1/tools/pr-points",
            json!({"track": "technical", "annual_income_jpy": -100}),
        ),
        (
            "/api/v1/scam-check/analyze",
            json!({"category": "exterior_gaiko", "quoted_total_jpy": 9_999_999_999_999_u64}),
        ),
    ] {
        let resp = srv.json("POST", path, &[], Some(&payload));
        assert_eq!(resp.status, 400, "Expected 400 for {path} {payload}: {}", resp.text());
    }

    // P02: Public GET query preservation (<=512B), stripped stale lang/city, private noindex isolation, open-redirect guard
    let guides_q_html = srv.get("/guides?q=visa&lang=en").text();
    assert!(
        guides_q_html.contains("next=%2Fguides%3Fq%3Dvisa"),
        "Expected query param preserved in set-lang link and lang stripped"
    );
    let set_lang_redir = srv.get("/set-lang?lang=ja&next=%2Fguides%3Fq%3Dvisa%26lang%3Den");
    assert_eq!(set_lang_redir.status, 302);
    assert_eq!(
        set_lang_redir.header("location"),
        Some("/guides?q=visa")
    );
    let set_city_redir =
        srv.get("/set-city?city=setagaya-ku&next=%2Ftools%2Ftake-home%3Fsalary%3D9000000%26city%3Dminato-ku");
    assert_eq!(set_city_redir.status, 302);
    assert_eq!(
        set_city_redir.header("location"),
        Some("/tools/take-home?salary=9000000")
    );
    let open_redir = srv.get("/set-lang?lang=ja&next=https%3A%2F%2Fevil.example%2Fphish");
    assert_eq!(open_redir.status, 302);
    assert_eq!(open_redir.header("location"), Some("/"));
    let huge_next = format!("/set-lang?lang=ja&next=%2Fguides%3Fq%3D{}", "a".repeat(520));
    let huge_redir = srv.get(&huge_next);
    assert_eq!(huge_redir.header("location"), Some("/"));
    let reset_html = srv.get("/reset-password?token=topsecret").text();
    assert!(!reset_html.contains("topsecret"));
    assert!(reset_html.contains(r#"content="noindex, nofollow""#));

    // P03 & P04 & P05: Localized dates + ISO datetime, localized ARIA/lang attrs, counter noindex, contrast tokens, unique SEO descriptions
    let guide_ja = srv
        .get("/guides/moving-living-kansai-osaka-kyoto-kobe?lang=ja")
        .text();
    assert!(guide_ja.contains(r#"itemprop="dateModified" datetime="202"#));
    assert!(guide_ja.contains("年") && guide_ja.contains("日"));
    assert!(guide_ja.contains(r#"aria-label="メイン""#));
    assert!(guide_ja.contains("暮らしのハンドブック"));
    let guide_en = srv.get("/guides/moving-living-kansai-osaka-kyoto-kobe").text();
    assert!(guide_en.contains(r#"<span lang="ja">日本生活ハンドブック</span>"#));
    let mi_en = srv.get("/tools/movein-cost").text();
    assert!(mi_en.contains(r#"<span lang="ja">敷金</span>"#));

    let guide_zh = srv
        .get("/guides/moving-living-kansai-osaka-kyoto-kobe?lang=zh-Hans")
        .text();
    assert!(guide_zh.contains("年") && guide_zh.contains("日"));
    assert!(guide_zh.contains(r#"aria-label="主菜单""#));

    let counter_en = srv.get("/counter/moving-living-kansai-osaka-kyoto-kobe/0").text();
    assert!(counter_en.contains(r#"<meta name="robots" content="noindex, nofollow" />"#));
    assert!(counter_en.contains(r#"class="counter-modal-actions" lang="en""#));

    let mut descriptions = std::collections::HashSet::new();
    for path in [
        "/",
        "/guides",
        "/guides/moving-living-kansai-osaka-kyoto-kobe",
        "/areas/setagaya-ku",
        "/packets/applying-for-daycare-hoikuen",
        "/tools/take-home",
        "/tools/loan-finder",
    ] {
        let html = srv.get(path).text();
        let marker = r#"<meta name="description" content=""#;
        let start = html
            .find(marker)
            .map(|i| i + marker.len())
            .unwrap_or_else(|| panic!("Missing meta description on {path}"));
        let end = html[start..].find('"').unwrap() + start;
        let desc = &html[start..end];
        assert!(
            descriptions.insert(desc.to_string()),
            "Duplicate meta description on {path}: {desc}"
        );
    }

    // P08: Contrast tokens + heading level alignment on compare cards
    let tokens_css = include_str!("../web/tokens.css");
    assert!(tokens_css
        .lines()
        .any(|l| l.contains("--ink-muted") && l.contains("#615c54")));
    assert!(tokens_css
        .lines()
        .any(|l| l.contains("--accent-vermilion") && l.contains("#b03425")));
    assert!(tokens_css
        .lines()
        .any(|l| l.contains("--text-tab") && l.contains("0.75rem")));

    // P10: GET with ?lang=ja only does not auto-render #result; empty POST required fields show validation error + empty input
    let take_home_lang_only = srv.get("/tools/take-home?lang=ja").text();
    assert!(
        !take_home_lang_only.contains(r#"id="result""#),
        "GET /tools/take-home?lang=ja must not auto-compute sample results"
    );
    let take_home_empty = http_request(
        &srv.base_url,
        "POST",
        "/tools/take-home",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html"),
        ],
        Some(b"annual_gross_yen=&prefecture=tokyo"),
    )
    .unwrap();
    assert_eq!(take_home_empty.status, 200);
    let th_empty_html = take_home_empty.text();
    assert!(th_empty_html.contains("Please check your entries"));
    assert!(!th_empty_html.contains(r#"id="result""#));
    assert!(th_empty_html.contains(r#"id="th-gross" name="annual_gross_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="""#));

    // Review parity fixes:
    // (1) Step-2 empty Scam Check submission yields insufficient_data ("More details needed")
    let step2_empty = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html"),
        ],
        Some(b"situation=big-quote&category=exterior_gaiko"),
    )
    .unwrap()
    .text();
    assert!(step2_empty.contains("More details needed"));
    assert!(!step2_empty.contains("No matched patterns"));

    // (2) Malformed/negative numeric input in SSR Scam Check renders inline validation error
    let step2_bad_num = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html"),
        ],
        Some(b"situation=big-quote&category=exterior_gaiko&quoted_total_jpy=-500"),
    )
    .unwrap()
    .text();
    assert!(
        step2_bad_num.contains(r#"role="alert""#),
        "Negative scam quote in SSR form must trigger inline validation alert: {step2_bad_num}"
    );

    // (3) Furusato preserves saved city cookie on ?lang=ja / ?mode=gensen and preserves cleared inputs on error
    let furu_ja_cookie = srv
        .get_with_headers(
            "/tools/furusato?lang=ja",
            &[("Cookie", "jp_city=kamakura-shi")],
        )
        .text();
    assert!(furu_ja_cookie.contains(r#"<option value="kanagawa" selected>"#));
    assert!(!furu_ja_cookie.contains(r#"id="result""#));

    let furu_empty_quick = http_request(
        &srv.base_url,
        "POST",
        "/tools/furusato",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html"),
        ],
        Some(b"mode=quick&annual_salary_yen=&prefecture=tokyo"),
    )
    .unwrap()
    .text();
    assert!(furu_empty_quick.contains(r#"name="annual_salary_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="""#));
    assert!(!furu_empty_quick.contains(r#"value="7,500,000""#));

    let furu_empty_gensen = http_request(
        &srv.base_url,
        "POST",
        "/tools/furusato",
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html"),
        ],
        Some(b"mode=gensen&slip_gross_yen=&slip_after_earned_yen=&slip_total_deductions_yen=&slip_mortgage_credit_yen="),
    )
    .unwrap()
    .text();
    assert!(furu_empty_gensen.contains(r#"id="fn-box2" name="slip_after_earned_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="""#));
    assert!(!furu_empty_gensen.contains(r#"value="7,550,000""#));

    // (4) Cleared required fields on pr-points, tax-residency, and moveout-cost reject empty strings
    for (path, body, needle) in [
        (
            "/tools/pr-points",
            b"track=technical&education=masters&age=32&work_years=7&annual_income_jpy=".as_slice(),
            r#"id="pr-income" name="annual_income_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="""#,
        ),
        (
            "/tools/tax-residency",
            b"years_in_japan_last_10_years=&visa_table=table_1".as_slice(),
            r#"id="tax-years" name="years_in_japan_last_10_years" type="number" min="0" max="10" step="any" value="""#,
        ),
        (
            "/tools/moveout-cost",
            b"years_lived=&claimed_flooring_jpy=50000".as_slice(),
            r#"id="mo-years" name="years_lived" type="number" min="0" max="40" step="any" value="""#,
        ),
    ] {
        let html = http_request(
            &srv.base_url,
            "POST",
            path,
            &[
                ("Content-Type", "application/x-www-form-urlencoded"),
                ("Accept", "text/html"),
            ],
            Some(body),
        )
        .unwrap()
        .text();
        assert!(html.contains("Please check your entries"), "{path} missing error banner");
        assert!(!html.contains(r#"id="result""#), "{path} must not auto-compute when required input cleared");
        assert!(html.contains(needle), "{path} must preserve empty field: {needle}");
    }

    // (5) Percent-encoded lang key stripped on preference redirect
    let enc_lang_redir =
        srv.get("/set-lang?lang=ja&next=%2Fguides%3Fq%3Dvisa%26%256cang%3Den");
    assert_eq!(enc_lang_redir.status, 302);
    assert_eq!(enc_lang_redir.header("location"), Some("/guides?q=visa"));
}

#[test]
fn pr3_tool_i18n_and_about_page() {
    let srv = TestServer::start();

    // P06: /about localized in EN/JA/zh-Hans, footer links, zero PII/JS, and sitemap hreflang
    for (path, title_needle, footer_home_needle) in [
        (
            "/about",
            "About, editorial policy &amp; contact",
            "About &amp; policy",
        ),
        (
            "/about?lang=ja",
            "このサイトについて・編集方針と連絡先",
            "このサイトについて",
        ),
        (
            "/about?lang=zh-Hans",
            "关于本站与编辑规范",
            "关于与编辑规范",
        ),
    ] {
        let resp = srv.get(path);
        assert_eq!(resp.status, 200, "Expected 200 on {path}");
        let csp = resp
            .header("content-security-policy")
            .unwrap_or_default();
        assert!(csp.contains("script-src 'none'"), "Missing strict CSP on {path}");
        let html = resp.text();
        assert!(html.contains(title_needle), "Missing localized title on {path}");
        assert!(html.contains("hello@japanhandbook.jp"));
        assert!(html.contains(r#"href="/contribute""#));
        assert!(html.contains(r#"href="/requests""#));
        assert!(html.contains(r#"href="/.well-known/security.txt""#));
        assert!(!html.contains("<script"));
        assert!(!html.contains("style="));
        assert!(!html.to_ascii_lowercase().contains("pieter"));
        assert!(
            html.contains(&format!(r#"<a href="/about">{footer_home_needle}</a>"#)),
            "Footer link label mismatch on {path}"
        );
    }

    let sitemap = srv.get("/sitemap.xml");
    assert_eq!(sitemap.status, 200);
    let sm_xml = sitemap.text();
    assert!(sm_xml.contains("<loc>https://japanhandbook.jp/about</loc>"));
    assert!(sm_xml.contains(r#"href="https://japanhandbook.jp/about?lang=ja""#));
    assert!(sm_xml.contains(r#"href="https://japanhandbook.jp/about?lang=zh-Hans""#));

    // P01: Tool UI localization (JA & zh-Hans) + valid HTML <option> + localized results
    let th_ja_get = srv.get("/tools/take-home?lang=ja").text();
    assert!(th_ja_get.contains("額面年収（円）"));
    assert!(th_ja_get.contains("青色申告特別控除・e-Tax（個人事業主）"));
    assert!(th_ja_get.contains("40〜64歳（介護保険料を加算）"));
    assert!(!th_ja_get.contains(r#"<option value="true"><span"#));
    assert!(th_ja_get.contains("青色申告"));

    let post_with_lang = |path: &str, cookie: &str, body: &[u8]| {
        http_request(
            &srv.base_url,
            "POST",
            path,
            &[
                ("Content-Type", "application/x-www-form-urlencoded"),
                ("Accept", "text/html"),
                ("Cookie", cookie),
            ],
            Some(body),
        )
        .unwrap()
        .text()
    };

    let th_ja_post = post_with_lang(
        "/tools/take-home",
        "jp_lang=ja",
        b"annual_gross_yen=6000000&prefecture=tokyo&employment_mode=employee",
    );
    assert!(th_ja_post.contains("手取り給与の試算"));
    assert!(th_ja_post.contains("税金・社会保険料の年額および月額内訳"));
    assert!(th_ja_post.contains("ふるさと納税の寄附上限額（目安）"));
    assert!(th_ja_post.contains("入力を編集"));
    assert!(!th_ja_post.contains("Annual &amp; monthly tax and insurance breakdown"));

    let mi_ja_get = srv.get("/tools/movein-cost?lang=ja").text();
    assert!(mi_ja_get.contains("月額賃料（家賃・円）"));
    let mi_zh_post = post_with_lang(
        "/tools/movein-cost",
        "jp_lang=zh-Hans",
        b"monthly_rent_yen=120000&management_fee_yen=8000&lease_type=standard",
    );
    assert!(mi_zh_post.contains("初期资金构成比例（可退押金、预付房租与不可退费用）"));
    assert!(mi_zh_post.contains("可退还押金"));
    assert!(mi_zh_post.contains("不可退杂费总计"));
    assert!(!mi_zh_post.contains(" vs "));

    let pr_ja_get = srv.get("/tools/pr-points?lang=ja").text();
    assert!(pr_ja_get.contains("申請区分（専門分野）"));
    let pr_ja_post = post_with_lang(
        "/tools/pr-points",
        "jp_lang=ja",
        b"track=technical&education=masters&age=32&work_years=7&annual_income_jpy=9000000",
    );
    assert!(pr_ja_post.contains("試算結果"));
    assert!(pr_ja_post.contains("内訳"));
    assert!(pr_ja_post.contains("点"));
    assert!(!pr_ja_post.contains(">Your estimate<"));

    let tax_ja_get = srv.get("/tools/tax-residency?lang=ja").text();
    assert!(tax_ja_get.contains("過去10年間の日本居住年数（合計）"));

    let mo_ja_get = srv.get("/tools/moveout-cost?lang=ja").text();
    assert!(mo_ja_get.contains("居住年数"));
    let mo_ja_post = post_with_lang(
        "/tools/moveout-cost",
        "jp_lang=ja",
        b"years_lived=4&claimed_wallpaper_jpy=120000",
    );
    assert!(mo_ja_post.contains("適正額の目安:"));

    let lf_ja_get = srv.get("/tools/loan-finder?lang=ja").text();
    assert!(lf_ja_get.contains("ご希望のローン種別"));
    let lf_ja_post = post_with_lang(
        "/tools/loan-finder",
        "jp_lang=ja",
        b"purpose=house_buy&visa_status=work_visa_3plus&japanese_ability=english_needed&loan_amount_jpy=50000000&term_years=35&quoted_apr_pct=2.8",
    );
    assert!(lf_ja_post.contains("毎月返済額と総利息額の比較"));
    assert!(lf_ja_post.contains("検証済み金融機関と審査条件"));
    assert!(lf_ja_post.contains("公的機関・公式出典"));
    assert!(lf_ja_post.contains("確認日"));

    let scam_ja_step1 = srv.get("/scam-check?lang=ja").text();
    assert!(scam_ja_step1.contains("リフォームや外構工事で高額な見積もりを受け取った"));
    let scam_ja_step2 = srv.get("/scam-check?situation=big-quote&lang=ja").text();
    assert!(scam_ja_step2.contains("当てはまるものをすべて選択してください。"));
    assert!(scam_ja_step2.contains("診断結果を見る"));

    let scam_ja_empty = post_with_lang(
        "/scam-check",
        "jp_lang=ja",
        b"situation=describe&notes=",
    );
    assert!(scam_ja_empty.contains("起きた状況を1〜2文で入力するか"));
    let scam_zh_empty = post_with_lang(
        "/scam-check",
        "jp_lang=zh-Hans",
        b"situation=describe&notes=",
    );
    assert!(scam_zh_empty.contains(r#"role="alert""#));
    assert!(!scam_zh_empty.contains("Please write a sentence"));

    let scam_ja_res = post_with_lang(
        "/scam-check",
        "jp_lang=ja",
        b"situation=big-quote&category=exterior_gaiko&signal=same_day_sign_pressure",
    );
    assert!(scam_ja_res.contains("今すぐ取るべき対応"));
    assert!(scam_ja_res.contains("公的な相談窓口"));
    assert!(scam_ja_res.contains("消費者ホットライン（局番なし188）"));
    assert!(scam_ja_res.contains("別の内容を診断する"));
    assert!(!scam_ja_res.contains(">Official sources<"));

    // Review fixes verification:
    // (a) /about En wraps 個人番号 in <span lang="ja">
    let about_en_html = srv.get("/about").text();
    assert!(about_en_html.contains(r#"<span lang="ja">個人番号</span>"#));

    // (b) scam step2 resign / job-offer wrap Japanese terms in <span lang="ja"> for en & zh-Hans
    let resign_zh = srv.get("/scam-check?situation=resign&lang=zh-Hans").text();
    assert!(resign_zh.contains(r#"<span lang="ja">退職届</span>"#));
    let job_zh = srv.get("/scam-check?situation=job-offer&lang=zh-Hans").text();
    assert!(job_zh.contains(r#"<span lang="ja">内定</span>"#));
    assert!(job_zh.contains(r#"<span lang="ja">試用期間</span>"#));

    // (c) cooling-off follow-up preserves space after period in ja/zh-Hans
    let dk_ja_res = post_with_lang(
        "/scam-check",
        "jp_lang=ja",
        b"situation=door-knock&category=door_to_door_inspection&sales_channel=door_to_door&signed_status=within_8_days&signal=unsolicited_free_inspection",
    );
    assert!(dk_ja_res.contains(" 8日以内に該当するため"));
    assert!(!dk_ja_res.contains(".8日以内"));

    // (d) movein-cost zh-Hans omits extra space after '：' and localizes red flag pill
    let mi_zh_flag_post = post_with_lang(
        "/tools/movein-cost",
        "jp_lang=zh-Hans",
        b"monthly_rent_yen=120000&brokerage_months=1.1&brokerage_consent_before_listing=false&lease_type=standard&monthly_net_income_yen=300000",
    );
    assert!(mi_zh_flag_post.contains("："));
    assert!(!mi_zh_flag_post.contains("</strong> 您的"));
    assert!(mi_zh_flag_post.contains("需重点处理") || mi_zh_flag_post.contains("建议确认"));
}

#[test]
fn mobile_search_forms_omit_datalist_while_preserving_desktop_autocomplete() {
    let srv = TestServer::start();

    let handbook_css = include_str!("../web/handbook.css");
    assert!(
        handbook_css.contains(".header-search.search-desktop-only,")
            && handbook_css.contains(".search-input-wrap.search-desktop-only,")
            && handbook_css.contains(".guides-search-form.search-desktop-only"),
        "web/handbook.css must hide all datalist-backed search forms on touch/mobile viewports"
    );

    let media_768 = handbook_css
        .split("@media (hover: hover) and (pointer: fine) and (min-width: 768px)")
        .nth(1)
        .and_then(|s| s.split("@media").next())
        .expect("fine-pointer 768px media block");
    assert!(
        media_768.contains(".search-input-wrap.search-touch-only")
            && media_768.contains(".guides-search-form.search-touch-only")
            && media_768.contains("display: none;")
            && media_768.contains(".search-input-wrap.search-desktop-only")
            && media_768.contains(".guides-search-form.search-desktop-only")
            && media_768.contains("display: flex;"),
        "768px fine-pointer media block must hide touch-only and display desktop-only search forms"
    );

    let media_1160 = handbook_css
        .split("@media (hover: hover) and (pointer: fine) and (min-width: 1160px)")
        .nth(1)
        .and_then(|s| s.split('}').take(3).collect::<Vec<_>>().join("}").into())
        .expect("fine-pointer 1160px media block");
    assert!(
        media_1160.contains(".header-search.search-touch-only")
            && media_1160.contains("display: none;")
            && media_1160.contains(".header-search.search-desktop-only")
            && media_1160.contains("display: block;"),
        "1160px fine-pointer media block must swap .header-search touch/desktop forms"
    );

    for (path, expected_list) in [
        ("/", r#"list="jp-quick-suggest""#),
        ("/guides", r#"list="jp-quick-suggest""#),
        ("/tools/mail-decoder", r#"list="mail-suggest""#),
        ("/tools/medicine-checker", r#"list="med-suggest""#),
    ] {
        let resp = srv.get(path);
        assert_eq!(resp.status, 200, "{path} should return 200");
        assert!(
            resp.header("content-security-policy")
                .unwrap_or("")
                .contains("script-src 'none'"),
            "{path} must preserve strict zero-JS CSP"
        );
        let html = resp.text();
        assert!(!html.contains("<script"), "{path} must not contain <script");
        assert!(
            !html.contains("style=\""),
            "{path} must not contain inline style=\""
        );

        // Compact topbar search form (< 1160px) must never attach a native datalist
        let quick_search = html
            .split(r#"class="quick-prefs-search""#)
            .nth(1)
            .and_then(|s| s.split("</form>").next())
            .expect("quick-prefs-search form");
        assert!(
            !quick_search.contains("list="),
            "{path}: .quick-prefs-search must omit list= datalist attribute"
        );

        // Check every paired .search-touch-only and .search-desktop-only form on the page
        let touch_forms: Vec<&str> = html
            .split("search-touch-only")
            .skip(1)
            .filter_map(|s| s.split("</form>").next())
            .collect();
        let desktop_forms: Vec<&str> = html
            .split("search-desktop-only")
            .skip(1)
            .filter_map(|s| s.split("</form>").next())
            .collect();
        let expected_pairs = if path == "/" { 1 } else { 2 };
        assert_eq!(
            touch_forms.len(),
            expected_pairs,
            "{path}: expected {expected_pairs} .search-touch-only form(s)"
        );
        assert_eq!(
            desktop_forms.len(),
            expected_pairs,
            "{path}: expected {expected_pairs} .search-desktop-only form(s)"
        );
        for tf in &touch_forms {
            assert!(
                !tf.contains("list="),
                "{path}: .search-touch-only form must omit list="
            );
        }
        assert!(
            desktop_forms.iter().any(|df| df.contains(expected_list)),
            "{path}: .search-desktop-only forms must preserve {expected_list}"
        );
        if path != "/" {
            assert!(
                desktop_forms
                    .iter()
                    .any(|df| df.contains(r#"list="jp-quick-suggest""#)),
                "{path}: .header-search.search-desktop-only must preserve jp-quick-suggest"
            );
        }
    }

    // Verify query-state parity across paired /guides forms (hidden view, value, role=search, clear link)
    let guides_cards = srv.get("/guides?view=cards&q=visa").text();
    let touch_guides = guides_cards
        .split(r#"class="guides-search-form search-touch-only""#)
        .nth(1)
        .and_then(|s| s.split("</form>").next())
        .expect("touch guides search form");
    let desk_guides = guides_cards
        .split(r#"class="guides-search-form search-desktop-only""#)
        .nth(1)
        .and_then(|s| s.split("</form>").next())
        .expect("desktop guides search form");
    for form in [touch_guides, desk_guides] {
        assert!(form.contains(r#"role="search""#));
        assert!(form.contains(r#"name="view" value="cards""#));
        assert!(form.contains(r#"value="visa""#));
        assert!(form.contains(r#"href="/guides?view=cards""#));
    }
    assert!(!touch_guides.contains("list="));
    assert!(desk_guides.contains(r#"list="jp-quick-suggest""#));
}

#[test]
fn shiori_guide_and_tool_cards_differentiate_from_static_notices() {
    let srv = TestServer::start();
    let css = include_str!("../web/handbook.css");

    // 1. Pure-CSS Shiori (栞) bookmark ribbon, icon tiles, dashed amber notices, hover border, and print suppression
    let ribbon_block = css
        .split(".related-card::before,")
        .nth(1)
        .and_then(|s| s.split('}').next())
        .expect("Shiori ribbon CSS rule");
    assert!(
        ribbon_block.contains(".cta-card-guide::before")
            && ribbon_block.contains("clip-path: polygon(0 0, 100% 0, 100% 100%, 50% 74%, 0 100%);")
            && ribbon_block.contains("background: var(--accent-vermilion);"),
        "Shiori ribbon rule must style both .related-card::before and .cta-card-guide::before"
    );
    let related_arrow = css
        .split(".related-card::after {")
        .nth(1)
        .and_then(|s| s.split('}').next())
        .expect(".related-card::after rule");
    assert!(related_arrow.contains(r#"content: "\2192";"#));
    let cta_icon_block = css
        .split(".cta-card-icon {")
        .nth(1)
        .and_then(|s| s.split('}').next())
        .expect(".cta-card-icon rule");
    assert!(
        cta_icon_block.contains("background: var(--accent-indigo-soft);")
            && cta_icon_block.contains("color: var(--accent-indigo);")
    );
    let related_icon_block = css
        .split(".related-card-icon {")
        .nth(1)
        .and_then(|s| s.split('}').next())
        .expect(".related-card-icon rule");
    assert!(related_icon_block.contains("width: 13px;"));
    assert!(
        css.split(".notice-amber {")
            .nth(1)
            .and_then(|s| s.split('}').next())
            .is_some_and(|b| b.contains("border-style: dashed;")),
        ".notice-amber must use a dashed border to recede from interactive cards"
    );
    // Bounded @media print hide-rule check (first rule inside @media print sets display: none !important)
    let print_hide_rule = css
        .split("@media print {")
        .nth(1)
        .and_then(|s| s.split('}').next())
        .expect("@media print hide rule");
    assert!(
        print_hide_rule.contains(".related-card::before")
            && print_hide_rule.contains(".related-card::after")
            && print_hide_rule.contains(".cta-card-guide::before")
            && print_hide_rule.contains("display: none !important;"),
        "@media print must hide Shiori bookmark ribbons and arrows with display: none !important"
    );

    // 2. Verify live SSR pages render icon tiles on tool CTAs & book icons on guide cards under strict CSP
    for path in [
        "/tools/furusato?annual_gross_yen=6000000&marital_status=single",
        "/tools/take-home?annual_gross_yen=6000000",
        "/guides/ward-office-juminhyo-inkan-moving-kanto",
    ] {
        let resp = srv.get(path);
        assert_eq!(resp.status, 200, "{path} should return 200");
        assert!(
            resp.header("content-security-policy")
                .unwrap_or("")
                .contains("script-src 'none'"),
            "{path} must keep strict zero-JS CSP"
        );
        let html = resp.text();
        assert!(
            html.contains(r#"class="related-card-icon""#),
            "{path} must render open-book icon inside .related-card-topic"
        );
        if path.starts_with("/tools/") {
            assert!(
                html.contains(r#"class="cta-card-icon""#),
                "{path} must render .cta-card-icon tile on tool handoff cards"
            );
        }
    }

    // 3. Packet detail full-guide CTA receives the vermilion Shiori .cta-card-guide class & book icon
    let packet_resp = srv.get("/packets/moving-in-ward-office");
    assert_eq!(
        packet_resp.status, 200,
        "/packets/moving-in-ward-office should return 200"
    );
    assert!(
        packet_resp
            .header("content-security-policy")
            .unwrap_or("")
            .contains("script-src 'none'"),
        "packet detail must keep strict zero-JS CSP"
    );
    let packet_html = packet_resp.text();
    assert!(
        packet_html.contains(r#"class="cta-card cta-card-guide""#)
            && packet_html.contains(r#"class="cta-card-icon""#),
        "packet detail guide CTA must render .cta-card-guide with .cta-card-icon"
    );
}

#[test]
fn region_agnostic_ui_omits_hardcoded_kanto_copy() {
    let srv = TestServer::start();
    let forbidden = [
        "関東に住む",
        "関東エリアの実務事例",
        "関東へ引っ越したばかり",
        "関東エリア一覧へ戻る",
        "関東ガイド全体",
        "関東各自治体の役所",
        "Just moved to Kanto",
        "Real examples from Kanto",
        "All Kanto areas",
        "关东地区实务案例",
        "刚搬到关东",
        "面向关东与关西地区",
        "（）",
        "（品川区・）",
        "市区市",
    ];
    for path in [
        "/",
        "/?lang=ja",
        "/?lang=zh-Hans",
        "/areas",
        "/areas/compare",
        "/areas/compare?lang=ja",
        "/areas/compare?lang=zh-Hans",
        "/phrases",
        "/phrases?lang=ja",
        "/phrases?lang=zh-Hans",
        "/checklist",
        "/checklist?lang=ja",
        "/checklist?lang=zh-Hans",
        "/tools",
        "/tools/take-home",
        "/guides",
        "/guides?lang=ja",
        "/guides?lang=zh-Hans",
        "/developers",
        "/llms.txt",
        "/openapi.json",
        "/guides/medications-prescriptions-adhd-controlled-drugs-kanto?lang=zh-Hans",
        "/guides/residence-card-renewal-parent-family-proxy-kanto?lang=zh-Hans",
        "/packets/applying-for-daycare-hoikuen?lang=zh-Hans",
    ] {
        let resp = srv.get(path);
        assert_eq!(resp.status, 200, "{path} should return 200");
        let html = resp.text();
        for phrase in forbidden {
            assert!(
                !html.contains(phrase),
                "{path} should not contain hardcoded regional copy {phrase:?}"
            );
        }
    }
}

#[test]
fn hub_pages_render_seamless_stationery_hanko_and_strict_zero_js_hygiene() {
    let srv = TestServer::start();
    let css = include_str!("../web/handbook.css");
    let mut defined = std::collections::HashSet::new();
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || bytes[end] == b'-'
                    || bytes[end] == b'_')
            {
                end += 1;
            }
            defined.insert(css[start..end].to_string());
            i = end;
            continue;
        }
        i += 1;
    }

    let check_hygiene = |path: &str, html: &str| {
        assert!(
            !html.contains("<script"),
            "{path} must never emit <script> tags"
        );
        assert!(
            !html.contains(r#"style=""#),
            "{path} must never emit inline style attributes"
        );
        let mut rest = html;
        while let Some(pos) = rest.find(r#"class=""#) {
            let after = &rest[pos + 7..];
            let Some(end) = after.find('"') else { break };
            for cls in after[..end].split_whitespace() {
                assert!(
                    defined.contains(cls),
                    "{path}: CSS class `{cls}` is missing from web/handbook.css"
                );
            }
            rest = &after[end + 1..];
        }
    };

    for lang_qs in ["", "?lang=ja", "?lang=zh-Hans"] {
        for theme_qs in ["", "theme=dark"] {
            let sep = if lang_qs.is_empty() { "?" } else { "&" };
            let qs = if theme_qs.is_empty() {
                lang_qs.to_string()
            } else {
                format!("{lang_qs}{sep}{theme_qs}")
            };

            let tools_path = format!("/tools{qs}");
            let tools_resp = srv.get(&tools_path);
            assert_eq!(tools_resp.status, 200, "{tools_path} must return 200");
            assert!(tools_resp
                .header("content-security-policy")
                .unwrap_or("")
                .contains("script-src 'none'"));
            let tools_html = tools_resp.text();
            check_hygiene(&tools_path, &tools_html);
            if theme_qs == "theme=dark" {
                assert!(
                    tools_html.contains(r#"data-theme="dark""#),
                    "{tools_path} must activate dark theme attribute"
                );
            }
            assert!(tools_html.contains(r#"class="page-jump-links""#));
            assert!(tools_html.contains(r##"href="#tools-money""##));
            assert!(tools_html.contains(r##"href="#tools-health""##));
            assert!(tools_html.contains(r##"href="#tools-plan""##));
            assert!(tools_html.contains(r#"class="stationery-head""#));
            assert!(tools_html.contains(r#"class="ink-glyph""#));
            assert!(tools_html.contains(r#"class="stationery-hanko""#));
            assert_eq!(
                tools_html.matches(r#"class="tool-card""#).count(),
                15,
                "{tools_path} must render all 15 tool cards"
            );

            let home_path = format!("/{qs}");
            let home_html = srv.get(&home_path).text();
            check_hygiene(&home_path, &home_html);
            assert!(home_html.contains(r#"class="stationery-head""#));
            assert!(home_html.contains(r#"class="stationery-icon""#));
            assert!(home_html.contains(r#"class="stationery-hanko""#));

            let guides_cards_path = if qs.is_empty() {
                "/guides?view=cards".to_string()
            } else {
                format!("/guides?view=cards&{}", &qs[1..])
            };
            let guides_cards_html = srv.get(&guides_cards_path).text();
            check_hygiene(&guides_cards_path, &guides_cards_html);
            assert!(guides_cards_html.contains(r#"class="guide-card""#));
            assert!(guides_cards_html.contains(r#"class="guide-card-head""#));
            assert!(guides_cards_html.contains(r#"class="stationery-icon""#));

            let topic_path = format!("/topics/finance{qs}");
            let topic_html = srv.get(&topic_path).text();
            check_hygiene(&topic_path, &topic_html);
            assert!(topic_html.contains(r#"class="topic-header-mark""#));
            assert!(topic_html.contains(r#"class="stationery-hanko""#));

            let areas_path = format!("/areas{qs}");
            let areas_html = srv.get(&areas_path).text();
            check_hygiene(&areas_path, &areas_html);
            assert!(areas_html.contains(r#"class="stationery-head""#));
            assert!(areas_html.contains(r#"class="ink-glyph""#));
            assert!(areas_html.contains(r#"class="area-city-pin""#));
            for redundant in [
                "area-card-meta",
                "City hall &middot; English desk",
                "役所窓口 &middot; 多言語相談",
                "市区役所 &middot; 外语咨询",
            ] {
                assert!(
                    !areas_html.contains(redundant),
                    "{areas_path} must omit superfluous repeated card meta `{redundant}`"
                );
            }
            if lang_qs == "?lang=ja" || lang_qs == "?lang=zh-Hans" {
                for en_sub in ["area-jp", "Kyoto City", "Shibuya Ward"] {
                    assert!(
                        !areas_html.contains(en_sub),
                        "{areas_path} must omit redundant city subtitle `{en_sub}`"
                    );
                }
                assert!(
                    !home_html.contains(r#"class="domain-jp""#),
                    "{home_path} must omit redundant domain-jp subtitle"
                );
                assert!(
                    !topic_html.contains(r#"class="domain-jp""#),
                    "{topic_path} must omit redundant domain-jp subtitle"
                );
            } else {
                assert!(areas_html.contains(r#"class="area-jp""#));
                assert!(areas_html.contains("京都市"));
                assert!(home_html.contains(r#"class="domain-jp""#));
                assert!(topic_html.contains(r#"class="domain-jp""#));
            }

            let packets_path = format!("/packets{qs}");
            let packets_html = srv.get(&packets_path).text();
            check_hygiene(&packets_path, &packets_html);
            assert!(packets_html.contains(r#"class="stationery-head""#));
            assert!(packets_html.contains(r#"class="stationery-hanko stationery-hanko-wide""#));
            if lang_qs == "?lang=ja" || lang_qs == "?lang=zh-Hans" {
                assert!(
                    !packets_html.contains(r#"class="packet-jp""#),
                    "{packets_path} must omit redundant packet-jp subtitle on index cards"
                );
            } else {
                assert!(packets_html.contains(r#"class="packet-jp""#));
            }
        }
    }

    // Verify all 13 area translations in JA and zh-Hans use the flat schema (no English fallback)
    for area in japanhandbook::areas::all_areas() {
        for lang in [
            japanhandbook::i18n::ReaderLang::Ja,
            japanhandbook::i18n::ReaderLang::ZhHans,
        ] {
            let tr = japanhandbook::i18n::localized_area_content(&area.slug, lang)
                .unwrap_or_else(|| panic!("missing {lang:?} translation for {}", area.slug));
            assert!(
                !tr.city_hall_name.trim().is_empty()
                    && !tr.city_hall_address.trim().is_empty()
                    && !tr.city_hall_hours.trim().is_empty()
                    && !tr.english_support_name.trim().is_empty()
                    && !tr.english_support_details.trim().is_empty(),
                "incomplete flat city_hall/english_support fields in {lang:?} for {}",
                area.slug
            );
        }
    }

    // Verify /areas/kyoto-shi, /areas/compare, and /calendar omit redundant subtitles in JA & zh-Hans
    for lang_qs in ["?lang=ja", "?lang=zh-Hans"] {
        let kyoto_html = srv.get(&format!("/areas/kyoto-shi{lang_qs}")).text();
        check_hygiene(&format!("/areas/kyoto-shi{lang_qs}"), &kyoto_html);
        assert!(!kyoto_html.contains("Kyoto City"));
        assert!(!kyoto_html.contains(r#"class="domain-jp""#));

        let cmp_html = srv
            .get(&format!("/areas/compare?a=kyoto-shi&b=shibuya-ku&{}", &lang_qs[1..]))
            .text();
        check_hygiene("/areas/compare", &cmp_html);
        assert!(!cmp_html.contains("Kyoto City"));
        assert!(!cmp_html.contains("Shibuya Ward"));

        let cal_html = srv.get(&format!("/calendar{lang_qs}")).text();
        check_hygiene(&format!("/calendar{lang_qs}"), &cal_html);
        assert!(!cal_html.contains(r#"class="domain-jp""#));
    }

    // Verify default /guides ledger view renders .topic-band-heading icons cleanly (EN keeps domain-jp)
    let guides_ledger_html = srv.get("/guides").text();
    check_hygiene("/guides", &guides_ledger_html);
    assert!(guides_ledger_html.contains(r#"class="topic-band-heading""#));
    assert!(guides_ledger_html.contains(r#"class="domain-jp""#));
    let guides_ja_html = srv.get("/guides?lang=ja").text();
    assert!(!guides_ja_html.contains(r#"class="domain-jp""#));
    let guides_zh_html = srv.get("/guides?lang=zh-Hans").text();
    assert!(!guides_zh_html.contains(r#"class="domain-jp""#));

    // Verify /checklist reuses the shared 3A stationery tool and packet cards
    let chk_html = srv.get("/checklist?interests=moving,banking").text();
    check_hygiene("/checklist", &chk_html);
    assert!(chk_html.contains(r#"class="stationery-hanko stationery-hanko-wide""#));
    assert!(chk_html.contains(r#"class="ink-glyph""#));

    // Verify /tools/form-helper omits romaji in JA & zh-Hans while EN keeps it,
    // syncs both forms to the active conversion, and shows dual-era transition headlines
    let fh_en = srv
        .get("/tools/form-helper?mode=western_to_wareki&western_year=2026")
        .text();
    assert!(fh_en.contains("(Reiwa)"));
    assert!(fh_en.contains(r#"class="panel wareki-card""#));
    assert!(fh_en.contains("2026 → 令和8年"));
    assert!(!fh_en.contains("2026 -> 令和8年"));
    let fh_1989 = srv
        .get("/tools/form-helper?western_year=1989")
        .text();
    assert!(fh_1989.contains("1989 = 昭和64年 / 平成元年"));
    assert!(fh_1989.contains(r#"<option value="heisei" selected>"#));
    assert!(fh_1989.contains(r#"id="fh-ey" name="era_year" type="number" min="1" max="82" step="1" value="1""#));
    assert!(fh_1989.contains(r#"autocomplete="off" data-form-type="other""#));
    let fh_h2 = srv
        .get("/tools/form-helper?era=heisei&era_year=2")
        .text();
    assert!(fh_h2.contains(r#"id="fh-wy" name="western_year" type="number" min="1868" max="2100" step="1" value="1990""#));
    for lang_qs in ["&lang=ja", "&lang=zh-Hans"] {
        let fh_cjk = srv
            .get(&format!(
                "/tools/form-helper?mode=western_to_wareki&western_year=2026{lang_qs}"
            ))
            .text();
        assert!(
            !fh_cjk.contains("(Reiwa)"),
            "form-helper{lang_qs} must omit (Reiwa) romaji"
        );
    }

    // Verify Japanese search for 転入届 does not duplicate identical search-result-term
    let search_ja = srv
        .get("/?q=%E8%BB%A2%E5%85%A5%E5%B1%8A&lang=ja")
        .text();
    assert!(!search_ja.contains(r#"<span class="search-result-term" lang="ja">転入届</span>"#));

    // Verify saved-city banner on /areas omits redundant English/kanji city subtitles
    let areas_ja_saved = http_request(
        &srv.base_url,
        "GET",
        "/areas?lang=ja",
        &[("Cookie", "jh_city=kamakura-shi")],
        None,
    )
    .unwrap()
    .text();
    assert!(areas_ja_saved.contains("鎌倉市"));
    assert!(!areas_ja_saved.contains("Kamakura City"));
    assert!(!areas_ja_saved.contains("Chiba City"));
    assert!(!areas_ja_saved.contains("area-card-meta"));

    // Verify /requests form labels, placeholders, hints, and any-language prompt are localized
    let req_en = srv.get("/requests").text();
    assert!(req_en.contains("Write in any language."));
    let req_ja = srv.get("/requests?lang=ja").text();
    assert!(req_ja.contains("知りたいこと"));
    assert!(req_ja.contains("どの言語でも記入できます。"));
    assert!(req_ja.contains("市区町村（任意）"));
    assert!(!req_ja.contains("What do you want to know?"));
    assert!(!req_ja.contains("Skip personal details and your My Number."));
    let req_zh = srv.get("/requests?lang=zh-Hans").text();
    assert!(req_zh.contains("想了解的问题"));
    assert!(req_zh.contains("可用任意语言填写。"));
    assert!(req_zh.contains("市区町村（可选）"));
    assert!(!req_zh.contains("What do you want to know?"));
    assert!(!req_zh.contains("Skip personal details and your My Number."));
}

fn extract_tag_inner(html: &str, open: &str, close: &str) -> String {
    let start = html
        .find(open)
        .map(|i| i + open.len())
        .unwrap_or_else(|| panic!("Missing {open}"));
    let end = html[start..]
        .find(close)
        .unwrap_or_else(|| panic!("Missing {close} after {open}"))
        + start;
    html[start..end].to_string()
}

#[test]
fn seed_guides_refreshes_rev1_title_and_summary_without_touching_rev2() {
    let db = japanhandbook::db::Db::open_in_memory().expect("open in-memory db");
    db.migrate().expect("migrate schema");
    let all_seeds = japanhandbook::seeds::all_kanto_guides();
    let base_seed = all_seeds
        .iter()
        .find(|g| g.slug == "japanese-license-renewal-gold-points-tickets-kanto")
        .expect("license renewal seed")
        .clone();
    let rev2_seed = all_seeds
        .iter()
        .find(|g| g.slug == "retiring-in-japan-pension-claims-senior-benefits-kanto")
        .expect("retiring seed")
        .clone();
    let community_rev1_seed = all_seeds
        .iter()
        .find(|g| g.slug == "foreign-license-conversion-gaiten-osaka-kansai")
        .expect("osaka seed")
        .clone();

    let mut stale_seed = base_seed.clone();
    stale_seed.title = "Japanese Driver's License Renewal in Kanto".to_string();
    stale_seed.summary = "Stale Kanto summary.".to_string();
    stale_seed.last_verified_at = "2025-01-01".to_string();
    db.seed_guides(&[stale_seed, rev2_seed.clone(), community_rev1_seed.clone()])
        .expect("initial seed");

    // Simulate (a) a merged revision-2 guide and (b) a community-created revision-1 guide
    // (proposal_id IS NOT NULL), neither of which may ever be overwritten by seed_guides.
    {
        let conn = db.lock();
        conn.execute(
            "UPDATE guides SET current_revision = 2, title = 'Community Merged Title' WHERE slug = ?1",
            rusqlite::params![rev2_seed.slug],
        )
        .expect("bump rev2");
        let prop_id = japanhandbook::crypto::uuid_v4();
        let author_id: String = conn
            .query_row(
                "SELECT id FROM users WHERE lower(email) = 'community-guest@japanhandbook.local'",
                [],
                |row| row.get(0),
            )
            .expect("guest sentinel user");
        conn.execute(
            "INSERT INTO change_proposals (id, proposal_type, target_slug, title, rationale, proposed_payload_json, citations_json, status, author_user_id, created_at, updated_at)
             VALUES (?1, 'create_guide', ?2, 'Community Created Rev1 Title', 'test', '{}', '[]', 'merged', ?3, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            rusqlite::params![prop_id, community_rev1_seed.slug, author_id],
        )
        .expect("insert merged proposal");
        conn.execute(
            "UPDATE guide_revisions SET proposal_id = ?1 WHERE guide_slug = ?2 AND revision = 1",
            rusqlite::params![prop_id, community_rev1_seed.slug],
        )
        .expect("tag community rev1");
        conn.execute(
            "UPDATE guides SET title = 'Community Created Rev1 Title' WHERE slug = ?1",
            rusqlite::params![community_rev1_seed.slug],
        )
        .expect("update community rev1 title");
    }

    // Re-seed with updated title/summary/last_verified_at only (terms, sections, citations unchanged).
    db.seed_guides(&[base_seed.clone(), rev2_seed.clone(), community_rev1_seed.clone()])
        .expect("refresh seed");

    let (title, summary, verified): (String, String, String) = db
        .lock()
        .query_row(
            "SELECT title, summary, last_verified_at FROM guides WHERE slug = ?1",
            rusqlite::params![base_seed.slug],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("query refreshed rev1");
    assert_eq!(title, base_seed.title);
    assert_eq!(summary, base_seed.summary);
    assert_eq!(verified, base_seed.last_verified_at);
    assert!(!title.contains("in Kanto"));

    let rev1_snapshot: String = db
        .lock()
        .query_row(
            "SELECT snapshot_json FROM guide_revisions WHERE guide_slug = ?1 AND revision = 1",
            rusqlite::params![base_seed.slug],
            |row| row.get(0),
        )
        .expect("query rev1 snapshot");
    assert!(rev1_snapshot.contains(&base_seed.title));

    let rev2_title: String = db
        .lock()
        .query_row(
            "SELECT title FROM guides WHERE slug = ?1",
            rusqlite::params![rev2_seed.slug],
            |row| row.get(0),
        )
        .expect("query rev2 title");
    assert_eq!(rev2_title, "Community Merged Title");

    let comm_rev1_title: String = db
        .lock()
        .query_row(
            "SELECT title FROM guides WHERE slug = ?1",
            rusqlite::params![community_rev1_seed.slug],
            |row| row.get(0),
        )
        .expect("query community rev1 title");
    assert_eq!(comm_rev1_title, "Community Created Rev1 Title");
}

fn assert_balanced_seo_text(context: &str, text: &str) {
    for (open, close) in [('(', ')'), ('（', '）'), ('「', '」'), ('《', '》')] {
        assert_eq!(
            text.matches(open).count(),
            text.matches(close).count(),
            "{context} has unbalanced {open}{close}: {text:?}"
        );
    }
    assert!(
        !text.contains("）（") && !text.contains(")(") && !text.contains(",,"),
        "{context} has malformed punctuation: {text:?}"
    );
}

#[test]
fn seo_page1_titles_and_meta_descriptions_stay_concise_and_actionable() {
    let srv = TestServer::start();

    // 1. Long guide <title> tags compact cleanly at clause boundaries while keeping full <h1>.
    for (path, expected_title_part, expected_h1_part) in [
        (
            "/guides/retiring-in-japan-pension-claims-senior-benefits-kanto",
            "Retiring in Japan: 10-Year Pension Eligibility, Claiming at 60–75",
            "Nenkin Net &amp; Senior Benefits",
        ),
        (
            "/guides/foreign-license-conversion-gaiten-osaka-kansai",
            "Foreign Driver&#39;s License Conversion (Gaiten / Gaimen Kirikae) in Osaka",
            "Kadoma, Komyoike &amp; Oct 2025 Rules",
        ),
        (
            "/guides/japanese-license-renewal-gold-points-tickets-kanto",
            "Japanese Driver&#39;s License Renewal, Gold Status, Violation Points",
            "Violation Points &amp; DUI Rules",
        ),
        (
            "/guides/wills-estate-planning-inheritance-foreigners-kanto",
            "Wills, Estate Planning &amp; Cross-Border Inheritance for Foreign Residents",
            "Foreign Residents",
        ),
        (
            "/guides/foreign-license-conversion-gaiten-osaka-kansai?lang=ja",
            "大阪の外国免許切替（外免切替）：門真・光明池運転免許試験場と2025年10月厳格化ルール",
            "厳格化ルール",
        ),
        (
            "/guides/foreign-license-conversion-gaiten-osaka-kansai?lang=zh-Hans",
            "大阪外国驾照换领（外免切替）：门真、光明池驾照中心与 2025 年 10 月新规",
            "2025 年 10 月新规",
        ),
    ] {
        let html = srv.get(path).text();
        let title = extract_tag_inner(&html, "<title>", "</title>");
        let raw_head = title.strip_suffix(" | JapanHandbook").expect("brand suffix");
        assert!(
            raw_head.contains(expected_title_part),
            "{path} title should contain {expected_title_part:?}, got {title:?}"
        );
        assert!(
            !raw_head.contains("in Kanto"),
            "{path} title must not contain stale 'in Kanto': {title:?}"
        );
        assert!(
            html.contains(expected_h1_part),
            "{path} full <h1> heading must stay intact"
        );
        let desc = extract_tag_inner(&html, r#"<meta name="description" content=""#, r#"""#);
        assert!(
            desc.chars().count() <= 170,
            "{path} meta description too long: {desc:?}"
        );
        assert_balanced_seo_text(path, &desc);
        assert!(
            !desc.ends_with(" r…")
                && !desc.ends_with("Departm…")
                && !desc.ends_with("full-scre…")
                && !desc.ends_with("50-…"),
            "{path} meta description must not chop mid-word: {desc:?}"
        );
    }

    // 2. All 16 counter packets across EN/JA/zh-Hans emit clean, balanced titles & meta descriptions.
    for pkt in japanhandbook::packets::all_packets() {
        for (qs, must_have_desc) in [
            ("", "step-by-step"),
            ("?lang=ja", "持ち物リスト"),
            ("?lang=zh-Hans", "所需材料清单"),
        ] {
            let path = format!("/packets/{}{qs}", pkt.slug);
            let html = srv.get(&path).text();
            let title = extract_tag_inner(&html, "<title>", "</title>");
            let desc = extract_tag_inner(&html, r#"<meta name="description" content=""#, r#"""#);
            assert!(
                desc.contains(must_have_desc),
                "{path} meta description missing {must_have_desc:?}: {desc:?}"
            );
            assert!(
                !desc.contains("…"),
                "{path} structured packet meta should fit without truncation: {desc:?}"
            );
            assert_balanced_seo_text(&path, &title);
            assert_balanced_seo_text(&path, &desc);
        }
    }
    let marriage_en = srv.get("/packets/registering-marriage").text();
    assert!(extract_tag_inner(&marriage_en, "<title>", "</title>")
        .contains(": Checklist &amp; Steps"));
    let inkan_en = srv.get("/packets/registering-personal-seal-inkan").text();
    assert!(extract_tag_inner(&inkan_en, "<title>", "</title>").contains(": Checklist"));
    let inkan_ja = srv
        .get("/packets/registering-personal-seal-inkan?lang=ja")
        .text();
    assert!(extract_tag_inner(&inkan_ja, "<title>", "</title>").contains("持ち物・手順"));

    // 3. All 13 area hubs across EN/JA/zh-Hans have accurate, non-duplicated titles.
    for area in japanhandbook::areas::all_areas() {
        let en_html = srv.get(&format!("/areas/{}", area.slug)).text();
        let en_title = extract_tag_inner(&en_html, "<title>", "</title>");
        assert!(
            !en_title.contains("City City") && !en_title.contains("Ward City"),
            "/areas/{} has duplicated hall/ward label: {en_title:?}",
            area.slug
        );
        assert!(
            en_title.contains("Resident Services &amp; Local Guide"),
            "/areas/{} EN title missing local guide suffix: {en_title:?}",
            area.slug
        );

        let ja_html = srv.get(&format!("/areas/{}?lang=ja", area.slug)).text();
        let ja_title = extract_tag_inner(&ja_html, "<title>", "</title>");
        assert!(
            ja_title.contains("の役所窓口・英語相談・生活手続きガイド"),
            "/areas/{}?lang=ja title unexpected: {ja_title:?}",
            area.slug
        );
        assert!(
            !ja_title.contains("マイナンバー"),
            "/areas/{}?lang=ja title must not overpromise My Number content: {ja_title:?}",
            area.slug
        );

        let zh_html = srv.get(&format!("/areas/{}?lang=zh-Hans", area.slug)).text();
        let zh_title = extract_tag_inner(&zh_html, "<title>", "</title>");
        assert!(
            zh_title.contains("役所窗口、外语咨询与生活手续指南"),
            "/areas/{}?lang=zh-Hans title unexpected: {zh_title:?}",
            area.slug
        );
    }
    let kawasaki_en = srv.get("/areas/kawasaki-shi").text();
    assert!(extract_tag_inner(&kawasaki_en, "<title>", "</title>")
        .starts_with("Kawasaki City Hall, Resident Services &amp; Local Guide"));
    let minato_en = srv.get("/areas/minato-ku").text();
    assert!(extract_tag_inner(&minato_en, "<title>", "</title>")
        .starts_with("Minato Ward Office, Resident Services &amp; Local Guide"));
    let minato_ja = srv.get("/areas/minato-ku?lang=ja").text();
    assert!(minato_ja.contains("<h1>港区</h1>"));

    // 4. Medicine checker and phrases emit clean SEO snippets free of UI counter chrome.
    for (path, expected_title, banned_desc) in [
        (
            "/tools/medicine-checker",
            "Japan Medicine Import Checker: Prescriptions, ADHD Meds &amp; Rules",
            "Showing ",
        ),
        (
            "/tools/medicine-checker?lang=ja",
            "海外処方薬・市販薬の日本持ち込みチェッカー（ADHD薬・輸入確認書）",
            "件表示中",
        ),
        (
            "/tools/medicine-checker?lang=zh-Hans",
            "日本入境携带药品查询：处方药、ADHD 药物与进口确认书",
            "当前显示",
        ),
        ("/phrases", "Japanese phrasebook &amp; counter glossary", "Showing "),
        ("/phrases?lang=ja", "役所・暮らしの日本語フレーズ集", "語を表示中"),
        ("/phrases?lang=zh-Hans", "实用日语词典与窗口词汇", "当前显示"),
    ] {
        let html = srv.get(path).text();
        let title = extract_tag_inner(&html, "<title>", "</title>");
        let desc = extract_tag_inner(&html, r#"<meta name="description" content=""#, r#"""#);
        assert!(
            title.contains(expected_title),
            "{path} expected title containing {expected_title:?}, got {title:?}"
        );
        assert!(
            !desc.contains(banned_desc),
            "{path} meta description must not leak UI counter chrome {banned_desc:?}: {desc:?}"
        );
        assert_balanced_seo_text(path, &desc);
    }
}

