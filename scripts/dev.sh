#!/usr/bin/env bash
# Well-lit developer & operations entrypoint for JapanHandbook.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BASE_URL="${JAPANHANDBOOK_URL:-${JAPANPASS_URL:-http://127.0.0.1:3000}}"
WORKER_ENV="${JAPANHANDBOOK_WORKER_ENV:-${HOME}/.config/japanhandbook/worker.env}"
OFFLINE_FLAG="${JAPANHANDBOOK_CARGO_OFFLINE-${JAPANPASS_CARGO_OFFLINE---offline}}"

usage() {
  cat <<'EOF'
JapanHandbook Well-Lit Dev/Ops CLI (./scripts/dev.sh)

Usage:
  ./scripts/dev.sh fast-check [files...]  Check touched (jj diff) or listed Rust/CSS/JSON/Py files
  ./scripts/dev.sh gate                   Run full ./scripts/lint_gate.sh commit gate
  ./scripts/dev.sh stack-gate             Walk every jj commit in main..heads(@::) and run lint_gate
  ./scripts/dev.sh audit [files...]       Run audit-citations + live HTTP link check on JSON files
  ./scripts/dev.sh drift [args...]        Run upstream drift monitor (supports --offline, --watch ID)
  ./scripts/dev.sh smoke                  Verify live k3s endpoints, strict CSP, and guide count
  ./scripts/dev.sh dogfood [args...]      Run 8x10 Playwright + AI-agent persona dogfood journeys
  ./scripts/dev.sh bench [args...]        Measure wire bytes (gzip/raw) and keep-alive latency
  K3S_NODES='...' ./scripts/dev.sh deploy Build Docker image, import to K3S_NODES, roll out k3s
  ./scripts/dev.sh provision-gcp [args]   Provision hardened Tokyo GCP VM, IAP firewall & GCS backup bucket
  ./scripts/dev.sh provision-gcp-ci       Provision keyless GitHub Actions OIDC -> GCP Tokyo CD (OS Login)
  ./scripts/dev.sh deploy-gcp             Build linux/amd64 image, upload via IAP SSH, roll out on GCP VM
  ./scripts/dev.sh doctor                 Check toolchain, jj, k3s, systemd timer, and config booleans
  ./scripts/dev.sh worker-dry-run         Poll open questions and run local agy triage (--dry-run)
  ./scripts/dev.sh publish-dry-run        Run clean GitHub export PII/secret gate (--dry-run)
EOF
}

cmd_fast_check() {
  local targets=()
  if [ "$#" -gt 0 ]; then
    targets=("$@")
  else
    while IFS= read -r rel; do
      [ -n "$rel" ] && targets+=("$ROOT/$rel")
    done < <(cd "$ROOT" && jj --no-pager diff --name-only 2>/dev/null || git -C "$ROOT" diff --name-only 2>/dev/null || true)
  fi

  local has_rust=0 has_css=0
  local py_files=() json_files=()
  for f in "${targets[@]}"; do
    local abs="$f"
    [[ "$abs" != /* ]] && abs="$ROOT/$f"
    [ -f "$abs" ] || continue
    case "$abs" in
      *.rs|*/Cargo.toml) has_rust=1 ;;
      *.css) has_css=1 ;;
      *.py) py_files+=("$abs") ;;
      */guides/*.json|*/guides/*/*.json|*/areas/*.json|*/packets/*.json|*/data_sources/*.json) json_files+=("$abs") ;;
    esac
  done

  if [ "$has_rust" -eq 0 ] && [ "$has_css" -eq 0 ] && [ "${#py_files[@]}" -eq 0 ] && [ "${#json_files[@]}" -eq 0 ]; then
    echo "No modified Rust/CSS/JSON/Python files detected. Pass paths explicitly or run './scripts/dev.sh gate'."
    return 0
  fi

  if [ "$has_css" -eq 1 ] || [ "$has_rust" -eq 1 ]; then
    python3 "$ROOT/scripts/check_css_hygiene.py"
  fi
  if [ "${#py_files[@]}" -gt 0 ]; then
    python3 -m py_compile "${py_files[@]}"
    echo "OK  Python syntax check (${#py_files[@]} file(s))."
  fi
  if [ "$has_rust" -eq 1 ]; then
    cargo clippy --manifest-path "$ROOT/Cargo.toml" $OFFLINE_FLAG --all-targets -- -D warnings
  fi
  if [ "${#json_files[@]}" -gt 0 ]; then
    python3 "$ROOT/scripts/check_live_links.py" "${json_files[@]}"
  fi
  echo "Fast-check passed."
}

cmd_stack_gate() {
  local had_empty_head=0
  if [ -n "$(cd "$ROOT" && jj --no-pager log --no-graph -r 'heads(@::) & empty()' -T 'change_id.short()')" ]; then
    had_empty_head=1
  fi
  local tip
  tip="$(cd "$ROOT" && jj --no-pager log --no-graph -r 'heads(@::)' -T 'change_id.short()')"
  local commits=()
  while IFS= read -r cid; do
    [ -n "$cid" ] && commits+=("$cid")
  done < <(cd "$ROOT" && jj --no-pager log --no-graph --reversed -r 'main..heads(@::) & ~empty()' -T 'change_id.short() ++ "\n"')

  if [ "${#commits[@]}" -eq 0 ]; then
    echo "No commits above main — running gate on current working copy."
    "$ROOT/scripts/lint_gate.sh"
    return 0
  fi

  local failed=0
  for cid in "${commits[@]}"; do
    echo "=== [stack-gate] Checking jj change $cid ==="
    (cd "$ROOT" && jj --no-pager edit "$cid")
    if ! "$ROOT/scripts/lint_gate.sh"; then
      echo "FAILED gate at jj change $cid" >&2
      failed=1
      break
    fi
  done
  if [ -n "$tip" ] && (cd "$ROOT" && jj --no-pager log --no-graph -r "$tip" >/dev/null 2>&1); then
    (cd "$ROOT" && jj --no-pager edit "$tip")
  else
    (cd "$ROOT" && jj --no-pager edit "${commits[${#commits[@]}-1]}")
    if [ "$had_empty_head" -eq 1 ]; then
      (cd "$ROOT" && jj --no-pager new)
    fi
  fi
  return "$failed"
}

cmd_audit() {
  local target_dir="${CARGO_TARGET_DIR:-$ROOT/target}"
  cargo build --manifest-path "$ROOT/Cargo.toml" --release $OFFLINE_FLAG --bin japanhandbook >/dev/null
  "$target_dir/release/japanhandbook" audit-citations --min-verified-date 2026-01-01
  if [ "$#" -gt 0 ]; then
    python3 "$ROOT/scripts/check_live_links.py" "$@"
  else
    python3 "$ROOT/scripts/check_live_links.py" \
      "$ROOT"/guides/*/*.json "$ROOT"/areas/*.json "$ROOT"/packets/*.json "$ROOT"/data_sources/*.json
  fi
}

cmd_drift() {
  python3 "$ROOT/scripts/check_upstream_drift.py" "$@"
}

cmd_dogfood() {
  local py_bin=""
  for candidate in \
    "${JAPANHANDBOOK_PW_PYTHON:-}" \
    "${HOME}/.cache/japanhandbook-playwright-venv/bin/python3" \
    "/tmp/japanhandbook-playwright-venv/bin/python3" \
    "python3"; do
    [ -n "$candidate" ] || continue
    if command -v "$candidate" >/dev/null 2>&1 || [ -x "$candidate" ]; then
      if "$candidate" -c "import playwright" >/dev/null 2>&1; then
        py_bin="$candidate"
        break
      fi
    fi
  done
  if [ -z "$py_bin" ]; then
    echo "FAIL: Python 'playwright' not found. Create an external venv outside the repo:" >&2
    echo "  python3 -m venv ~/.cache/japanhandbook-playwright-venv && ~/.cache/japanhandbook-playwright-venv/bin/pip install playwright" >&2
    return 2
  fi
  "$py_bin" "$ROOT/scripts/dogfood_personas.py" "$@"
}

cmd_smoke() {
  local endpoints=(
    "/health"
    "/"
    "/guides"
    "/areas"
    "/areas/compare"
    "/packets"
    "/phrases"
    "/calendar"
    "/calendar.ics"
    "/checklist"
    "/tools"
    "/tools/take-home"
    "/tools/furusato"
    "/tools/movein-cost"
    "/tools/mail-decoder"
    "/tools/medicine-checker"
    "/tools/form-helper"
    "/tools/loan-finder"
    "/scam-check"
    "/requests"
    "/llms.txt"
    "/openapi.json"
  )
  for ep in "${endpoints[@]}"; do
    local meta bytes ms
    meta="$(curl -sf --max-time 8 -o /dev/null -w '%{size_download} %{time_total}' "${BASE_URL}${ep}")"
    bytes="${meta%% *}"
    ms="$(python3 -c 'import sys; print(int(round(float(sys.argv[1]) * 1000)))' "${meta#* }")"
    printf "OK  %-24s (%6s bytes, %4sms)\n" "$ep" "$bytes" "$ms"
    if [ "$ms" -gt 500 ]; then
      echo "WARN: ${ep} latency ${ms}ms exceeded 500ms budget" >&2
    fi
  done

  local headers
  headers="$(curl -sI --max-time 8 "${BASE_URL}/")"
  echo "$headers" | grep -qi "script-src 'none'" || { echo "FAIL: missing strict CSP script-src 'none'" >&2; return 1; }
  echo "$headers" | grep -qi "X-My-Number-Policy: prohibited" || { echo "FAIL: missing X-My-Number-Policy header" >&2; return 1; }
  echo "OK  CSP (script-src 'none') and X-My-Number-Policy verified."

  local total
  total="$(curl -sf --max-time 8 "${BASE_URL}/api/v1/meta/taxonomy" | python3 -c 'import json,sys; print(json.load(sys.stdin)["total_guides"])')"
  echo "OK  Live total_guides=${total}"
}

cmd_deploy() {
  local k3s_nodes="${K3S_NODES:-}"
  local image_name="${JAPANHANDBOOK_IMAGE:-japanhandbook:latest}"
  local k8s_deploy="${K8S_DEPLOYMENT:-japanhandbook}"
  local k8s_ns="${K8S_NAMESPACE:-default}"
  if [ -z "$k3s_nodes" ]; then
    echo "Set K3S_NODES (space-separated SSH hostnames) before deploying, e.g.:" >&2
    echo "  K3S_NODES='node1 node2' ./scripts/dev.sh deploy" >&2
    return 2
  fi
  local tar_path
  tar_path="$(mktemp /tmp/japanhandbook-deploy.XXXXXX.tar)"
  trap 'rm -f "$tar_path"' RETURN
  echo "1/4 Building ${image_name}..."
  docker build -t "$image_name" "$ROOT"
  docker save "$image_name" -o "$tar_path"

  echo "2/4 Importing image to k3s nodes (${k3s_nodes})..."
  for node in $k3s_nodes; do
    ssh "$node" "sudo -n k3s ctr images import -" < "$tar_path"
  done

  echo "3/4 Applying k8s/deploy.yaml and restarting rollout..."
  kubectl apply -f "$ROOT/k8s/deploy.yaml"
  kubectl rollout restart "deployment/${k8s_deploy}" -n "$k8s_ns"
  kubectl rollout status "deployment/${k8s_deploy}" -n "$k8s_ns" --timeout=90s

  echo "4/4 Waiting for NodePort endpoint and running live smoke verification..."
  for _ in $(seq 1 15); do
    if curl -sf --max-time 3 "${BASE_URL}/health" >/dev/null 2>&1; then
      break
    fi
    sleep 1
  done
  cmd_smoke
}

cmd_doctor() {
  local failures=0
  check_bin() {
    local label="$1"
    local bin="$2"
    if [ -x "$bin" ] || command -v "$bin" >/dev/null 2>&1; then
      printf "OK    %-28s %s\n" "$label" "$(command -v "$bin" 2>/dev/null || echo "$bin")"
    else
      printf "FAIL  %-28s missing (%s)\n" "$label" "$bin"
      failures=$((failures + 1))
    fi
  }

  check_bin "cargo" "cargo"
  check_bin "rustc" "rustc"
  check_bin "jj (Jujutsu)" "jj"
  check_bin "git" "git"
  check_bin "python3" "python3"
  check_bin "docker" "docker"
  check_bin "kubectl" "kubectl"
  check_bin "agy CLI" "${HOME}/.local/bin/agy"

  if [ -d "$ROOT/.jj" ]; then
    printf "OK    %-28s colocated (.jj + .git)\n" "jj repository"
  else
    printf "FAIL  %-28s missing .jj directory\n" "jj repository"
    failures=$((failures + 1))
  fi

  if [ -x "$ROOT/.git/hooks/pre-commit" ]; then
    printf "OK    %-28s installed\n" "git pre-commit hook"
  else
    printf "WARN  %-28s not installed (run ./scripts/install_git_hooks.sh)\n" "git pre-commit hook"
  fi

  if systemctl --user is-active --quiet japanhandbook-question-worker.timer 2>/dev/null; then
    printf "OK    %-28s active\n" "question-worker timer"
  else
    printf "WARN  %-28s inactive\n" "question-worker timer"
  fi

  local app_pem="${HOME}/.config/japanhandbook/app.pem"
  if [ -f "$WORKER_ENV" ] && grep -Eq '^GITHUB_APP_ID=.+' "$WORKER_ENV" && [ -f "$app_pem" ]; then
    printf "OK    %-28s configured=true (GitHub App auto-renewing JWT)\n" "worker GitHub auth"
  elif [ -f "$WORKER_ENV" ] && grep -Eq '^GITHUB_TOKEN=.+' "$WORKER_ENV"; then
    printf "OK    %-28s configured=true (static PAT)\n" "worker GitHub auth"
  else
    printf "WARN  %-28s configured=false (set GITHUB_APP_ID + %s)\n" "worker GitHub auth" "$app_pem"
  fi

  if curl -sf --max-time 4 "${BASE_URL}/health" >/dev/null 2>&1; then
    printf "OK    %-28s reachable (%s)\n" "live k3s service" "$BASE_URL"
  else
    printf "WARN  %-28s unreachable (%s)\n" "live k3s service" "$BASE_URL"
  fi

  return "$failures"
}

sub="${1:-help}"
shift || true
case "$sub" in
  fast-check) cmd_fast_check "$@" ;;
  gate) "$ROOT/scripts/lint_gate.sh" ;;
  stack-gate) cmd_stack_gate ;;
  audit) cmd_audit "$@" ;;
  drift) cmd_drift "$@" ;;
  smoke) cmd_smoke ;;
  deploy) cmd_deploy ;;
  provision-gcp) "$ROOT/ops/gcp/provision.sh" "$@" ;;
  provision-gcp-ci) "$ROOT/ops/gcp/provision-ci-oidc.sh" "$@" ;;
  deploy-gcp) "$ROOT/ops/gcp/deploy.sh" "$@" ;;
  doctor) cmd_doctor ;;
  worker-dry-run) python3 "$ROOT/scripts/question_pr_worker.py" --dry-run "$@" ;;
  publish-dry-run) "$ROOT/scripts/publish_github.sh" --dry-run ;;
  dogfood) cmd_dogfood "$@" ;;
  bench) python3 "$ROOT/scripts/bench_wire_perf.py" "$@" ;;
  help|-h|--help) usage ;;
  *) echo "Unknown subcommand: $sub" >&2; usage >&2; exit 2 ;;
esac
