---
name: review-stack
description: >-
  Executes the 3-stage Review Stack for Commit in JapanHandbook: baseline Rust test
  metrics, zero-JS/CSS/clippy/release-test/citation gates, live link checks on
  content edits, atomic jj stack verification, and multi-model fresh-context
  regression review before pushing or merging.
---

# JapanHandbook Review Stack for Commit

Use this skill before starting a change stack and before pushing commits or merging PRs.

## Stage 1: Establish Baseline
1. Confirm `AGENTS.md`, `GEMINI.md`, and relevant skills (`japanhandbook-ops`, `rust-readability`, `jj-vcs`) have been read.
2. Snapshot baseline Rust test metrics and verify the clean gate:
   ```bash
   ./scripts/check_test_metrics.py --save-baseline /tmp/japanhandbook_test_baseline.json
   ./scripts/dev.sh gate
   ```

## Stage 2: Validate Changes, Citations & Tests
1. Every bug fix includes a failing-first / regression test in `tests/`.
2. Any edit to `guides/`, `areas/`, `packets/`, or `data_sources/` passes live HTTP verification with **0 dead (404/410) links**:
   ```bash
   python3 scripts/check_live_links.py <modified-json-files>
   ```
3. Run the full gate and confirm non-decreasing test count against baseline:
   ```bash
   ./scripts/check_test_metrics.py --baseline-file /tmp/japanhandbook_test_baseline.json
   ./scripts/dev.sh gate
   ```

## Stage 3: Fresh-Context Multi-Model Review & Stack Gate
1. Inspect `jj --no-pager log -r 'main..heads(@::)'` and run `./scripts/dev.sh stack-gate` so every single commit in the stack passes `./scripts/lint_gate.sh` (remember `.git/hooks/pre-commit` does not run on `jj commit`).
2. Follow `.agents/skills/code-review/SKILL.md` for a multi-model (Gemini `pro` + read-only Claude Swarm verifier when Claude quota `> 0%`) fresh-context review checking for unrequested deletions, CSP/CSRF/My-Number regressions, CSS class drift, technical jargon on consumer pages, and unverified claims.
3. Re-run `./scripts/dev.sh gate` after any remediation.
