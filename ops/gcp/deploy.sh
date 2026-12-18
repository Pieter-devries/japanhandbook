#!/usr/bin/env bash
# Build JapanHandbook (or reuse prebuilt japanhandbook:latest), upload image + compose configs
# over IAP SSH, and roll out on the Tokyo GCP VM with loopback health & CSP verification.
#
# Usage:
#   GCP_PROJECT=your-project-id ./ops/gcp/deploy.sh
#   SKIP_DOCKER_BUILD=true GCP_SSH_KEY_EXPIRE=15m GCP_PROJECT=your-project-id ./ops/gcp/deploy.sh
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PROJECT="${GCP_PROJECT:-$(gcloud config get-value project 2>/dev/null || true)}"
ZONE="${GCP_ZONE:-asia-northeast1-a}"
VM_NAME="${GCP_VM_NAME:-japanhandbook-prod}"
SKIP_BUILD="${SKIP_DOCKER_BUILD:-false}"
SSH_KEY_EXPIRE="${GCP_SSH_KEY_EXPIRE:-}"

if [ -z "$PROJECT" ]; then
  echo "ERROR: Set GCP_PROJECT=<your-gcp-project-id> or run 'gcloud config set project <id>'." >&2
  exit 2
fi

TAR_PATH="$(mktemp /tmp/japanhandbook-gcp-image.XXXXXX.tar.gz)"
CFG_PATH="$(mktemp /tmp/japanhandbook-gcp-configs.XXXXXX.tar.gz)"
cleanup() { rm -f "$TAR_PATH" "$CFG_PATH"; }
trap cleanup EXIT

SSH_EXTRA_ARGS=()
if [ -n "$SSH_KEY_EXPIRE" ]; then
  SSH_EXTRA_ARGS+=(--ssh-key-expire-after="$SSH_KEY_EXPIRE")
fi

if [ "$SKIP_BUILD" = "true" ]; then
  echo "1/4 Using prebuilt japanhandbook:latest image (SKIP_DOCKER_BUILD=true)..."
else
  echo "1/4 Building linux/amd64 japanhandbook:latest image locally..."
  docker build --platform linux/amd64 -t japanhandbook:latest "$ROOT_DIR"
fi
docker save japanhandbook:latest | gzip -1 > "$TAR_PATH"
tar -C "${ROOT_DIR}/ops/gcp" -czf "$CFG_PATH" docker-compose.yml Caddyfile backup-sqlite.sh

REMOTE_TAR="/tmp/$(basename "$TAR_PATH")"
REMOTE_CFG="/tmp/$(basename "$CFG_PATH")"

echo "2/4 Uploading image and ops/gcp configs to ${VM_NAME} (${ZONE}) via IAP SSH..."
gcloud compute scp \
  --quiet \
  --project "$PROJECT" \
  --zone "$ZONE" \
  --tunnel-through-iap \
  "${SSH_EXTRA_ARGS[@]}" \
  "$TAR_PATH" \
  "$CFG_PATH" \
  "${VM_NAME}:/tmp/"

echo "3/4 Loading image and starting hardened Docker Compose stack on ${VM_NAME}..."
gcloud compute ssh "$VM_NAME" \
  --quiet \
  --project "$PROJECT" \
  --zone "$ZONE" \
  --tunnel-through-iap \
  "${SSH_EXTRA_ARGS[@]}" \
  --command "set -euo pipefail
    STAGE_DIR=\$(mktemp -d /tmp/japanhandbook-cfg.XXXXXX)
    cleanup_remote() { rm -rf \"\$STAGE_DIR\" '${REMOTE_TAR}' '${REMOTE_CFG}'; }
    trap cleanup_remote EXIT
    tar -xzf '${REMOTE_CFG}' -C \"\$STAGE_DIR\"
    sudo install -d -m 755 /opt/japanhandbook
    sudo install -d -m 750 -o 10001 -g 10001 /var/lib/japanhandbook /var/lib/japanhandbook/data /var/lib/japanhandbook/data/backups
    sudo install -m 644 \"\$STAGE_DIR/docker-compose.yml\" /opt/japanhandbook/docker-compose.yml
    sudo install -m 644 \"\$STAGE_DIR/Caddyfile\" /opt/japanhandbook/Caddyfile
    sudo install -m 755 \"\$STAGE_DIR/backup-sqlite.sh\" /opt/japanhandbook/backup-sqlite.sh
    if ! sudo test -s /etc/japanhandbook/prod.env; then
      echo 'ERROR: /etc/japanhandbook/prod.env is missing or empty. Create it first (see ops/gcp/prod.env.example).' >&2
      exit 1
    fi
    if sudo grep -Eq '^COMPOSE_PROFILES=.*caddy' /etc/japanhandbook/prod.env; then
      sudo ufw allow 80/tcp >/dev/null
      sudo ufw allow 443/tcp >/dev/null
      sudo ufw allow 443/udp >/dev/null
    fi
    sudo gzip -dc '${REMOTE_TAR}' | sudo docker load
    cd /opt/japanhandbook
    EXTRA_COMPOSE_ENV=()
    if sudo grep -Eq '^[[:space:]]*(export[[:space:]]+)?COMPOSE_PROFILES=[^#]*\<cloudflare\>' /etc/japanhandbook/prod.env; then
      if ! sudo grep -Eq '^[[:space:]]*(export[[:space:]]+)?TRUST_CF_CONNECTING_IP=' /etc/japanhandbook/prod.env; then
        EXTRA_COMPOSE_ENV+=(TRUST_CF_CONNECTING_IP=true)
      fi
      if ! sudo grep -Eq '^[[:space:]]*(export[[:space:]]+)?CLOUDFLARED_METRICS_URL=' /etc/japanhandbook/prod.env; then
        EXTRA_COMPOSE_ENV+=(CLOUDFLARED_METRICS_URL=http://cloudflared:20241/metrics)
      fi
    fi
    COMPOSE_ERR=\$(mktemp /tmp/japanhandbook-compose.XXXXXX)
    COMPOSE_OK=0
    if [ \"\${#EXTRA_COMPOSE_ENV[@]}\" -gt 0 ]; then
      if sudo env \"\${EXTRA_COMPOSE_ENV[@]}\" docker compose --env-file /etc/japanhandbook/prod.env up -d --remove-orphans >\"\$COMPOSE_ERR\" 2>&1; then
        COMPOSE_OK=1
      fi
    else
      if sudo docker compose --env-file /etc/japanhandbook/prod.env up -d --remove-orphans >\"\$COMPOSE_ERR\" 2>&1; then
        COMPOSE_OK=1
      fi
    fi
    cat \"\$COMPOSE_ERR\"
    if [ \"\$COMPOSE_OK\" -ne 1 ]; then
      if ! sudo grep -Eq '^[[:space:]]*(export[[:space:]]+)?DOCKER_LOG_DRIVER=' /etc/japanhandbook/prod.env && grep -qiE 'gcplogs|logging driver|logging\.googleapis\.com|metadata' \"\$COMPOSE_ERR\"; then
        rm -f \"\$COMPOSE_ERR\"
        echo 'WARN: gcplogs unavailable (check logging.googleapis.com API); falling back to local log driver.' >&2
        if [ \"\${#EXTRA_COMPOSE_ENV[@]}\" -gt 0 ]; then
          sudo env \"\${EXTRA_COMPOSE_ENV[@]}\" DOCKER_LOG_DRIVER=local docker compose --env-file /etc/japanhandbook/prod.env up -d --remove-orphans
        else
          sudo DOCKER_LOG_DRIVER=local docker compose --env-file /etc/japanhandbook/prod.env up -d --remove-orphans
        fi
      else
        rm -f \"\$COMPOSE_ERR\"
        exit 1
      fi
    fi
    rm -f \"\$COMPOSE_ERR\"
    sudo docker image prune -f >/dev/null
  "

echo "4/4 Running remote loopback health & strict CSP smoke check..."
gcloud compute ssh "$VM_NAME" \
  --quiet \
  --project "$PROJECT" \
  --zone "$ZONE" \
  --tunnel-through-iap \
  "${SSH_EXTRA_ARGS[@]}" \
  --command "set -euo pipefail
    for _ in \$(seq 1 20); do
      if curl -sf --max-time 3 http://127.0.0.1:3000/health >/dev/null 2>&1; then
        break
      fi
      sleep 1
    done
    curl -sf --max-time 5 http://127.0.0.1:3000/health && echo ''
    HDRS=\$(curl -sI --max-time 5 http://127.0.0.1:3000/)
    echo \"\$HDRS\" | grep -qi \"script-src 'none'\"
    echo \"\$HDRS\" | grep -qi \"X-My-Number-Policy: prohibited\"
    echo 'OK  Remote JapanHandbook container healthy with strict CSP and My Number guard.'
  "
