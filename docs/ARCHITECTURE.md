# Architecture & Low-Cost Design — JapanHandbook (Rust)

## 1. Design Goals & Scope Boundaries

JapanHandbook is a **100% Pure-Rust, backend-and-SSR platform** designed to validate and operate:
1. **AI-native, evidence-backed civic knowledge base** (98 guides, 447 primary `.go.jp`/`.lg.jp`/statutory citations, `/llms.txt`, `/llms-full.txt`, `/openapi.json`, Markdown + YAML frontmatter, `ETag`/`304` caching).
2. **Non-wiki pull-request living document loop** combining a public **Information Request Queue** (`info_requests` + upvoting) with **Pull-Request Change Proposals** (`change_proposals` + maintainer `approve_and_merge` + atomic auto-fulfillment).
3. **Zero-knowledge personal PII & document vault** (`AES-256-GCM` + `PBKDF2-SHA256` client-side encryption via OpenSSL `libcrypto`) paired with a **100% client-side local household matcher** (`src/client/local_matcher.rs`) and **4-layer strict My Number prohibition**.
4. **Full personal AI agent coverage** via scoped `jh_pat_...` Personal API Keys and the `japanhandbook` Rust CLI alongside pre-body per-IP rate limiting.
5. **Ultra-lightweight, near-zero infrastructure cost** with zero frontend/UI files and zero JS/Node runtime overhead.

---

## 2. Lightweight, Low-Cost Stack

| Layer | Implementation | Cost & Operational Benefit |
| :--- | :--- | :--- |
| **Language & Runtime** | Native Rust (`rustc 1.100`, edition 2021) | Zero GC pauses, sub-10 MB idle RSS, single compiled binary (`japanhandbook-server`), instant cold start. |
| **Crate Footprint** | 5 direct crates (`serde`, `serde_json`, `rusqlite`, `regex`, `clap`) | Compiles 100% offline in seconds; tiny attack surface and dependency maintenance. |
| **HTTP Server & Client** | Pure Rust `std::net::TcpListener` / `TcpStream` with bounded worker pool | Zero async-runtime bloat; strict header/body caps and pre-body IP rate limiting. |
| **Database** | Embedded SQLite (`rusqlite` + system `libsqlite3`) in `WAL` mode | Zero managed DB hosting bill; ACID `BEGIN IMMEDIATE` transactions, foreign keys, fast concurrent reads. |
| **Cryptography** | System OpenSSL `libcrypto` via audited RAII FFI (`src/crypto.rs`) | Hardware-accelerated AES-256-GCM, SHA-256, PBKDF2-SHA256, scrypt, CSPRNG, constant-time `CRYPTO_memcmp`. |
| **Encrypted Blobs** | Local filesystem `$DATA_DIR/vault_blobs/<user_id>/<doc_id>.enc` | Zero S3 egress fees at early scale; atomic `.tmp` + `rename` writes with UUID-only names. |
| **Public Caching** | SHA-256 `ETag` + `If-None-Match` (`304 Not Modified`) + `japanhandbook export-corpus` | Cuts bandwidth for AI agents/CLIs and enables optional zero-cost static CDN mirroring. |

---

## 3. Strict HTTP Security Pipeline (`src/http_server.rs`)

Every incoming TCP request executes in a fixed security-first sequence:

1. **Default Security Headers**: Every response sets `X-Content-Type-Options: nosniff`, `X-My-Number-Policy: prohibited`, and a UUID `X-Request-Id`.
2. **Safe URL Parsing**: Rejects malformed `%xx` percent-encoding and invalid UTF-8 (`400 BAD_REQUEST`).
3. **Route Matching**: Matches static, `:param`, and `:slug.md` patterns (`404 NOT_FOUND` if unmatched).
4. **Pre-Body Per-IP Rate Limiting (`src/rate_limit.rs`)**: Enforces separate `public` and `auth` buckets (`/health` exempt) **before** buffering request bodies, running `scrypt`, or touching SQLite. Ignores `X-Forwarded-For` unless `TRUST_PROXY=true`.
5. **Strict Media Type & Bounded JSON Parsing**: On `POST`/`PUT`/`PATCH`, requires `Content-Type: application/json` (`415`) and checks `Content-Length` against route-specific caps (`413`) before allocating/reading. Recursively rejects `__proto__`, `constructor`, `prototype`, and nesting > 64 levels (`400`).
6. **Active My Number Guard (`src/my_number_guard.rs`)**: Inspects path segments, query keys/values, `X-Filename`, and JSON body (folding full-width ASCII `FF01..FF5E`, ideographic spaces, Unicode dashes, and digit prolonged sound marks `ー`). Rejects any My Number key, keyword, or 12-digit pattern with `422 MY_NUMBER_PROHIBITED` without echoing input.
7. **Authentication, Roles & Scopes (`src/services/auth.rs`)**: Resolves session token or `jh_pat_...` Personal API Key (both SHA-256 hashed at rest), enforcing `None | Optional | Required | SessionOnly`, `maintainer` role, and API key scopes (`public:read`, `proposals:write`, `vault:read`, `vault:write`).
8. **Handler Execution & PII-Safe Logging (`src/logger.rs`)**: Emits one JSON line containing strictly `{ ts, level, event, request_id, method, path, status, duration_ms, error_code }` — never bodies, query strings, tokens, headers, or IP addresses.

---

## 4. Zero-Knowledge Vault & Client-Side Local Matcher

```text
+--------------------------------------------+        +---------------------------------------+
| User Device / AI Agent (`japanhandbook` CLI) |        |  `japanhandbook-server` (Rust Backend)  |
|  - src/client/vault_crypto.rs              |        |  - src/services/vault.rs              |
|  - src/client/local_matcher.rs             |        |                                       |
|                                            |        |  NEVER sees passphrases               |
|  1. Passphrase -> PBKDF2-SHA256 -> 32B Key |        |  NEVER sees decryption keys           |
|  2. AES-256-GCM encrypt PII / files / meta |------->|  1. Strict allowlist + base64 checks  |
|  3. Fetch public guides JSON (/api/v1/...) |<-------|  2. Store opaque ciphertext in SQLite |
|  4. Decrypt profile locally & run matcher  |        |  3. Store opaque blob at:             |
|     (zero household PII sent to server)    |        |     vault_blobs/<uid>/<doc_id>.enc    |
+--------------------------------------------+        +---------------------------------------+
```

- Server services never import `src/client/vault_crypto.rs` and cannot decrypt user data.
- Unexpected top-level or nested keys in vault requests (e.g., `child_age`, `neighborhood`, `filename`) are rejected with `422 VALIDATION_ERROR`.
- Declared vault base64 fields bypass 12-digit My Number regexes **only** after passing strict canonical RFC 4648 base64 validation; smuggled plaintext strings are scanned by the My Number guard and rejected with `422 MY_NUMBER_PROHIBITED`.

---

## 5. Living Document State Machine (Info Requests + PR Proposals)

```text
  Resident / Agent: POST /api/v1/requests
         |
         v
     [ open ] <--- POST /api/v1/requests/:id/vote (community demand ranking)
         |
         | Contributor / Agent: POST /api/v1/proposals (with request_id + .go.jp/.lg.jp citations)
         v
 [ proposal_linked ]   &   Proposal: [ pending_review ] <----+
                                        /      |      \      | PATCH /api/v1/proposals/:id
                                       v       |       v     |
                                 [ rejected ]  |  [ changes_requested ]
                                               |
                                               | Maintainer (session_only + role=maintainer):
                                               | POST /api/v1/proposals/:id/review (approve_and_merge)
                                               v
                                           [ merged ]
                                   (single BEGIN IMMEDIATE tx:
                                    1. INSERT/UPDATE guides + bump revision
                                    2. INSERT immutable guide_revisions snapshot
                                    3. UPDATE linked info_requests -> fulfilled)
```

- **Non-wiki guarantee**: Submitting or editing requests/proposals never modifies `guides` or `guide_revisions`.
- **Citation gate**: All 22 embedded seeds, all new proposals, all proposal edits, and all merges validate citations via `src/citations.rs` (`https:` only, no userinfo, strict `.go.jp`, `.lg.jp`, Kanto municipal, or allowlisted statutory domains).
- **Optimistic concurrency**: `update_guide` proposals verify `base_revision` against `guides.current_revision`, failing stale merges with `409 CONFLICT`.

---

## 6. Broadening Beyond Kanto & Scaling Path

- **Nationwide / Multi-Stage Expansion**: `guides.region`, `guides.category`, and `guides.scope` (`prefectures`, `municipalities`, `resident_types`, `life_stages`) accept arbitrary values with zero schema migrations.
- **Scaling Beyond One Node**: When traffic grows, swap local disk blobs in `src/services/vault.rs` for S3-compatible object storage, put a CDN in front of the `ETag`-enabled public endpoints (or static `japanhandbook export-corpus` output), and replace the in-memory `RateLimiter` map with a shared store behind the same API contract.
