---
name: japanhandbook-ops
description: >-
  Well-lit developer and operations commands for JapanHandbook via ./scripts/dev.sh:
  fast-check, full lint_gate, live k3s smoke checks, Docker + k3s cluster
  deploy, citation link audit, jj stack-gate, doctor, worker dry-run, and clean
  GitHub publish dry-run.
---

# JapanHandbook Well-Lit Dev & Ops Guide (`./scripts/dev.sh`)

Always prefer `./scripts/dev.sh` subcommands over improvising raw Cargo, Docker, `kubectl`, or `jj` loops.

## Subcommands

| Command | What it does |
| :--- | :--- |
| `./scripts/dev.sh fast-check [files...]` | Checks files modified in `jj diff --name-only` (or listed paths): Rust clippy/check, CSS hygiene, JSON citation check, Python syntax |
| `./scripts/dev.sh gate` | Runs full `./scripts/lint_gate.sh` (zero-JS, CSS hygiene, clippy `-D warnings`, release tests + 68-query benchmark, `audit-citations`, non-decreasing test count, Python checks) |
| `./scripts/dev.sh stack-gate` | Walks every non-empty commit in `main..heads(@::)` via `jj edit` and runs `./scripts/lint_gate.sh` at each commit, returning to tip |
| `./scripts/dev.sh audit [files...]` | Runs `audit-citations` plus live HTTP link verification (`scripts/check_live_links.py`) across all 117 content JSON files (or specified files) |
| `./scripts/dev.sh smoke` | Verifies live endpoint (`http://127.0.0.1:3000` or `$JAPANHANDBOOK_URL`): HTTP 200 across key pages, `script-src 'none'` CSP, `X-My-Number-Policy: prohibited`, and `total_guides >= 91` |
| `./scripts/dev.sh dogfood [args...]` | Runs 8×10 rotating Playwright (Desktop + Mobile, EN/JA/zh-Hans) & Claude Code/ChatGPT AI-agent persona dogfood journeys via `scripts/dogfood_personas.py` (`--rotations N`, `--file-github-issues`, `--url https://...`) |
| `./scripts/dev.sh bench [args...]` | Runs `scripts/bench_wire_perf.py` to measure exact wire bytes (gzip & raw), cold 1st-load budget, ETag 304, and keep-alive p50/p95 latency across 10 routes |
| `K3S_NODES='...' ./scripts/dev.sh deploy` | Builds `japanhandbook:latest`, imports tarball into `K3S_NODES` containerd, applies `k8s/deploy.yaml`, restarts rollout, waits until ready, and runs `smoke` |
| `./scripts/dev.sh provision-gcp [args]` | Provisions a hardened Tokyo (`asia-northeast1`) `e2-micro` GCE VM, Standard Network Tier, IAP-only SSH firewall, least-privilege service account, and 30-day GCS SQLite backup bucket (`ops/gcp/provision.sh`) |
| `./scripts/dev.sh provision-gcp-ci` | Provisions keyless GitHub Actions OIDC Workload Identity Federation + VM-scoped OS Login IAM for automated deploys on `main` (`ops/gcp/provision-ci-oidc.sh`) |
| `./scripts/dev.sh deploy-gcp` | Builds `linux/amd64` `japanhandbook:latest`, uploads over IAP SSH, deploys hardened `ops/gcp/docker-compose.yml` (`cloudflare` or `caddy` profile), and runs loopback health + strict CSP smoke checks |
| `./scripts/dev.sh doctor` | Checks toolchain (`cargo`, `rustc`, `clippy`, `jj`, `git`, `docker`, `kubectl`, `agy`), systemd timer status, and boolean-only secret config check (never prints tokens) |
| `./scripts/dev.sh worker-dry-run` | Polls open `/api/v1/requests` and runs local `agy` triage without pushing branches or opening PRs |
| `./scripts/dev.sh publish-dry-run` | Runs `scripts/publish_github.sh --dry-run` PII/secret export gate on tracked files |

## Colocated `jj` Reminder
- Working repo is colocated Git + Jujutsu (`jj 0.46.0`) with `trunk()` aliased to `main`.
- Before pushing to GitHub, advance the `main` bookmark if needed (`jj bookmark set main -r @-`) and run `jj git push --bookmark main` (or `git push -u origin main`).
- Remember `.git/hooks/pre-commit` fires on `git commit`, NOT `jj commit` — always run `./scripts/dev.sh gate` or `./scripts/dev.sh stack-gate` before pushing a `jj` stack.

### Upstream Drift Monitoring
- `./scripts/dev.sh drift --offline`: Validate `data_sources/upstream_watches.json` (schema, 12-tool coverage, authoritative URLs, `param_refs` JSON dot-paths).
- `./scripts/dev.sh drift`: Run live checks against all e-Gov Law API v2 revisions and official agency HTML pages (`--watch <id>` to target a specific watch).
