# Critical User Journeys (CUJs) — End-to-End Test Specification

All 9 Critical User Journeys below are implemented as automated end-to-end tests in [`tests/cuj_e2e.rs`](../tests/cuj_e2e.rs) running against a live Rust `japanhandbook-server`, real SQLite WAL storage, disk-backed encrypted blobs, the client-side OpenSSL vault crypto SDK, the client-side local matcher, the Pure-Rust zero-JS SSR UI, and the compiled `japanhandbook` CLI binary.

---

## CUJ 1: Sangenjaya (Setagaya-ku) Family Navigating Daycare & Babysitters (Zero-Knowledge)
- **Test**: `cuj1_sangenjaya_family_daycare_babysitter_zero_knowledge_journey`
- **Persona**: Long-term resident parent living in Sangenjaya (Setagaya-ku) with a 2-year-old child.
- **Flow**:
  1. Registers account and issues a scoped Personal API Key (`jh_pat_...`) for their local AI assistant.
  2. Client encrypts household PII (`neighborhood: "Sangenjaya"`, `child_age: 2`, babysitter/hoikuen interests) and a babysitter contract PDF using `PBKDF2-SHA256` + `AES-256-GCM`, then uploads opaque envelopes via the Personal API Key.
  3. Agent fetches public Kanto guides, decrypts the household profile strictly locally, and runs `match_guides_locally` to surface `daycare-hoikuen-kanto`, `babysitters-childcare-support-kanto`, early-childcare deadline alerts, and Setagaya-ku primary `.lg.jp` links.
  4. **Verification**: Inspects raw SQLite database bytes and captured server logs to prove zero plaintext family PII or contract contents exist on the server.

## CUJ 2: Kanto Homeowner Planning Solar Panels, Battery & Eco-Renovation Subsidies
- **Test**: `cuj2_homeowner_solar_battery_renovation_subsidies_journey`
- **Persona**: Foreign homeowner in Tokyo researching solar panels, home batteries, and window insulation grants.
- **Flow**:
  1. Scrapes `solar-panels-subsidies-kanto.md` and verifies Cool Net Tokyo primary links, *Kofu Kettei Mae Chakko* pre-application warnings, and `ETag`/`If-None-Match` -> `304 Not Modified` caching.
  2. Runs local matcher and verifies both `solar-panels-subsidies-kanto` and `home-renovations-eco-subsidies-kanto` rank in the top 2 alongside the critical pre-contract sequencing alert.
  3. Uploads an encrypted 5kW solar + battery contractor quote to the zero-knowledge document vault and submits a targeted Info Request (`target_slug: "solar-panels-subsidies-kanto"`) asking for Nerima-ku ward top-up caps.

## CUJ 3: Year-6 Resident Preparing Kakutei Shinkoku, Bank Transfers & My Number Guardrail
- **Test**: `cuj3_year6_resident_taxes_remittances_and_my_number_guardrail_journey`
- **Persona**: Permanent Resident in Year 6 preparing tax filings and overseas remittances.
- **Flow**:
  1. Retrieves all 4 finance guides (`taxes-kakutei-shinkoku-banking-kanto`, `currency-exchange-overseas-remittances-kanto`, `nisa-ideco-pensions-retirement-kanto`, `furusato-nozei-medical-deductions-gift-tax-kanto`).
  2. Runs local matcher and confirms both the **Year 6+ Overseas Asset Report (>¥50M)** alert and **Table 2 PR Worldwide Gift/Inheritance Tax** alert fire.
  3. Encrypts and round-trips a *Gensen Choshuhyo* withholding slip (`doc_kind: "tax_slip"`) via Personal API Key.
  4. Attempts to submit a My Number (`1234-5678-9012`) in a request -> immediately blocked with `422 MY_NUMBER_PROHIBITED`.

## CUJ 4: Full Living-Document Loop (Request -> Upvote -> Agent PR -> Maintainer Merge -> Auto-Fulfill)
- **Test**: `cuj4_end_to_end_living_document_request_upvote_pr_review_merge_journey`
- **Persona**: Resident A (requester), Resident B + AI research agent (upvoter/contributor), and Human Maintainer.
- **Flow**:
  1. Resident A opens an Info Request for Kanto dog registration & annual rabies vaccinations.
  2. Resident B upvotes the request (`vote_count: 2`).
  3. Resident B's Personal AI Agent submits a cited `create_guide` proposal linked via `request_id` (`MHLW` `.go.jp` citation) -> guide remains unpublished (`404`, non-wiki guarantee) while request transitions to `proposal_linked`.
  4. Maintainer approves & merges via `session_only` auth -> guide immediately publishes to `/api/v1/guides`, `/llms.txt`, and `/llms-full.txt`, AND the linked Info Request automatically transitions to `fulfilled`.

## CUJ 5: End-to-End `japanhandbook` Rust CLI Agent Workflow & Static Corpus Export
- **Test**: `cuj5_rust_cli_agent_workflow_export_corpus_and_rate_limit_defense`
- **Persona**: Developer / power user driving the platform through the compiled `japanhandbook` CLI binary.
- **Flow**:
  1. Executes `japanhandbook guides get mortgages-home-loans-buying-property-kanto --format md` against live HTTP server and verifies JHF Flat 35 primary citations.
  2. Executes `japanhandbook vault put-item` / `get-item` and `japanhandbook vault put-doc` / `get-doc` round-trips with client-side encryption.
  3. Executes `japanhandbook match`, `japanhandbook requests create`, `japanhandbook taxonomy`, and `japanhandbook export-corpus` (verifying generated static `llms.txt`, `llms-full.txt`, `openapi.json`, and per-guide Markdown files).

## CUJ 6: Cross-Domain Life Transitions (Moving, Job Change, Leaving Japan) & Citation Audit
- **Test**: `cuj6_life_transition_moving_job_change_leaving_japan_and_citation_audit`
- **Persona**: Resident planning a job transition or permanent departure from Japan.
- **Flow**:
  1. Queries `?life_stage=leaving_japan`, `?q=納税管理人` (Japanese statutory term search), and `?topic=hello-work` across domains.
  2. Runs `japanhandbook audit-citations --min-verified-date 2026-12-01` and verifies all guides and primary citations pass with zero issues.

## CUJ 7: Exterior (*Gaiko*) Contractor Trap — Matching Portal Honeypot & Illegal Sub-¥5M Split
- **Test**: `cuj7_exterior_gaiko_matching_portal_and_illegal_5m_split_scam_check`
- **Persona**: Foreign homeowner building a custom house who received a ¥10M exterior quote via a Japanese multi-quote matching portal (*ikkatsu mitsumori*).
- **Flow**:
  1. Submits quote parameters to `POST /api/v1/scam-check/analyze` (referral portal, ¥10M total, 50% upfront, unverified MLIT license, offer to split into two sub-¥5M contracts, all-*isshiki* lump sum, unexplained back-of-contract clauses, builder warranty interface conflict).
  2. Verifies `CRITICAL` verdict firing `REFERRAL_PORTAL_HONEYPOT`, `UNVERIFIED_OR_MISSING_5M_LICENSE`, `ILLEGAL_CONTRACT_SPLITTING`, `EXTREME_UPFRONT_DEPOSIT`, `OPAQUE_LUMP_SUM_QUOTE`, `ABUSIVE_CONTRACT_CLAUSES`, and `HOUSE_WARRANTY_INTERFACE_RISK`, citing MLIT ETSURAN2 and `building-a-house-exterior-gaiko-kanto`.
  3. Submits the same scenario through the zero-JS Pure-Rust SSR HTML form (`POST /scam-check`) and verifies `script-src 'none'` CSP and rendered critical verdict with zero `<script>` tags.

## CUJ 8: Solar Subsidy 17-Yr/6-Yr Clawback Trap, High-APR Affiliate Loan & Cross-Border Tax/FX Check
- **Test**: `cuj8_solar_subsidy_clawback_high_apr_loan_and_tax_fx_check`
- **Persona**: Homeowner evaluating a referral-portal solar + battery contract with a 5.1% variable *shinpan* loan while planning to relocate within 1 year, plus settling cross-border taxes.
- **Flow**:
  1. Analyzes a 7.44 kW + 13.3 kWh ¥3.2M subsidized solar quote with 5.1% APR and 1-year relocation window -> triggers `SUBSIDY_CLAWBACK_UNDISCLOSED`, `HIGH_APR_SOLAR_LOAN`, `SCAFFOLDING_RUSH_PRESSURE`, and `REFERRAL_PORTAL_HONEYPOT`, returning the exact Japanese `財産処分承認申請` verification question for city hall.
  2. Runs `japanhandbook scam-check` CLI on a tax-phishing SMS + PayPal FX conversion scenario -> flags `TAX_OR_DELIVERY_PHISHING` and `HIDDEN_FX_CONVERSION_MARKUP`.

## CUJ 9: Google-Style Typo/Intent Search & Zero-JS Fullscreen Ward Counter Mode
- **Test**: `cuj9_google_style_typo_intent_search_and_zero_js_counter_mode`
- **Persona**: Resident searching with typos and plain English, then showing Japanese counter phrases at city hall / a contractor meeting.
- **Flow**:
  1. Queries `/api/v1/search?q=soler+panle+subsidy` (typo-corrected to `solar-panels-subsidies-kanto`) and `?q=landlord+keeping+deposit` (intent-expanded to `rental-contracts-tenant-rights-disputes-kanto`).
  2. Runs `japanhandbook search "gaiko exterior contractor"` via CLI -> surfaces `building-a-house-exterior-gaiko-kanto`.
  3. Verifies Pure-Rust SSR `/`, `/guides/building-a-house-exterior-gaiko-kanto`, and fullscreen `/counter/building-a-house-exterior-gaiko-kanto/1` (`窓口でお見せください`) all serve with strict `script-src 'none'` and zero `<script>` tags.
