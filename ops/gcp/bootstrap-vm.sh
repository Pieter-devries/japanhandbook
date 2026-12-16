#!/usr/bin/env bash
# Idempotent GCE startup-script for Debian 12 (Bookworm) hosting JapanHandbook.
set -euo pipefail

export DEBIAN_FRONTEND=noninteractive

if ! command -v docker >/dev/null 2>&1 || ! docker compose version >/dev/null 2>&1; then
  apt-get update
  apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    gnupg \
    gzip \
    ufw \
    unattended-upgrades
  install -m 0755 -d /etc/apt/keyrings
  if [ ! -f /etc/apt/keyrings/docker.asc ]; then
    curl -fsSL https://download.docker.com/linux/debian/gpg -o /etc/apt/keyrings/docker.asc
    chmod a+r /etc/apt/keyrings/docker.asc
  fi
  echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/debian $(. /etc/os-release && echo "$VERSION_CODENAME") stable" \
    > /etc/apt/sources.list.d/docker.list
  apt-get update
  apt-get install -y --no-install-recommends \
    docker-ce \
    docker-ce-cli \
    containerd.io \
    docker-compose-plugin
  systemctl enable --now docker
  systemctl enable --now unattended-upgrades
fi

# Host firewall: default deny incoming; allow IAP SSH only (and 80/443 only in caddy mode)
ufw --force default deny incoming
ufw --force default allow outgoing
ufw allow from 35.235.240.0/20 to any port 22 proto tcp comment 'GCP IAP SSH'
if [ -f /etc/japanhandbook/prod.env ] && grep -Eq '^COMPOSE_PROFILES=.*caddy' /etc/japanhandbook/prod.env; then
  ufw allow 80/tcp comment 'Caddy ACME HTTP'
  ufw allow 443/tcp comment 'Caddy HTTPS'
  ufw allow 443/udp comment 'Caddy HTTP/3'
fi
ufw --force enable

# Runtime directories (UID/GID 10001 matches japanhandbook user in Dockerfile)
install -d -m 750 -o 10001 -g 10001 /var/lib/japanhandbook /var/lib/japanhandbook/data /var/lib/japanhandbook/data/backups
install -d -m 755 /opt/japanhandbook
install -d -m 700 /etc/japanhandbook

# Daily SQLite backup systemd unit + timer (03:15 UTC)
cat >/etc/systemd/system/japanhandbook-backup.service <<'EOF'
[Unit]
Description=JapanHandbook Daily SQLite Backup
After=docker.service
Requires=docker.service

[Service]
Type=oneshot
ExecStart=/opt/japanhandbook/backup-sqlite.sh
Nice=10
IOSchedulingClass=best-effort
EOF

cat >/etc/systemd/system/japanhandbook-backup.timer <<'EOF'
[Unit]
Description=Run JapanHandbook Daily SQLite Backup at 03:15 UTC

[Timer]
OnCalendar=*-*-* 03:15:00 UTC
RandomizedDelaySec=5m
Persistent=true

[Install]
WantedBy=timers.target
EOF

systemctl daemon-reload
systemctl enable --now japanhandbook-backup.timer
