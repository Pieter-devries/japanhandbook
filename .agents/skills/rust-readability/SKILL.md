---
name: rust-readability
description: >-
  Enforces Microsoft Pragmatic Rust Guidelines, Rust-Lang API Guidelines,
  rustfmt, Clippy safety lints, zero-JS SSR discipline, and cargo test gates
  whenever creating, editing, or reviewing Rust code in JapanHandbook.
---

# JapanHandbook Rust Readability & Safety Guide

Load this skill whenever creating, editing, or reviewing Rust files (`src/**/*.rs`, `tests/**/*.rs`, `Cargo.toml`) in this repository.

## 1. Mandatory Workspace Configuration & CI Gate
- Formatting: `rustfmt.toml` (`edition = "2021"`, `max_width = 100`, `use_field_init_shorthand = true`, `use_try_shorthand = true`).
- Thresholds & bans: `clippy.toml` (`allow-unwrap-in-tests = true`, `allow-expect-in-tests = true`, `disallowed-methods` banning `std::process::exit` in library code).
- Mandatory gate commands (wired into `./scripts/lint_gate.sh` and `.github/workflows/ci.yml`):
```bash
cargo clippy --all-targets -- -D warnings
cargo test --release
./target/release/japanhandbook audit-citations --min-verified-date 2026-01-01
```

## 2. Microsoft Pragmatic Rust & API Guideline Rules
- **Zero Production Panics**: Propagate errors directly with `?` using structured `ApiError` / `ApiResult<T>` (`src/error.rs`). Never add `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, or `dbg!()` in production `src/` paths.
- **Zero `unsafe` Code**: Never introduce `unsafe` blocks in JapanHandbook.
- **Accept Borrowed Slices, Return Owned Only When Needed**: Prefer `&str`, `&[T]`, and `impl AsRef<Path>` over `&String`, `&Vec<T>`, or `&PathBuf`. Follow `as_` (cheap borrow), `to_` (conversion), and `into_` (ownership transfer) naming.
- **Single Shared Engine Across Web, API & CLI**: Keep business logic inside `src/services/` (`tools.rs`, `search.rs`, `scam_check.rs`, `guides.rs`, `requests.rs`, `proposals.rs`) and keep `src/web_ui.rs`, `src/http_server.rs`, and `src/bin/japanhandbook.rs` as thin adapters.
- **Strict HTML Escaping & Zero Inline Styles**: Escape all user- or JSON-derived text via `esc(...)` in `src/web_ui.rs`; never emit `<script>`, `on*="..."`, or inline `style="..."` attributes.
- **Low Cognitive Complexity & Early Returns**: Flatten deep `match` and `if let` pyramids using `let ... else` and small single-purpose helper functions.
- **Never Embed PII or Guess Citations**: All data embedded via `include_str!` (`guides/`, `areas/`, `packets/`, `data_sources/`) must pass `src/citations.rs` allowlist and `scripts/check_live_links.py`.
