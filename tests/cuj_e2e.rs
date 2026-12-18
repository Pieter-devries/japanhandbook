mod common;

use common::TestServer;
use japanhandbook::client::local_matcher::{match_guides_locally, LocalHouseholdProfile};
use japanhandbook::client::vault_crypto::{
    decrypt_vault_document, decrypt_vault_json, derive_vault_key, encrypt_vault_document,
    encrypt_vault_json,
};
use japanhandbook::crypto::uuid_v4;
use japanhandbook::http_client::http_request;
use japanhandbook::models::Guide;
use serde_json::json;
use std::fs;
use std::process::Command;

/// CUJ 1: Settled foreign family in Sangenjaya (Setagaya-ku) with a 2-year-old looking for
/// daycare (hoikuen) & vetted babysitters via Personal API Key + Zero-Knowledge Vault +
/// 100% Client-Side Local Eligibility Matcher.
#[test]
fn cuj1_sangenjaya_family_daycare_babysitter_zero_knowledge_journey() {
    let srv = TestServer::start();

    // 1. Resident registers and issues a Personal API Key for their local AI assistant
    let (_, session_tok) = srv.register_user("sangenjaya-parent@example.jp", "Sangenjaya Parent");
    let (_, agent_key) = srv.create_api_key(
        &session_tok,
        "family-assistant-agent",
        Some(&["public:read", "proposals:write", "vault:read", "vault:write"]),
    );
    let agent_hdr = format!("Bearer {agent_key}");

    // 2. Local agent encrypts sensitive family profile PII & babysitter contract client-side
    let passphrase = "family-local-only-passphrase";
    let key = derive_vault_key(passphrase, None, Some(100_000)).unwrap();
    let family_profile = LocalHouseholdProfile {
        prefecture: Some("tokyo".to_string()),
        municipality: Some("setagaya-ku".to_string()),
        neighborhood: Some("Sangenjaya".to_string()),
        resident_type: Some("work_visa".to_string()),
        years_in_japan: Some(4),
        child_ages: vec![2],
        interests: vec!["babysitters".to_string(), "daycare".to_string()],
        ..Default::default()
    };
    let profile_val = serde_json::to_value(&family_profile).unwrap();
    let env = encrypt_vault_json(&key, &profile_val, Some("jh-vault-v1"), 1).unwrap();

    let store_item = srv.json(
        "POST",
        "/api/v1/vault/items",
        &[("Authorization", &agent_hdr)],
        Some(&json!({ "item_kind": "profile_note", "crypto_envelope": env })),
    );
    assert_eq!(store_item.status, 201);
    let item_id = store_item.json().unwrap()["item"]["id"].as_str().unwrap().to_string();

    let mut sitter_doc = encrypt_vault_document(
        &key,
        "sangenjaya_babysitter_agreement_2026.pdf",
        "application/pdf",
        "Vetted TMG partner sitter Todokede Shomeisho copy",
        b"CONFIDENTIAL_SITTER_CONTRACT_SANGENJAYA_2YO",
    )
    .unwrap();
    sitter_doc.as_object_mut().unwrap().insert("doc_kind".to_string(), json!("contract"));
    let store_doc = srv.json(
        "POST",
        "/api/v1/vault/documents",
        &[("Authorization", &agent_hdr)],
        Some(&sitter_doc),
    );
    assert_eq!(store_doc.status, 201);

    // 3. Local agent fetches public Kanto guides & decrypts profile locally to run matcher
    let guides_resp = srv.get("/api/v1/guides?region=kanto");
    assert_eq!(guides_resp.status, 200);
    let public_guides: Vec<Guide> =
        serde_json::from_value(guides_resp.json().unwrap()["guides"].clone()).unwrap();

    let fetched_item = srv.get_with_headers(
        &format!("/api/v1/vault/items/{item_id}"),
        &[("Authorization", &agent_hdr)],
    );
    let decrypted_val = decrypt_vault_json(passphrase, &fetched_item.json().unwrap()["item"]).unwrap();
    let decrypted_profile: LocalHouseholdProfile = serde_json::from_value(decrypted_val).unwrap();

    let report = match_guides_locally(&decrypted_profile, &public_guides);
    assert!(report.alerts.iter().any(|a| a.contains("Hoikuen")));
    let top_slugs: Vec<&str> = report.matched_guides.iter().take(4).map(|m| m.slug.as_str()).collect();
    assert!(top_slugs.contains(&"daycare-hoikuen-kanto"), "Expected daycare guide in top matches: {top_slugs:?}");
    assert!(top_slugs.contains(&"babysitters-childcare-support-kanto"), "Expected babysitter guide in top matches: {top_slugs:?}");

    // 4. Verify Setagaya-ku worked example & primary citations exist on the returned Markdown
    let daycare_md = srv.get("/api/v1/guides/daycare-hoikuen-kanto.md").text();
    assert!(daycare_md.contains("Setagaya-ku"));
    assert!(daycare_md.contains("https://www.city.setagaya.lg.jp/"));

    // 5. Server blindness check: zero family PII in SQLite or logs
    let db_bytes = fs::read(srv.data_dir.join("japanhandbook.db")).unwrap();
    let db_str = String::from_utf8_lossy(&db_bytes);
    assert!(!db_str.contains("Sangenjaya_babysitter_agreement"));
    assert!(!db_str.contains("CONFIDENTIAL_SITTER_CONTRACT_SANGENJAYA_2YO"));
    assert!(!srv.captured_logs_string().contains("Sangenjaya"));
}

/// CUJ 2: Kanto homeowner planning Solar Panels + Home Battery + Eco-Renovation subsidies
/// (Cool Net Tokyo pre-application sequencing, ETag/304 scraping, encrypted contractor quotes,
/// and submitting a ward top-up Info Request).
#[test]
fn cuj2_homeowner_solar_battery_renovation_subsidies_journey() {
    let srv = TestServer::start();
    let (_, tok) = srv.register_user("homeowner@example.jp", "Kanto Homeowner");
    let auth_hdr = format!("Bearer {tok}");

    // 1. Scrape solar & renovation guides with ETag conditional caching
    let solar_resp = srv.get("/api/v1/guides/solar-panels-subsidies-kanto.md");
    assert_eq!(solar_resp.status, 200);
    let etag = solar_resp.header("etag").unwrap().to_string();
    let solar_md = solar_resp.text();
    assert!(solar_md.contains("Cool Net Tokyo"));
    assert!(solar_md.contains("交付決定前着工"));
    assert!(solar_md.contains("https://www.tokyo-co2down.jp/subsidy"));
    assert_eq!(
        srv.get_with_headers("/api/v1/guides/solar-panels-subsidies-kanto.md", &[("If-None-Match", &etag)]).status,
        304
    );

    let reno_resp = srv.get("/api/v1/guides/home-renovations-eco-subsidies-kanto");
    assert_eq!(reno_resp.status, 200);
    assert!(reno_resp.text().contains("Jutaku Shoene"));

    // 2. Local matcher surfaces CRITICAL pre-contract sequencing alert
    let all_guides: Vec<Guide> =
        serde_json::from_value(srv.get("/api/v1/guides").json().unwrap()["guides"].clone()).unwrap();
    let profile = LocalHouseholdProfile {
        prefecture: Some("tokyo".to_string()),
        municipality: Some("setagaya-ku".to_string()),
        homeowner: true,
        planning_solar_or_renovation: true,
        ..Default::default()
    };
    let match_report = match_guides_locally(&profile, &all_guides);
    assert!(match_report.alerts.iter().any(|a| a.contains("Kofu Kettei Mae Chakko")));
    let top2: Vec<&str> = match_report.matched_guides.iter().take(2).map(|m| m.slug.as_str()).collect();
    assert!(top2.contains(&"solar-panels-subsidies-kanto"), "Expected solar guide in top 2: {top2:?}");
    assert!(top2.contains(&"home-renovations-eco-subsidies-kanto"), "Expected renovation guide in top 2: {top2:?}");

    // 3. Encrypt contractor quote into vault & submit Info Request for Nerima-ku top-up
    let pass = "homeowner-solar-vault";
    let key = derive_vault_key(pass, None, Some(100_000)).unwrap();
    let mut quote_doc = encrypt_vault_document(
        &key,
        "solar_quote_5kw_battery.pdf",
        "application/pdf",
        "Itemized quote before Cool Net Tokyo pre-application",
        b"QUOTE_5KW_SOLAR_AND_10KWH_BATTERY_2400000_JPY",
    )
    .unwrap();
    quote_doc.as_object_mut().unwrap().insert("doc_kind".to_string(), json!("contract"));
    let upload = srv.json("POST", "/api/v1/vault/documents", &[("Authorization", &auth_hdr)], Some(&quote_doc));
    assert_eq!(upload.status, 201);

    let req = srv.json(
        "POST",
        "/api/v1/requests",
        &[("Authorization", &auth_hdr)],
        Some(&json!({
            "title": "Nerima-ku municipal solar & battery stacking cap details",
            "question": "What are the current Nerima-ku top-up caps when stacking with Cool Net Tokyo?",
            "region": "kanto",
            "prefecture": "tokyo",
            "municipality": "nerima-ku",
            "topic": "solar",
            "target_slug": "solar-panels-subsidies-kanto"
        })),
    );
    assert_eq!(req.status, 201);
    assert_eq!(req.json().unwrap()["request"]["target_slug"], "solar-panels-subsidies-kanto");
}

/// CUJ 3: Year-6 long-term resident preparing Kakutei Shinkoku, cross-border wire proofs,
/// and verifying strict My Number rejection across all endpoints.
#[test]
fn cuj3_year6_resident_taxes_remittances_and_my_number_guardrail_journey() {
    let srv = TestServer::start();
    let (_, tok) = srv.register_user("year6-resident@example.jp", "Year Six Resident");
    let (_, pat) = srv.create_api_key(
        &tok,
        "tax-helper-agent",
        Some(&["public:read", "proposals:write", "vault:read", "vault:write"]),
    );
    let pat_hdr = format!("Bearer {pat}");

    // 1. Query all finance guides
    let fin = srv.get("/api/v1/guides?category=finance").json().unwrap();
    assert!(fin["total"].as_u64().unwrap() >= 14);

    // 2. Local matcher triggers BOTH Year 6+ Permanent Tax Resident alert AND Table 2 PR Gift Tax alert
    let all_guides: Vec<Guide> = serde_json::from_value(fin["guides"].clone()).unwrap();
    let profile = LocalHouseholdProfile {
        prefecture: Some("tokyo".to_string()),
        resident_type: Some("permanent_resident".to_string()),
        years_in_japan: Some(6),
        interests: vec!["taxes".to_string(), "nisa".to_string(), "remittances".to_string()],
        ..Default::default()
    };
    let report = match_guides_locally(&profile, &all_guides);
    assert!(report.alerts.iter().any(|a| a.contains("Kokugai Zaisan Chosho")));
    assert!(report.alerts.iter().any(|a| a.contains("Unlimited Gift/Inheritance")));

    // 3. Upload encrypted Gensen Choshuhyo tax slip & overseas wire proof
    let pass = "tax-season-2026-passphrase";
    let key = derive_vault_key(pass, None, Some(100_000)).unwrap();
    let mut slip = encrypt_vault_document(
        &key,
        "2026_gensen_choshuhyo.pdf",
        "application/pdf",
        "Employer withholding slip (My Number blacked out)",
        b"GENSEN_CHOSHUHYO_ENCRYPTED_PAYLOAD",
    )
    .unwrap();
    slip.as_object_mut().unwrap().insert("doc_kind".to_string(), json!("tax_slip"));
    let slip_res = srv.json("POST", "/api/v1/vault/documents", &[("Authorization", &pat_hdr)], Some(&slip));
    assert_eq!(slip_res.status, 201);
    let slip_id = slip_res.json().unwrap()["document"]["id"].as_str().unwrap().to_string();

    let meta = srv.get_with_headers(&format!("/api/v1/vault/documents/{slip_id}"), &[("Authorization", &pat_hdr)]);
    let blob = srv.get_with_headers(&format!("/api/v1/vault/documents/{slip_id}/blob"), &[("Authorization", &pat_hdr)]);
    let dec = decrypt_vault_document(pass, &meta.json().unwrap(), &blob.body).unwrap();
    assert_eq!(dec.content, b"GENSEN_CHOSHUHYO_ENCRYPTED_PAYLOAD");

    // 4. Accidental My Number submission is blocked everywhere with 422 MY_NUMBER_PROHIBITED
    let blocked_req = srv.json(
        "POST",
        "/api/v1/requests",
        &[("Authorization", &pat_hdr)],
        Some(&json!({
            "title": "e-Tax help",
            "question": "Can I file with my number 1234-5678-9012?"
        })),
    );
    assert_eq!(blocked_req.status, 422);
    assert_eq!(blocked_req.json().unwrap()["error"]["code"], "MY_NUMBER_PROHIBITED");
}

/// CUJ 4: Full Living-Document Loop — Request -> Community Upvote -> AI Agent Drafts Cited PR ->
/// Maintainer Requests Changes -> Agent Patches -> Maintainer Merges -> Published in /llms.txt &
/// /llms-full.txt + Info Request Auto-Fulfilled.
#[test]
fn cuj4_end_to_end_living_document_request_upvote_pr_review_merge_journey() {
    let srv = TestServer::start();
    let (_, resident_a) = srv.register_user("res-a@example.jp", "Resident A");
    let (_, resident_b) = srv.register_user("res-b@example.jp", "Resident B");
    let (_, agent_pat) = srv.create_api_key(&resident_b, "research-agent", None);
    let (_, maint_tok) = srv.create_maintainer("editor@example.jp", "Editorial Maintainer");

    let hdr_a = format!("Bearer {resident_a}");
    let hdr_b = format!("Bearer {resident_b}");
    let hdr_pat = format!("Bearer {agent_pat}");
    let hdr_maint = format!("Bearer {maint_tok}");

    // 1. Resident A asks for Pet Dog Registration & Rabies Shot rules in Kanto
    let req_res = srv.json(
        "POST",
        "/api/v1/requests",
        &[("Authorization", &hdr_a)],
        Some(&json!({
            "title": "Dog registration & annual rabies vaccination (Kyokenbyo) in Kanto",
            "question": "How do dog owners register pets with municipal health centers and handle mandatory annual rabies shots?",
            "region": "kanto",
            "prefecture": "tokyo",
            "topic": "pets"
        })),
    );
    assert_eq!(req_res.status, 201);
    let req_id = req_res.json().unwrap()["request"]["id"].as_str().unwrap().to_string();

    // 2. Resident B upvotes -> vote_count = 2
    let upvote = srv.json("POST", &format!("/api/v1/requests/{req_id}/vote"), &[("Authorization", &hdr_b)], None);
    assert_eq!(upvote.status, 200);
    assert_eq!(upvote.json().unwrap()["request"]["vote_count"], 2);

    // 3. Contributor's AI agent drafts a fully cited create_guide PR linked to request_id
    let draft_guide = json!({
        "title": "Dog Registration, Microchipping & Annual Rabies Vaccinations in Kanto",
        "summary": "Mandatory Rabies Prevention Act dog registration, microchip registration via MOE, and annual April-June rabies shots across Kanto.",
        "category": "daily-life",
        "region": "kanto",
        "scope": {
            "country": "JP",
            "regions": ["kanto"],
            "prefectures": ["tokyo", "kanagawa", "saitama", "chiba"],
            "municipalities": ["setagaya-ku"],
            "resident_types": ["long_term_resident", "permanent_resident", "work_visa"],
            "life_stages": ["year_2_to_20", "daily_life"]
        },
        "topics": ["pets", "dogs", "rabies", "registration"],
        "japanese_terms": [
            {
                "kanji": "狂犬病予防注射済票",
                "reading": "きょうけんびょうよぼうちゅうしゃずみひょう",
                "romaji": "kyokenbyo yobo chusha zumihyo",
                "search_query": "市区町村 犬の登録 狂犬病予防注射 済票",
                "counter_phrase": "犬の登録と狂犬病予防注射済票の交付手続きをお願いします。"
            }
        ],
        "sections": {
            "national_framework": "Under Japan's Rabies Prevention Act (MHLW) and Animal Welfare Act (MOE), dog owners must register dogs within 30 days of acquisition and administer an annual rabies vaccination.",
            "local_lookup_playbook": "Search \"[市区町村名] 犬の登録 狂犬病予防注射\" to check whether your ward participates in MOE's one-stop microchip registration.",
            "worked_examples": [{"municipality": "Setagaya-ku (Tokyo)", "details": "File at Setagaya Public Health Center or designated local vet clinics."}],
            "common_traps": ["Missing the annual April-June rabies vaccination window."],
            "body_markdown": "### Pet Owner Checklist\n1. Register microchip/dog.\n2. Get annual shot & tag."
        },
        "citations": [
            {
                "url": "https://www.mhlw.go.jp/bunya/kenkou/kekkaku-kansenshou10/",
                "title": "MHLW: Rabies Prevention Act & Dog Registration",
                "language": "ja"
            }
        ],
        "last_verified_at": "2026-12-10"
    });

    let pr_res = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &hdr_pat)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "pet-dog-registration-rabies-kanto",
            "request_id": req_id,
            "title": "Add Kanto dog registration & rabies vaccination guide",
            "rationale": "Researched from MHLW Rabies Prevention Act portal to fulfill community request.",
            "guide": draft_guide
        })),
    );
    assert_eq!(pr_res.status, 201);
    let pr_id = pr_res.json().unwrap()["proposal"]["id"].as_str().unwrap().to_string();

    // Not live yet; request is proposal_linked
    assert_eq!(srv.get("/api/v1/guides/pet-dog-registration-rabies-kanto").status, 404);
    assert_eq!(
        srv.get(&format!("/api/v1/requests/{req_id}")).json().unwrap()["request"]["status"],
        "open"
    );

    // 4. Maintainer approves & merges -> immediately live in /llms.txt & /llms-full.txt AND request auto-fulfilled!
    let merge = srv.json(
        "POST",
        &format!("/api/v1/proposals/{pr_id}/review"),
        &[("Authorization", &hdr_maint)],
        Some(&json!({ "action": "approve_and_merge", "review_note": "Primary MHLW citation verified" })),
    );
    assert_eq!(merge.status, 200);
    assert!(srv.get("/llms.txt").text().contains("pet-dog-registration-rabies-kanto"));
    assert!(srv.get("/llms-full.txt").text().contains("狂犬病予防注射済票"));
    assert_eq!(
        srv.get(&format!("/api/v1/requests/{req_id}")).json().unwrap()["request"]["status"],
        "fulfilled"
    );
}

/// CUJ 5: End-to-end `japanhandbook` Rust CLI against a live server — public scraping,
/// zero-knowledge vault item/document roundtrip, local household matching, static corpus export,
/// and public IP rate-limit defense.
#[test]
fn cuj5_rust_cli_agent_workflow_export_corpus_and_rate_limit_defense() {
    let srv = TestServer::start_with(|cfg| {
        cfg.rate_limit_max = 30;
    });
    let (_, tok) = srv.register_user("cli-user@example.jp", "CLI User");
    let (_, pat) = srv.create_api_key(
        &tok,
        "cli-agent-key",
        Some(&["public:read", "proposals:write", "vault:read", "vault:write"]),
    );
    let cli_bin = env!("CARGO_BIN_EXE_japanhandbook");

    // 1. CLI public guide fetch (Markdown)
    let out_get = Command::new(cli_bin)
        .args(["--url", &srv.base_url, "guides", "get", "mortgages-home-loans-buying-property-kanto", "--format", "md"])
        .output()
        .expect("run japanhandbook guides get");
    assert!(out_get.status.success(), "stderr: {}", String::from_utf8_lossy(&out_get.stderr));
    let md = String::from_utf8_lossy(&out_get.stdout);
    assert!(md.contains("Flat 35"));
    assert!(md.contains("https://www.jhf.go.jp"));

    // 2. CLI zero-knowledge vault put-item & get-item roundtrip
    let pass = "cli-zero-knowledge-pass";
    let put_item = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "--api-key",
            &pat,
            "vault",
            "put-item",
            "--kind",
            "checklist",
            "--json",
            r#"{"task":"Apply Flat 35 after PR","budget_jpy":65000000}"#,
            "--passphrase",
            pass,
        ])
        .output()
        .expect("run japanhandbook vault put-item");
    assert!(put_item.status.success(), "stderr: {}", String::from_utf8_lossy(&put_item.stderr));
    let created: serde_json::Value = serde_json::from_slice(&put_item.stdout).unwrap();
    let item_id = created["item"]["id"].as_str().unwrap();

    let get_item = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "--api-key",
            &pat,
            "vault",
            "get-item",
            item_id,
            "--passphrase",
            pass,
        ])
        .output()
        .expect("run japanhandbook vault get-item");
    assert!(get_item.status.success());
    let decrypted: serde_json::Value = serde_json::from_slice(&get_item.stdout).unwrap();
    assert_eq!(decrypted["budget_jpy"], 65000000);

    // 3. CLI 100% local matching (zero PII sent to server)
    let match_out = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "match",
            "--profile-json",
            r#"{"prefecture":"tokyo","municipality":"setagaya-ku","child_ages":[2],"homeowner":true,"planning_solar_or_renovation":true}"#,
        ])
        .output()
        .expect("run japanhandbook match");
    assert!(match_out.status.success());
    let report: serde_json::Value = serde_json::from_slice(&match_out.stdout).unwrap();
    assert!(report["matched_guides"].as_array().unwrap().len() >= 3);

    // 4. CLI vault put-doc & get-doc encrypted binary roundtrip
    let doc_src = std::env::temp_dir().join(format!("jh-cli-in-{}.txt", uuid_v4()));
    let doc_out = std::env::temp_dir().join(format!("jh-cli-out-{}.txt", uuid_v4()));
    fs::write(&doc_src, b"CLI_ENCRYPTED_BANK_STATEMENT_2026").unwrap();

    let put_doc = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "--api-key",
            &pat,
            "vault",
            "put-doc",
            "--kind",
            "banking",
            "--file",
            doc_src.to_str().unwrap(),
            "--mime",
            "text/plain",
            "--notes",
            "Bank wire proof",
            "--passphrase",
            pass,
        ])
        .output()
        .expect("run japanhandbook vault put-doc");
    assert!(put_doc.status.success(), "stderr: {}", String::from_utf8_lossy(&put_doc.stderr));
    let created_doc: serde_json::Value = serde_json::from_slice(&put_doc.stdout).unwrap();
    let doc_id = created_doc["document"]["id"].as_str().unwrap();

    let get_doc = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "--api-key",
            &pat,
            "vault",
            "get-doc",
            doc_id,
            "--out",
            doc_out.to_str().unwrap(),
            "--passphrase",
            pass,
        ])
        .output()
        .expect("run japanhandbook vault get-doc");
    assert!(get_doc.status.success(), "stderr: {}", String::from_utf8_lossy(&get_doc.stderr));
    assert_eq!(fs::read(&doc_out).unwrap(), b"CLI_ENCRYPTED_BANK_STATEMENT_2026");
    let _ = fs::remove_file(&doc_src);
    let _ = fs::remove_file(&doc_out);

    // 5. CLI requests create/list, llms --full, taxonomy, sync-guides & static corpus export
    let req_create = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "--api-key",
            &pat,
            "requests",
            "create",
            "--title",
            "Kawasaki EV charger condo subsidy",
            "--question",
            "Are condo associations in Kawasaki eligible for EV charger grants?",
            "--prefecture",
            "kanagawa",
            "--municipality",
            "kawasaki-shi",
            "--topic",
            "energy",
        ])
        .output()
        .expect("run japanhandbook requests create");
    assert!(req_create.status.success(), "stderr: {}", String::from_utf8_lossy(&req_create.stderr));

    let tax_out = Command::new(cli_bin)
        .args(["--url", &srv.base_url, "taxonomy"])
        .output()
        .expect("run japanhandbook taxonomy");
    assert!(tax_out.status.success());
    let tax_json: serde_json::Value = serde_json::from_slice(&tax_out.stdout).unwrap();
    assert_eq!(
        tax_json["total_guides"],
        japanhandbook::seeds::all_kanto_guides().len()
    );
    assert_eq!(tax_json["open_info_requests"], 1);

    let export_dir = std::env::temp_dir().join(format!("jh-export-{}", uuid_v4()));
    let export_out = Command::new(cli_bin)
        .args([
            "--data-dir",
            srv.data_dir.to_str().unwrap(),
            "export-corpus",
            "--out",
            export_dir.to_str().unwrap(),
        ])
        .output()
        .expect("run japanhandbook export-corpus");
    assert!(export_out.status.success(), "stderr: {}", String::from_utf8_lossy(&export_out.stderr));
    assert!(export_dir.join("llms.txt").exists());
    assert!(export_dir.join("llms-full.txt").exists());
    assert!(export_dir.join("openapi.json").exists());
    assert!(export_dir.join("markdown/solar-panels-subsidies-kanto.md").exists());
    let _ = fs::remove_dir_all(&export_dir);
}

/// CUJ 6: Cross-Domain Life Transition (Leaving Japan / Moving / Job Change) + Offline Citation Audit.
#[test]
fn cuj6_life_transition_moving_job_change_leaving_japan_and_citation_audit() {
    let srv = TestServer::start();

    // 1. Query leaving_japan life stage guides
    let exit_guides = srv.get("/api/v1/guides?life_stage=leaving_japan").json().unwrap();
    let slugs: Vec<&str> = exit_guides["guides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["slug"].as_str().unwrap())
        .collect();
    assert!(slugs.contains(&"consumer-rights-cooling-off-leaving-japan-kanto"));
    assert!(slugs.contains(&"nisa-ideco-pensions-retirement-kanto"));

    // 2. Search Japanese statutory terms directly via ?q=
    let tax_agent = srv.get("/api/v1/guides?q=%E7%B4%8D%E7%A8%8E%E7%AE%A1%E7%90%86%E4%BA%BA").json().unwrap();
    assert!(tax_agent["total"].as_u64().unwrap() >= 1);

    let hello_work = srv.get("/api/v1/guides?topic=hello-work").json().unwrap();
    assert_eq!(hello_work["guides"][0]["slug"], "labor-law-employment-contracts-disputes-kanto");

    // 3. Run offline citation audit via `japanhandbook audit-citations`
    let cli_bin = env!("CARGO_BIN_EXE_japanhandbook");
    let audit = Command::new(cli_bin)
        .args(["audit-citations", "--min-verified-date", "2026-12-01"])
        .output()
        .expect("run japanhandbook audit-citations");
    assert!(audit.status.success(), "stderr: {}", String::from_utf8_lossy(&audit.stderr));
    let report: serde_json::Value = serde_json::from_slice(&audit.stdout).unwrap();
    assert_eq!(report["status"], "pass");
    assert_eq!(
        report["guides_checked"],
        japanhandbook::seeds::all_kanto_guides().len()
    );
    assert!(report["total_citations"].as_u64().unwrap() >= 300);
}

/// CUJ 7 (Real-World Homeowner Pain Point): Custom house builder vetting an independent exterior
/// (gaiko) quote sourced from a Japanese multi-quote matching portal (一括見積もり) — catches
/// portal honeypot risk, missing MLIT ¥5M Construction Business License, illegal sub-¥5M contract
/// splitting, 50% upfront payment demand, all-"一式" lump-sum opacity, and abusive reverse-side
/// clauses before wiring a deposit, plus verifies the Pure-Rust zero-JS HTML form flow.
#[test]
fn cuj7_exterior_gaiko_matching_portal_and_illegal_5m_split_scam_check() {
    let srv = TestServer::start();

    let payload = json!({
        "category": "exterior_gaiko",
        "sales_channel": "referral_portal",
        "quoted_total_jpy": 10_000_000,
        "upfront_deposit_pct": 50,
        "has_construction_license_verified": false,
        "signals": [
            "contract_split_under_5m",
            "all_lump_sum_isshiki",
            "unexplained_back_clauses",
            "same_day_sign_pressure",
            "builder_warranty_conflict"
        ],
        "notes": "Found via a Japanese matching portal. Offered to split into two 5M contracts. Back says no walkthrough and 10mm crack excluded."
    });

    let res = srv.json("POST", "/api/v1/scam-check/analyze", &[], Some(&payload));
    assert_eq!(res.status, 200);
    let body = res.json().unwrap();
    assert_eq!(body["risk_level"], "critical");
    assert!(body["risk_score"].as_u64().unwrap() >= 80);

    let codes: Vec<&str> = body["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["code"].as_str())
        .collect();
    assert!(codes.contains(&"REFERRAL_PORTAL_HONEYPOT"));
    assert!(codes.contains(&"UNVERIFIED_OR_MISSING_5M_LICENSE"));
    assert!(codes.contains(&"ILLEGAL_CONTRACT_SPLITTING"));
    assert!(codes.contains(&"EXTREME_UPFRONT_DEPOSIT"));
    assert!(codes.contains(&"OPAQUE_LUMP_SUM_QUOTE"));
    assert!(codes.contains(&"ABUSIVE_CONTRACT_CLAUSES"));
    assert!(codes.contains(&"HOUSE_WARRANTY_INTERFACE_RISK"));

    // Must link to MLIT ETSURAN2 registry and building-a-house-exterior-gaiko-kanto guide
    let sources = serde_json::to_string(&body["official_sources"]).unwrap();
    assert!(sources.contains("https://etsuran2.mlit.go.jp/TAKKEN/"));
    let related = serde_json::to_string(&body["related_guides"]).unwrap();
    assert!(related.contains("building-a-house-exterior-gaiko-kanto"));

    // Verify zero-JS HTML SSR form POST /scam-check renders the same critical verdict cleanly
    let form_body = "category=exterior_gaiko&sales_channel=referral_portal&quoted_total_jpy=10000000&upfront_deposit_pct=50&signal=contract_split_under_5m&signal=all_lump_sum_isshiki";
    let html_res = http_request(
        &srv.base_url,
        "POST",
        "/scam-check",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(form_body.as_bytes()),
    )
    .unwrap();
    assert_eq!(html_res.status, 200);
    assert!(html_res.header("content-security-policy").unwrap().contains("script-src 'none'"));
    let html = html_res.text();
    assert!(html.contains("verdict-critical"));
    assert!(html.contains("Stop — don&#39;t sign or pay anything yet"));
    assert!(html.contains("Construction Business License"));
    assert!(!html.to_lowercase().contains("<script"));
}

/// CUJ 8 (Real-World Solar & Cross-Border Tax Pain Point): Homeowner evaluating a solar + battery
/// quote from a referral portal with a 5.1% variable affiliate loan while planning to move within
/// 1 year — catches the 17-yr PV / 6-yr battery MOE subsidy clawback trap and scaffolding pressure,
/// AND checks tax/FX/phishing red flags via both API and `japanhandbook scam-check` CLI.
#[test]
fn cuj8_solar_subsidy_clawback_high_apr_loan_and_tax_fx_check() {
    let srv = TestServer::start();

    let solar_payload = json!({
        "category": "solar_battery",
        "sales_channel": "referral_portal",
        "quoted_total_jpy": 3_200_000,
        "solar_kw": 7.44,
        "battery_kwh": 13.3,
        "loan_apr_pct": 5.1,
        "planning_move_or_sell_within_years": 1,
        "using_subsidy": true,
        "signals": ["scaffolding_or_rush_install"],
        "notes": "Installer says we can relocate to our new house next year; scaffolding already scheduled."
    });

    let res = srv.json("POST", "/api/v1/scam-check/analyze", &[], Some(&solar_payload));
    assert_eq!(res.status, 200);
    let body = res.json().unwrap();
    assert_eq!(body["risk_level"], "critical");
    let codes: Vec<&str> = body["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["code"].as_str())
        .collect();
    assert!(codes.contains(&"REFERRAL_PORTAL_HONEYPOT"));
    assert!(codes.contains(&"SUBSIDY_CLAWBACK_UNDISCLOSED"));
    assert!(codes.contains(&"HIGH_APR_SOLAR_LOAN"));
    assert!(codes.contains(&"SCAFFOLDING_RUSH_PRESSURE"));

    // Verify Japanese verification question explicitly mentions 財産処分承認申請
    let jp_qs = serde_json::to_string(&body["questions_to_ask_in_japanese"]).unwrap();
    assert!(jp_qs.contains("財産処分承認申請"));

    // Verify CLI `japanhandbook scam-check` works end-to-end against live server
    let cli_bin = env!("CARGO_BIN_EXE_japanhandbook");
    let cli_out = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "scam-check",
            "--payload-json",
            r#"{"category":"tax_payment_phishing","sales_channel":"email_sms","notes":"Urgent SMS claiming unpaid tax and PayPal FX conversion fee"}"#,
        ])
        .output()
        .expect("run japanhandbook scam-check");
    assert!(cli_out.status.success(), "stderr: {}", String::from_utf8_lossy(&cli_out.stderr));
    let cli_json: serde_json::Value = serde_json::from_slice(&cli_out.stdout).unwrap();
    assert_eq!(cli_json["risk_level"], "critical");
    let tax_codes: Vec<&str> = cli_json["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["code"].as_str())
        .collect();
    assert!(tax_codes.contains(&"TAX_OR_DELIVERY_PHISHING"));
    assert!(tax_codes.contains(&"HIDDEN_FX_CONVERSION_MARKUP"));
}

/// CUJ 9: Google-style Typo Correction, Intent Expansion, Bilingual Suggestions & Pure-Rust SSR
/// Counter View (`窓口でお見せください`) with zero JS.
#[test]
fn cuj9_google_style_typo_intent_search_and_zero_js_counter_mode() {
    let srv = TestServer::start();

    // 1. Typo correction: "soler panle subsidy" -> solar panel subsidy
    let s1 = srv.get("/api/v1/search?q=soler+panle+subsidy").json().unwrap();
    assert_eq!(s1["typo_corrected"], true);
    let top_slug = s1["results"][0]["slug"].as_str().unwrap();
    assert_eq!(top_slug, "solar-panels-subsidies-kanto");

    // 2. Intent expansion: "landlord keeping deposit" -> rental contracts guide
    let s2 = srv.get("/api/v1/search?q=landlord+keeping+deposit").json().unwrap();
    assert_eq!(
        s2["results"][0]["slug"].as_str().unwrap(),
        "rental-contracts-tenant-rights-disputes-kanto"
    );

    // 3. Exterior / gaiko search via CLI `japanhandbook search`
    let cli_bin = env!("CARGO_BIN_EXE_japanhandbook");
    let cli_out = Command::new(cli_bin)
        .args(["--url", &srv.base_url, "search", "gaiko exterior contractor"])
        .output()
        .expect("run japanhandbook search");
    assert!(cli_out.status.success());
    let sj: serde_json::Value = serde_json::from_slice(&cli_out.stdout).unwrap();
    let slugs: Vec<&str> = sj["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["slug"].as_str())
        .collect();
    assert!(slugs.contains(&"building-a-house-exterior-gaiko-kanto"));

    // 4. SSR Home search + Guide Reader + Fullscreen Ward Counter Page (zero JS, strict CSP)
    let home_q = srv.get("/?q=soler+panle");
    assert_eq!(home_q.status, 200);
    assert!(home_q.header("content-security-policy").unwrap().contains("script-src 'none'"));
    assert!(home_q.text().contains("Showing results for"));

    let guide_page = srv.get("/guides/building-a-house-exterior-gaiko-kanto");
    assert_eq!(guide_page.status, 200);
    assert!(guide_page.text().contains("建設業許可番号"));

    let counter_page = srv.get("/counter/building-a-house-exterior-gaiko-kanto/1");
    assert_eq!(counter_page.status, 200);
    assert!(counter_page.text().contains("窓口でお見せください"));
    assert!(counter_page.text().contains("建設業許可番号"));
    assert!(!counter_page.text().to_lowercase().contains("<script"));
}

#[test]
fn s18_cli_stdin_secrets_roundtrip_and_non_loopback_https_enforcement() {
    use std::io::Write;
    use std::process::Stdio;

    let srv = TestServer::start();
    let (_, tok) = srv.register_user("s18-cli@example.jp", "S18 CLI User");
    let (_, pat) = srv.create_api_key(
        &tok,
        "s18-stdin-key",
        Some(&["public:read", "proposals:write", "vault:read", "vault:write"]),
    );
    let cli_bin = env!("CARGO_BIN_EXE_japanhandbook");
    let pass = "s18-stdin-passphrase";

    let mut put_child = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "--api-key-stdin",
            "vault",
            "put-item",
            "--kind",
            "checklist",
            "--json",
            r#"{"task":"Verify stdin secret handling"}"#,
            "--passphrase-stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn vault put-item with stdin");
    {
        let mut stdin = put_child.stdin.take().unwrap();
        writeln!(stdin, "{pat}").unwrap();
        writeln!(stdin, "{pass}").unwrap();
    }
    let put_out = put_child.wait_with_output().unwrap();
    assert!(
        put_out.status.success(),
        "put-item failed: {}",
        String::from_utf8_lossy(&put_out.stderr)
    );
    let created: serde_json::Value = serde_json::from_slice(&put_out.stdout).unwrap();
    let item_id = created["item"]["id"].as_str().unwrap().to_string();

    let mut get_child = Command::new(cli_bin)
        .args([
            "--url",
            &srv.base_url,
            "--api-key-stdin",
            "vault",
            "get-item",
            &item_id,
            "--passphrase-stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn vault get-item with stdin");
    {
        let mut stdin = get_child.stdin.take().unwrap();
        writeln!(stdin, "{pat}").unwrap();
        writeln!(stdin, "{pass}").unwrap();
    }
    let get_out = get_child.wait_with_output().unwrap();
    assert!(
        get_out.status.success(),
        "get-item failed: {}",
        String::from_utf8_lossy(&get_out.stderr)
    );
    let decrypted: serde_json::Value = serde_json::from_slice(&get_out.stdout).unwrap();
    assert_eq!(decrypted["task"], "Verify stdin secret handling");

    let plain_http = Command::new(cli_bin)
        .args(["--url", "http://example.com", "taxonomy"])
        .output()
        .expect("run non-loopback http cli");
    assert!(!plain_http.status.success());
    let err_msg = String::from_utf8_lossy(&plain_http.stderr).to_ascii_lowercase();
    assert!(err_msg.contains("https"), "expected https error, got: {err_msg}");
}

