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
2. **Strict My Number Prohibition (`422 MY_NUMBER_PROHIBITED`)**: `src/my_number_guard.rs` rejects any 12-digit My Number pattern (including Unicode/spaced/percent-encoded variants) across query strings, URL paths, JSON payloads, and HTML forms before storage or logging.
3. **Zero-Knowledge Personal Vault**: Vault notes and documents are encrypted client-side before upload; the server stores only opaque ciphertext envelopes and never logs plaintext credentials or tokens.
4. **Zero-PII Repository**: Do not submit personal names, addresses, My Numbers, API keys, or session secrets in issues, pull requests, or community guides.
