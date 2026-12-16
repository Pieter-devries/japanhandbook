mod common;

use common::TestServer;
use japanhandbook::citations::is_authoritative_url;
use japanhandbook::crypto::uuid_v4;
use japanhandbook::http_client::http_request;
use japanhandbook::seeds::all_kanto_guides;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn collect_workspace_files(dir: &Path, acc: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(name_str.as_ref(), "target" | ".git" | "data") {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_workspace_files(&path, acc);
        } else if path.is_file() {
            acc.push(path);
        }
    }
}

#[test]
fn ac1_full_24_kanto_guides_agent_endpoints_markdown_filters_etag_and_revisions() {
    let srv = TestServer::start();
    let expected_count = all_kanto_guides().len();
    assert!(
        expected_count >= 94,
        "Expected at least 94 seeded guides, got {expected_count}"
    );

    // 1. GET /llms.txt
    let llms = srv.get("/llms.txt");
    assert_eq!(llms.status, 200);
    assert!(llms.header("content-type").unwrap().starts_with("text/plain"));
    let llms_txt = llms.text();
    assert!(llms_txt.to_lowercase().contains("my number"));
    assert!(llms_txt.to_lowercase().contains("strictly prohibited"));
    assert!(llms_txt.contains("/llms-full.txt"));
    assert!(llms_txt.contains("/openapi.json"));
    assert!(llms_txt.contains("daycare-hoikuen-kanto"));
    assert!(llms_txt.contains("solar-panels-subsidies-kanto"));
    assert!(llms_txt.contains("visas-permanent-residency-hsp-kanto"));
    assert!(llms_txt.contains("mortgages-home-loans-buying-property-kanto"));

    // 2. GET /llms-full.txt & ETag 304 check
    let llms_full = srv.get("/llms-full.txt");
    assert_eq!(llms_full.status, 200);
    assert!(llms_full.header("content-type").unwrap().starts_with("text/markdown"));
    let etag = llms_full.header("etag").expect("ETag header").to_string();
    assert!(llms_full.text().len() > 25_000, "Full corpus should be rich and substantial");
    let not_mod = srv.get_with_headers("/llms-full.txt", &[("If-None-Match", &etag)]);
    assert_eq!(not_mod.status, 304);

    // 3. GET /openapi.json & /api/v1/meta/taxonomy
    let openapi = srv.get("/openapi.json");
    assert_eq!(openapi.status, 200);
    let spec = openapi.json().unwrap();
    assert_eq!(spec["openapi"], "3.1.0");
    assert!(spec["paths"]["/api/v1/requests"].is_object());
    assert!(spec["paths"]["/api/v1/vault/documents"].is_object());

    let tax_resp = srv.get("/api/v1/meta/taxonomy");
    assert_eq!(tax_resp.status, 200);
    let tax = tax_resp.json().unwrap();
    assert_eq!(tax["total_guides"], expected_count);
    assert!(tax["total_citations"].as_u64().unwrap() >= 300);
    assert!(tax["categories"].as_object().unwrap().len() >= 8);

    // 4. GET /api/v1/guides returns all seeded guides with valid authoritative citations
    let list_resp = srv.get("/api/v1/guides");
    assert_eq!(list_resp.status, 200);
    let list_json = list_resp.json().unwrap();
    assert_eq!(list_json["total"], expected_count);
    let guides_arr = list_json["guides"].as_array().unwrap();
    assert_eq!(guides_arr.len(), expected_count);

    for g in guides_arr {
        let slug = g["slug"].as_str().unwrap();
        let citations = g["citations"].as_array().unwrap();
        assert!(!citations.is_empty(), "{slug} must have citations");
        for c in citations {
            let url = c["url"].as_str().unwrap();
            assert!(
                is_authoritative_url(url),
                "Guide {slug} has non-authoritative citation: {url}"
            );
            assert!(!c["title"].as_str().unwrap().trim().is_empty());
        }
        assert!(!g["japanese_terms"].as_array().unwrap().is_empty());
        assert_eq!(g["current_revision"], 1);
    }

    // 5. Filtering: region, prefecture, municipality, category, topic, resident_type, life_stage, q
    let kanto_total = srv.get("/api/v1/guides?region=kanto").json().unwrap()["total"]
        .as_u64()
        .unwrap() as usize;
    let kansai_total = srv.get("/api/v1/guides?region=kansai").json().unwrap()["total"]
        .as_u64()
        .unwrap() as usize;
    assert!(kanto_total >= 93, "Expected >=93 Kanto guides, got {kanto_total}");
    assert!(kansai_total >= 1, "Expected >=1 Kansai guides, got {kansai_total}");
    assert_eq!(kanto_total + kansai_total, expected_count);
    assert_eq!(srv.get("/api/v1/guides?region=hokkaido").json().unwrap()["total"], 0);
    assert!(srv.get("/api/v1/guides?topic=solar").json().unwrap()["total"].as_u64().unwrap() >= 1);
    assert!(srv.get("/api/v1/guides?category=finance").json().unwrap()["total"].as_u64().unwrap() >= 4);
    assert!(srv.get("/api/v1/guides?municipality=setagaya-ku").json().unwrap()["total"].as_u64().unwrap() >= 4);
    assert!(srv.get("/api/v1/guides?life_stage=homeowner").json().unwrap()["total"].as_u64().unwrap() >= 3);
    assert!(srv.get("/api/v1/guides?q=Shibuya-ku").json().unwrap()["total"].as_u64().unwrap() >= 1);

    // 6. Markdown delivery consistency: .md, Accept: text/markdown, ?format=md
    let slug = "daycare-hoikuen-kanto";
    let md1 = srv.get(&format!("/api/v1/guides/{slug}.md"));
    let md2 = srv.get_with_headers(&format!("/api/v1/guides/{slug}"), &[("Accept", "text/markdown")]);
    let md3 = srv.get(&format!("/api/v1/guides/{slug}?format=md"));
    for resp in [&md1, &md2, &md3] {
        assert_eq!(resp.status, 200);
        assert!(resp.header("content-type").unwrap().starts_with("text/markdown"));
        let txt = resp.text();
        assert!(txt.starts_with("---\n"));
        assert!(txt.contains("slug: \"daycare-hoikuen-kanto\""));
        assert!(txt.contains("## Primary Sources"));
        assert!(txt.contains("https://www.cfa.go.jp"));
    }
    assert_eq!(md1.text(), md2.text());
    assert_eq!(md1.text(), md3.text());

    // 7. Revisions endpoint
    let revs = srv.get(&format!("/api/v1/guides/{slug}/revisions"));
    assert_eq!(revs.status, 200);
    let rj = revs.json().unwrap();
    assert_eq!(rj["current_revision"], 1);
    assert_eq!(rj["revisions"].as_array().unwrap().len(), 1);
}

#[test]
fn ac6_pure_rust_zero_js_strict_csp_and_binary_sigterm_lifecycle() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut all_files = Vec::new();
    collect_workspace_files(&manifest_dir, &mut all_files);

    // Strictly forbid ALL JavaScript/TypeScript/bundler/HTML files anywhere in workspace.
    // Only pure CSS tokens/styles under web/ are permitted alongside Pure-Rust SSR.
    let forbidden_exts = [
        "js", "mjs", "cjs", "ts", "jsx", "tsx", "vue", "svelte", "html", "htm", "scss", "sass",
        "less",
    ];
    let bad: Vec<String> = all_files
        .iter()
        .filter(|p| {
            let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if matches!(file_name, "package.json" | "package-lock.json") {
                return true;
            }
            p.extension()
                .and_then(|e| e.to_str())
                .map(|ext| forbidden_exts.contains(&ext.to_ascii_lowercase().as_str()))
                .unwrap_or(false)
        })
        .map(|p| p.display().to_string())
        .collect();
    assert!(
        bad.is_empty(),
        "Workspace must be 100% Pure Rust + CSS with ZERO JavaScript/Node/HTML files, found: {bad:?}"
    );

    // Spawn real `japanhandbook-server` binary on ephemeral PORT=0
    let server_bin = env!("CARGO_BIN_EXE_japanhandbook-server");
    let temp_dir = std::env::temp_dir().join(format!("jh-bin-{}", uuid_v4()));
    fs::create_dir_all(&temp_dir).unwrap();

    let mut child = Command::new(server_bin)
        .env("HOST", "127.0.0.1")
        .env("PORT", "0")
        .env("DATA_DIR", &temp_dir)
        .env("LOG_LEVEL", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn japanhandbook-server");

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let port: u16 = loop {
        line.clear();
        let n = reader.read_line(&mut line).expect("read stdout");
        assert!(n > 0, "japanhandbook-server exited before emitting server_started");
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) {
            if v["event"] == "server_started" {
                break v["port"].as_u64().unwrap() as u16;
            }
        }
    };

    let base_url = format!("http://127.0.0.1:{port}");
    let health = http_request(&base_url, "GET", "/health", &[], None).unwrap();
    assert_eq!(health.status, 200);
    let hj = health.json().unwrap();
    assert_eq!(hj["status"], "ok");
    assert_eq!(hj["runtime"], "rust");
    assert_eq!(hj["my_number_policy"], "strictly_prohibited");

    let guides = http_request(&base_url, "GET", "/api/v1/guides", &[], None).unwrap();
    assert_eq!(guides.status, 200);
    assert_eq!(guides.json().unwrap()["total"], all_kanto_guides().len());

    // Confirm Pure-Rust SSR homepage + swappable CSS serve cleanly with strict zero-JS CSP
    let home = http_request(&base_url, "GET", "/", &[], None).unwrap();
    assert_eq!(home.status, 200);
    assert!(home.header("content-security-policy").unwrap().contains("script-src 'none'"));
    assert!(!home.text().to_lowercase().contains("<script"));

    let tokens = http_request(&base_url, "GET", "/tokens.css", &[], None).unwrap();
    assert_eq!(tokens.status, 200);
    assert!(tokens.text().contains("--bg-paper"));

    // Send SIGTERM and confirm clean exit code 0
    let pid = child.id().to_string();
    let _ = Command::new("kill").args(["-TERM", &pid]).status();
    let status = child.wait().expect("wait for japanhandbook-server");
    assert!(status.success(), "Expected clean exit code 0 after SIGTERM, got {status:?}");

    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn every_japanese_term_flashcard_has_english_and_renders_on_web_and_counter() {
    let guides = all_kanto_guides();
    assert!(guides.len() >= 93);

    let mut missing = Vec::new();
    for g in &guides {
        for (idx, term) in g.japanese_terms.iter().enumerate() {
            if term.english.trim().is_empty() {
                missing.push(format!("{}[{}] ({}): missing english", g.slug, idx, term.kanji));
            }
            if term.counter_phrase_english.trim().is_empty() {
                missing.push(format!(
                    "{}[{}] ({}): missing counter_phrase_english",
                    g.slug, idx, term.kanji
                ));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "Flashcards missing English translations ({}):\n{}",
        missing.len(),
        missing.join("\n")
    );

    let srv = TestServer::start();
    let guide_resp = http_request(
        &srv.base_url,
        "GET",
        "/guides/solar-panels-subsidies-kanto",
        &[],
        None,
    )
    .unwrap();
    assert_eq!(guide_resp.status, 200);
    let guide_html = guide_resp.text();
    assert!(guide_html.contains("class=\"term-english\""));
    assert!(guide_html.contains("class=\"term-phrase-en\""));

    let counter_resp = http_request(
        &srv.base_url,
        "GET",
        "/counter/solar-panels-subsidies-kanto/0",
        &[],
        None,
    )
    .unwrap();
    assert_eq!(counter_resp.status, 200);
    let counter_html = counter_resp.text();
    assert!(counter_html.contains("class=\"counter-ref-phrase-en\""));
    assert!(counter_html.contains("class=\"counter-ref-en\""));
}
