mod common;

use common::TestServer;
use japanhandbook::http_client::http_request;
use japanhandbook::i18n::ReaderLang;
use japanhandbook::services::email::{build_ops_alert_message, build_password_reset_message};
use japanhandbook::wire_opt::minify_css;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;

fn extract_block_after<'a>(css: &'a str, marker: &str) -> &'a str {
    let start = css
        .find(marker)
        .unwrap_or_else(|| panic!("missing CSS marker: {marker}"));
    let rest = &css[start + marker.len()..];
    let open = rest
        .find('{')
        .unwrap_or_else(|| panic!("missing opening brace after {marker}"));
    let mut depth = 0usize;
    let bytes = rest.as_bytes();
    for (idx, &b) in bytes.iter().enumerate().skip(open) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return &rest[open + 1..idx];
            }
        }
    }
    panic!("unbalanced braces after {marker}");
}

fn parse_css_tokens(block: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for raw_line in block.lines() {
        let line = raw_line.split("/*").next().unwrap_or("").trim();
        if !line.starts_with("--") {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let val = v.trim().trim_end_matches(';').trim().to_string();
            map.insert(k.trim().to_string(), val);
        }
    }
    map
}

fn srgb_channel(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(hex: &str) -> f64 {
    let h = hex.trim().trim_start_matches('#');
    assert_eq!(h.len(), 6, "expected 6-digit hex color, got {hex}");
    let r = u8::from_str_radix(&h[0..2], 16).expect("red");
    let g = u8::from_str_radix(&h[2..4], 16).expect("green");
    let b = u8::from_str_radix(&h[4..6], 16).expect("blue");
    0.2126 * srgb_channel(r) + 0.7152 * srgb_channel(g) + 0.0722 * srgb_channel(b)
}

fn contrast_ratio(fg_hex: &str, bg_hex: &str) -> f64 {
    let l1 = relative_luminance(fg_hex);
    let l2 = relative_luminance(bg_hex);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn raw_http(base_url: &str, req: &[u8]) -> String {
    let addr = base_url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(addr).expect("connect test server");
    stream.write_all(req).expect("write raw request");
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

#[test]
fn night_mode_tokens_parity_wcag_aa_contrast_and_print_reset() {
    let tokens_css = include_str!("../web/tokens.css");
    let handbook_css = include_str!("../web/handbook.css");

    // 1. Automatic OS dark media block must be screen-scoped (never override @media print)
    //    and match explicit data-theme="dark" 100%
    let light_block = extract_block_after(tokens_css, ":root");
    let media_dark_outer =
        extract_block_after(tokens_css, "@media screen and (prefers-color-scheme: dark)");
    let media_dark_block =
        extract_block_after(media_dark_outer, r#":root:not([data-theme="light"])"#);
    let explicit_dark_block = extract_block_after(tokens_css, r#":root[data-theme="dark"]"#);
    let print_outer = extract_block_after(tokens_css, "@media print");

    assert!(
        light_block.contains("color-scheme: light dark;"),
        ":root must advertise light dark color-scheme"
    );
    assert!(
        tokens_css.contains(r#":root[data-theme="light"]"#),
        "tokens.css must lock color-scheme: light on [data-theme=\"light\"]"
    );
    assert!(media_dark_block.contains("color-scheme: dark;"));
    assert!(explicit_dark_block.contains("color-scheme: dark;"));
    assert!(
        print_outer.contains(r#":root:not([data-theme="light"])"#)
            && print_outer.contains(r#":root[data-theme="dark"]"#)
            && print_outer.contains("color-scheme: light;")
            && print_outer.contains("--bg-paper: #ffffff;")
            && print_outer.contains("--ink-primary: #000000;")
            && print_outer.contains("--shadow-card: none;"),
        "@media print must match Auto/Dark specificity and force black-on-white shadowless paper"
    );

    let light_tokens = parse_css_tokens(light_block);
    let media_dark_tokens = parse_css_tokens(media_dark_block);
    let explicit_dark_tokens = parse_css_tokens(explicit_dark_block);

    assert_eq!(
        media_dark_tokens, explicit_dark_tokens,
        "OS prefers-color-scheme: dark and [data-theme=\"dark\"] tokens must stay 100% identical"
    );

    // Every visual color/shadow/glow/hanko/motif token must be overridden in dark mode
    for key in light_tokens.keys() {
        let is_theme_token = key.starts_with("--bg-")
            || key.starts_with("--border-")
            || key.starts_with("--ink-")
            || key.starts_with("--accent-")
            || key.starts_with("--focus-")
            || key.starts_with("--selection-")
            || key.starts_with("--shadow-")
            || key.starts_with("--hero-glow-")
            || key.starts_with("--hanko-")
            || key.starts_with("--brand-seal-")
            || key.starts_with("--btn-primary-")
            || key.starts_with("--motif-opacity-");
        if is_theme_token {
            assert!(
                explicit_dark_tokens.contains_key(key),
                "dark theme missing override for token {key}"
            );
        }
    }

    // 2. Verify WCAG 2.1 AA (>= 4.5:1) contrast on ALL foreground/background pairings in BOTH themes
    let pairs: &[(&str, &str)] = &[
        ("--ink-primary", "--bg-paper"),
        ("--ink-primary", "--bg-surface"),
        ("--ink-primary", "--bg-paper-deep"),
        ("--ink-secondary", "--bg-paper"),
        ("--ink-secondary", "--bg-surface"),
        ("--ink-secondary", "--bg-paper-deep"),
        ("--ink-muted", "--bg-paper"),
        ("--ink-muted", "--bg-surface"),
        ("--ink-muted", "--bg-paper-deep"),
        ("--accent-indigo", "--bg-paper"),
        ("--accent-indigo", "--bg-surface"),
        ("--accent-indigo", "--bg-paper-deep"),
        ("--accent-indigo", "--accent-indigo-soft"),
        ("--accent-indigo-hover", "--bg-surface"),
        ("--ink-inverse", "--accent-indigo"),
        ("--ink-inverse", "--accent-indigo-hover"),
        ("--accent-vermilion", "--bg-paper"),
        ("--accent-vermilion", "--bg-surface"),
        ("--accent-vermilion", "--bg-paper-deep"),
        ("--accent-vermilion", "--accent-vermilion-soft"),
        ("--accent-vermilion-hover", "--bg-surface"),
        ("--ink-inverse", "--accent-vermilion"),
        ("--ink-inverse", "--accent-vermilion-hover"),
        ("--accent-sage", "--bg-paper"),
        ("--accent-sage", "--bg-surface"),
        ("--accent-sage", "--bg-paper-deep"),
        ("--accent-sage", "--accent-sage-soft"),
        ("--ink-inverse", "--accent-sage"),
        ("--accent-amber", "--bg-paper"),
        ("--accent-amber", "--bg-surface"),
        ("--accent-amber", "--bg-paper-deep"),
        ("--accent-amber", "--accent-amber-soft"),
        ("--ink-inverse", "--accent-amber"),
        ("--ink-primary", "--accent-indigo-soft"),
        ("--ink-primary", "--accent-vermilion-soft"),
        ("--ink-primary", "--accent-sage-soft"),
        ("--ink-primary", "--accent-amber-soft"),
        ("--ink-secondary", "--bg-paper-subtle"),
        ("--ink-secondary", "--bg-surface-hover"),
        ("--ink-secondary", "--accent-indigo-soft"),
        ("--ink-secondary", "--accent-vermilion-soft"),
        ("--ink-secondary", "--accent-sage-soft"),
        ("--ink-secondary", "--accent-amber-soft"),
        ("--ink-muted", "--bg-paper-subtle"),
        ("--ink-muted", "--bg-surface-hover"),
        ("--ink-muted", "--accent-indigo-soft"),
        ("--ink-muted", "--accent-vermilion-soft"),
        ("--ink-muted", "--accent-sage-soft"),
        ("--ink-muted", "--accent-amber-soft"),
    ];

    for (theme_name, map) in [("light", &light_tokens), ("dark", &explicit_dark_tokens)] {
        for &(fg, bg) in pairs {
            let fg_val = map
                .get(fg)
                .unwrap_or_else(|| panic!("{theme_name} missing {fg}"));
            let bg_val = map
                .get(bg)
                .unwrap_or_else(|| panic!("{theme_name} missing {bg}"));
            let cr = contrast_ratio(fg_val, bg_val);
            assert!(
                cr >= 4.5,
                "{theme_name} theme contrast FAIL: {fg} ({fg_val}) on {bg} ({bg_val}) = {cr:.2}:1 (< 4.5:1 AA)"
            );
        }
    }

    // 3. Verify wire_opt::minify_css preserves dark-mode selectors & descendant combinator spaces
    let min_tokens = String::from_utf8(minify_css(tokens_css)).expect("utf8 minified tokens");
    assert!(min_tokens.contains("@media screen and (prefers-color-scheme: dark){"));
    assert!(min_tokens.contains(r#":root:not([data-theme="light"]){"#));
    assert!(min_tokens.contains(r#":root[data-theme="dark"]{"#));
    assert!(min_tokens.contains("@media print{"));
    assert!(
        min_tokens.contains(
            r#"@media print{:root,:root:not([data-theme="light"]),:root[data-theme="dark"],:root[data-theme="light"]{"#
        ),
        "minified tokens.css must preserve full @media print specificity reset selectors"
    );

    let min_handbook = String::from_utf8(minify_css(handbook_css)).expect("utf8 minified handbook");
    assert!(
        min_handbook
            .contains(r#":root:not([data-theme="light"]) .theme-icon-light{display: none}"#),
        "minified handbook.css must preserve descendant space before .theme-icon-light"
    );
    assert!(
        min_handbook
            .contains(r#":root:not([data-theme="light"]) .theme-icon-dark{display: block}"#),
        "minified handbook.css must preserve descendant space before .theme-icon-dark"
    );

    // 4. Mobile topbar shrinkability & pill icon-gap invariants
    let pill_block = extract_block_after(handbook_css, ".quick-prefs-pill ");
    assert!(
        pill_block.contains("gap: var(--space-2);"),
        ".quick-prefs-pill must define base gap for mobile theme icons"
    );
    let quick_prefs_responsive = handbook_css
        .split(r#"body:has(.hero .search-shell) .quick-prefs[data-menu="search"]"#)
        .nth(1)
        .expect("quick-prefs responsive section");
    let mobile_479 = extract_block_after(quick_prefs_responsive, "@media (max-width: 479px)");
    assert!(
        mobile_479.contains("flex: 0 1 auto;") && mobile_479.contains("min-width: 0;"),
        ".brand must be shrinkable inside @media (max-width: 479px) so 5 topbar actions never overflow"
    );
    let desktop_640 = extract_block_after(quick_prefs_responsive, "@media (min-width: 640px)");
    assert!(
        desktop_640.contains("justify-content: space-between;"),
        "lang menu pills must preserve justify-content: space-between on >= 640px"
    );
}

#[test]
fn night_mode_ssr_cookie_query_cache_control_and_all_html_surfaces() {
    let srv = TestServer::start_with(|cfg| {
        cfg.ops_port = Some(0);
    });

    // 1. Default cookieless Auto mode keeps public Cache-Control, media-aware theme-color & light dark color-scheme
    let home_auto = srv.get("/");
    assert_eq!(home_auto.status, 200);
    let cc_auto = home_auto.header("cache-control").unwrap_or("");
    assert!(
        cc_auto.starts_with("public,"),
        "default cookieless page should remain public-cacheable, got {cc_auto}"
    );
    let html_auto = home_auto.text();
    assert!(html_auto.contains(r#"<html lang="en" data-reader-lang="en">"#));
    assert!(html_auto.contains(r#"<meta name="color-scheme" content="light dark" />"#));
    assert!(html_auto.contains(
        r##"<meta name="theme-color" content="#f7f4ed" media="(prefers-color-scheme: light)" />"##
    ));
    assert!(html_auto.contains(
        r##"<meta name="theme-color" content="#131417" media="(prefers-color-scheme: dark)" />"##
    ));
    assert!(html_auto.contains("theme-icon-light"));
    assert!(html_auto.contains("theme-icon-dark"));

    // 2. Persisted jp_theme=dark cookie sets data-theme="dark", dark chrome meta, and private Cache-Control
    let home_dark = srv.get_with_headers("/", &[("Cookie", "jp_theme=dark")]);
    assert_eq!(home_dark.status, 200);
    let cc_dark = home_dark.header("cache-control").unwrap_or("");
    assert!(
        cc_dark.starts_with("private,"),
        "jp_theme cookie must switch SSR response to private Cache-Control, got {cc_dark}"
    );
    let html_dark = home_dark.text();
    assert!(html_dark.contains(r#"<html lang="en" data-reader-lang="en" data-theme="dark">"#));
    assert!(html_dark.contains(r#"<meta name="color-scheme" content="dark" />"#));
    assert!(html_dark.contains(r##"<meta name="theme-color" content="#131417" />"##));

    // 3. Persisted jp_theme=light cookie sets data-theme="light" and light chrome meta
    let home_light = srv.get_with_headers("/", &[("Cookie", "jp_theme=light")]);
    assert_eq!(home_light.status, 200);
    assert!(home_light
        .header("cache-control")
        .unwrap_or("")
        .starts_with("private,"));
    let html_light = home_light.text();
    assert!(html_light.contains(r#"<html lang="en" data-reader-lang="en" data-theme="light">"#));
    assert!(html_light.contains(r#"<meta name="color-scheme" content="light" />"#));
    assert!(html_light.contains(r##"<meta name="theme-color" content="#f7f4ed" />"##));

    // Distinct ETags across Auto / Dark / Light so conditional caches never serve cross-theme HTML
    let etag_auto = home_auto.header("etag").expect("auto etag");
    let etag_dark = home_dark.header("etag").expect("dark etag");
    let etag_light = home_light.header("etag").expect("light etag");
    assert_ne!(etag_auto, etag_dark);
    assert_ne!(etag_auto, etag_light);
    assert_ne!(etag_dark, etag_light);

    // 3b. Bare calculator GET routes with ?theme=dark must NOT trigger spurious validation errors
    //     or lose public Cache-Control
    for calc_path in [
        "/tools/take-home?theme=dark",
        "/tools/furusato?theme=dark",
        "/tools/furusato?mode=gensen&theme=dark",
        "/tools/movein-cost?theme=dark",
    ] {
        let r = srv.get(calc_path);
        assert_eq!(r.status, 200, "{calc_path} should return 200");
        let body = r.text();
        assert!(
            body.contains(r#"data-theme="dark""#),
            "{calc_path} must render dark theme"
        );
        assert!(
            !body.contains(r#"role="alert""#),
            "{calc_path} must not trigger spurious validation error banner when only ?theme=dark is passed"
        );
        if !calc_path.contains("mode=") {
            let cc = r.header("cache-control").unwrap_or("");
            assert!(
                cc.starts_with("public,"),
                "{calc_path} should stay public-cacheable, got {cc}"
            );
        }
    }

    // 4. Query param ?theme= overrides cookie (incl. aliases night/day/clear) and strips theme= from switcher next=
    let q_override =
        srv.get_with_headers("/guides?q=visa&theme=light", &[("Cookie", "jp_theme=dark")]);
    assert_eq!(q_override.status, 200);
    let q_html = q_override.text();
    assert!(q_html.contains(r#"data-theme="light""#));
    assert!(
        q_html.contains(r#"href="/set-theme?theme=dark&amp;next=%2Fguides%3Fq%3Dvisa""#),
        "theme switcher next= must preserve q=visa and strip theme="
    );

    let night_alias = srv.get("/guides?theme=night").text();
    assert!(night_alias.contains(r#"data-theme="dark""#));
    let clear_override = srv
        .get_with_headers("/guides?theme=clear", &[("Cookie", "jp_theme=dark")])
        .text();
    assert!(clear_override.contains(r#"<html lang="en" data-reader-lang="en">"#));
    assert!(!clear_override.contains(r#"data-theme="dark""#));

    // 5. Fullscreen Show-at-Counter modal respects jp_theme cookie
    let counter_dark = srv.get_with_headers(
        "/counter/ward-office-juminhyo-inkan-moving-kanto/0",
        &[("Cookie", "jp_theme=dark")],
    );
    assert_eq!(counter_dark.status, 200);
    let counter_html = counter_dark.text();
    assert!(counter_html.contains(r#"<html lang="ja" data-theme="dark">"#));
    assert!(counter_html.contains(r#"<meta name="color-scheme" content="dark" />"#));

    // 6. HTML 404 error page respects jp_theme cookie (no flashbang on errors)
    let err_dark = srv.get_with_headers(
        "/this-page-does-not-exist",
        &[("Accept", "text/html"), ("Cookie", "jp_theme=dark")],
    );
    assert_eq!(err_dark.status, 404);
    let err_html = err_dark.text();
    assert!(err_html.contains(r#"data-theme="dark""#));
    assert!(err_html.contains(r#"<meta name="color-scheme" content="dark" />"#));

    // 7. Private Ops Telemetry dashboard supports automatic & explicit night mode + /set-theme
    let ops_url = srv.ops_base_url.as_deref().expect("ops listener active");
    let ops_auto_resp = http_request(ops_url, "GET", "/", &[], None).expect("ops auto");
    let ops_vary = ops_auto_resp.header("vary").unwrap_or("");
    assert!(
        ops_vary.contains("Cookie"),
        "ops dashboard must emit Vary containing Cookie, got {ops_vary}"
    );
    let ops_auto = ops_auto_resp.text();
    assert!(ops_auto.contains(r#"<meta name="color-scheme" content="light dark" />"#));
    assert!(ops_auto.contains(r#"class="ops-theme-group" role="group" aria-label="Appearance""#));
    let ops_dark = http_request(ops_url, "GET", "/?theme=dark&refresh=30", &[], None)
        .expect("ops dark")
        .text();
    assert!(ops_dark.contains(r#"<html lang="en" data-theme="dark">"#));
    assert!(ops_dark.contains(r#"<meta name="color-scheme" content="dark" />"#));
    assert!(ops_dark.contains(r#"href="/?refresh=30&amp;theme=dark""#));
    assert!(ops_dark.contains(r#"href="/set-theme?theme=dark&amp;next=%2F%3Frefresh%3D30""#));

    let ops_set = http_request(
        ops_url,
        "GET",
        "/set-theme?theme=dark&next=%2F%3Frefresh%3D30",
        &[],
        None,
    )
    .expect("ops set-theme");
    assert_eq!(ops_set.status, 302);
    assert_eq!(ops_set.header("location"), Some("/?refresh=30"));
    assert!(ops_set
        .header("set-cookie")
        .unwrap_or("")
        .starts_with("jp_theme=dark; SameSite=Lax; Path=/; Max-Age=15552000"));

    let ops_set_cross = http_request(
        ops_url,
        "GET",
        "/set-theme?theme=dark&next=/",
        &[("Sec-Fetch-Site", "cross-site")],
        None,
    )
    .expect("ops cross-site");
    assert_eq!(ops_set_cross.status, 403);

    let ops_set_head = http_request(ops_url, "HEAD", "/set-theme?theme=dark", &[], None)
        .expect("ops head set-theme");
    assert_eq!(ops_set_head.status, 405);
    let ops_head_allow = ops_set_head
        .header("allow")
        .expect("Allow header on ops HEAD /set-theme");
    assert!(
        ops_head_allow.contains("GET") && !ops_head_allow.contains("HEAD"),
        "ops HEAD /set-theme Allow header must not advertise HEAD, got {ops_head_allow}"
    );
    assert!(ops_set_head.header("set-cookie").is_none());

    let ops_set_opt = raw_http(
        ops_url,
        b"OPTIONS /set-theme?theme=dark HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        ops_set_opt.starts_with("HTTP/1.1 204"),
        "ops OPTIONS /set-theme must return 204, got: {}",
        ops_set_opt.lines().next().unwrap_or("")
    );
    let ops_opt_allow = ops_set_opt
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("allow:"))
        .expect("Allow header on ops OPTIONS /set-theme");
    assert!(
        ops_opt_allow.contains("GET")
            && ops_opt_allow.contains("OPTIONS")
            && !ops_opt_allow.contains("HEAD"),
        "ops OPTIONS /set-theme Allow must be GET, OPTIONS, got {ops_opt_allow}"
    );
    assert!(!ops_set_opt.to_ascii_lowercase().contains("set-cookie:"));

    let ops_mn_theme = http_request(
        ops_url,
        "GET",
        "/set-theme?theme=123456789012&next=/",
        &[],
        None,
    )
    .expect("ops my number set-theme");
    assert_eq!(ops_mn_theme.status, 422);
    assert!(ops_mn_theme.text().contains("MY_NUMBER_PROHIBITED"));
    assert!(ops_mn_theme.header("set-cookie").is_none());

    let ops_mn_dash = http_request(ops_url, "GET", "/?theme=123456789012", &[], None)
        .expect("ops my number dashboard");
    assert_eq!(ops_mn_dash.status, 422);
    assert!(ops_mn_dash.text().contains("MY_NUMBER_PROHIBITED"));
}

#[test]
fn night_mode_set_theme_security_seo_delineation_and_i18n() {
    let srv = TestServer::start();

    // 1. GET /set-theme sets jp_theme cookie, redirects safely, emits noindex + private no-store
    let set_dark = srv.get("/set-theme?theme=dark&next=%2Fguides%3Fq%3Dvisa%26theme%3Dlight");
    assert_eq!(set_dark.status, 302);
    assert_eq!(set_dark.header("location"), Some("/guides?q=visa"));
    assert_eq!(set_dark.header("x-robots-tag"), Some("noindex, nofollow"));
    assert_eq!(set_dark.header("cache-control"), Some("private, no-store"));
    let cookie = set_dark
        .header("set-cookie")
        .expect("Set-Cookie on /set-theme");
    assert!(cookie.starts_with("jp_theme=dark; SameSite=Lax; Path=/; Max-Age=15552000"));
    assert!(!cookie.contains("; Secure"));

    // Auto / clear / invalid theme expires cookie (Max-Age=0)
    for val in ["auto", "clear", "neon-invalid"] {
        let cleared = srv.get(&format!("/set-theme?theme={val}&next=/tools"));
        assert_eq!(cleared.status, 302);
        assert_eq!(cleared.header("location"), Some("/tools"));
        let sc = cleared.header("set-cookie").expect("clear Set-Cookie");
        assert!(
            sc.starts_with("jp_theme=; SameSite=Lax; Path=/; Max-Age=0"),
            "theme={val} must expire jp_theme cookie, got {sc}"
        );
    }

    // 2. Trusted HTTPS proxy adds ; Secure flag; untrusted proxy does not
    let untrusted_https = srv.get_with_headers(
        "/set-theme?theme=dark&next=/",
        &[("X-Forwarded-Proto", "https")],
    );
    assert!(!untrusted_https
        .header("set-cookie")
        .unwrap_or("")
        .contains("; Secure"));

    let srv_tls = TestServer::start_with(|cfg| {
        cfg.trust_proxy = true;
    });
    let trusted_https = srv_tls.get_with_headers(
        "/set-theme?theme=dark&next=/",
        &[("X-Forwarded-Proto", "https")],
    );
    assert!(trusted_https
        .header("set-cookie")
        .unwrap_or("")
        .contains("; Secure"));

    // 3. Security: same-origin check, open-redirect blocking, HEAD=405, OPTIONS=GET+OPTIONS, My Number 422
    let cross_site = srv.get_with_headers(
        "/set-theme?theme=dark&next=/",
        &[("Sec-Fetch-Site", "cross-site")],
    );
    assert_eq!(cross_site.status, 403);

    for bad_next in [
        "https%3A%2F%2Fevil.example%2Fphish",
        "%2F%2Fevil.example",
        "%2Fguides%3F%5Cbad",
    ] {
        let r = srv.get(&format!("/set-theme?theme=dark&next={bad_next}"));
        assert_eq!(r.status, 302);
        assert_eq!(
            r.header("location"),
            Some("/"),
            "open redirect must fall back to / for next={bad_next}"
        );
    }

    let head_resp = raw_http(
        &srv.base_url,
        b"HEAD /set-theme?theme=dark HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        head_resp.starts_with("HTTP/1.1 405"),
        "HEAD /set-theme must be 405 Method Not Allowed, got: {}",
        head_resp.lines().next().unwrap_or("")
    );
    assert!(head_resp.to_ascii_lowercase().contains("allow:"));
    assert!(!head_resp.to_ascii_lowercase().contains("set-cookie:"));

    let opt_resp = raw_http(
        &srv.base_url,
        b"OPTIONS /set-theme?theme=dark HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(opt_resp.starts_with("HTTP/1.1 204"));
    let allow_line = opt_resp
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("allow:"))
        .expect("Allow header on OPTIONS /set-theme");
    assert!(allow_line.contains("GET") && allow_line.contains("OPTIONS"));
    assert!(!allow_line.contains("HEAD"));

    let mn_resp = srv.get("/set-theme?theme=123456789012&next=/");
    assert_eq!(mn_resp.status, 422);
    assert!(mn_resp.text().contains("MY_NUMBER_PROHIBITED"));

    // 4. SEO & speculation-rules hygiene
    let robots = srv.get("/robots.txt").text();
    assert!(robots.contains("Disallow: /set-theme"));

    let spec = srv.get("/speculation-rules.json").text();
    assert!(spec.contains("\"/set-theme\""));
    assert!(spec.contains("\"/set-theme/*\""));

    // 5. Topbar menu delineation, footer switcher, rel="nofollow", and EN/JA/zh-Hans i18n
    for (lang, expected_labels) in [
        ("en", ["Appearance", "Auto", "Light", "Dark"]),
        ("ja", ["外観", "自動", "ライト", "ダーク"]),
        ("zh-Hans", ["外观", "自动", "浅色", "深色"]),
    ] {
        let html = srv.get(&format!("/guides?lang={lang}")).text();
        assert!(
            html.contains(r#"<details class="quick-prefs" name="topbar-menu" data-menu="theme">"#)
        );
        let theme_block = html
            .split(r#"data-menu="theme">"#)
            .nth(1)
            .and_then(|s| s.split("</details>").next())
            .expect("theme dropdown block");
        assert!(theme_block.contains("/set-theme?theme=auto"));
        assert!(theme_block.contains("/set-theme?theme=light"));
        assert!(theme_block.contains("/set-theme?theme=dark"));
        assert!(!theme_block.contains("/set-lang?"));
        assert!(!theme_block.contains("/set-city?"));

        let footer_theme = html
            .split(r#"class="footer-theme" role="group""#)
            .nth(1)
            .and_then(|s| s.split("</div>").next())
            .expect("footer-theme block with valid ARIA role=\"group\"");
        for lbl in expected_labels {
            assert!(
                theme_block.contains(lbl),
                "theme dropdown ({lang}) missing label {lbl}"
            );
        }
        for lbl in &expected_labels[1..] {
            assert!(
                footer_theme.contains(lbl),
                "footer-theme ({lang}) missing label {lbl}"
            );
        }

        // Every /set-theme anchor must carry rel="nofollow"
        for seg in html.split("href=\"/set-theme?").skip(1) {
            let tag_tail = seg.split('>').next().unwrap_or("");
            assert!(
                tag_tail.contains(r#"rel="nofollow""#),
                "missing rel=\"nofollow\" on /set-theme link ({lang}): {tag_tail}"
            );
        }
    }

    // 6. Transactional HTML emails advertise color-scheme & Sumi Night dark-mode CSS
    let (_subj, reset_html, _txt) = build_password_reset_message(
        "https://japanhandbook.jp/reset-password?token=abc",
        "support@japanhandbook.jp",
        30,
        ReaderLang::En,
    );
    let (alert_html, _alert_txt) =
        build_ops_alert_message("High 5xx rate", &[("5xx_5m".to_string(), "12".to_string())]);
    for (name, email_html) in [("password_reset", reset_html), ("ops_alert", alert_html)] {
        assert!(
            email_html.contains(r#"<meta name="color-scheme" content="light dark" />"#),
            "{name} email missing color-scheme meta"
        );
        assert!(
            email_html.contains(r#"<meta name="supported-color-schemes" content="light dark" />"#),
            "{name} email missing supported-color-schemes meta"
        );
        assert!(
            email_html.contains("@media (prefers-color-scheme: dark)")
                && email_html.contains("#131417")
                && email_html.contains("#1c1e24")
                && email_html.contains("#ece9e2")
                && email_html.contains(".em-link, .em-link a"),
            "{name} email missing Sumi Night dark-mode CSS"
        );
    }
}
