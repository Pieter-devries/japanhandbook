---
name: code-review
description: >-
  Run the automated JapanHandbook zero-JS, CSS hygiene, Rust readability, test-metric,
  and citation gates followed by multi-model (Gemini + Claude) fresh-context
  regression reviews before committing or merging changes.
---

# JapanHandbook Pre-Commit Code & Regression Review

Use together with `.agents/skills/review-stack/SKILL.md` before finalizing commits or PRs.

## Steps
1. Verify `AGENTS.md`, `GEMINI.md`, `rust-readability`, `japanhandbook-ops`, and `jj-vcs` rules are satisfied.
2. Run the full automated gate:
   ```bash
   ./scripts/dev.sh gate
   ```
3. Check test count delta explicitly:
   ```bash
   ./scripts/check_test_metrics.py
   ```
4. If content JSON files changed, run live citation verification:
   ```bash
   python3 scripts/check_live_links.py <changed-json-files>
   ```
5. Run a **Multi-Model Fresh-Context Review (Gemini + Claude)**:
   - **Gemini reviewer**: Invoke a fresh-context read-only subagent (`Model: "pro"`) pasting `jj --no-pager status` and the exact changed file paths to audit for regressions, unrequested deletions, CSP/CSRF/My-Number safety, CLI/API parity, and zero-hallucination claims.
   - **Claude reviewer**: Check `swarm(action="models", all=true)`. When Claude quota `> 0%`, spawn a strictly read-only Swarm verifier pinned to `claude-opus-5-5-high` (`workspace: "inherit"`, brief forbidding edits/commits/secret reads). When Claude quota is `"0%"`, log that Claude quota is exhausted and skip gracefully.
6. Remediate all `CRITICAL`, `HIGH`, and `MEDIUM` findings and re-run `./scripts/dev.sh gate` before finalizing.
