mod common;

use common::TestServer;
use japanhandbook::areas;
use japanhandbook::packets;
use japanhandbook::services::scam_check;
use japanhandbook::services::search::strip_md_emphasis;
use japanhandbook::services::tools;
use serde_json::json;

#[test]
fn search_benchmark_80_messy_foreigner_queries_top3_relevance() {
    let srv = TestServer::start();

    // 80 real-world messy foreigner queries: typos, plain English, kanji, romaji, and ward names
    // spanning original, Phase 2, Phase 3, and Cohesive v1.1 guides & tools.
    let cases: &[(&str, &[&str])] = &[
        // Typos & romaji
        ("hoiken sangenjaya", &["daycare-hoikuen-kanto"]),
        ("soler panle coolnet", &["solar-panels-subsidies-kanto"]),
        ("morgage flat35", &["mortgages-home-loans-buying-property-kanto"]),
        ("bicycel blue ticket fine", &["bicycles-registration-insurance-traffic-fines-kanto"]),
        ("naturlization kika", &["naturalization-kika-vs-permanent-residency-kanto"]),
        // Plain English — Family & Parenting
        ("having a baby in tokyo", &["pregnancy-childbirth-allowances-kanto", "prenatal-checkups-choosing-hospital-birth-plan-kanto"]),
        ("epidural birth plan maternity hospital", &["prenatal-checkups-choosing-hospital-birth-plan-kanto"]),
        ("newborn baby 30 day visa", &["registering-newborn-baby-30-day-visa-kanto"]),
        ("after school care gakudo school lunch", &["after-school-care-gakudo-pta-school-lunches-kanto"]),
        ("high school entrance exam scholarship jasso", &["high-school-entrance-university-scholarships-kanto"]),
        ("sick child daycare food allergy 8000", &["child-safety-allergies-sick-child-care-kanto"]),
        ("divorce joint custody hague convention", &["divorce-child-custody-hague-convention-kanto"]),
        ("babysitter subsidy tokyo", &["babysitters-childcare-support-kanto"]),
        // Plain English — Housing & Moving
        ("buying old akiya used home inspection 1981", &["buying-used-homes-akiya-inspections-kanto"]),
        ("realtor charging 1 month brokerage fee key money", &["real-estate-broker-fees-key-money-negotiation-kanto"]),
        ("moving company cancel fee hikkoshi quote", &["moving-companies-estimates-change-of-address-kanto"]),
        ("typhoon roof damage fire insurance claim", &["home-disaster-insurance-claims-typhoon-earthquake-kanto"]),
        ("co buying house pair loan joint ownership", &["co-buying-pair-loans-joint-ownership-kanto"]),
        ("ur apartment no guarantor sharehouse furnished", &["short-term-furnished-housing-sharehouses-ur-kanto"]),
        ("mold broken ac landlord refuses repair", &["noise-mold-pests-landlord-repairs-rights-kanto"]),
        ("landlord keeping deposit wallpaper", &["rental-contracts-tenant-rights-disputes-kanto"]),
        ("exterior gaiko contractor 5 million license", &["building-a-house-exterior-gaiko-kanto"]),
        ("big trash sofa sodai gomi", &["utilities-garbage-sodai-gomi-disaster-prep-kanto"]),
        ("condo mansion kanri kumiai reserve fund", &["condo-mansion-ownership-management-kanto"]),
        ("dog rabies quarantine microchip", &["pets-dogs-registration-rabies-quarantine-kanto"]),
        ("fiber internet sim card nhk", &["mobile-sim-home-internet-nhk-kanto"]),
        // Plain English — Mobility & Shipping
        ("buying used car shaken parking shako", &["buying-used-car-shaken-taxes-parking-kanto"]),
        ("renewing gold drivers license violation points", &["japanese-license-renewal-gold-points-tickets-kanto"]),
        ("suica commuter pass shinkansen etc highway toll", &["commuter-passes-ic-cards-etc-highway-tolls-kanto"]),
        ("international shipping household goods customs c-5360", &["international-shipping-moving-household-goods-kanto"]),
        ("convert foreign drivers license gaimen kirikae", &["driving-license-conversion-car-ownership-kanto"]),
        // Plain English — Immigration
        ("leaving japan over 1 year keep pr re-entry permit", &["re-entry-permits-long-overseas-trips-kanto"]),
        ("lost stolen residence card passport", &["lost-stolen-residence-card-passport-kanto"]),
        ("student visa graduating job hunting 28 hours", &["student-visa-working-graduating-job-hunting-kanto"]),
        ("tokyo startup visa business manager j-find", &["business-manager-startup-visa-tokyo-kanto"]),
        ("invite parents short term visitor visa", &["bringing-parents-short-term-visitor-invitations-kanto"]),
        ("embassy apostille notary certified translation", &["embassy-apostille-official-translations-kanto"]),
        ("permanent residency 80 points hsp", &["visas-permanent-residency-hsp-kanto"]),
        // Plain English — Taxes, Finance & Banking
        ("credit card rejected cic credit score", &["credit-card-rejections-building-credit-history-kanto"]),
        ("pension lump sum withdrawal totalization", &["pension-lump-sum-withdrawal-vs-totalization-kanto"]),
        ("inheritance gift tax overseas assets foreign resident", &["inheritance-gift-tax-rules-foreign-residents-kanto"]),
        ("side income crypto tax 200000", &["side-income-crypto-rental-income-taxes-kanto"]),
        ("freelance invoice system consumption tax inboisu", &["invoice-system-consumption-tax-freelancers-kanto"]),
        ("corporate bank account kk gk director salary", &["business-bank-accounts-corporate-taxes-japan-kanto"]),
        ("wire money overseas remittance wise", &["currency-exchange-overseas-remittances-kanto"]),
        // Plain English — Work
        ("job offer naitei rescinded probation non compete", &["job-offers-probation-non-compete-severance-kanto"]),
        ("remote work foreign employer eor taxes", &["remote-work-foreign-employer-eor-taxes-kanto"]),
        ("injured at work commuting accident rosai", &["workplace-injury-workers-comp-rosai-kanto"]),
        ("retiring in japan pension nenkin net age 65", &["retiring-in-japan-pension-claims-senior-benefits-kanto"]),
        ("employer forcing me to resign overtime", &["labor-law-employment-contracts-disputes-kanto"]),
        // Plain English — Healthcare
        ("find english speaking doctor hospital referral surcharge", &["finding-english-doctors-referrals-large-hospitals-kanto"]),
        ("chronic illness intractable disease nanbyo cancer screening", &["chronic-illness-intractable-disease-subsidies-kanto"]),
        ("glasses contact lenses eye doctor ganka lasik", &["eye-care-glasses-contact-lenses-hearing-aids-kanto"]),
        ("flu covid shingles travel vaccine clinic", &["vaccinations-flu-covid-travel-clinics-kanto"]),
        ("hospital surgery consent medical interpreter", &["hospitalization-surgery-consent-medical-interpreters-kanto"]),
        // Plain English — Legal & Exit
        ("sue landlord small claims court 600000 mediation", &["small-claims-court-civil-mediation-disputes-kanto"]),
        ("domestic violence stalking emergency shelter hide address", &["domestic-violence-stalking-emergency-shelters-kanto"]),
        ("cancel gym subscription dark pattern chargeback", &["online-shopping-subscription-gym-cancellation-traps-kanto"]),
        ("defamation google review cyber scam online harassment", &["defamation-privacy-cyber-scams-online-harassment-kanto"]),
        ("death in japan funeral cremation repatriation", &["death-in-japan-funerals-reporting-repatriation-kanto"]),
        // Kanji queries
        ("原状回復 敷金", &["rental-contracts-tenant-rights-disputes-kanto"]),
        ("労災保険 通勤災害", &["workplace-injury-workers-comp-rosai-kanto"]),
        ("少額訴訟 民事調停", &["small-claims-court-civil-mediation-disputes-kanto"]),
        ("内定取消 試用期間", &["job-offers-probation-non-compete-severance-kanto"]),
        ("住民票 印鑑登録", &["ward-office-juminhyo-inkan-moving-kanto"]),
        // Guide #91 Foreigner Loans queries
        ("prestia non pr mortgage tokyo star shinsei", &["loans-in-japan-house-car-solar-foreigners-kanto"]),
        ("zankure car loan dealer title retention", &["loans-in-japan-house-car-solar-foreigners-kanto"]),
        ("ribo revolving credit 15 percent cap", &["loans-in-japan-house-car-solar-foreigners-kanto"]),
        // Guides #92 & #93 Medications/ADHD & Mental Disability Certificate queries
        ("adhd concerta patient card japan vyvanse adderall", &["medications-prescriptions-adhd-controlled-drugs-kanto"]),
        ("mental disability certificate shogaisha techo jr discount", &["disability-certificate-mental-health-benefits-kanto"]),
        ("jiritsu shien iryo 10 percent copay simultaneous application", &["disability-certificate-mental-health-benefits-kanto"]),
        // Cohesive v1.1 queries (Take-Home/Furusato, Move-In/UR/Brokerage, Mail, Calendar, Phrases, Checklist, Compare)
        (
            "take home pay furusato nozei resident tax",
            &[
                "furusato-nozei-medical-deductions-gift-tax-kanto",
                "taxes-kakutei-shinkoku-banking-kanto",
            ],
        ),
        (
            "shakai hoken kenpo paycheck withholding year 2 tax",
            &[
                "taxes-kakutei-shinkoku-banking-kanto",
                "health-insurance-high-cost-medical-kanto",
            ],
        ),
        (
            "apartment initial cost reikin brokerage cap half month",
            &[
                "real-estate-broker-fees-key-money-negotiation-kanto",
                "rental-contracts-tenant-rights-disputes-kanto",
            ],
        ),
        (
            "ur apartment no key money no guarantor move in cost",
            &[
                "short-term-furnished-housing-sharehouses-ur-kanto",
                "real-estate-broker-fees-key-money-negotiation-kanto",
            ],
        ),
        (
            "fuzaihyo missed parcel redelivery slip",
            &["mail-deliveries-customs-duties-importing-kanto"],
        ),
        (
            "red envelope overdue resident tax payment slip",
            &[
                "taxes-kakutei-shinkoku-banking-kanto",
                "ward-office-juminhyo-inkan-moving-kanto",
            ],
        ),
        (
            "kakutei shinkoku deadline march 15 resident tax",
            &[
                "taxes-kakutei-shinkoku-banking-kanto",
                "freelancing-sole-proprietor-kk-gk-kanto",
            ],
        ),
        (
            "14 day moving deadline ward office address registration",
            &[
                "ward-office-juminhyo-inkan-moving-kanto",
                "moving-companies-estimates-change-of-address-kanto",
            ],
        ),
        (
            "japanese counter phrase juminhyo ward office",
            &["ward-office-juminhyo-inkan-moving-kanto"],
        ),
        (
            "newcomer checklist moving bank account ward office",
            &[
                "ward-office-juminhyo-inkan-moving-kanto",
                "opening-bank-account-credit-cards-cashless-kanto",
            ],
        ),
        (
            "compare setagaya minato daycare ward office",
            &[
                "daycare-hoikuen-kanto",
                "ward-office-juminhyo-inkan-moving-kanto",
            ],
        ),
        (
            "shibuya shinjuku ward office juminhyo moving",
            &["ward-office-juminhyo-inkan-moving-kanto"],
        ),
        // Medicine Import Checker & Wareki / Paper-Form Helper queries
        (
            "can I bring adderall concerta vyvanse medicine into japan",
            &[
                "medications-prescriptions-adhd-controlled-drugs-kanto",
                "dentists-prescriptions-checkups-importing-medicine-kanto",
            ],
        ),
        (
            "sudafed pseudoephedrine zolpidem ambien yunyu kakuninsho",
            &[
                "dentists-prescriptions-checkups-importing-medicine-kanto",
                "medications-prescriptions-adhd-controlled-drugs-kanto",
            ],
        ),
        (
            "wareki reiwa heisei tennyu todoke move in form",
            &["ward-office-juminhyo-inkan-moving-kanto"],
        ),
        (
            "furusato one stop form tax certificate nendo",
            &[
                "furusato-nozei-medical-deductions-gift-tax-kanto",
                "taxes-kakutei-shinkoku-banking-kanto",
            ],
        ),
        (
            "e-Tax MynaPortal Mac IC card reader",
            &["taxes-kakutei-shinkoku-banking-kanto"],
        ),
        (
            "foreign driver license conversion gaiten Osaka",
            &["foreign-license-conversion-gaiten-osaka-kansai"],
        ),
        (
            "certified contents mail naiyo shomei delivery proof",
            &["certified-contents-mail-naiyo-shomei-delivery-proof-kanto"],
        ),
        (
            "内容証明郵便 配達証明 e内容証明",
            &["certified-contents-mail-naiyo-shomei-delivery-proof-kanto"],
        ),
        (
            "renew parent residence card family proxy Shinagawa",
            &["residence-card-renewal-parent-family-proxy-kanto"],
        ),
        (
            "親 在留カード 更新 代理 品川区",
            &["residence-card-renewal-parent-family-proxy-kanto"],
        ),
    ];

    let total = cases.len();
    assert!(total >= 80, "Expected at least 80 benchmark queries, got {total}");

    let mut passed = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for (query, expected_any) in cases {
        let encoded = query.replace(' ', "+");
        let resp = srv.get(&format!("/api/v1/search?q={encoded}&limit=5"));
        assert_eq!(resp.status, 200, "Search failed for '{query}'");
        let body = resp.json().unwrap();
        let results = body["results"].as_array().unwrap();
        let top3: Vec<&str> = results
            .iter()
            .take(3)
            .filter_map(|r| r["slug"].as_str())
            .collect();

        // Also assert snippets never leak raw markdown emphasis (*...*)
        for r in results.iter().take(3) {
            let snip = r["snippet"].as_str().unwrap_or("");
            assert!(
                !snip.contains("**") && !snip.contains('*'),
                "Raw asterisk leaked in snippet for '{query}': {snip}"
            );
        }

        if expected_any.iter().any(|exp| top3.contains(exp)) {
            passed += 1;
        } else {
            failures.push(format!(
                "Query '{query}': expected one of {expected_any:?} in top 3, got {top3:?}"
            ));
        }
    }

    let pct = (passed as f64 / total as f64) * 100.0;
    assert!(
        pct >= 95.0,
        "Search benchmark Top-3 relevance {passed}/{total} ({pct:.1}%) < 95%!\nFailures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn search_cross_entity_areas_packets_tools_and_italic_stripping() {
    assert_eq!(
        strip_md_emphasis("Ask for *Joto Shomeisho* and **Shobyo Teatekin** (`form 1`)"),
        "Ask for Joto Shomeisho and Shobyo Teatekin (form 1)"
    );

    let srv = TestServer::start();

    // Area hub match (with typo!)
    let area_res = srv.get("/api/v1/search?q=kamakrua+city+hall").json().unwrap();
    let entities = area_res["related_entities"].as_array().unwrap();
    assert!(
        entities
            .iter()
            .any(|e| e["kind"] == "area" && e["slug"] == "kamakura-shi"),
        "Expected kamakura-shi area hub in related_entities, got {entities:?}"
    );

    // Counter packet match
    let pkt_res = srv
        .get("/api/v1/search?q=moving+in+ward+office+checklist")
        .json()
        .unwrap();
    let pkt_entities = pkt_res["related_entities"].as_array().unwrap();
    assert!(
        pkt_entities
            .iter()
            .any(|e| e["kind"] == "packet" && e["slug"] == "moving-in-ward-office"),
        "Expected moving-in-ward-office packet in related_entities, got {pkt_entities:?}"
    );

    // Calculator tool match (PR points + Loan Finder)
    let tool_res = srv
        .get("/api/v1/search?q=pr+points+calculator")
        .json()
        .unwrap();
    let tool_entities = tool_res["related_entities"].as_array().unwrap();
    assert!(
        tool_entities
            .iter()
            .any(|e| e["kind"] == "tool" && e["slug"] == "pr-points"),
        "Expected pr-points calculator in related_entities, got {tool_entities:?}"
    );

    let loan_tool_res = srv
        .get("/api/v1/search?q=prestia+zankure+car+loan")
        .json()
        .unwrap();
    let loan_entities = loan_tool_res["related_entities"].as_array().unwrap();
    assert!(
        loan_entities
            .iter()
            .any(|e| e["kind"] == "tool" && e["slug"] == "loan-finder"),
        "Expected loan-finder tool in related_entities, got {loan_entities:?}"
    );

    // Cohesive v1.1 cross-entity queries: tools, Japanese/English mail decoder, calendar .ics,
    // 448-phrase glossary, personalized checklist, and Kanto ward comparison
    let pct_encode = |raw: &str| -> String {
        let mut out = String::new();
        for b in raw.as_bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                out.push(*b as char);
            } else {
                out.push_str(&format!("%{:02X}", b));
            }
        }
        out
    };
    let entity_cases: &[(&str, &str, &str)] = &[
        ("take home pay furusato", "tool", "take-home"),
        ("move in cost reikin brokerage ur", "tool", "movein-cost"),
        ("ご不在連絡票", "mail_item", "missed-delivery-fuzaihyo"),
        ("督促状", "mail_item", "resident-tax-direct-bill"),
        ("red envelope", "mail_item", "resident-tax-direct-bill"),
        ("resident calendar .ics deadlines", "deadline", "resident-calendar"),
        ("448 phrases phrasebook", "phrase", "phrasebook"),
        ("personalized checklist", "checklist", "checklist"),
        ("compare setagaya minato", "area_compare", "areas-compare"),
    ];
    for (q, expected_kind, expected_slug) in entity_cases {
        let res = srv
            .get(&format!("/api/v1/search?q={}&limit=5", pct_encode(q)))
            .json()
            .unwrap();
        for r in res["results"].as_array().unwrap().iter().take(3) {
            let snip = r["snippet"].as_str().unwrap_or("");
            assert!(
                !snip.contains("**") && !snip.contains('*'),
                "Raw asterisk leaked in snippet for '{q}': {snip}"
            );
        }
        let ents = res["related_entities"].as_array().unwrap();
        assert!(
            ents.iter()
                .any(|e| e["kind"] == *expected_kind && e["slug"] == *expected_slug),
            "Query '{q}': expected ({expected_kind}, {expected_slug}) in related_entities, got {ents:?}"
        );
    }
}

#[test]
fn areas_and_packets_data_integrity_and_guide_links() {
    let all_areas = areas::all_areas();
    assert_eq!(all_areas.len(), 13, "Expected 13 embedded Kanto & Kansai Area Hubs");
    assert!(areas::find_area("kamakura-shi").is_some());
    assert!(areas::find_area("setagaya-ku").is_some());
    assert_eq!(areas::list_areas_by_prefecture(Some("Tokyo")).len(), 5);
    assert_eq!(areas::list_areas_by_prefecture(Some("Kanagawa")).len(), 3);

    let all_packets = packets::all_packets();
    assert_eq!(all_packets.len(), 16, "Expected 16 embedded Counter Visit Packets");
    assert!(packets::find_packet("moving-in-ward-office").is_some());
    assert!(packets::find_packet("maina-card-renewal").is_some());
    assert!(packets::find_packet("applying-mental-health-support-disability-certificate").is_some());
    assert!(!packets::find_packets_for_guide("ward-office-juminhyo-inkan-moving-kanto").is_empty());

    // Confirm every area highlight and packet related_guide_slug points to a real guide in DB
    let srv = TestServer::start();
    let guides_resp = srv.get("/api/v1/guides").json().unwrap();
    let slugs: std::collections::HashSet<String> = guides_resp["guides"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|g| g["slug"].as_str().map(String::from))
        .collect();
    assert!(
        slugs.len() >= 94,
        "Expected at least 94 seeded guides, got {}",
        slugs.len()
    );

    for a in all_areas {
        for h in &a.highlights {
            assert!(
                slugs.contains(&h.guide_slug),
                "Area {} links to unknown guide '{}'",
                a.slug,
                h.guide_slug
            );
        }
    }
    for p in all_packets {
        assert!(
            slugs.contains(&p.related_guide_slug),
            "Packet {} links to unknown guide '{}'",
            p.slug,
            p.related_guide_slug
        );
    }
}

#[test]
fn calculators_pr_points_tax_residency_and_moveout_cost() {
    // 1. PR Points: 80+ fast-track eligible now (also tests stringified HTML form values!)
    let pr_fast = tools::calculate_pr_points(&json!({
        "track": "technical",
        "education": "masters",
        "work_years": "7",
        "annual_income_jpy": "10,000,000",
        "age": "32",
        "jlpt_level": "N2",
        "hsp_points_held_years": "1.5",
        "current_visa_length_years": "3"
    }))
    .unwrap();
    // 20 (masters) + 15 (7y) + 40 (10M) + 10 (age 32) + 10 (N2) = 95
    assert_eq!(pr_fast["total_points"], 95);
    assert_eq!(pr_fast["hsp_tier"], "fast_track_1y");
    assert_eq!(pr_fast["eligible_now"], true);

    // 1b. Age 40+ with ¥7M salary -> 0 salary pts + 1-year visa blocker
    let pr_blocked = tools::calculate_pr_points(&json!({
        "track": "technical",
        "education": "bachelors",
        "work_years": 10,
        "annual_income_jpy": 7_000_000,
        "age": 42,
        "jlpt_level": "N1",
        "current_visa_length_years": 1
    }))
    .unwrap();
    // 10 (bachelors) + 20 (10y) + 0 (40+ under 8M) + 0 (age 40+) + 15 (N1) = 45
    assert_eq!(pr_blocked["total_points"], 45);
    assert_eq!(pr_blocked["eligible_now"], false);
    assert!(pr_blocked["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("1-year visa")));

    // 2. Tax Residency: NPR (<5 yrs) vs Permanent (>5 yrs) + ¥50M Overseas Asset Report + ¥100M Exit Tax
    let tax_npr = tools::check_tax_residency(&json!({
        "months_in_japan_last_10_years": 36,
        "has_foreign_source_income": true,
        "remits_to_japan": true,
        "overseas_assets_jpy": 80_000_000,
        "exit_tax_securities_jpy": 120_000_000,
        "visa_table": "table_1"
    }))
    .unwrap();
    assert_eq!(tax_npr["residency_status"], "non_permanent_resident");
    assert_eq!(tax_npr["overseas_asset_report"]["required"], false);
    assert_eq!(tax_npr["exit_tax"]["at_risk"], false);
    assert!(tax_npr["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("Remittance trap")));

    let tax_perm = tools::check_tax_residency(&json!({
        "years_in_japan_last_10_years": "6.5",
        "overseas_assets_jpy": "65000000",
        "exit_tax_securities_jpy": "150000000",
        "visa_table": "table_2",
        "years_on_table2_visa_last_10_years": "5.5"
    }))
    .unwrap();
    assert_eq!(tax_perm["residency_status"], "permanent_tax_resident");
    assert_eq!(tax_perm["overseas_asset_report"]["required"], true);
    assert_eq!(tax_perm["exit_tax"]["at_risk"], true);

    // 3. Move-Out Cost: 6-year wallpaper depreciation & wear-and-tear overcharge estimator
    let moveout_6y = tools::estimate_moveout_cost(&json!({
        "years_lived": 6.5,
        "deposit_paid_jpy": 150_000,
        "claimed_wallpaper_jpy": 120_000,
        "wallpaper_damage_cause": "normal_wear",
        "claimed_cleaning_jpy": 50_000,
        "cleaning_clause_in_lease": false,
        "claimed_key_change_jpy": 25_000,
        "keys_lost": false
    }))
    .unwrap();
    assert_eq!(moveout_6y["wallpaper_remaining_pct"], 0.0);
    assert_eq!(moveout_6y["estimated_fair_tenant_share_jpy"], 0);
    assert_eq!(moveout_6y["potential_overcharge_jpy"], 195_000);
    assert_eq!(moveout_6y["estimated_deposit_refund_jpy"], 150_000);
    assert!(moveout_6y["japanese_notice_template"]["japanese_body"]
        .as_str()
        .unwrap()
        .contains("原状回復"));

    let moveout_3y_fault = tools::estimate_moveout_cost(&json!({
        "months_lived": 36,
        "deposit_paid_jpy": 100_000,
        "claimed_wallpaper_jpy": 100_000,
        "wallpaper_damage_cause": "tenant_fault",
        "claimed_cleaning_jpy": 40_000,
        "cleaning_clause_in_lease": true
    }))
    .unwrap();
    assert_eq!(moveout_3y_fault["wallpaper_remaining_pct"], 50.0);
    assert_eq!(moveout_3y_fault["estimated_fair_tenant_share_jpy"], 90_000);
    assert_eq!(moveout_3y_fault["potential_overcharge_jpy"], 50_000);
}

#[test]
fn scam_check_11_situations_and_copyable_japanese_notice_templates() {
    let cats = scam_check::list_categories();
    assert_eq!(cats["categories"].as_array().unwrap().len(), 11);

    let templates = scam_check::list_notice_templates();
    assert!(templates["templates"].as_array().unwrap().len() >= 7);

    // 1. real_estate_fees (MLIT 0.5-month default cap + junk add-on fees)
    let re = scam_check::analyze_scam_risk(&json!({
        "category": "real_estate_fees",
        "monthly_rent_jpy": 150_000,
        "brokerage_fee_jpy": 165_000,
        "signals": ["brokerage_over_half_month_no_consent", "mandatory_junk_fees"],
        "notes": "Charging 1 month brokerage + antibacterial spray and 24h support."
    }))
    .unwrap();
    let re_codes: Vec<&str> = re["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["code"].as_str())
        .collect();
    assert!(re_codes.contains(&"BROKERAGE_OVER_HALF_MONTH_DEFAULT"));
    assert!(re_codes.contains(&"OPTIONAL_MOVEIN_JUNK_FEES"));
    assert!(re["notice_templates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["id"] == "brokerage-cap"));

    // 2. moving_quotes (MLIT Standard Moving Terms cancel cap + upfront deposit)
    let mv = scam_check::analyze_scam_risk(&json!({
        "category": "moving_quotes",
        "cancel_days_before": 5,
        "cancel_fee_pct": 30.0,
        "signals": ["illegal_cancel_fee_3days", "upfront_deposit_demanded"]
    }))
    .unwrap();
    let mv_codes: Vec<&str> = mv["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["code"].as_str())
        .collect();
    assert!(mv_codes.contains(&"MLIT_MOVING_CANCEL_FEE_VIOLATION"));
    assert!(mv_codes.contains(&"PROHIBITED_MOVING_UPFRONT_DEPOSIT"));
    assert!(mv["notice_templates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["id"] == "moving-cancel"));

    // 3. telecom_nhk (8-day Initial Contract Cancellation + NHK Art. 64)
    let tel = scam_check::analyze_scam_risk(&json!({
        "category": "telecom_nhk",
        "sales_channel": "phone",
        "signals": ["fiber_reseller_pitch", "within_8_days_telecom", "nhk_no_tv_pressure"],
        "notes": "Called claiming NTT fiber switching and NHK collector demanded signup with no TV."
    }))
    .unwrap();
    assert_eq!(tel["cooling_off"]["eligible"], true);
    assert_eq!(tel["cooling_off"]["window_days"], 8);
    let tel_codes: Vec<&str> = tel["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["code"].as_str())
        .collect();
    assert!(tel_codes.contains(&"DECEPTIVE_FIBER_RESELLER_PITCH"));
    assert!(tel_codes.contains(&"NHK_UNWARRANTED_CONTRACT_PRESSURE"));
    assert!(tel["notice_templates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["id"] == "telecom-initial-cancel"));

    // 4. job_offer_noncompete (naitei rescission + illegal penalty + broad non-compete)
    let job = scam_check::analyze_scam_risk(&json!({
        "category": "job_offer_noncompete",
        "signals": ["naitei_rescinded", "quit_penalty_or_visa_repayment", "broad_noncompete_no_pay"]
    }))
    .unwrap();
    let job_codes: Vec<&str> = job["red_flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["code"].as_str())
        .collect();
    assert!(job_codes.contains(&"UNLAWFUL_NAITEI_RESCISSION"));
    assert!(job_codes.contains(&"ILLEGAL_LABOR_PENALTY_CLAUSE"));
    assert!(job_codes.contains(&"UNENFORCEABLE_BROAD_NONCOMPETE"));
    assert!(job["notice_templates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["id"] == "employment-written-grounds"));

    // 5. Door-to-door includes クーリング・オフ通知書 template
    let d2d = scam_check::analyze_scam_risk(&json!({
        "category": "door_to_door_inspection",
        "sales_channel": "door_to_door"
    }))
    .unwrap();
    assert!(d2d["notice_templates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["japanese_title"].as_str().unwrap().contains("クーリング・オフ")));
}

#[test]
fn loan_finder_verified_lenders_amortization_and_traps() {
    let list = tools::list_tools();
    let tool_arr = list["tools"].as_array().unwrap();
    assert_eq!(tool_arr.len(), 10);
    let tool_slugs: Vec<&str> = tool_arr
        .iter()
        .filter_map(|t| t["slug"].as_str())
        .collect();
    for expected in [
        "pr-points",
        "tax-residency",
        "moveout-cost",
        "loan-finder",
        "take-home",
        "furusato",
        "movein-cost",
        "mail-decoder",
        "medicine-checker",
        "form-helper",
    ] {
        assert!(
            tool_slugs.contains(&expected),
            "Missing expected tool '{expected}' in tools::list_tools()"
        );
    }

    // 1. Non-PR work visa + English needed buying a house:
    // PRESTIA is eligible with full_bilingual; Flat 35 & MUFG/Mizuho/BoY & SBI Shinsei are ineligible!
    let house_non_pr = tools::find_loans(&json!({
        "purpose": "house_buy",
        "visa_status": "work_visa_3plus",
        "japanese_ability": "english_needed",
        "loan_amount_jpy": "50,000,000",
        "term_years": "35",
        "quoted_apr_pct": "2.4",
        "down_payment_pct": "5"
    }))
    .unwrap();
    let lenders = house_non_pr["eligible_lenders"].as_array().unwrap();
    let find_lender = |id: &str| lenders.iter().find(|l| l["id"] == id).unwrap();
    assert_eq!(find_lender("prestia_housing")["eligibility_status"], "eligible");
    assert_eq!(find_lender("jhf_flat35")["eligibility_status"], "ineligible");
    assert_eq!(find_lender("sbi_shinsei_powersmart")["eligibility_status"], "ineligible");
    assert_eq!(find_lender("mufg_mizuho_boy_housing")["eligibility_status"], "ineligible");
    // Tokyo Star is conditional because English is needed
    assert_eq!(find_lender("tokyo_star_non_pr")["eligibility_status"], "conditional");
    // Down payment < 10% warning triggered
    assert!(house_non_pr["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("90%")));
    // Amortization math compares 2.4% vs 0.9% benchmark and shows positive yen savings
    assert!(house_non_pr["amortization_comparison"]["interest_difference_jpy"].as_i64().unwrap() > 10_000_000);

    // 2. Spouse of Japanese/PR unlocks SBI Shinsei, but Flat 35 STILL requires PR
    let house_spouse = tools::find_loans(&json!({
        "purpose": "house_buy",
        "visa_status": "spouse_jp_or_pr",
        "japanese_ability": "fluent"
    }))
    .unwrap();
    let sp_lenders = house_spouse["eligible_lenders"].as_array().unwrap();
    assert_eq!(
        sp_lenders.iter().find(|l| l["id"] == "sbi_shinsei_powersmart").unwrap()["eligibility_status"],
        "eligible"
    );
    assert_eq!(
        sp_lenders.iter().find(|l| l["id"] == "jhf_flat35").unwrap()["eligibility_status"],
        "ineligible"
    );

    // 3. Car loan amortization: ¥3M over 5 years at 6.9% dealer quote vs 2.5% bank benchmark
    let car = tools::find_loans(&json!({
        "purpose": "car",
        "visa_status": "pr",
        "japanese_ability": "fluent",
        "loan_amount_jpy": 3_000_000,
        "term_years": 5,
        "quoted_apr_pct": 6.9
    }))
    .unwrap();
    let amort = &car["amortization_comparison"];
    assert_eq!(amort["quoted_monthly_jpy"], 59_262);
    assert_eq!(amort["benchmark_monthly_jpy"], 53_242);
    assert!(amort["interest_difference_jpy"].as_i64().unwrap() > 350_000);
    assert!(car["loan_type_traps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t.as_str().unwrap().contains("Shoyuken Ryuho")));

    // 4. Education/Personal with illegal 22% APR on ¥1.5M triggers critical statutory cap alert
    let ribo = tools::find_loans(&json!({
        "purpose": "education_personal",
        "visa_status": "work_visa_3plus",
        "japanese_ability": "basic",
        "loan_amount_jpy": 1_500_000,
        "term_years": 3,
        "quoted_apr_pct": 22.0
    }))
    .unwrap();
    assert_eq!(ribo["verdict_level"], "critical");
    assert!(ribo["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("ILLEGAL INTEREST RATE ALERT")));

    // 5. Business startup on employee work visa flags visa-activity restriction
    let biz = tools::find_loans(&json!({
        "purpose": "business_startup",
        "visa_status": "work_visa_3plus",
        "japanese_ability": "fluent"
    }))
    .unwrap();
    assert!(biz["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("business management")));
}

#[test]
fn issue_2_etax_macos_mynaportal_guide_coverage_and_search() {
    let srv = TestServer::start();
    let fact = srv
        .get("/api/v1/agent/fact?q=e-Tax+MynaPortal+Mac+IC+card+reader&format=md")
        .text()
        .to_ascii_lowercase();
    assert!(
        fact.contains("taxes-kakutei-shinkoku-banking-kanto"),
        "Expected e-Tax macOS query to surface taxes-kakutei-shinkoku-banking-kanto: {fact}"
    );
    let md = srv
        .get("/api/v1/guides/taxes-kakutei-shinkoku-banking-kanto.md")
        .text()
        .to_ascii_lowercase();
    for kw in ["mac", "nfc", "ic card", "e-tax.nta.go.jp", "jpki.go.jp"] {
        assert!(md.contains(kw), "Missing keyword '{kw}' in e-Tax macOS guide");
    }
}

#[test]
fn issue_3_osaka_foreign_license_conversion_guide_and_search() {
    let srv = TestServer::start();
    let fact = srv
        .get("/api/v1/agent/fact?q=foreign+driver+license+conversion+gaiten+Osaka&format=md")
        .text()
        .to_ascii_lowercase();
    assert!(
        fact.contains("foreign-license-conversion-gaiten-osaka-kansai"),
        "Expected Osaka license query to surface foreign-license-conversion-gaiten-osaka-kansai: {fact}"
    );
    let md = srv
        .get("/api/v1/guides/foreign-license-conversion-gaiten-osaka-kansai.md")
        .text()
        .to_ascii_lowercase();
    for kw in ["kadoma", "komyoike", "osaka", "gaiten", "50-question", "90%", "police.pref.osaka.lg.jp"] {
        assert!(md.contains(kw), "Missing keyword '{kw}' in Osaka license guide");
    }
}

#[test]
fn issue_7_certified_contents_mail_guide_and_search() {
    let srv = TestServer::start();
    let fact = srv
        .get("/api/v1/agent/fact?q=certified+contents+mail+naiyo+shomei+delivery+proof&format=md")
        .text()
        .to_ascii_lowercase();
    assert!(
        fact.contains("certified-contents-mail-naiyo-shomei-delivery-proof-kanto"),
        "Expected Naiyo Shomei query to surface new guide: {fact}"
    );
    let md = srv
        .get("/api/v1/guides/certified-contents-mail-naiyo-shomei-delivery-proof-kanto.md")
        .text()
        .to_ascii_lowercase();
    for kw in ["haitatsu shomei", "e-naiyo", "post.japanpost.jp", "shuhai"] {
        assert!(md.contains(kw), "Missing keyword '{kw}' in Certified Contents Mail guide");
    }
}

#[test]
fn issue_9_parent_residence_card_renewal_proxy_guide_and_search() {
    let srv = TestServer::start();
    let fact = srv
        .get("/api/v1/agent/fact?q=renew+parent+residence+card+family+proxy+Shinagawa&format=md")
        .text()
        .to_ascii_lowercase();
    assert!(
        fact.contains("residence-card-renewal-parent-family-proxy-kanto"),
        "Expected parent residence card query to surface new guide: {fact}"
    );
    let md = srv
        .get("/api/v1/guides/residence-card-renewal-parent-family-proxy-kanto.md")
        .text()
        .to_ascii_lowercase();
    for kw in ["shinagawa", "ininjo", "shindansho", "nyuukokukanri10_00011", "16-3"] {
        assert!(md.contains(kw), "Missing keyword '{kw}' in parent Residence Card renewal guide");
    }
}

fn pct_encode_query(raw: &str) -> String {
    let mut out = String::new();
    for b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[test]
fn chinese_and_japanese_search_benchmark_and_ui_hygiene() {
    let srv = TestServer::start();

    // 1. User-reported Chinese queries + compound unspaced CJK queries + all 8 zh-Hans quick chips
    let zh_cases: &[(&str, &[&str])] = &[
        ("父母", &["bringing-parents-short-term-visitor-invitations-kanto"]),
        ("父母签证", &["bringing-parents-short-term-visitor-invitations-kanto"]),
        ("高龄父母", &["bringing-parents-short-term-visitor-invitations-kanto"]),
        ("父母探亲", &["bringing-parents-short-term-visitor-invitations-kanto"]),
        ("新生儿 30 天签证", &["registering-newborn-baby-30-day-visa-kanto"]),
        ("开设日本银行账户", &["opening-bank-account-credit-cards-cashless-kanto"]),
        ("税后薪资 故乡纳税", &["furusato-nozei-medical-deductions-gift-tax-kanto", "taxes-kakutei-shinkoku-banking-kanto"]),
        ("日语信件解码", &["mail-deliveries-customs-duties-importing-kanto"]),
        ("自行车罚款 保险", &["bicycles-registration-insurance-traffic-fines-kanto"]),
        ("退房押金纠纷", &["rental-contracts-tenant-rights-disputes-kanto"]),
        ("租房押金", &["rental-contracts-tenant-rights-disputes-kanto"]),
        ("太阳能板补助", &["solar-panels-subsidies-kanto"]),
        ("确定申告", &["taxes-kakutei-shinkoku-banking-kanto"]),
        ("买房贷款", &["mortgages-home-loans-buying-property-kanto", "loans-in-japan-house-car-solar-foreigners-kanto"]),
        ("幼儿园报名", &["daycare-hoikuen-kanto"]),
        ("搬家手续", &["ward-office-juminhyo-inkan-moving-kanto", "moving-companies-estimates-address-change-kanto"]),
        ("永住积分", &["visas-permanent-residency-hsp-kanto"]),
        ("带药入境", &["dentists-prescriptions-checkups-importing-medicine-kanto"]),
        ("换驾照", &["driving-license-conversion-car-ownership-kanto"]),
        ("医保看病", &["health-insurance-high-cost-medical-kanto"]),
        ("垃圾分类", &["utilities-garbage-sodai-gomi-disaster-prep-kanto"]),
    ];

    let mut zh_failures = Vec::new();
    for (query, expected_any) in zh_cases {
        let enc = pct_encode_query(query);
        let body = srv.get(&format!("/api/v1/search?q={enc}&limit=5")).json().unwrap();
        let results = body["results"].as_array().unwrap();
        let top3: Vec<&str> = results
            .iter()
            .take(3)
            .filter_map(|r| r["slug"].as_str())
            .collect();
        if !expected_any.iter().any(|exp| top3.contains(exp)) {
            zh_failures.push(format!(
                "zh query '{query}': expected one of {expected_any:?} in top 3, got {top3:?}"
            ));
        }
    }
    assert!(
        zh_failures.is_empty(),
        "Chinese search failures:\n{}",
        zh_failures.join("\n")
    );

    // 2. Japanese queries (including user-reported '親' and all 8 ja quick chips)
    let ja_cases: &[(&str, &[&str])] = &[
        ("親", &["bringing-parents-short-term-visitor-invitations-kanto"]),
        ("新生児 30日 ビザ", &["registering-newborn-baby-30-day-visa-kanto"]),
        ("銀行口座 開設", &["opening-bank-account-credit-cards-cashless-kanto"]),
        ("手取り ふるさと納税", &["furusato-nozei-medical-deductions-gift-tax-kanto", "taxes-kakutei-shinkoku-banking-kanto"]),
        ("郵便物 解読", &["mail-deliveries-customs-duties-importing-kanto"]),
        ("自転車 反則金 保険", &["bicycles-registration-insurance-traffic-fines-kanto"]),
        ("敷金 退去費用", &["rental-contracts-tenant-rights-disputes-kanto"]),
        ("太陽光パネル 補助金", &["solar-panels-subsidies-kanto"]),
        ("確定申告", &["taxes-kakutei-shinkoku-banking-kanto"]),
        ("住宅ローン", &["mortgages-home-loans-buying-property-kanto", "loans-in-japan-house-car-solar-foreigners-kanto"]),
    ];

    let mut ja_failures = Vec::new();
    for (query, expected_any) in ja_cases {
        let enc = pct_encode_query(query);
        let body = srv.get(&format!("/api/v1/search?q={enc}&limit=5")).json().unwrap();
        let results = body["results"].as_array().unwrap();
        let top3: Vec<&str> = results
            .iter()
            .take(3)
            .filter_map(|r| r["slug"].as_str())
            .collect();
        if !expected_any.iter().any(|exp| top3.contains(exp)) {
            ja_failures.push(format!(
                "ja query '{query}': expected one of {expected_any:?} in top 3, got {top3:?}"
            ));
        }
    }
    assert!(
        ja_failures.is_empty(),
        "Japanese search failures:\n{}",
        ja_failures.join("\n")
    );

    // 3. Exact SSR verification of user-reported bugs in zh-Hans UI
    let parents_html = srv
        .get(&format!("/?q={}&lang=zh-Hans", pct_encode_query("父母")))
        .text();
    assert!(
        parents_html.contains("bringing-parents-short-term-visitor-invitations-kanto"),
        "/?q=父母&lang=zh-Hans must return the parents invitation guide"
    );
    assert!(
        !parents_html.contains("暂未收录关于"),
        "/?q=父母&lang=zh-Hans must NOT show empty state"
    );

    // Exact mode (exact=1) and /guides?q=父母 must also work in Chinese
    let exact_html = srv
        .get(&format!("/?q={}&exact=1&lang=zh-Hans", pct_encode_query("父母")))
        .text();
    assert!(
        exact_html.contains("bringing-parents-short-term-visitor-invitations-kanto"),
        "/?q=父母&exact=1&lang=zh-Hans must match localized Chinese guide content"
    );
    let guides_html = srv
        .get(&format!("/guides?q={}&lang=zh-Hans", pct_encode_query("父母")))
        .text();
    assert!(
        guides_html.contains("bringing-parents-short-term-visitor-invitations-kanto"),
        "/guides?q=父母&lang=zh-Hans must return the parents invitation guide"
    );

    // Suggest endpoint works in Chinese
    let sug = srv
        .get(&format!("/api/v1/search/suggest?q={}", pct_encode_query("父母")))
        .json()
        .unwrap();
    assert!(
        !sug["suggestions"].as_array().unwrap().is_empty(),
        "/api/v1/search/suggest?q=父母 must return localized suggestions"
    );

    // Related chips (`相关`) on zh-Hans must render cleanly and NEVER leak Japanese hiragana/katakana
    // or unrelated low-scoring tax terms like 修正申告・更正の請求
    for q in ["親", "父母"] {
        let html = srv
            .get(&format!("/?q={}&lang=zh-Hans", pct_encode_query(q)))
            .text();
        let start = html
            .find(r#"<div class="search-suggest-row">"#)
            .unwrap_or_else(|| panic!("Expected zh-Hans 相关 row for '{q}'"));
        let row_end = html[start..].find("</div>").map(|i| start + i).unwrap_or(html.len());
        let row = &html[start..row_end];
        assert!(
            !row.contains("招へい理由書") && !row.contains("更正の請求"),
            "zh-Hans 相关 row for '{q}' leaked Japanese kana / unrelated terms: {row}"
        );
        assert!(
            !row.chars().any(|c| ('\u{3040}'..='\u{30FF}').contains(&c)),
            "zh-Hans 相关 row for '{q}' must not contain hiragana/katakana: {row}"
        );
    }

    // Simplified Chinese city name triggers Instant City Desk card
    let kamakura_html = srv
        .get(&format!("/?q={}&lang=zh-Hans", pct_encode_query("镰仓")))
        .text();
    assert!(
        kamakura_html.contains("instant-answer") && kamakura_html.contains("/areas/kamakura-shi"),
        "Searching 镰仓 in zh-Hans must show the instant Kamakura city desk card"
    );
}

#[test]
fn chinese_tool_searchers_cover_phrases_mail_medicine_and_calendar() {
    let srv = TestServer::start();

    // Cross-entity Chinese searches
    let city = srv
        .get(&format!("/api/v1/search?q={}", pct_encode_query("横滨")))
        .json()
        .unwrap();
    assert!(
        city["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "area" && e["slug"] == "yokohama-shi"),
        "Expected yokohama-shi area hub for 横滨: {:?}",
        city["related_entities"]
    );

    let takehome = srv
        .get(&format!("/api/v1/search?q={}", pct_encode_query("税后薪资")))
        .json()
        .unwrap();
    assert!(
        takehome["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "tool" && e["slug"] == "take-home"),
        "Expected take-home calculator for 税后薪资: {:?}",
        takehome["related_entities"]
    );

    let scam = srv
        .get(&format!("/api/v1/search?q={}", pct_encode_query("防骗")))
        .json()
        .unwrap();
    assert!(
        scam["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["slug"] == "scam-check"),
        "Expected scam-check for 防骗: {:?}",
        scam["related_entities"]
    );

    // Tool-level searchers in Chinese
    let phrases_res = srv
        .get(&format!("/api/v1/phrases?q={}", pct_encode_query("押金")))
        .json()
        .unwrap();
    assert!(
        phrases_res["total"].as_u64().unwrap_or(0) >= 1,
        "Expected /api/v1/phrases?q=押金 to match Chinese term meanings: {phrases_res}"
    );
    let phrases_compound = srv
        .get(&format!("/api/v1/phrases?q={}", pct_encode_query("租房押金")))
        .json()
        .unwrap();
    assert!(
        phrases_compound["total"].as_u64().unwrap_or(0) >= 1,
        "Expected /api/v1/phrases?q=租房押金 compound query to match via CJK bigrams: {phrases_compound}"
    );

    let mail_res = srv
        .get(&format!("/api/v1/tools/mail-decoder?q={}", pct_encode_query("雇主代扣住民税")))
        .json()
        .unwrap();
    assert!(
        mail_res["total"].as_u64().unwrap_or(0) >= 1,
        "Expected /api/v1/tools/mail-decoder to match Chinese titles: {mail_res}"
    );

    let med_res = srv
        .get(&format!("/api/v1/tools/medicine-checker?q={}", pct_encode_query("处方")))
        .json()
        .unwrap();
    assert!(
        med_res["total"].as_u64().unwrap_or(0) >= 1,
        "Expected /api/v1/tools/medicine-checker to match Chinese text: {med_res}"
    );

    let cal_res = srv
        .get(&format!("/api/v1/calendar?q={}", pct_encode_query("报税")))
        .json()
        .unwrap();
    assert!(
        cal_res["total"].as_u64().unwrap_or(0) >= 1,
        "Expected /api/v1/calendar?q=报税 to match Chinese deadlines: {cal_res}"
    );
}
