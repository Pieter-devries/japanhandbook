#!/usr/bin/env bash
# Provision a low-cost, hardened Tokyo (asia-northeast1) GCP VM for JapanHandbook.
#
# Usage:
#   GCP_PROJECT=your-project-id ./ops/gcp/provision.sh [--mode cloudflare|caddy] [--zone asia-northeast1-a] [--machine e2-micro]
#
# Cost profile (Tokyo, Standard Network Tier):
#   e2-micro (~$7.84) + 20GB pd-standard (~$0.80) + Standard IPv4 (~$3.65) + <200 GiB egress ($0) ≈ $12/mo
#   (In us-west1-b Free Tier with 30GB pd-standard, base VM+disk is Always Free eligible.)
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PROJECT="${GCP_PROJECT:-$(gcloud config get-value project 2>/dev/null || true)}"
REGION="${GCP_REGION:-asia-northeast1}"
ZONE="${GCP_ZONE:-asia-northeast1-a}"
MACHINE_TYPE="${GCP_MACHINE_TYPE:-e2-micro}"
VM_NAME="${GCP_VM_NAME:-japanhandbook-prod}"
MODE="cloudflare"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --mode) MODE="${2:?missing mode}"; shift 2 ;;
    --zone) ZONE="${2:?missing zone}"; REGION="${ZONE%-*}"; shift 2 ;;
    --machine) MACHINE_TYPE="${2:?missing machine}"; shift 2 ;;
    --vm) VM_NAME="${2:?missing vm}"; shift 2 ;;
    -h|--help)
      sed -n '2,10p' "$0"
      exit 0
      ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

if [ -z "$PROJECT" ]; then
  echo "ERROR: Set GCP_PROJECT=<your-gcp-project-id> or run 'gcloud config set project <id>'." >&2
  exit 2
fi
if [ "$MODE" != "cloudflare" ] && [ "$MODE" != "caddy" ]; then
  echo "ERROR: --mode must be 'cloudflare' or 'caddy' (got '$MODE')." >&2
  exit 2
fi

SA_NAME="japanhandbook-vm"
SA_EMAIL="${SA_NAME}@${PROJECT}.iam.gserviceaccount.com"
BACKUP_BUCKET="${GCP_BACKUP_BUCKET:-${PROJECT}-japanhandbook-backups}"
VM_TAG="japanhandbook-vm"

echo "1/6 Enabling required GCP APIs on project '${PROJECT}'..."
gcloud services enable compute.googleapis.com storage.googleapis.com iap.googleapis.com logging.googleapis.com --project "$PROJECT"

echo "2/6 Creating least-privilege service account '${SA_EMAIL}'..."
if ! gcloud iam service-accounts describe "$SA_EMAIL" --project "$PROJECT" >/dev/null 2>&1; then
  gcloud iam service-accounts create "$SA_NAME" \
    --display-name "JapanHandbook VM Runtime" \
    --project "$PROJECT"
fi
gcloud projects add-iam-policy-binding "$PROJECT" \
  --member "serviceAccount:${SA_EMAIL}" \
  --role "roles/logging.logWriter" \
  --quiet >/dev/null

echo "3/6 Creating regional SQLite backup bucket 'gs://${BACKUP_BUCKET}' (${REGION})..."
if ! gcloud storage buckets describe "gs://${BACKUP_BUCKET}" --project "$PROJECT" >/dev/null 2>&1; then
  gcloud storage buckets create "gs://${BACKUP_BUCKET}" \
    --project "$PROJECT" \
    --location "$REGION" \
    --default-storage-class STANDARD \
    --uniform-bucket-level-access
  # Auto-expire backups older than 30 days
  LIFECYCLE_JSON="$(mktemp /tmp/japanhandbook-gcs-lifecycle.XXXXXX.json)"
  trap 'rm -f "$LIFECYCLE_JSON"' EXIT
  cat >"$LIFECYCLE_JSON" <<'EOF'
{"rule":[{"action":{"type":"Delete"},"condition":{"age":30}}]}
EOF
  gcloud storage buckets update "gs://${BACKUP_BUCKET}" --lifecycle-file="$LIFECYCLE_JSON"
fi
# Append-only create+stat permissions on backups (no delete/update) so a compromised VM cannot delete prior backups
gcloud storage buckets add-iam-policy-binding "gs://${BACKUP_BUCKET}" \
  --member "serviceAccount:${SA_EMAIL}" \
  --role "roles/storage.objectCreator" \
  --quiet >/dev/null
gcloud storage buckets add-iam-policy-binding "gs://${BACKUP_BUCKET}" \
  --member "serviceAccount:${SA_EMAIL}" \
  --role "roles/storage.objectViewer" \
  --quiet >/dev/null

echo "4/6 Configuring VPC firewall rules (IAP SSH only; mode=${MODE})..."
if ! gcloud compute firewall-rules describe japanhandbook-allow-iap-ssh --project "$PROJECT" >/dev/null 2>&1; then
  gcloud compute firewall-rules create japanhandbook-allow-iap-ssh \
    --project "$PROJECT" \
    --direction=INGRESS \
    --action=ALLOW \
    --rules=tcp:22 \
    --source-ranges=35.235.240.0/20 \
    --target-tags="$VM_TAG"
fi

if [ "$MODE" = "caddy" ]; then
  if ! gcloud compute firewall-rules describe japanhandbook-allow-web --project "$PROJECT" >/dev/null 2>&1; then
    gcloud compute firewall-rules create japanhandbook-allow-web \
      --project "$PROJECT" \
      --direction=INGRESS \
      --action=ALLOW \
      --rules=tcp:80,tcp:443,udp:443 \
      --source-ranges=0.0.0.0/0 \
      --target-tags="$VM_TAG"
  fi
fi

echo "5/6 Creating Compute Engine VM '${VM_NAME}' (${MACHINE_TYPE}, ${ZONE}, Standard Network Tier)..."
if ! gcloud compute instances describe "$VM_NAME" --zone "$ZONE" --project "$PROJECT" >/dev/null 2>&1; then
  gcloud compute instances create "$VM_NAME" \
    --project "$PROJECT" \
    --zone "$ZONE" \
    --machine-type "$MACHINE_TYPE" \
    --network-tier=STANDARD \
    --image-family=debian-12 \
    --image-project=debian-cloud \
    --boot-disk-size=20GB \
    --boot-disk-type=pd-standard \
    --service-account="$SA_EMAIL" \
    --scopes="https://www.googleapis.com/auth/devstorage.read_write,https://www.googleapis.com/auth/logging.write" \
    --tags="$VM_TAG" \
    --shielded-secure-boot \
    --shielded-vtpm \
    --shielded-integrity-monitoring \
    --metadata=block-project-ssh-keys=true,enable-oslogin=TRUE \
    --metadata-from-file="startup-script=${ROOT_DIR}/ops/gcp/bootstrap-vm.sh"
else
  echo "VM '${VM_NAME}' already exists in ${ZONE}; skipping create."
fi

echo "6/6 Provisioning complete."
echo ""
echo "Next steps:"
echo "  1. Set a GCP Billing Budget alert (recommended: \$10 / \$25) in Cloud Console -> Billing -> Budgets."
echo "  2. Wait ~60s for Docker bootstrap, then create /etc/japanhandbook/prod.env on the VM:"
echo "       gcloud compute ssh ${VM_NAME} --zone=${ZONE} --project=${PROJECT} --tunnel-through-iap"
echo "       sudo install -m 600 /dev/null /etc/japanhandbook/prod.env"
echo "       sudo nano /etc/japanhandbook/prod.env   # set COMPOSE_PROFILES=${MODE}, BACKUP_GCS_BUCKET=${BACKUP_BUCKET}, and TUNNEL_TOKEN or JAPANHANDBOOK_DOMAIN"
echo "  3. Deploy the app from your workstation:"
echo "       GCP_PROJECT=${PROJECT} GCP_ZONE=${ZONE} GCP_VM_NAME=${VM_NAME} ./scripts/dev.sh deploy-gcp"
