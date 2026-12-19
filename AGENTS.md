# JapanHandbook: Engineering Standards & Review Stack for Commit

This repository is **JapanHandbook**, a Pure-Rust, zero-JavaScript (`Content-Security-Policy: script-src 'none'`), evidence-backed, agent-accessible civic handbook, calculator suite, and CLI for foreign long-term residents in Japan (Kanto-first, expanding nationwide).

## Hard Workspace Boundaries
- **Pure Rust & Zero Browser JS**: Never add `.js`, `.mjs`, `.cjs`, `.ts`, `.tsx`, `.jsx`, `.html`, `package.json`, or Node/npm tooling anywhere in the repository. Only Pure-Rust SSR (`src/web_ui.rs`) and swappable pure CSS (`web/tokens.css`, `web/handbook.css`) are permitted. Enforced by `tests/knowledge_base.rs` (`ac6`) and `./scripts/lint_gate.sh`.
- **Zero Hallucination & Primary Citations Only**: Every guide, ward hub, counter packet, and loan/calculator rule must be backed by live-verified official `.go.jp`, `.lg.jp`, Kanto municipal, or primary bank/statutory URLs (`src/citations.rs`). Never invent URLs, APRs, LTV limits, or statutory deadlines; explicitly state `"verify current terms directly with lender/agency"` whenever screening criteria vary.
- **Zero PII & Strict My Number Prohibition**: Never commit personal names, emails, addresses, vendor names, or secrets anywhere in the repository. Keep `src/my_number_guard.rs` strictly enforced (`422 MY_NUMBER_PROHIBITED`) across all paths, JSON, and HTML forms. Never use `mynumber` in URL slugs (use `maina-card-...`).
- **Zero Internal Jargon on Consumer Pages**: Never surface developer, architecture, or meta jargon on consumer pages (keep `/developers`, `/llms.txt`, and `/openapi.json` linked in the footer).
- **Zero-Knowledge Secret Handling**: Never echo, print, `cat`, decode, or log `~/.config/japanhandbook/worker.env`, `GITHUB_TOKEN`, API keys, or session secrets. Status/doctor scripts must report only booleans (`configured` / `missing`).
- **PR Governance (Issue + Design Doc + Changelog)**: Every Pull Request must reference a GitHub Issue (`Closes #N` / `Fixes #N` / `Resolves #N` / `Refs #N`), update `docs/DESIGN.md` (or a spec under `docs/designs/*.md`), and add an entry under `## [Unreleased]` in `CHANGELOG.md`. Enforced automatically by CI (`pr-governance`).
- **Repository Isolation**: Do NOT modify sibling repositories outside this workspace.

---

## Mandatory 3-Stage Review Stack for Commit

### Stage 1: Before Writing Code
1. Read `AGENTS.md` and the relevant workspace skills for the files and workflow you will touch:
   - Standard Dev/Ops Paths: `.agents/skills/japanhandbook-ops/SKILL.md` (`./scripts/dev.sh fast-check | gate | smoke | deploy | audit | doctor | stack-gate | worker-dry-run | publish-dry-run`)
   - Rust Readability & Safety: `.agents/skills/rust-readability/SKILL.md`
   - Commit Stack Navigation (`jj`): `.agents/skills/jj-vcs/SKILL.md` (reference: `.agents/skills/jj-vcs/references/jj-cheatsheet.md`)
2. Run the baseline gate and test-metric snapshot before editing:
   - `./scripts/check_test_metrics.py`
   - `./scripts/lint_gate.sh`
3. Record baseline Rust test count and citation count so no commit silently drops tests, assertions, or verified citations.

### Stage 2: While Working (Isolation, Anti-Churn & Non-Superficial Testing)
1. **One Change Per Commit (CL) via Jujutsu (`jj`)**: Never mix a bug fix, a content update, and a UI/deployment refactor in one commit. Split multi-part work into clean, reviewable commits (`jj commit -m "..." <paths>`) where every commit passes `./scripts/lint_gate.sh`.
2. **Never Rewrite Untouched Code for Lint Counters**: Do not rename working symbols, reformat untouched files, or churn unrelated code solely to appease a linter.
3. **Preserve Assertions & Search Relevance**: Never delete or loosen existing tests, `ac6` zero-JS checks, My Number guard checks, or `tests/search_benchmark.rs` queries (`>=95%` Top-3 accuracy) to make a build pass.
4. **Tests Must Be Real, Complete, and Verified Running**:
   - **Bug Fixes Require a Regression Test**: Every bug fix needs a test that fails under the broken behavior and passes once fixed.
   - **Single Shared Engine Across Web, API & CLI**: Every calculator (`/tools/*`), area hub (`/areas/*`), counter packet (`/packets/*`), and scam flow (`/scam-check`) must share one Pure-Rust service module so Web SSR, `/api/v1/*`, and `japanhandbook` CLI stay consistent.
   - **Zero Inline Styles & Full CSS Class Coverage**: Every CSS class emitted by `src/web_ui.rs` must exist in `web/handbook.css`, with zero `style="..."` inline attributes and balanced braces. Enforced by `scripts/check_css_hygiene.py`.
   - **Live Link Verification on Content Changes**: Whenever editing or adding files in `guides/`, `areas/`, `packets/`, or `data_sources/`, run `python3 scripts/check_live_links.py <changed-files>` to confirm **0 HTTP 404/410 dead links**.
5. **Pave & Maintain Standard Dev/Ops Paths**: Route repeated dev/ops intents through `./scripts/dev.sh` instead of improvising raw flags. If a documented path degrades or fails twice, fix `./scripts/dev.sh` and update `.agents/skills/japanhandbook-ops/SKILL.md` in the same task.

### Stage 3: Self-Review Before Committing or Pushing
1. Run `.agents/skills/review-stack/SKILL.md` (which executes `./scripts/lint_gate.sh` across Zero-JS, CSS hygiene, `cargo clippy`, full `cargo test --release`, `audit-citations`, and non-decreasing Rust test metrics).
2. Run a **multi-model fresh-context regression review** (`.agents/skills/code-review/SKILL.md`): Gemini `pro` subagent + strictly read-only Claude Swarm verifier (`claude-opus-5-5-high`) when Claude quota `> 0%` (skipping automatically if quota is `0%`), checking for:
   - Unrequested feature deletions or broken routes;
   - Hunks belonging in a separate commit;
   - Commit claims unsupported by the diff;
   - Regressions to CSP (`script-src 'none'`), CSRF/cookies, My Number guard, CLI flags, `/llms.txt`, `/openapi.json`, or `k8s/deploy.yaml`;
   - Unverified lender/legal claims or dead `.go.jp`/`.lg.jp` URLs.
3. On multi-commit `jj` stacks, remember `.git/hooks/pre-commit` only fires on `git commit` (not `jj commit` / `jj describe`), so run `./scripts/dev.sh stack-gate` to walk every non-empty commit in `main..heads(@::)` via `jj edit` and verify `./scripts/lint_gate.sh` passes at **every commit**, rather than only at the stack tip.
