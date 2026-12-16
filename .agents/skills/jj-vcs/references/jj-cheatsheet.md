# Jujutsu (`jj`) Cheatsheet (`v0.46.0` Verified)

> Local reference for colocated `jj` + Git repositories. All commands below avoid interactive TUI/editor prompts so both humans and AI workers can execute them deterministically.

---

## 1. Mental Model (`jj` vs. `git`)

| Concept | Git | Jujutsu (`jj`) |
| :--- | :--- | :--- |
| **Working copy** | Unstaged files + index (`git add`) | Always a real commit named **`@`** (auto-snapshotted on every `jj` command) |
| **Parent commit** | `HEAD` | **`@-`** (in colocated repos, Git `HEAD` stays synced at `@-` when `@` is edited or moved) |
| **Stable identifier** | Commit SHA (changes on rebase) | **Change ID** (e.g. `komxmluz`, survives `edit` / `rebase` / `squash`) |
| **Branches** | Detached `HEAD` or checked-out branch | **Bookmarks** (`main` / `master`), which do not auto-advance like Git branches |
| **Mid-stack edits** | `git rebase -i`, manual `fixup`, fix conflicts mid-rebase | `jj edit <change-id>` edits directly; descendants rebase automatically |
| **Undo / recovery** | `git reflog` + `git reset --hard` | **`jj op log` + `jj undo` / `jj op restore <op-id>`** (atomic snapshots of the whole repo) |

---

## 2. Navigation: Walking Backward & Forward

| Task | Command | Notes |
| :--- | :--- | :--- |
| View stack graph | `jj --no-pager log` | Shows `trunk()..@` plus nearby commits |
| View only current stack | `jj --no-pager log -r 'trunk()..@'` | Add `--reversed` for bottom-to-top commit order |
| Check modified files in `@` | `jj status` (alias `jj st`) | Auto-snapshots working tree first |
| View diff of `@` | `jj --no-pager diff` | Equivalent to `@- -> @` diff |
| View commit message + diff | `jj --no-pager show [REV]` | Defaults to `@`; pass `-r <rev>` or positional rev |
| **Walk backward 1 commit** | **`jj prev -e`** (`--edit`) | Moves `@` to edit `@-` directly (no new child created) |
| **Walk backward N commits** | **`jj prev -e <N>`** | Steps N parents back along the stack |
| **Walk forward 1 commit** | **`jj next -e`** (`--edit`) | Moves `@` to edit `@+` directly |
| **Walk forward N commits** | **`jj next -e <N>`** | Steps N children forward toward tip |
| Jump to specific commit | `jj edit <change-id>` | Immediately switches working copy to that commit |
| Start fresh child commit | `jj new [REV]` | Starts empty `@` on top of `@` (or `<rev>`) |
| Insert commit before `<rev>` | `jj new -B <rev> -m "msg"` | Descendants rebase above the new commit |
| Insert commit after `<rev>` | `jj new -A <rev> -m "msg"` | Inserts cleanly mid-stack |

> **Pitfall to avoid**: Bare `jj prev` / `jj next` (without `-e`) creates a *new empty commit* alongside the target revision rather than moving onto the target revision itself. Always pass `-e` when walking a stack to inspect or fix commits. Also, leaving an empty undescribed `@` auto-abandons it; run `jj new` at the tip when you want an empty working commit on top.

---

## 3. Non-Interactive Stack Building & Amending

| Task | Command | Notes |
| :--- | :--- | :--- |
| Commit specific files from `@` | `jj commit -m "msg" <path1> <path2>` | Moves those paths into `@-`, keeps rest in new `@` |
| Commit all of `@` | `jj commit -m "msg"` | Sets `@` message and opens new empty child `@` |
| Set/update message without editor | `jj describe -m "msg"` | Add `-r <rev>` to reword another commit in stack |
| Non-interactive split by path | `jj split -m "msg" <path1> <path2>` | Selected files become parent; remainder stay in child |
| Fold all of `@` into parent `@-` | `jj squash -u` | Uses parent's commit message (`-u` = `--use-destination-message`) |
| Fold specific files into any commit | `jj squash -u --from @ --into <dst> <path>` | Ideal for pushing a fixup straight down to an older commit |
| Fold commit `R` with new message | `jj squash -m "msg" --from <src> --into <dst>` | Avoids launching an editor when both have messages |
| Discard edits in specific paths | `jj restore --from @- <path1>` | Restores files in `@` back to `@-` state |
| Reorder / move a single commit | `jj rebase -r <rev> -A <after-rev>` | Or `-B <before-rev>` / `-o <onto-rev>` |
| Rebase a commit + descendants | `jj rebase -s <root-rev> -o <onto-rev>` | Moves `<root-rev>` and everything stacked above it |
| Drop an unwanted commit | `jj abandon <rev>` | Rebases children onto `<rev>`'s parent |
| Duplicate a commit elsewhere | `jj duplicate <rev> -o <onto-rev>` | Useful for safe experimentation |

---

## 4. Walking & Gating a Whole Commit Stack

Check out every non-empty commit in your stack from oldest to newest and run the gate script (save `TIP` and use `master..heads(@::)` — or `trunk()..heads(@::)` when a remote `origin`/`upstream` exists — so rebased descendants aren't skipped if `@` starts mid-stack):

```bash
TIP=$(jj --no-pager log --no-graph -r 'heads(@::)' -T 'change_id.short()')
for cid in $(jj --no-pager log --no-graph --reversed -r 'master..heads(@::) & ~empty()' -T 'change_id.short() ++ "\n"'); do
  echo "=== Verifying $cid ==="
  jj edit "$cid"
  ./scripts/lint_gate.sh || { echo "FAILED at $cid"; break; }
done
jj edit "$TIP"
```

Check whether a mid-stack rebase left conflicts anywhere in the stack:

```bash
jj --no-pager log -r 'conflicts() & master..heads(@::)'
jj resolve --list
```

Resolve conflicts directly inside the flagged commit (`jj edit <conflicted-id>`), remove `<<<<<<<`/`%%%%%%%`/`>>>>>>>` conflict markers in the file, and verify `jj --no-pager log -r 'conflicts()'` becomes empty.

---

## 5. Revset & Fileset Cheat Sheet

### Revsets (`-r '<expr>'`)
- `@`: current working-copy commit
- `@-` / `@--`: parent / grandparent of `@`
- `@+`: child(ren) of `@`
- `trunk()`: matches remote `main`/`master`/`trunk` on `origin`/`upstream`, or `root()` if no remote exists (in local-only repos without a remote, use `master` / `main` directly or set `revset-aliases."trunk()"`)
- `master..@` / `trunk()..@`: commits in the current stack (use `heads(@::)` instead of `@` when mid-stack to include descendants)
- `::@`: all ancestors of `@` including `@`
- `@::`: `@` and all descendants of `@`
- `heads(all())`: all tip commits
- `bookmarks()`: all commits targeted by local bookmarks
- `conflicts()`: all revisions containing unresolved merge conflicts
- `description(substring:"fix")`: commits whose description contains `"fix"` (note: bare `description("fix")` uses exact `glob:` and fails to match substrings or trailing newlines; `subject(substring:"fix")` matches first line only)
- `empty()` / `~empty()`: filter empty vs. non-empty revisions
- Boolean operators: `A & B` (intersection), `A | B` (union), `~A` (not A), `A..B` (ancestors of B minus ancestors of A)

### Filesets (trailing path arguments)
- Exact path or directory: `backend/app/models.py`, `backend/tests/`
- Glob pattern: `'glob:"**/*.py"'`
- Exact literal path (disable globbing): `'file:"path[1].ts"'`

---

## 6. Colocation, Bookmarks & Remotes

- **Initialize `jj` inside an existing Git repo**: `jj git init --colocate` (already active in this repo; `.jj` lives alongside `.git` and shares objects).
- **Advance a Git branch (`master` or feature bookmark) before pushing**:
  ```bash
  jj bookmark list
  jj bookmark set master -r @-     # Move master bookmark to the top committed change (@-)
  ```
- **Sync with remote**:
  ```bash
  jj git fetch
  jj rebase -d master@origin        # Rebase local work onto fetched remote bookmark
  jj git push --bookmark <name>     # Push bookmark cleanly to Git remote
  ```

---

## 7. Git-to-`jj` Quick Translation

| Git Command | Jujutsu (`jj`) Equivalent |
| :--- | :--- |
| `git status` | `jj status` (`jj st`) |
| `git log --oneline --graph` | `jj --no-pager log` |
| `git diff` | `jj --no-pager diff` |
| `git show <sha>` | `jj --no-pager show -r <change-id>` |
| `git add <files> && git commit -m "msg"` | `jj commit -m "msg" <files>` |
| `git commit --amend --no-edit` | `jj squash -u` (from `@` into `@-`) or edit directly inside `@` after `jj prev -e` |
| `git checkout HEAD~1` | `jj prev -e` |
| *(no built-in Git equivalent)* | `jj next -e` (step forward along stack) |
| `git rebase -i` (reword) | `jj describe -r <rev> -m "new msg"` |
| `git rebase -i` (reorder/drop) | `jj rebase -r <rev> -A <target>` / `jj abandon <rev>` |
| `git checkout -- <file>` | `jj restore --from @- <file>` |
| `git branch -f name rev` | `jj bookmark set name -r rev` |
| `git reflog` + `git reset --hard HEAD@{n}` | `jj --no-pager op log` + `jj undo` / `jj op restore <op-id>` |
