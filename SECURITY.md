# Security Policy

## Supported Versions

JapanHandbook deploys continuously from the `main` branch. Security fixes are applied to `main` and rolled out directly to production (`https://japanhandbook.jp`).

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via **GitHub Security Advisories** ("Report a vulnerability" under the **Security** tab of this repository). Include:
- Affected endpoint, CLI command, or file path
- Minimal reproduction steps or proof-of-concept request
- Impact assessment

## Core Security Boundaries

JapanHandbook enforces the following non-negotiable architectural invariants (verified on every commit in CI):

1. **Zero Browser JavaScript (`Content-Security-Policy: script-src 'none'`)**: The repository forbids `.js`, `.ts`, `.html`, and `package.json` files. All pages are Pure-Rust SSR with pure CSS and zero inline styles.
2. **Strict My Number Prohibition (`422 MY_NUMBER_PROHIBITED`)**: `src/my_number_guard.rs` rejects 12-digit My Number patterns (including Unicode full-width, line-broken, dotted, double-percent-encoded, numeric-HTML-entity-encoded, and split array/object/form-fragment variants) across query strings, URL paths (including allowlisted `.go.jp`/`.lg.jp` proposal citation paths), headers, JSON payloads, and HTML forms before storage or logging. JapanHandbook intentionally retains broad 12-digit rejection without check-digit exemption so mistyped My Numbers are never persisted, while carving out documented non-My-Number formats (13-digit Corporate Numbers `[1,4,4,4]`, valid dotted IPv4 quads, RFC 4122 UUIDs, ISO dates, 32-hex CSRF tokens, and `81-(70|80|90)-XXXX-XXXX` international mobile strings without keywords) and allowing neutral prose references (such as `"My Number card"` without digits) on SSR `/requests` and `/contribute`.
3. **Zero-Knowledge Personal Vault**: Vault notes and documents are encrypted client-side before upload (`AES-256-GCM`, `PBKDF2-SHA256`, context-bound AAD, and `blob_sha256` integrity verification); the server stores only opaque ciphertext envelopes and record metadata (`item_kind`/`doc_kind`, byte sizes, and timestamps) and never logs plaintext credentials or tokens.
4. **Zero-PII Repository**: Do not submit personal names, addresses, My Numbers, API keys, or session secrets in issues, pull requests, or community guides.
5. **Authentication & Account Enumeration Posture**: Password login (`/login`, `/api/v1/auth/login`) and password reset (`/forgot-password`, `/api/v1/auth/forgot-password`) return uniform non-enumerating errors/202 responses with dummy-hash equalization and per-account pre-scrypt login throttling. Account creation (`/register`, `/api/v1/auth/register`) intentionally returns `409 Conflict` when an email already exists so human visitors are guided to sign in or reset their password; this UX tradeoff is scoped strictly to registration behind per-IP rate limits.
