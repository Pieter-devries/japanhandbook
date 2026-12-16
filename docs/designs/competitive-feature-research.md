# JapanHandbook — Competitive Feature Research, FY2026 Statutory Synthesis & Zero-JS Architecture

> **Status:** Wave 1 Synthesis & Wave 2 Architecture Blueprint (v1.1 Expansion)  
> **Scope:** 6 new zero-JS resident tools integrated into JapanHandbook's Pure-Rust SSR, REST API (`/api/v1/*`), and `japanhandbook` CLI without increasing top-level nav complexity or loosening Zero-JS / Zero-PII / My Number guarantees.

---

## 1. Competitive Feature Audit & UX Benchmark Synthesis

To beat fragmented expat blogs, ad-heavy broker funnels, and JS-heavy single-purpose calculators, Wave 1 benchmarked 14 leading Japan expat, financial, and civic platforms alongside global civic design systems:

| Platform | Domain | Best UX & Product Patterns | Concrete Gaps JapanHandbook Beats (100% Zero-JS) |
| :--- | :--- | :--- | :--- |
| **kei3.japanfinance.org** | Take-home pay | Multi-mode inputs (salary + bonus, RSU, Blue Return, commuting); official NTA tooltips; percentile framing | Lacks coupled Furusato Nozei safe cap, Year-1 vs. Year-2 Resident Tax June lag alert, housing affordability handoff, and requires client JS |
| **japantaxcalculator.com** | Take-home pay | Instant employee vs. freelancer toggle; color-coded percentage split bar (Tax / Shakai Hoken / Net); annual + monthly cards | Missing FY2026 Basic Deduction (`¥1.04M`) & Employment Deduction (`¥740k`) overhaul and FY2026 `0.23%` Child Support levy; no Kanto prefecture rate switching |
| **japanfinance.tools** | Cross-border tax | High-friction expat edge tools (Inheritance, Gift, Tax Residency Q&A, RSU Buddy) | Disconnected from daily-life handbook, ward offices, and printable City Hall sheets; zero Japanese counter phrases |
| **RetireJapan** | Long-term finance | Clear plain-English explanations of NISA, iDeCo, Furusato Nozei, and Resident Tax mechanics | Prose-heavy format with no live calculators, structured `.ics` deadlines, or printable checklists |
| **Satofull / Furusato Choice** | Furusato simulators | Simple vs. Detailed progressive disclosure funnel; safety margin buffer below hard cap | Japanese-only e-commerce funnel requiring login to save; no English explanation of tax-year lag or Permanent Residency tax-compliance impact |
| **MailMate** | Mail & bill triage | Email-style triage (`sender`, `amount/deadline`, `action needed`) and plain-English notice summaries | Paid SaaS (`mailmate.jp`); no zero-PII self-serve decoder, no My Number safety guard, no paper field anatomy or ward counter phrases |
| **Affarah / Moklav** | Move-in & Furusato | Itemized move-in breakdown (`shikikin`, `reikin`, brokerage `0.5` vs `1.0 mo`, guarantor `50–100%`); Refundable vs. Prepaid vs. Sunk ratio | Brokerage lead-gen funnels; omit UR "4 Zeros" (`礼金/仲介/更新/保証人 0円`) savings comparison and net take-home affordability (`<= 30%`) check |
| **TokyoDev** | Tech expat guides | Deep, accurate engineering-resident context on taxes, visas, and housing | Niche software-engineer articles; no interactive calculators, mail decoder, `.ics` calendar, or ward comparison matrix |
| **Japan-Guide / GaijinPot / Tokyo Cheapo** | Living & lifestyle | Readable neighborhood vibe guides and consumer tips | Editorial blogs with mixed/dated figures lacking primary `.go.jp`/`.lg.jp` citations, calculators, or City Hall counter packets |
| **Tokyo-Tsunagari (TIPS) / CLAIR** | Official / quasi-gov | Authoritative multilingual orientation portals (`clair.or.jp`, `tokyo-tsunagari.or.jp`) | Siloed across agencies and PDFs; no interactive estimators, `.ics` deadline export, or unified mail/phrase search |
| **All About Berlin** | Civic handbook benchmark | Pairs plain-English guides directly with single-purpose calculators, letter helpers, and a centralized glossary (`/phrases`) | JapanHandbook matches this cohesion while enforcing strict zero-JS CSP (`script-src 'none'`) and primary statutory citations |
| **GOV.UK** | Civic design system | 2/3 form measure (`--flow-width: 640px`), verdict-first `.verdict` banner, KPI `.calc-stat-grid`, key-value `.breakdown-list`, native `<details>` progressive disclosure, stateless `GET` flows | Adopted natively in Pure-Rust SSR + `web/handbook.css` |
| **Singapore LifeSG** | Moments of Life | Bundles cross-agency tasks by real-world life events rather than ministry silos, with concrete day-count timelines | Drives `/checklist` and `/calendar` action windows (`8-day`, `14-day`, `20-day`, `30-day`) |

### Key UX Principles Adopted in Zero-JS Pure HTML + CSS
1. **Stateless `GET`-First Calculators & Checklists:** Bookmarkable, shareable, Back-button-safe URLs that echo submitted inputs and chain state across tools (e.g., `/tools/take-home` → `/tools/movein-cost?monthly_net_income_yen=...` → `/areas/compare`).
2. **Progressive Disclosure via Native `<details class="disclosure">`:** Default calculators stay focused on 3–5 core fields while optional adjustments (age 40–64 Nursing Care, iDeCo, dependents, fire insurance, lock change, padded add-on fees) expand without JS.
3. **Pure-CSS Proportionality & Scannable Verdicts:** Stacked CSS ratio bars (`Net vs. Tax vs. Social Insurance`; `Refundable vs. Prepaid Rent vs. Sunk Fees`) using semantic CSS classes (zero inline `style="..."`), paired with verdict-first callouts.
4. **Mail Triage Card Anatomy:** `Document Type | Sender | Urgency & Deadline | Paper Anatomy (Kanji → English) | Action Steps | Scam/Verification Rule | Ward Phrase | Official URL`.
5. **Responsive Ward Comparison Without Mobile Horizontal Scroll:** Attribute-grouped `.compare-card` 2-up blocks at `375px–767px`, transitioning to a sticky-first-column `.compare-table` at `>= 1024px`.

---

## 2. Verified FY2025 vs. FY2026 Statutory Parameters (As of December 2026)

### 2.1 NTA National Income Tax (`所得税`) & FY2026 Reform
*Effective December 1, 2026 (`令和8年分`), governing 2026 year-end adjustments (`年末調整`) and final returns:*
- **7 Statutory Tax Brackets (NTA Tax Answer No. 2260, +2.1% Special Reconstruction Surtax):**
  - `¥1,000–¥1,949,000`: **5%** (`- ¥0`)
  - `¥1,950,000–¥3,299,000`: **10%** (`- ¥97,500`)
  - `¥3,300,000–¥6,949,000`: **20%** (`- ¥427,500`)
  - `¥6,950,000–¥8,999,000`: **23%** (`- ¥636,000`)
  - `¥9,000,000–¥17,999,000`: **33%** (`- ¥1,536,000`)
  - `¥18,000,000–¥39,999,000`: **40%** (`- ¥2,796,000`)
  - `>= ¥40,000,000`: **45%** (`- ¥4,796,000`)
- **Basic Deduction (`基礎控除`, No. 1199 & `2026kiso`):**
  - **FY2026 (`令和8年分`):** Base `¥620,000` plus FY2026–2027 special addition: `<= ¥4.89M` total income → **`¥1,040,000`** (`¥620k + ¥420k`); `<= ¥6.55M` → **`¥670,000`**; `<= ¥23.50M` → **`¥620,000`**; `<= ¥24.00M` → `¥480,000`; `<= ¥24.50M` → `¥320,000`; `<= ¥25.00M` → `¥160,000`; `> ¥25.00M` → `¥0`.
  - **FY2025 (`令和7年分`):** `<= ¥1.32M` → `¥950,000`; `<= ¥3.36M` → `¥880,000`; `<= ¥4.89M` → `¥680,000`; `<= ¥6.55M` → `¥630,000`; `<= ¥23.50M` → `¥580,000` (with same upper phase-outs).
- **Employment Income Deduction (`給与所得控除`, No. 1410):**
  - **FY2026:** Minimum raised from `¥650,000` (FY2025) to **`¥740,000`** (for salary `<= ¥2,200,000`), lifting the national tax-free employment income threshold from `¥1.60M` to **`¥1.78M`**. Upper brackets (`30% + ¥80k`, `20% + ¥440k`, `10% + ¥1.10M`, **`¥1,950,000`** cap over `¥8.50M`) remain unchanged.

### 2.2 Social Insurance (`社会保険`, Kanto FY2026 vs. FY2025)
| Premium | FY2025 Employee | FY2026 Employee | Statutory Cap & Effective Timing |
| :--- | :---: | :---: | :--- |
| **Kyokai Kenpo — Tokyo** | `4.955%` | **`4.925%`** | Total `9.85%`; effective Mar 2026 (`3月分`); Grade 50 monthly cap `¥1,390,000`, bonus cap `¥5,730,000/yr` |
| **Kyokai Kenpo — Kanagawa** | `4.960%` | **`4.960%`** | Total `9.92%`; same monthly & annual bonus caps |
| **Kyokai Kenpo — Saitama** | `4.880%` | **`4.835%`** | Total `9.67%`; same monthly & annual bonus caps |
| **Kyokai Kenpo — Chiba** | `4.895%` | **`4.865%`** | Total `9.73%`; same monthly & annual bonus caps |
| **Nursing Care (`介護保険`, Age 40–64)** | `0.795%` | **`0.810%`** | Total `1.62%` nationwide; effective Mar 2026 (`3月分`) |
| **Child & Childcare Support (`子ども・子育て支援金`)** | N/A | **`0.115%`** | Total **`0.23%`**; new statutory levy effective Apr 2026 (`4月分`) on monthly SMR & bonus |
| **Kosei Nenkin (`厚生年金`)** | `9.150%` | **`9.150%`** | Total `18.30%`; Grade 32 monthly cap `¥650,000`, bonus cap `¥1,500,000/payment` |
| **National Pension (`国民年金`)** | `¥17,510/mo` | **`¥17,920/mo`** | Flat monthly premium (Apr 2026–Mar 2027) |
| **Employment Insurance (`雇用保険`, General)** | `0.550%` | **`0.500%`** | Total `1.35%` (`5/1,000` employee, Apr 2026–Mar 2027) |

### 2.3 MIC Resident Tax (`住民税`) & Furusato Nozei Safe Cap
- **Resident Tax:** **10%** income levy (`所得割`, 4% pref + 6% municipal or 2% + 8% designated cities) + **¥5,000/yr** flat per-capita (`均等割 ¥4,000` + national Forest Environment Tax `¥1,000`). Resident Tax Basic Deduction remains `¥430,000`; Resident Tax Employment Deduction minimum shifts to `¥740,000` in FY2027 (`令和9年度`, levied on 2026 income). Billed in arrears starting **June** (meaning Year-1 arrivals face `¥0` Resident Tax until June of Year 2).
- **Furusato Nozei Cap Formula (MIC Mechanism):**
  `Hard Cap ≈ (Resident_Tax_Income_Levy × 20%) / (90% − Income_Tax_Marginal_Rate × 1.021) + ¥2,000`
  JapanHandbook surfaces both the theoretical ceiling and a **Safe Buffer Cap** (`max(0, hard_cap - ¥4,000)`) with clear One-Stop (`<= 5` municipalities, Jan 10 postmark) vs. `Kakutei Shinkoku` rules.

### 2.4 MLIT Brokerage Act Art. 46 & UR "4 Zeros"
- **Brokerage Fee Cap (`仲介手数料`):** Combined landlord + tenant commission cannot exceed `1.0 month + 10% tax`. Residential default is **`<= 0.5 month + 10% tax` (`0.55 mo`)** per party; charging `1.0 month + 10% tax` (`1.10 mo`) to the tenant requires **explicit prior consent before brokerage engagement**, never retroactively at signing (note statutory low-value `空き家等` exception; always verify terms directly with agency/landlord).
- **UR Rental Housing (`ur-net.go.jp/chintai/whats/`):** **4 Zeros (`4つのナシ`)** — `¥0` key money (`礼金`), `¥0` brokerage fee (`仲介手数料`), `¥0` renewal fee (`更新料`), and `¥0` guarantor/guarantor-company (`保証人`).

---

## 3. Cohesive Zero-JS Feature Architecture

All 6 new capabilities share JapanHandbook's single Pure-Rust service layer (`src/services/*`) and SSR view modules (`src/web_ui_extras.rs` + `src/web_ui.rs`), keep the 5-item top/mobile navigation bar unchanged (`Guides | Areas | Tools | Scam check | Ask us`), enforce strict CSP (`script-src 'none'`), and enforce `src/my_number_guard.rs` (`422 MY_NUMBER_PROHIBITED`):

| Capability | Web SSR Route | JSON API / Export | Pure-Rust Service Module | Grounding Data Source |
| :--- | :--- | :--- | :--- | :--- |
| **Take-Home Pay & Furusato** | `GET/POST /tools/take-home` | `POST /api/v1/tools/take-home` | `src/services/salary_tax.rs` | 2026 Income Tax / FY2026 Kyokai Kenpo / JPS / MHLW / MIC tables |
| **Move-In Cost & Affordability** | `GET/POST /tools/movein-cost` | `POST /api/v1/tools/movein-cost` | `src/services/movein_cost.rs` | MLIT Art. 46, Genjo Kaifuku, UR 4 Zeros |
| **Mail & Notice Decoder** | `GET /tools/mail-decoder` | `GET/POST /api/v1/tools/mail-decoder` | `src/services/mail_decoder.rs` | `data_sources/mail_decoder.json` (35 items, 5 categories) |
| **Bilingual Phrasebook** | `GET /phrases` | `GET /api/v1/phrases` | `src/services/phrases.rs` | `crate::seeds::all_kanto_guides()` (448 `JapaneseTerm` flashcards, zero duplication) |
| **Resident Calendar & `.ics`** | `GET /calendar` | `GET /api/v1/calendar`, `/calendar.ics`, `/calendar/event/:id.ics` | `src/services/calendar.rs` | `data_sources/civic_deadlines.json` (31 deadlines: 17 annual + 14 life-event windows) |
| **My Japan Checklist** | `GET /checklist` | `GET/POST /api/v1/checklist` | `src/services/checklist.rs` | Wraps `local_matcher.rs`, `guides`, `areas`, `packets`, `tools::list_tools`, `calendar` |
| **Ward Comparison** | `GET /areas/compare` | `GET /api/v1/areas/compare` | `src/areas.rs` + `src/web_ui_extras.rs` | 10 `AreaHub` datasets (`areas/*.json`) |

### Cross-Safety & Citation Governance
- **My Number Safety:** All `id`, `slug`, `keywords`, and quick-search chips in `mail_decoder.json` and `civic_deadlines.json` use `maina-card-...` / `マイナカード` naming and contain **zero** `mynumber` / `マイナンバー` / `個人番号` / `通知カード` substrings or 12-digit numeric examples, ensuring interactive queries never collide with `src/my_number_guard.rs`.
- **Primary Citation Allowlist:** Every entry in `data_sources/mail_decoder.json` and `data_sources/civic_deadlines.json` is validated at startup by `crate::citations::validate_citations_slice` (`.go.jp`, `.lg.jp`, `metro.tokyo.jp`, `pref.kanagawa.jp`, `city.*.jp`, `clair.or.jp`, `houterasu.or.jp`, `tokyo-tsunagari.or.jp`, `tokyo-co2down.jp`, `kyoukaikenpo.or.jp`, `ideco-koushiki.jp`) and live-probed with `scripts/check_live_links.py` for zero `404`/`410` dead links.
