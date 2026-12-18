# Internal Operations Runbook — JapanHandbook

This runbook documents day-to-day internal operations for running, maintaining, and auditing the pure-Rust **JapanHandbook** backend and CLI.

---

## 1. Bootstrapping a Maintainer Account

Public registration (`POST /api/v1/auth/register`) always creates `role = 'member'`. Maintainers must be created or promoted out-of-band directly against SQLite:

```bash
./target/release/japanhandbook \
  --data-dir ./data \
  bootstrap-maintainer \
  --email maintainer@example.jp \
  --password "YourStrongMaintainerPassword!" \
  --display-name "Kanto Lead Maintainer"
```

Maintainer review endpoints (`POST /api/v1/proposals/:id/review` and `POST /api/v1/requests/:id/triage`) strictly require **session authentication (`session_only`)** — Personal API Keys (`jh_pat_...`) are blocked with `403 FORBIDDEN` to enforce human editorial approval.

---

## 2. Managing the Knowledge Base (`guides/`)

All canonical guides live as structured JSON files under `guides/<domain>/<slug>.json` and are loaded from `$CONTENT_DIR` via `src/seeds.rs`.

### Adding or Syncing New Seed Guides
1. Add a new JSON guide file under `guides/<domain>/` and register it in `src/seeds.rs`.
2. Run the offline citation and structure audit before building:
   ```bash
   ./target/release/japanhandbook audit-citations --min-verified-date 2026-12-01
   ```
3. Rebuild and incrementally sync into an existing SQLite database (inserts only new slugs; never overwrites existing guides or user-merged revisions):
   ```bash
   cargo build --release --offline
   ./target/release/japanhandbook --data-dir ./data sync-guides
   ```

### Reviewing Community Requests & PR Proposals
1. Check top-voted open resident requests:
   ```bash
   ./target/release/japanhandbook --url http://127.0.0.1:3000 requests list --status open --sort votes
   ```
2. Contributors or AI research agents draft a fully cited proposal referencing `request_id` via `POST /api/v1/proposals` (status enters `pending_review`; request automatically moves to `proposal_linked`).
3. Log in as a maintainer (`POST /api/v1/auth/login`) and call `POST /api/v1/proposals/:id/review` with:
   - `{"action": "request_changes", "review_note": "..."}`
   - `{"action": "reject", "review_note": "..."}`
   - `{"action": "approve_and_merge", "review_note": "..."}` — atomically publishes/updates the guide, appends `guide_revisions`, updates `/llms.txt` & `/llms-full.txt`, and marks any linked `info_requests` row `fulfilled`.

---

## 3. April Fiscal-Year Freshness & Citation Audits

Japanese subsidies (Cool Net Tokyo, Jutaku Shoene, municipal daycare rules, tax brackets) reset every **April 1**. Run regular audits with a rolling `--min-verified-date`:

```bash
./target/release/japanhandbook audit-citations --min-verified-date 2027-04-01
```

Any guide with an older `last_verified_at`, missing Japanese counter terms, missing worked examples, or non-authoritative citation URL causes a non-zero exit code for CI enforcement.

---

## 4. Zero-Cost Static Mirroring & Backups

### Static Corpus Export (CDN / Git Archival)
Export every published guide as static `.md`, `.json`, `llms.txt`, `llms-full.txt`, `openapi.json`, and `taxonomy.json`:

```bash
./target/release/japanhandbook --data-dir ./data export-corpus --out ./static_mirror
```

### Safe SQLite WAL + Encrypted Blob Backup & Restore Drill
Because `japanhandbook.db` runs in `WAL` mode and zero-knowledge vault uploads store ciphertext blobs in `${DATA_DIR}/vault_blobs/`, daily backups MUST archive both together via `ops/gcp/backup-sqlite.sh` (which verifies `PRAGMA integrity_check;` == `ok`, checks `gzip -t` and `tar -tzf`, maintains 14-day retention on both `japanhandbook-*.db.gz` and `vault_blobs-*.tar.gz`, and uploads both to GCS when configured):

```bash
# Run on GCP VM (host cron / timer)
sudo /opt/japanhandbook/backup-sqlite.sh

# Isolated local restore drill (verified 2026-12-18 against temp DATA_DIR):
mkdir -p /tmp/jh-restore-drill
gzip -dc /var/lib/japanhandbook/data/backups/japanhandbook-<TS>.db.gz > /tmp/jh-restore-drill/japanhandbook.db
# If vault_blobs/ existed at backup time, also extract the matching vault_blobs-<TS>.tar.gz archive:
tar -C /tmp/jh-restore-drill -xzf /var/lib/japanhandbook/data/backups/vault_blobs-<TS>.tar.gz
sqlite3 /tmp/jh-restore-drill/japanhandbook.db "PRAGMA integrity_check;"   # must print: ok
ls -la /tmp/jh-restore-drill/vault_blobs
rm -rf /tmp/jh-restore-drill
```

---

## 5. Personal AI Agent Integration via `japanhandbook` CLI

Users can grant their own local AI agent full access to public guides, request/proposal submission, and their zero-knowledge vault using a scoped Personal API Key + local vault passphrase (the passphrase NEVER leaves the user's machine):

```bash
export JAPANHANDBOOK_URL="http://127.0.0.1:3000"
export JAPANHANDBOOK_API_KEY="jh_pat_..."
export JAPANHANDBOOK_VAULT_PASSPHRASE="local-only-secret-passphrase"

# Scrape public guides or full LLM corpus
japanhandbook llms
japanhandbook guides list --prefecture tokyo --topic solar --format md
japanhandbook guides get daycare-hoikuen-kanto --format md

# Encrypt & store PII / sensitive documents client-side
japanhandbook vault put-item --kind profile_note --json '{"municipality":"setagaya-ku","child_age":2}'
japanhandbook vault put-doc --kind tax_slip --file ./gensen_2026.pdf --mime application/pdf --notes "2026 slip"

# Match public guides against local household profile (zero PII sent over the network)
japanhandbook match --profile-json '{"prefecture":"tokyo","municipality":"setagaya-ku","child_ages":[2],"homeowner":true,"planning_solar_or_renovation":true}'
```
