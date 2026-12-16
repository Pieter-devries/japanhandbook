#!/usr/bin/env bash
# Clean GitHub Publisher & Pre-Publish PII/Secret Gate:
# Exports tracked files only (zero .env/data/secrets/db), scans for private keys
# and personal identifiers, and optionally pushes a clean snapshot.
#
# Usage:
#   ./scripts/publish_github.sh --dry-run
#   ./scripts/publish_github.sh <remote-url>

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REMOTE_URL="${1:-}"

if [ -z "$REMOTE_URL" ]; then
  echo "Usage: ./scripts/publish_github.sh <--dry-run | <github-repo-url>>" >&2
  exit 2
fi

STAGE_DIR="$(mktemp -d /tmp/japanhandbook-github-export.XXXXXX)"
cleanup() { rm -rf "$STAGE_DIR"; }
trap cleanup EXIT

echo "1/3 Exporting tracked files only (zero .env, data/, target/, or local DBs)..."
git -C "$ROOT_DIR" archive HEAD | tar -x -C "$STAGE_DIR"

echo "2/3 Running strict pre-publish secret, PII & zero-JS gate..."
if find "$STAGE_DIR" -type f \( -name ".env" -o -name "*.env" -o -name "*.db" -o -name "*.sqlite*" -o -name "*.pem" -o -name "*.key" -o -name "*.js" -o -name "*.mjs" -o -name "*.cjs" -o -name "*.ts" -o -name "*.tsx" -o -name "*.jsx" -o -name "*.html" -o -name "package.json" \) | grep -q .; then
  echo "ABORT: Forbidden local/secret/JS file found in export archive!" >&2
  exit 1
fi

PATTERNS="BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY|github_pat_[A-Za-z0-9_]+|ghp_[A-Za-z0-9]+|(jh|jlg)_pat_[A-Za-z0-9_-]{16,}"
USER_EMAIL="$(git -C "$ROOT_DIR" config user.email 2>/dev/null || true)"
if [ -n "$USER_EMAIL" ]; then
  ESCAPED_EMAIL="$(printf '%s' "$USER_EMAIL" | sed 's/[.[\*^$()+?{|]/\\&/g')"
  PATTERNS="${PATTERNS}|${ESCAPED_EMAIL}"
fi
if grep -rnEI "$PATTERNS" "$STAGE_DIR" >/dev/null 2>&1; then
  echo "ABORT: Secret, token, or personal email pattern detected in export archive!" >&2
  grep -rnEI "$PATTERNS" "$STAGE_DIR" | head -n 20 >&2
  exit 1
fi

echo "OK  Pre-publish PII & secret gate passed ($(find "$STAGE_DIR" -type f | wc -l) clean files)."

if [ "$REMOTE_URL" = "--dry-run" ]; then
  echo "Dry-run complete — export snapshot is 100% clean and ready to push."
  exit 0
fi

echo "3/3 Creating single-commit snapshot and pushing to $REMOTE_URL (main)..."
git -C "$STAGE_DIR" init -b main >/dev/null
git -C "$STAGE_DIR" add -A
git -C "$STAGE_DIR" commit -m "Initial commit: JapanHandbook v1.0 (Pure-Rust, zero-JS civic handbook & CLI for Japan)" >/dev/null
git -C "$STAGE_DIR" remote add origin "$REMOTE_URL"
git -C "$STAGE_DIR" push -u origin main
echo "OK  Published clean single-commit snapshot to $REMOTE_URL (branch: main)."
