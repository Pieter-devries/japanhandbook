#!/usr/bin/env bash
# Daily SQLite online backup for JapanHandbook on GCP Compute Engine.
# Safe to run while japanhandbook-server is serving traffic (uses SQLite .backup).
set -euo pipefail

ENV_FILE="/etc/japanhandbook/prod.env"
DATA_DIR="/var/lib/japanhandbook/data"
BACKUP_DIR="${DATA_DIR}/backups"
TS="$(date -u +%Y%m%d-%H%M%S)"
OUT_DB="${BACKUP_DIR}/japanhandbook-${TS}.db"

if [ -f "$ENV_FILE" ]; then
  # Read only BACKUP_GCS_BUCKET without executing arbitrary shell code
  BACKUP_GCS_BUCKET="$(grep -E '^BACKUP_GCS_BUCKET=' "$ENV_FILE" | head -n1 | cut -d= -f2- | tr -d '"' | tr -d "'" || true)"
else
  BACKUP_GCS_BUCKET=""
fi

mkdir -p "$BACKUP_DIR"
chown 10001:10001 "$BACKUP_DIR"
chmod 750 "$BACKUP_DIR"

if [ -f "${DATA_DIR}/japanhandbook.db" ]; then
  CONTAINER_DB="/data/japanhandbook.db"
elif [ -f "${DATA_DIR}/jlg.db" ]; then
  CONTAINER_DB="/data/jlg.db"
else
  echo "[japanhandbook-backup] ERROR: no SQLite DB found in ${DATA_DIR}" >&2
  exit 1
fi

docker exec japanhandbook sqlite3 "$CONTAINER_DB" ".timeout 5000" ".backup '/data/backups/japanhandbook-${TS}.db'"
gzip -9 "$OUT_DB"
chmod 640 "${OUT_DB}.gz"

# Keep 14 days locally
find "$BACKUP_DIR" -maxdepth 1 -type f -name 'japanhandbook-*.db.gz' -mtime +14 -delete

if [ -n "$BACKUP_GCS_BUCKET" ] && command -v gcloud >/dev/null 2>&1; then
  gcloud storage cp "${OUT_DB}.gz" "gs://${BACKUP_GCS_BUCKET}/backups/japanhandbook-${TS}.db.gz" --quiet
fi

echo "[japanhandbook-backup] Completed ${OUT_DB}.gz"
