mod common;

use common::TestServer;
use serde_json::{json, Value};

fn valid_guide_payload() -> Value {
    json!({
        "title": "Kanto Resident Bicycle Anti-Theft Registration Guide",
        "summary": "Mandatory bicycle anti-theft registration (bohan toroku) rules and transfer procedures in Kanto.",
        "category": "mobility",
        "region": "kanto",
        "scope": {
            "country": "JP",
            "regions": ["kanto"],
            "prefectures": ["tokyo", "kanagawa"],
            "municipalities": ["setagaya-ku"],
            "resident_types": ["long_term_resident", "work_visa"],
            "life_stages": ["arrival", "year_2_to_20"]
        },
        "topics": ["bicycle", "mobility", "registration"],
        "japanese_terms": [
            {
                "kanji": "防犯登録",
                "reading": "ぼうはんとうろく",
                "romaji": "bohan toroku",
                "search_query": "自転車 防犯登録 東京都",
                "counter_phrase": "自転車の防犯登録をお願いします。"
            }
        ],
        "sections": {
            "national_framework": "Under the Act on Promotion of Safe Use of Bicycles, owners must register bicycles with the prefectural public safety commission.",
            "local_lookup_playbook": "Search \"[都道府県名] 自転車 防犯登録 変更\" when buying a secondhand bicycle or moving prefectures.",
            "worked_examples": [
                {
                    "municipality": "Setagaya-ku (Tokyo)",
                    "details": "Register at any authorized bicycle shop with Zairyu card and receipt."
                }
            ],
            "common_traps": ["Buying a secondhand bike without a signed transfer certificate (joto shomeisho)."],
            "body_markdown": "### Checklist\n1. Bring bike, ID, and purchase receipt."
        },
        "citations": [
            {
                "url": "https://www.keishicho.metro.tokyo.lg.jp/kurashi/anzen/bicycle/toroku.html",
                "title": "Tokyo Metropolitan Police Department: Bicycle Anti-Theft Registration",
                "language": "ja"
            }
        ],
        "last_verified_at": "2026-12-10"
    })
}

#[test]
fn ac2_non_wiki_pr_workflow_and_info_request_queue_auto_fulfillment() {
    let srv = TestServer::start();
    let (_, member1_tok) = srv.register_user("member1@example.jp", "Member One");
    let (_, member2_tok) = srv.register_user("member2@example.jp", "Member Two");
    let (_, maintainer_tok) = srv.create_maintainer("lead@example.jp", "Lead Maintainer");
    let (_, maintainer_pat) = srv.create_api_key(&maintainer_tok, "maintainer-pat", None);

    let m1_hdr = format!("Bearer {member1_tok}");
    let m2_hdr = format!("Bearer {member2_tok}");
    let maint_hdr = format!("Bearer {maintainer_tok}");
    let maint_pat_hdr = format!("Bearer {maintainer_pat}");

    // 1. Info Request Queue: submit request, upvote from second resident, verify vote ranking
    let req_resp = srv.json(
        "POST",
        "/api/v1/requests",
        &[("Authorization", &m1_hdr)],
        Some(&json!({
            "title": "Bicycle anti-theft registration (bohan toroku) in Setagaya-ku",
            "question": "How do I register a secondhand bike bought from a friend in Tokyo?",
            "region": "kanto",
            "prefecture": "tokyo",
            "municipality": "setagaya-ku",
            "topic": "bicycle",
            "suggested_urls": ["https://www.keishicho.metro.tokyo.lg.jp/kurashi/anzen/bicycle/toroku.html"]
        })),
    );
    assert_eq!(req_resp.status, 201);
    let info_req = req_resp.json().unwrap()["request"].clone();
    let req_id = info_req["id"].as_str().unwrap().to_string();
    assert_eq!(info_req["status"], "open");
    assert_eq!(info_req["vote_count"], 1);
    assert_eq!(info_req["suggested_urls"][0]["is_authoritative_primary"], true);

    let vote_resp = srv.json(
        "POST",
        &format!("/api/v1/requests/{req_id}/vote"),
        &[("Authorization", &m2_hdr)],
        None,
    );
    assert_eq!(vote_resp.status, 200);
    assert_eq!(vote_resp.json().unwrap()["request"]["vote_count"], 2);

    // 2. Reject proposals with non-authoritative / HTTP / spoofed / userinfo / empty citations
    let bad_citations = vec![
        (json!([{"url": "https://example.com/blog", "title": "Blog", "language": "en"}]), "INVALID_CITATION_DOMAIN"),
        (json!([{"url": "http://www.cfa.go.jp/policies/", "title": "HTTP", "language": "ja"}]), "INVALID_CITATION_DOMAIN"),
        (json!([{"url": "https://user:pass@www.cfa.go.jp/", "title": "Userinfo", "language": "ja"}]), "INVALID_CITATION_DOMAIN"),
        (json!([{"url": "https://city.shibuya.tokyo.jp.evil.com/", "title": "Spoof", "language": "ja"}]), "INVALID_CITATION_DOMAIN"),
        (json!([]), "VALIDATION_ERROR"),
    ];
    for (cits, expected_code) in bad_citations {
        let mut g = valid_guide_payload();
        g["citations"] = cits;
        let res = srv.json(
            "POST",
            "/api/v1/proposals",
            &[("Authorization", &m1_hdr)],
            Some(&json!({
                "proposal_type": "create_guide",
                "target_slug": "bad-citation-test",
                "title": "Bad citation",
                "rationale": "Testing validation",
                "guide": g
            })),
        );
        assert_eq!(res.status, 422);
        assert_eq!(res.json().unwrap()["error"]["code"], expected_code);
    }

    // 3. Submit create_guide proposal linked to info request -> pending_review, NOT published
    let prop_resp = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &m1_hdr)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "bicycle-registration-kanto",
            "request_id": req_id,
            "title": "Add Kanto bicycle registration guide",
            "rationale": "Fulfills community request for bohan toroku steps.",
            "guide": valid_guide_payload()
        })),
    );
    assert_eq!(prop_resp.status, 201);
    let prop_id = prop_resp.json().unwrap()["proposal"]["id"].as_str().unwrap().to_string();

    // Non-wiki check: guide is still 404 and total remains unchanged; request is proposal_linked
    let base_total = japanhandbook::seeds::all_kanto_guides().len();
    assert_eq!(srv.get("/api/v1/guides/bicycle-registration-kanto").status, 404);
    assert_eq!(srv.get("/api/v1/guides").json().unwrap()["total"], base_total);
    let linked_req = srv.get(&format!("/api/v1/requests/{req_id}")).json().unwrap();
    assert_eq!(linked_req["request"]["status"], "proposal_linked");
    assert_eq!(linked_req["request"]["linked_proposal_id"], prop_id);

    // 4. RBAC: member and API-key maintainer get 403 on session_only review
    assert_eq!(
        srv.json(
            "POST",
            &format!("/api/v1/proposals/{prop_id}/review"),
            &[("Authorization", &m1_hdr)],
            Some(&json!({ "action": "approve_and_merge" })),
        )
        .status,
        403
    );
    assert_eq!(
        srv.json(
            "POST",
            &format!("/api/v1/proposals/{prop_id}/review"),
            &[("Authorization", &maint_pat_hdr)],
            Some(&json!({ "action": "approve_and_merge" })),
        )
        .status,
        403
    );

    // 5. Maintainer requests changes -> author PATCHes -> Maintainer merges -> published + request auto-fulfilled!
    let rc_resp = srv.json(
        "POST",
        &format!("/api/v1/proposals/{prop_id}/review"),
        &[("Authorization", &maint_hdr)],
        Some(&json!({ "action": "request_changes", "review_note": "Add statutory fee note." })),
    );
    assert_eq!(rc_resp.status, 200);
    assert_eq!(rc_resp.json().unwrap()["proposal"]["status"], "changes_requested");
    assert_eq!(srv.get("/api/v1/guides/bicycle-registration-kanto").status, 404);

    let mut revised_guide = valid_guide_payload();
    revised_guide["summary"] = json!("Mandatory bicycle anti-theft registration (small statutory fee) in Kanto.");
    let patch_resp = srv.json(
        "PATCH",
        &format!("/api/v1/proposals/{prop_id}"),
        &[("Authorization", &m1_hdr)],
        Some(&json!({ "guide": revised_guide })),
    );
    assert_eq!(patch_resp.status, 200);
    assert_eq!(patch_resp.json().unwrap()["proposal"]["status"], "pending_review");

    let merge_resp = srv.json(
        "POST",
        &format!("/api/v1/proposals/{prop_id}/review"),
        &[("Authorization", &maint_hdr)],
        Some(&json!({ "action": "approve_and_merge", "review_note": "Verified & merged" })),
    );
    assert_eq!(merge_resp.status, 200);
    assert_eq!(merge_resp.json().unwrap()["proposal"]["status"], "merged");
    assert_eq!(merge_resp.json().unwrap()["guide"]["current_revision"], 1);

    // Published now & total incremented by 1 & info request automatically fulfilled!
    assert_eq!(srv.get("/api/v1/guides/bicycle-registration-kanto").status, 200);
    assert_eq!(srv.get("/api/v1/guides").json().unwrap()["total"], base_total + 1);
    let fulfilled_req = srv.get(&format!("/api/v1/requests/{req_id}")).json().unwrap();
    assert_eq!(fulfilled_req["request"]["status"], "fulfilled");
    assert!(fulfilled_req["request"]["fulfilled_at"].is_string());

    // Re-merge returns 409 Conflict
    assert_eq!(
        srv.json(
            "POST",
            &format!("/api/v1/proposals/{prop_id}/review"),
            &[("Authorization", &maint_hdr)],
            Some(&json!({ "action": "approve_and_merge" })),
        )
        .status,
        409
    );

    // 6. Optimistic concurrency conflict on update_guide with stale base_revision
    let base_daycare = srv.get("/api/v1/guides/daycare-hoikuen-kanto").json().unwrap();
    let mut upd_guide = json!({
        "title": base_daycare["title"],
        "summary": "Updated daycare summary rev 2",
        "category": base_daycare["category"],
        "region": base_daycare["region"],
        "scope": base_daycare["scope"],
        "topics": base_daycare["topics"],
        "japanese_terms": base_daycare["japanese_terms"],
        "sections": base_daycare["sections"],
        "citations": base_daycare["citations"],
        "last_verified_at": "2026-12-10"
    });

    let p1 = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &m1_hdr)],
        Some(&json!({
            "proposal_type": "update_guide",
            "target_slug": "daycare-hoikuen-kanto",
            "base_revision": 1,
            "title": "Update daycare rev 2",
            "rationale": "First update",
            "guide": upd_guide
        })),
    );
    assert_eq!(p1.status, 201);
    let p1_id = p1.json().unwrap()["proposal"]["id"].as_str().unwrap().to_string();

    upd_guide["summary"] = json!("Competing update at base rev 1");
    let p2 = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &m2_hdr)],
        Some(&json!({
            "proposal_type": "update_guide",
            "target_slug": "daycare-hoikuen-kanto",
            "base_revision": 1,
            "title": "Competing daycare update",
            "rationale": "Should conflict on merge",
            "guide": upd_guide
        })),
    );
    assert_eq!(p2.status, 201);
    let p2_id = p2.json().unwrap()["proposal"]["id"].as_str().unwrap().to_string();

    // Merge p1 -> rev 2
    let m1 = srv.json(
        "POST",
        &format!("/api/v1/proposals/{p1_id}/review"),
        &[("Authorization", &maint_hdr)],
        Some(&json!({ "action": "approve_and_merge" })),
    );
    assert_eq!(m1.status, 200);
    assert_eq!(m1.json().unwrap()["guide"]["current_revision"], 2);

    // Merging stale p2 -> 409 Conflict
    let m2 = srv.json(
        "POST",
        &format!("/api/v1/proposals/{p2_id}/review"),
        &[("Authorization", &maint_hdr)],
        Some(&json!({ "action": "approve_and_merge" })),
    );
    assert_eq!(m2.status, 409);
}

#[test]
fn non_maintainer_proposal_cannot_lock_third_party_open_request() {
    let srv = TestServer::start();
    let (_, req_tok) = srv.register_user("requester_s12@example.jp", "Requester");
    let (_, other_tok) = srv.register_user("second_s12@example.jp", "Second Member");
    let (_, third_tok) = srv.register_user("third_s12@example.jp", "Third Member");
    let (_, maint_tok) = srv.create_maintainer("maint_s12@example.jp", "Maintainer S12");

    let req_hdr = format!("Bearer {req_tok}");
    let other_hdr = format!("Bearer {other_tok}");
    let third_hdr = format!("Bearer {third_tok}");
    let maint_hdr = format!("Bearer {maint_tok}");

    let req_resp = srv.json(
        "POST",
        "/api/v1/requests",
        &[("Authorization", &req_hdr)],
        Some(&json!({
            "title": "S12 bicycle registration follow-up",
            "question": "How do I update bicycle registration after moving inside Tokyo?",
            "region": "kanto",
            "prefecture": "tokyo",
            "municipality": "setagaya-ku",
            "topic": "bicycle"
        })),
    );
    assert_eq!(req_resp.status, 201);
    let req_id = req_resp.json().unwrap()["request"]["id"].as_str().unwrap().to_string();

    // A different non-maintainer member links a proposal -> request remains "open"
    let p_other = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &other_hdr)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "s12-bike-first-kanto",
            "request_id": req_id,
            "title": "First member attempt",
            "rationale": "First attempt linking third-party open request.",
            "guide": valid_guide_payload()
        })),
    );
    assert_eq!(p_other.status, 201, "{}", p_other.text());
    let p_other_id = p_other.json().unwrap()["proposal"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let req_after_other = srv.get(&format!("/api/v1/requests/{req_id}")).json().unwrap();
    assert_eq!(req_after_other["request"]["status"], "open");

    // A third contributor can still link a competing proposal because request wasn't locked
    let p_third = srv.json(
        "POST",
        "/api/v1/proposals",
        &[("Authorization", &third_hdr)],
        Some(&json!({
            "proposal_type": "create_guide",
            "target_slug": "s12-bike-second-kanto",
            "request_id": req_id,
            "title": "Competing member attempt",
            "rationale": "Should succeed while request remains open.",
            "guide": valid_guide_payload()
        })),
    );
    assert_eq!(p_third.status, 201, "{}", p_third.text());

    // Merging p_other_id by maintainer transitions the request to fulfilled
    let merge = srv.json(
        "POST",
        &format!("/api/v1/proposals/{p_other_id}/review"),
        &[("Authorization", &maint_hdr)],
        Some(&json!({ "action": "approve_and_merge" })),
    );
    assert_eq!(merge.status, 200, "{}", merge.text());
    let req_fulfilled = srv.get(&format!("/api/v1/requests/{req_id}")).json().unwrap();
    assert_eq!(req_fulfilled["request"]["status"], "fulfilled");
}

