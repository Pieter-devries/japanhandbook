# JapanHandbook GCP Tokyo (`asia-northeast1`) Deployment Guide

This guide deploys **JapanHandbook** onto a single, hardened `e2-micro` Compute Engine VM in **Tokyo (`asia-northeast1`)** using Docker Compose, zero public web ports (via **Cloudflare Tunnel**), IAP-only SSH, and daily offsite SQLite backups to Google Cloud Storage.

## Expected Cost (Moderate Usage: 50k–250k pageviews/month)
- **`e2-micro` VM (`asia-northeast1`)**: ~$7.84/mo (2 shared vCPU, 1 GB RAM; JapanHandbook uses ~18 MiB RSS idle, capped at 256 MiB).
- **20 GB `pd-standard` disk + GCS SQLite backups**: ~$0.85/mo.
- **Standard Network Tier external IPv4**: ~$3.65/mo (required for outbound `cloudflared` + OS updates without paying ~$32/mo for Cloud NAT).
- **Standard Tier Egress**: $0/mo up to 200 GiB/mo free allowance (then $0.085/GiB).
- **Cloudflare Tunnel + TLS + DDoS/WAF**: $0/mo (Cloudflare Free).
- **Total**: **~$12/mo** in Tokyo (or **~$0–$4/mo** if you run `provision.sh --zone us-west1-b` on GCP's US Always Free tier).

## Security Posture
- **Zero open public ports** in default `cloudflare` mode (no 80/443 firewall rules; SSH allowed only via GCP Identity-Aware Proxy `35.235.240.0/20`).
- **Hardened container runtime** (`ops/gcp/docker-compose.yml`): non-root UID `10001`, `read_only: true`, `cap_drop: [ALL]`, `no-new-privileges:true`, `256m` memory limit, `SECURE_COOKIES=true`, `TRUST_PROXY=true` bound only to `127.0.0.1:3000` and the internal bridge network.
- **Write-only GCS backup IAM** (`roles/storage.objectCreator` on the backup bucket only): a compromised VM cannot delete prior backups.
- **Automatic OS security patches** (`unattended-upgrades`) and **Shielded VM** enabled.

## What You Need To Do (One-Time Setup)

### 1. Install `gcloud` CLI & Authenticate
Install the Google Cloud CLI on your workstation, create a GCP project with Billing enabled, and log in:
```bash
gcloud auth login
gcloud config set project YOUR_GCP_PROJECT_ID
```
*(Recommended immediately: open **Cloud Console → Billing → Budgets & alerts** and set alerts at `$10`, `$25`, and `$50`.)*

### 2. Provision the Tokyo VM, Firewall, Service Account & Backup Bucket
```bash
GCP_PROJECT=YOUR_GCP_PROJECT_ID ./ops/gcp/provision.sh --mode cloudflare
```
*(Prefer direct HTTPS without Cloudflare? Pass `--mode caddy` instead — this opens ports `80/443` and auto-provisions Let's Encrypt TLS via `ops/gcp/Caddyfile`.)*

### 3. Create a Cloudflare Tunnel & Write `/etc/japanhandbook/prod.env` on the VM
In **Cloudflare Zero Trust → Networks → Tunnels → Create a tunnel**:
1. Name the tunnel (e.g. `japanhandbook-tokyo`) and copy the **Tunnel Token**.
2. Under **Public Hostname**, add your domain (e.g. `japanhandbook.jp`) pointing to:
   - **Type:** `HTTP`
   - **URL:** `japanhandbook:3000`
3. Wait ~60 seconds for the VM startup script to finish installing Docker, then SSH in via IAP and create `/etc/japanhandbook/prod.env`:
```bash
gcloud compute ssh japanhandbook-prod --zone=asia-northeast1-a --project=YOUR_GCP_PROJECT_ID --tunnel-through-iap
sudo install -m 600 /dev/null /etc/japanhandbook/prod.env
sudo nano /etc/japanhandbook/prod.env
```
Paste (filling in your token and bucket printed by `provision.sh`):
```env
COMPOSE_PROFILES=cloudflare
TUNNEL_TOKEN=eyJ...your-cloudflare-tunnel-token...
BACKUP_GCS_BUCKET=YOUR_GCP_PROJECT_ID-japanhandbook-backups
```

### 4. Build & Deploy JapanHandbook
From the repo root:
```bash
GCP_PROJECT=YOUR_GCP_PROJECT_ID ./scripts/dev.sh deploy-gcp
```
This builds `japanhandbook:latest` (`linux/amd64`), uploads the image and `ops/gcp/` configs over IAP SSH (no Artifact Registry fees), starts the hardened container stack, and runs a health + strict CSP smoke check.

### 5. Bootstrap Your First Maintainer Account (Optional)
Once running, bootstrap a maintainer account directly in the VM container:
```bash
gcloud compute ssh japanhandbook-prod --zone=asia-northeast1-a --project=YOUR_GCP_PROJECT_ID --tunnel-through-iap \
  --command "sudo docker exec -it japanhandbook japanhandbook --data-dir /data bootstrap-maintainer --email you@example.com --password 'CHANGE_ME_STRONG_PASS'"
```

## Day-2 Operations & Observability
- **Cloud Logging (full searchable request & tunnel history):** Containers ship non-blocking structured JSON logs directly to **GCP Cloud Logging** via Docker's `gcplogs` driver (50 GiB/mo free tier). Filter in Logs Explorer with `resource.type="gce_instance" AND jsonPayload.container.name="japanhandbook"`.
- **Private Ops Dashboard (`ops.japanhandbook.jp`):** `OPS_PORT=3001` binds exclusively inside the internal Docker network (never host-exposed) and serves `/` (Zero-JS telemetry UI), `/api/telemetry`, and `/metrics` (Prometheus) over `cloudflared` behind **Cloudflare Access**.
- **Automated Resend Alerts:** When `RESEND_API_KEY` is configured, origin `5xx`/`429` spikes and consecutive `cloudflared` metrics failures email `ALERT_EMAIL_TO` (`support@japanhandbook.jp`, 900s cooldown).
- **Redeploy after code/guide updates:** `GCP_PROJECT=YOUR_GCP_PROJECT_ID ./scripts/dev.sh deploy-gcp`
- **View container logs locally:** `gcloud compute ssh japanhandbook-prod --zone=asia-northeast1-a --tunnel-through-iap --command "sudo docker logs -f japanhandbook"`
- **Trigger manual SQLite backup:** `gcloud compute ssh japanhandbook-prod --zone=asia-northeast1-a --tunnel-through-iap --command "sudo /opt/japanhandbook/backup-sqlite.sh"`
- **Check live public endpoint:** `JAPANHANDBOOK_URL=https://your-domain.example ./scripts/dev.sh smoke`

## Keyless GitHub Actions CD (Workload Identity Federation + OS Login)

Automated deploys run via `.github/workflows/deploy-gcp.yml` whenever `JapanHandbook CI` completes cleanly on a `push` to `main` (or via manual `workflow_dispatch` on `main`), with **zero static GCP JSON keys**:

1. Provision Workload Identity Federation (`github-actions` pool + `github-japanhandbook` OIDC provider), enable VM OS Login (`enable-oslogin=TRUE`), and bind a least-privilege deployer service account (`japanhandbook-deployer`):
   ```bash
   GCP_PROJECT=YOUR_GCP_PROJECT_ID GITHUB_REPO=owner/repo ./scripts/dev.sh provision-gcp-ci
   ```
   - Token exchange is restricted at both the OIDC provider (`assertion.repository == 'owner/repo' && assertion.ref == 'refs/heads/main'`) and IAM binding so PRs and forks can never assume GCP credentials.
   - `japanhandbook-deployer` holds only instance-scoped `roles/compute.osAdminLogin` on `japanhandbook-prod`, `roles/iam.serviceAccountUser` on `japanhandbook-vm`, `roles/iap.tunnelResourceAccessor`, and `roles/compute.viewer` (zero billing, GCS backup, firewall, or metadata-write access).
   - Ephemeral OS Login SSH keys expire automatically after 15 minutes (`GCP_SSH_KEY_EXPIRE=15m`).
2. Add the 3 printed non-secret Repository Variables under **GitHub → Settings → Secrets and variables → Actions → Variables**:
   - `GCP_PROJECT_ID`
   - `GCP_WIF_PROVIDER`
   - `GCP_DEPLOYER_SA`
3. Community forks without these variables automatically skip the deploy job without failing CI.
