#!/usr/bin/env bash
# Daily SQLite online backup for JapanHandbook on GCP Compute Engine.
# Safe to run while japanhandbook-server is serving traffic (uses SQLite .backup).
set -euo pipefail

ENV_FILE="${JAPANHANDBOOK_ENV_FILE:-/etc/japanhandbook/prod.env}"
DATA_DIR="${JAPANHANDBOOK_DATA_DIR:-/var/lib/japanhandbook/data}"
BACKUP_DIR="${JAPANHANDBOOK_BACKUP_DIR:-${DATA_DIR}/backups}"
BACKUP_MODE="${JAPANHANDBOOK_BACKUP_MODE:-docker}"
TS="${JAPANHANDBOOK_BACKUP_TS:-$(date -u +%Y%m%d-%H%M%S)}"
OUT_DB="${BACKUP_DIR}/japanhandbook-${TS}.db"
OUT_BLOBS="${BACKUP_DIR}/vault_blobs-${TS}.tar.gz"

if [ -f "$ENV_FILE" ]; then
  # Read only BACKUP_GCS_BUCKET without executing arbitrary shell code
  BACKUP_GCS_BUCKET="$(grep -E '^BACKUP_GCS_BUCKET=' "$ENV_FILE" | head -n1 | cut -d= -f2- | tr -d '"' | tr -d "'" || true)"
else
  BACKUP_GCS_BUCKET=""
fi

mkdir -p "$BACKUP_DIR"
if [ "$(id -u)" -eq 0 ]; then
  chown 10001:10001 "$BACKUP_DIR"
fi
chmod 750 "$BACKUP_DIR"

if [ -f "${DATA_DIR}/japanhandbook.db" ]; then
  SRC_DB_HOST="${DATA_DIR}/japanhandbook.db"
  CONTAINER_DB="/data/japanhandbook.db"
elif [ -f "${DATA_DIR}/jlg.db" ]; then
  SRC_DB_HOST="${DATA_DIR}/jlg.db"
  CONTAINER_DB="/data/jlg.db"
else
  echo "[japanhandbook-backup] ERROR: no SQLite DB found in ${DATA_DIR}" >&2
  exit 1
fi

if [ "$BACKUP_MODE" = "local" ]; then
  sqlite3 "$SRC_DB_HOST" ".timeout 5000" ".backup '${OUT_DB}'"
  INTEGRITY="$(sqlite3 "$OUT_DB" "PRAGMA integrity_check;" | tr -d '\r')"
else
  docker exec japanhandbook sqlite3 "$CONTAINER_DB" ".timeout 5000" ".backup '/data/backups/japanhandbook-${TS}.db'"
  INTEGRITY="$(docker exec japanhandbook sqlite3 "/data/backups/japanhandbook-${TS}.db" "PRAGMA integrity_check;" | tr -d '\r')"
fi

if [ "$INTEGRITY" != "ok" ]; then
  echo "[japanhandbook-backup] ERROR: SQLite integrity_check failed (${INTEGRITY})" >&2
  rm -f "$OUT_DB"
  exit 1
fi

gzip -9 "$OUT_DB"
gzip -t "${OUT_DB}.gz"
chmod 640 "${OUT_DB}.gz"

HAVE_BLOBS=0
if [ -d "${DATA_DIR}/vault_blobs" ]; then
  tar -C "$DATA_DIR" -czf "$OUT_BLOBS" vault_blobs
  gzip -t "$OUT_BLOBS"
  tar -tzf "$OUT_BLOBS" >/dev/null
  chmod 640 "$OUT_BLOBS"
  HAVE_BLOBS=1
fi

# Keep 14 days locally
find "$BACKUP_DIR" -maxdepth 1 -type f \( -name 'japanhandbook-*.db*' -o -name 'vault_blobs-*.tar.gz' \) -mtime +14 -delete

if [ -n "$BACKUP_GCS_BUCKET" ] && command -v gcloud >/dev/null 2>&1; then
  gcloud storage cp "${OUT_DB}.gz" "gs://${BACKUP_GCS_BUCKET}/backups/japanhandbook-${TS}.db.gz" --quiet
  if [ "$HAVE_BLOBS" -eq 1 ]; then
    gcloud storage cp "$OUT_BLOBS" "gs://${BACKUP_GCS_BUCKET}/backups/vault_blobs-${TS}.tar.gz" --quiet
  fi
fi

if [ "$HAVE_BLOBS" -eq 1 ]; then
  echo "[japanhandbook-backup] Completed ${OUT_DB}.gz and ${OUT_BLOBS}"
else
  echo "[japanhandbook-backup] Completed ${OUT_DB}.gz (no vault_blobs directory present)"
fi
