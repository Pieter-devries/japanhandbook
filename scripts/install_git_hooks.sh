#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HOOK_PATH="$ROOT/.git/hooks/pre-commit"

cat <<'EOF' > "$HOOK_PATH"
#!/usr/bin/env bash
set -euo pipefail
ROOT="$(git rev-parse --show-toplevel)"
exec "$ROOT/scripts/lint_gate.sh"
EOF

chmod +x "$HOOK_PATH"
echo "Installed pre-commit gate at $HOOK_PATH"
