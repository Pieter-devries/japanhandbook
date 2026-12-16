# JapanHandbook — Workspace Instructions

Follow `AGENTS.md` in the repository root for all repository rules, zero-JS & zero-PII boundaries, primary-source citation discipline, and the 3-Stage Review Stack for Commit.

- **Language & Workflow Skills** (read before editing code or navigating commits):
  - Dev/Ops Well-Lit Paths: `.agents/skills/japanhandbook-ops/SKILL.md` (`./scripts/dev.sh`)
  - Rust Readability & Safety: `.agents/skills/rust-readability/SKILL.md`
  - Commit Stack Navigation (`jj`): `.agents/skills/jj-vcs/SKILL.md` (cheatsheet: `.agents/skills/jj-vcs/references/jj-cheatsheet.md`)
- **Pre-Commit Review & Verification**: Run `.agents/skills/review-stack/SKILL.md` and `.agents/skills/code-review/SKILL.md` before finalizing commits or PRs.
- **Automated Gate (`./scripts/lint_gate.sh`)**:
  - Zero-JS guard (0 `.js`/`.ts`/`.html`/`package.json`)
  - Pure-CSS hygiene (`scripts/check_css_hygiene.py`: balanced braces, 0 undefined tokens, 0 inline styles, 0 missing classes)
  - Rust (`cargo clippy --all-targets -- -D warnings`, `cargo test --release` incl. 80-query search benchmark, `japanhandbook audit-citations`)
  - Non-decreasing Rust test count (`scripts/check_test_metrics.py`)
  - Python script syntax & secret hygiene (`scripts/*.py`)
- **Do NOT modify sibling repositories** outside this workspace.
