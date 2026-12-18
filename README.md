# JapanHandbook (`japanhandbook.jp`) — 100% Pure-Rust Civic Handbook

AI-native, primary-source-backed civic handbook for foreign long-term residents in Japan (Kanto & Kansai; nationwide statutory law), featuring **98 verified guides** (447+ live `.go.jp`/`.lg.jp` citations), **13 municipal hubs**, **16 printable counter packets**, **14 zero-JS calculators & tools**, full **EN / JA / zh-Hans** parity, an ultra-cheap AI agent fact API (`/api/v1/agent/fact`), and a zero-knowledge personal vault — built **100% in Rust** (`script-src 'none'`).

> **100% Pure Rust & Zero JavaScript (`script-src 'none'`)**: Zero `.js`, `.ts`, or Node.js files anywhere in the repo. The Warm Cream Civic Handbook UI is server-rendered directly in Rust (`src/web_ui.rs`) with strict `Content-Security-Policy: script-src 'none'`, styled by disk-served swappable CSS (`web/tokens.css` & `web/handbook.css`) so visual edits refresh immediately without recompiling Rust.

---

## Why Pure Rust? (Ultra-Lightweight & Low-Cost Footprint)

Monetization is intentionally deferred, so operating cost is minimized from day one:
- **Single native binary (`japanhandbook-server`)**: Compiles offline with only 5 minimal crates (`serde`, `serde_json`, `rusqlite`, `regex`, `clap`) + system `libsqlite3` and OpenSSL `libcrypto`.
- **Sub-10 MB runtime memory footprint**: Bounded worker thread pool, embedded SQLite (`WAL` mode, `foreign_keys = ON`, `busy_timeout = 5000`), local UUID-addressed encrypted blobs (`$DATA_DIR/vault_blobs/`), and in-memory pre-body IP rate limiting.
- **Zero external infrastructure required**: No Redis, PostgreSQL, S3, or Node runtime needed at launch. Runs comfortably on a single tiny VM (~256–512 MB RAM) and can also export the entire public corpus as static files (`japanhandbook export-corpus`) for near-zero-cost CDN hosting.

---

## Quick Start & Canonical Commands

Run from the repository root:

```bash
# Build server (`japanhandbook-server`) and CLI (`japanhandbook`) offline
cargo build --release --offline

# Run the entire test suite (135 Rust tests: integration, security hardening, My Number guard, smart search, scam check, and 9 E2E CUJs)
cargo test --release --offline

# Start the server + zero-JS Warm Cream Handbook UI (default http://127.0.0.1:3000)
./target/release/japanhandbook-server

# Run intent-aware, typo-correcting search via CLI
./target/release/japanhandbook search "soler panle subsidy"

# Run the "Am I Being Scammed?" red-flag analyzer via CLI
./target/release/japanhandbook scam-check --payload-json '{"category":"exterior_gaiko","sales_channel":"referral_portal","quoted_total_jpy":10000000,"upfront_deposit_pct":50,"signals":["contract_split_under_5m"]}'

# Audit all 98 guide files for valid .go.jp/.lg.jp/statutory primary citations & freshness
./target/release/japanhandbook audit-citations --min-verified-date 2026-12-01

# Export static Markdown, JSON, llms.txt, llms-full.txt & openapi.json
./target/release/japanhandbook export-corpus --out ./exported_corpus
```

### Environment Variables (`japanhandbook-server`)

| Variable | Default | Description |
| :--- | :--- | :--- |
| `HOST` | `127.0.0.1` | Bind host |
| `PORT` | `3000` | Listen port (`0` selects an ephemeral port) |
| `DATA_DIR` | `./data` | Directory holding `japanhandbook.db` and `vault_blobs/` |
| `WEB_DIR` | `./web` | Directory holding swappable `tokens.css` & `handbook.css` (live-read from disk, embedded fallback) |
| `RATE_LIMIT_WINDOW_MS` | `60000` | Per-IP rate-limit window (ms) |
| `RATE_LIMIT_MAX_REQUESTS` | `60` | Max requests per IP per window on public/general routes (`240` in Docker/k8s) |
| `AUTH_RATE_LIMIT_MAX` | `20` | Max requests per IP per window on `/auth/register` & `/auth/login` |
| `NOT_FOUND_RATE_LIMIT_MAX` | `30` | Max `404` responses per IP per window before `429` isolation |
| `TRUST_PROXY` | `false` | When `true`, trusts rightmost valid IP in `X-Forwarded-For` |
| `TRUST_CF_CONNECTING_IP` | `false` | When `true` alongside `TRUST_PROXY=true`, prefers valid `CF-Connecting-IP` (only enable behind Cloudflare Tunnel/proxy) |
| `SESSION_TTL_HOURS` | `168` | Session token lifetime (7 days) |
| `WORKER_THREADS` | `8` | Bounded HTTP worker thread pool size |
| `LOG_LEVEL` | `info` | `debug \| info \| warn \| error \| silent` |
| `OPS_PORT` | unset | Optional private listener port (`3001` in Docker Compose) serving `/`, `/api/telemetry`, `/metrics`, `/health` (never exposed on public `PORT`) |
| `OPS_BIND_HOST` | `127.0.0.1` | Bind host for the optional ops telemetry listener |
| `CLOUDFLARED_METRICS_URL` | unset | Optional Prometheus metrics URL (e.g. `http://cloudflared:20241/metrics`) scraped with a 2s timeout |
| `ALERT_EMAIL_TO` | unset | Optional recipient email (`support@japanhandbook.jp` in Docker Compose) for automated Resend origin/tunnel alerts |
| `ALERT_5XX_THRESHOLD` | `5` | Rolling 5m server `5xx` count triggering an alert email |
| `ALERT_429_THRESHOLD` | `50` | Rolling 5m rate-limit `429` count triggering an alert email |
| `ALERT_COOLDOWN_SECS` | `900` | Per-alert-kind email cooldown (seconds, min `60`) |

---

## Core Long-Term Resident Knowledge Base (`98` Guides Under `guides/`)

All **98 guides** live as Git-friendly JSON files under `guides/` (loaded at runtime from `$CONTENT_DIR` by `japanhandbook-server` & `japanhandbook`), backed by **447 authoritative primary citations** (`.go.jp`, `.lg.jp`, municipal domains, and allowlisted statutory bodies) and structured Japanese counter phrases (first 24 core Kanto guides listed below; see `/guides` or `/llms.txt` for the full 98-guide Kanto & Kansai catalog):

1. **Immigration & Residency (`guides/immigration/`)**
   - `visas-permanent-residency-hsp-kanto` — 10-year PR, 70/80-point HSP fast-track PR, Shinagawa/Yokohama/Saitama/Chiba ISA, 14-day notifications
   - `spouse-visa-marriage-divorce-kanto` — *Kon'in Todoke*, Spouse Visas, 14-day divorce/bereavement ISA notifications, *Teijusha*, Houterasu
   - `ward-office-juminhyo-inkan-moving-kanto` — *Tenshutsu/Tennyu* moving (incl. Mynaportal), *Juminhyo*, *Jitsuin* seal registration, konbini certificates
2. **Family, Childcare & Education (`guides/family/`)**
   - `daycare-hoikuen-kanto` — *Ninka Hoikuen*, *shisu-hyo* points, *hokatsu* timeline, Setagaya/Shibuya/Yokohama examples, *Youho Mushoka*
   - `babysitters-childcare-support-kanto` — CFA *Todokede Shomeisho*, Tokyo hourly babysitter subsidies (incl. Setagaya-ku), Family Support Centers, *byoji hoiku*
   - `pregnancy-childbirth-allowances-kanto` — *Boshi Techo*, ¥500,000 *Shussan Ikuji Ichijikin*, 67%/50% *Ikuji Kyugyo Kyufukin*, *Jido Teate*, Tokyo 018 Support
   - `public-schools-education-kanto` — Public *Shogakko/Chugakko*, MEXT Castanet / *Nihongo Shido*, *Gakudo Hoiku*, *Shugaku Enjo*
3. **Housing, Mortgages, Solar, Renovations & Utilities (`guides/housing/`)**
   - `solar-panels-subsidies-kanto` — METI FIT/FIP, Cool Net Tokyo + ward stacking, *Kofu Kettei Mae Chakko* pre-application sequencing, **17-yr PV / 6-yr battery property disposal clawbacks (`財産処分制限`)**, affiliate *shinpan* loan APRs, and retail vs. grid address mismatches
   - `building-a-house-exterior-gaiko-kanto` — Custom builds (*Chumon Jutaku*), MLIT ¥5M Construction Business License & anti-splitting law, ETSURAN2 lookup, front-loaded deposit & *isshiki* lump-sum traps, direct purchases (*seishushikyu*), builder warranty interfaces, and multi-quote portal honeypot risks
   - `mortgages-home-loans-buying-property-kanto` — PR vs Non-PR loans, JHF Flat 35 PR rule, 0.7% *Jutaku Loan Kojo*, *Danshin*, closing & property taxes
   - `home-renovations-eco-subsidies-kanto` — MLIT/METI/MOE *Jutaku Shoene* (windows/EcoCute), Cool Net Tokyo stacking, pre-1981 seismic grants
   - `rental-contracts-tenant-rights-disputes-kanto` — *Futsu* vs *Teiki Shakka*, MLIT *Genjo Kaifuku* deposit guidelines, Tokyo Rule ordinance, 188 disputes
   - `utilities-garbage-sodai-gomi-disaster-prep-kanto` — Deregulated utilities, ward *Sodai Gomi* tickets, 4-item Appliance Recycling Law, *Tokyo Bousai*
4. **Taxes, Finance, Currency & Pensions (`guides/finance/`)**
   - `taxes-kakutei-shinkoku-banking-kanto` — 5-year tax residency rule, *Kakutei Shinkoku*, >¥50M *Kokugai Zaisan Chosho*, *Juminzei* lags
   - `currency-exchange-overseas-remittances-kanto` — FSA *Shikin Ido Gyosha* registry, SWIFT AML prep, NTA >¥1M remittance reporting, Customs ≥¥1M cash rule
   - `nisa-ideco-pensions-retirement-kanto` — FSA New NISA (¥18M), MHLW iDeCo, Japan Pension Service, Social Security Agreements, *Dattai Ichijikin* + 20.42% refund
   - `furusato-nozei-medical-deductions-gift-tax-kanto` — *Furusato Nozei* One-Stop trap, *Iryohi Kojo*, overseas dependents, Table 1 vs Table 2 Gift/Inheritance Tax
5. **Healthcare & Mental Health (`guides/healthcare/`)**
   - `health-insurance-high-cost-medical-kanto` — *Shakai Hoken* vs NHI, *Kogaku Ryoyohi* monthly cap, *Shobyo Teatekin*, MHLW *Iryo Joho Net* & Tokyo Himawari
   - `mental-health-emergencies-ambulance-kanto` — `119` vs `#7119` vs `#8000`, 10% copay *Jiritsu Shien Iryo*, controlled medication import warnings
6. **Employment, Labor Law & Business (`guides/work/`)**
   - `labor-law-employment-contracts-disputes-kanto` — *Rodo Joken Tsuchisho*, *Yukyu*, dismissal protections vs *Taishoku Kansho*, MHLW consultation, Hello Work
   - `freelancing-sole-proprietor-kk-gk-kanto` — *Kaigyo Todoke*, ¥650k *Aoiro Shinkoku*, *Inboisu Seido*, GK vs KK, TOSBEC 50% tax cut, JFC loans
7. **Driving & Mobility (`guides/mobility/`)**
   - `driving-license-conversion-car-ownership-kanto` — *Gaimen Kirikae* (Samezu/Fuchu/Futamatagawa/Konosu/Makuhari), *Shako Shomeisho*, *Shaken*, *Nin'i Hoken*
8. **Consumer Protection, Scam Detection & Leaving Japan (`guides/legal_exit/`)**
   - `consumer-rights-cooling-off-leaving-japan-kanto` — 8-day/20-day Cooling-Off + `188`, Houterasu, *Kaigai Tenshutsu*, *Nozei Kanrinin*, ¥100M Exit Tax
   - `scam-detection-contractor-contract-traps-kanto` — Multi-quote referral portal (*ikkatsu mitsumori*) false-trust honeypots, unlicensed ¥5M+ contractors, solar subsidy clawbacks, *tenken shoho* roof scams, Consumer Contract Act cancellation, and rapid 5-step freeze plan

---

## Documentation Map

- [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md) — Pure-Rust architecture, HTTP security pipeline, zero-knowledge OpenSSL vault boundary, My Number 4-layer defense, and scaling path.
- [`docs/INTERNAL_OPERATIONS.md`](./docs/INTERNAL_OPERATIONS.md) — Internal ops runbook for maintainers, guide syncing, Info Request triage, PR review, citation audits, static exports, and personal AI agent CLI usage.
- [`docs/CUJS.md`](./docs/CUJS.md) — All 6 End-to-End Critical User Journeys implemented and verified in `tests/cuj_e2e.rs`.
- [`CONTRIBUTING.md`](./CONTRIBUTING.md) — Contribution guidelines, citation standards, and dual-license contributor terms.
- [`SECURITY.md`](./SECURITY.md) — Responsible disclosure, zero-JS CSP boundary, and strict My Number prohibition policy.

---

## License & Disclaimer

JapanHandbook (`japanhandbook.jp`) is dual-licensed to keep both the Pure-Rust platform and the civic knowledge base openly reusable:

- **Code & Infrastructure (`src/`, `tests/`, `web/`, `scripts/`, `ops/`, `k8s/`)**: Licensed under the **Apache License, Version 2.0** — see [`LICENSE`](./LICENSE).
- **Civic Content & Translations (`guides/`, `areas/`, `packets/`, `data_sources/`, `translations/`)**: Licensed under **Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0)** — see [`LICENSE-CONTENT`](./LICENSE-CONTENT).

> **General Information Only**: JapanHandbook summarizes official Japanese government and municipal sources for informational purposes and does not constitute legal, tax, immigration, financial, or medical advice. Always verify current requirements directly with the relevant Japanese agency, ward office, or licensed professional.
