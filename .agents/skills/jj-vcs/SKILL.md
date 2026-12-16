---
name: jj-vcs
description: >-
  Non-interactive Jujutsu (jj) workflow and stacked-commit navigation guide for
  workers. Use when walking forward or backward through commit stacks (jj prev
  -e / jj next -e), splitting uncommitted changes into atomic commits, rebasing
  or amending mid-stack commits, recovering via jj undo / jj op log, or running
  presubmit checks across every commit in a stack.
---

# Jujutsu (`jj`) Workflow & Stack Navigation Guide

Use this skill whenever navigating forward or backward through commit stacks, splitting uncommitted work into atomic commits, amending mid-stack changes, or verifying every commit in a stack in colocated Git+`jj` repositories.

Complete CLI quick reference: [references/jj-cheatsheet.md](./references/jj-cheatsheet.md).

## 1. Mandatory Non-Interactive Rules for AI Workers

1. **Never invoke interactive editors or TUI diff tools in headless shells**:
   - Always pass `-m "..."` to `jj commit`, `jj describe`, `jj new`, and `jj split`.
   - Always pass `-u` (`--use-destination-message`) or `-m "..."` to `jj squash`.
   - **Never** run bare `jj split`, `jj squash -i`, `jj restore -i`, or bare `jj describe` (with no `-m`) without explicit paths/flags, or the terminal will hang waiting for an interactive editor/TUI.
2. **Disable pagers when inspecting logs or diffs**:
   - Pass `--no-pager` (e.g., `jj --no-pager log`, `jj --no-pager show`).
3. **Walk commits with `--edit` (`-e`), not bare `jj prev` / `jj next`**:
   - Bare `jj prev` / `jj next` creates a *new empty child commit* at an offset.
   - Use `jj prev -e` (`--edit`) to step backward into the parent commit, and `jj next -e` (`--edit`) to step forward into the child commit.
   - Note: if you leave an empty, undescribed working-copy `@` commit via `jj prev -e` or `jj edit`, `jj` automatically prunes that empty placeholder. Run `jj new` at the tip when you want an empty working copy again.
4. **Use Change IDs, not mutable commit hashes**:
   - Rewriting a mid-stack commit automatically rebases all descendants and updates their Git commit hashes, while their `jj` **Change IDs** (letters `k`–`z` reversed-hex encoding) stay constant.
5. **Know `trunk()` in local-only repos & guard against build-cache snapshots**:
   - In `jj 0.46.0` defaults, `trunk()` only matches remote bookmarks (`main|master|trunk` on `origin|upstream`) or `root()`, NOT local-only `main`/`master`. In local-only repos without a remote, replace `trunk()` with `master` or `main` (e.g., `master..@`), or configure `jj config set --repo 'revset-aliases."trunk()"' 'master'`.
   - Never track or stage `.env`, `data/`, or build caches (`*.tsbuildinfo`). Every `jj` command auto-snapshots `@` according to `.gitignore`, so keep build artifacts ignored so `jj edit` during stack checks stays clean.

## 2. Core Workflows

### A. Walk Backward & Forward Through a Commit Stack
```bash
# Inspect the stack and note Change IDs (replace master with trunk() when origin exists)
jj --no-pager log -r 'master..heads(@::)'

# Step backward one commit (edits the parent directly in place)
jj --no-pager prev -e

# Step forward one commit (edits the child directly in place)
jj --no-pager next -e

# Jump straight to any commit by Change ID and inspect its diff
jj --no-pager edit <change-id>
jj --no-pager show
```

### B. Peel an Uncommitted `@` Into an Atomic Commit Stack
When `@` holds multiple changes, extract one atomic change at a time into linear commits below `@`:
```bash
# Commit only specific paths/filesets into a new parent commit, keeping remaining edits in @
jj commit -m "fix(scope): one cohesive change" path/to/file1 path/to/file2

# Repeat for the next logical change
jj commit -m "test(scope): add regression coverage" path/to/tests/
```

### C. Fix a Mid-Stack Commit Without Breaking Descendants
```bash
# 1. Remember your tip so you can return after mid-stack edits
TIP=$(jj --no-pager log --no-graph -r 'heads(@::)' -T 'change_id.short()')

# 2. Walk/jump to the failing commit in the stack
jj edit <change-id>

# 3. Edit files directly — jj auto-snapshots edits into <change-id> and auto-rebases descendants

# 4. Verify the commit passes all repository gates
./scripts/lint_gate.sh

# 5. Check the full stack (using heads(@::), not ..@, so rebased descendants are included) and return to tip
jj --no-pager log -r 'conflicts() & master..heads(@::)'
jj edit "$TIP"
```

### D. Verify Every Commit in the Stack (`master..heads(@::)`)
```bash
TIP=$(jj --no-pager log --no-graph -r 'heads(@::)' -T 'change_id.short()')
for cid in $(jj --no-pager log --no-graph --reversed -r 'master..heads(@::) & ~empty()' -T 'change_id.short() ++ "\n"'); do
  jj edit "$cid"
  ./scripts/lint_gate.sh || { echo "Gate failed at $cid"; break; }
done
jj edit "$TIP"
```

### E. Undo Any Mistake Safely
```bash
jj --no-pager op log -n 10   # Inspect every past repo operation (like reflog++)
jj undo                       # Undo the last operation
jj op restore <op-id>         # Time-travel to any exact prior repo snapshot
```
