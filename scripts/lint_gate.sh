#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OFFLINE_FLAG="${JAPANHANDBOOK_CARGO_OFFLINE:-${JAPANPASS_CARGO_OFFLINE:---offline}}"

echo "1/7 Zero-JS workspace guard..."
if find "$ROOT" \( -path "$ROOT/.git" -o -path "$ROOT/.jj" -o -path "$ROOT/target" \) -prune -o \
  -type f \( -name '*.js' -o -name '*.mjs' -o -name '*.cjs' -o -name '*.ts' -o -name '*.tsx' -o -name '*.jsx' -o -name '*.html' -o -name 'package.json' \) -print | grep -q .; then
  echo "FAIL: Forbidden JS/TS/HTML file found in Pure-Rust workspace!" >&2
  exit 1
fi
echo "OK  Zero JS/TS/HTML files."

echo "2/7 Pure-CSS & SSR hygiene guard..."
python3 "$ROOT/scripts/check_css_hygiene.py"

echo "3/7 Python ops script syntax & Japanese/Chinese translation quality gates..."
python3 -m py_compile "$ROOT"/scripts/*.py
python3 -m unittest "$ROOT/scripts/test_worker_and_quality.py"
python3 "$ROOT/scripts/check_ja_quality.py"
python3 "$ROOT/scripts/check_zh_quality.py"
python3 "$ROOT/scripts/check_upstream_drift.py" --offline
echo "OK  Python ops scripts, JA/ZH-Hans & offline upstream drift gates passed."

echo "4/7 Rust Clippy (-D warnings, --locked)..."
cargo clippy --manifest-path "$ROOT/Cargo.toml" --locked $OFFLINE_FLAG --all-targets -- -D warnings

echo "5/7 Rust Release Test Suite (incl. 80-query search benchmark, ac6 & flashcard i18n)..."
cargo test --manifest-path "$ROOT/Cargo.toml" --release --locked $OFFLINE_FLAG

echo "6/7 Release binaries, binary size/dep/unsafe health guard..."
cargo build --manifest-path "$ROOT/Cargo.toml" --release --locked $OFFLINE_FLAG --bins >/dev/null
python3 "$ROOT/scripts/check_binary_health.py"

echo "7/7 Primary-source citation audit & non-decreasing test metrics..."
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
"$TARGET_DIR/release/japanhandbook" audit-citations --min-verified-date 2026-01-01
python3 "$ROOT/scripts/check_test_metrics.py"

echo "All JapanHandbook zero-JS, CSS, Rust, binary-health, citation, security, and test-metric gates passed."
