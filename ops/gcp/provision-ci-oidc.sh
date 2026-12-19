#!/usr/bin/env bash
# Provision keyless GitHub Actions -> GCP Tokyo CD via Workload Identity Federation (OIDC) + OS Login.
#
# Zero static JSON keys. Binds token exchange strictly to:
#   repository == <GITHUB_REPO> && ref == 'refs/heads/main'
#   && job_workflow_ref == '<GITHUB_REPO>/.github/workflows/deploy-gcp.yml@refs/heads/main'
#   && environment == 'production'
#
# Usage:
#   GCP_PROJECT=japanhandbook GITHUB_REPO=owner/repo ./ops/gcp/provision-ci-oidc.sh
set -euo pipefail

PROJECT="${GCP_PROJECT:-$(gcloud config get-value project 2>/dev/null || true)}"
GITHUB_REPO="${GITHUB_REPO:-}"
ZONE="${GCP_ZONE:-asia-northeast1-a}"
VM_NAME="${GCP_VM_NAME:-japanhandbook-prod}"
VM_SA_NAME="${GCP_VM_SA_NAME:-japanhandbook-vm}"
DEPLOYER_SA_NAME="${GCP_DEPLOYER_SA_NAME:-japanhandbook-deployer}"
POOL_ID="${GCP_WIF_POOL_ID:-github-actions}"
PROVIDER_ID="${GCP_WIF_PROVIDER_ID:-github-japanhandbook}"

if [ -z "$PROJECT" ] || [ -z "$GITHUB_REPO" ]; then
  echo "Usage: GCP_PROJECT=<project-id> GITHUB_REPO=<owner/repo> ./ops/gcp/provision-ci-oidc.sh" >&2
  exit 2
fi

if ! printf '%s' "$GITHUB_REPO" | grep -Eq '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$'; then
  echo "ERROR: GITHUB_REPO must look like 'owner/repo' (got '$GITHUB_REPO')." >&2
  exit 2
fi

PROJECT_NUMBER="$(gcloud projects describe "$PROJECT" --format='value(projectNumber)')"
VM_SA_EMAIL="${VM_SA_NAME}@${PROJECT}.iam.gserviceaccount.com"
DEPLOYER_SA_EMAIL="${DEPLOYER_SA_NAME}@${PROJECT}.iam.gserviceaccount.com"
WIF_POOL_NAME="projects/${PROJECT_NUMBER}/locations/global/workloadIdentityPools/${POOL_ID}"
WIF_PROVIDER_NAME="${WIF_POOL_NAME}/providers/${PROVIDER_ID}"
# Use principalSet by attribute.repository rather than principal://.../subject/... because
# slashes in `refs/heads/main` do not match GCP IAM subject principals directly; the OIDC
# provider's attributeCondition strictly enforces ref, deploy-gcp.yml workflow, and production environment.
PRINCIPAL="principalSet://iam.googleapis.com/${WIF_POOL_NAME}/attribute.repository/${GITHUB_REPO}"
CONDITION="assertion.repository == '${GITHUB_REPO}' && assertion.ref == 'refs/heads/main' && assertion.job_workflow_ref == '${GITHUB_REPO}/.github/workflows/deploy-gcp.yml@refs/heads/main' && assertion.environment == 'production'"

echo "1/6 Enabling IAM, STS, IAM Credentials, and OS Login APIs on project '${PROJECT}'..."
gcloud services enable \
  iam.googleapis.com \
  iamcredentials.googleapis.com \
  sts.googleapis.com \
  oslogin.googleapis.com \
  iap.googleapis.com \
  --project "$PROJECT"

echo "2/6 Enabling OS Login on Compute Engine VM '${VM_NAME}' (${ZONE})..."
gcloud compute instances add-metadata "$VM_NAME" \
  --project "$PROJECT" \
  --zone "$ZONE" \
  --metadata=enable-oslogin=TRUE

echo "3/6 Creating least-privilege deployer service account '${DEPLOYER_SA_EMAIL}'..."
if ! gcloud iam service-accounts describe "$DEPLOYER_SA_EMAIL" --project "$PROJECT" >/dev/null 2>&1; then
  gcloud iam service-accounts create "$DEPLOYER_SA_NAME" \
    --project "$PROJECT" \
    --display-name "JapanHandbook GitHub Actions OIDC Deployer"
fi

echo "4/6 Granting strictly scoped IAP + OS Login permissions (zero billing/GCS/firewall access)..."
# Instance-scoped OS Login admin (only on japanhandbook-prod, needed for sudo docker compose rollout)
gcloud compute instances add-iam-policy-binding "$VM_NAME" \
  --project "$PROJECT" \
  --zone "$ZONE" \
  --member "serviceAccount:${DEPLOYER_SA_EMAIL}" \
  --role "roles/compute.osAdminLogin" \
  --quiet >/dev/null

# Required by OS Login when connecting to a VM that runs with an attached service account
gcloud iam service-accounts add-iam-policy-binding "$VM_SA_EMAIL" \
  --project "$PROJECT" \
  --member "serviceAccount:${DEPLOYER_SA_EMAIL}" \
  --role "roles/iam.serviceAccountUser" \
  --quiet >/dev/null

# Read-only instance metadata lookup + IAP TCP tunneling (no VM create/delete/metadata-write rights)
gcloud projects add-iam-policy-binding "$PROJECT" \
  --member "serviceAccount:${DEPLOYER_SA_EMAIL}" \
  --role "roles/compute.viewer" \
  --condition=None \
  --quiet >/dev/null

gcloud projects add-iam-policy-binding "$PROJECT" \
  --member "serviceAccount:${DEPLOYER_SA_EMAIL}" \
  --role "roles/iap.tunnelResourceAccessor" \
  --condition=None \
  --quiet >/dev/null

echo "5/6 Creating Workload Identity Pool '${POOL_ID}' & OIDC Provider '${PROVIDER_ID}'..."
if ! gcloud iam workload-identity-pools describe "$POOL_ID" \
  --project "$PROJECT" \
  --location global >/dev/null 2>&1; then
  gcloud iam workload-identity-pools create "$POOL_ID" \
    --project "$PROJECT" \
    --location global \
    --display-name "GitHub Actions OIDC Pool"
fi

if ! gcloud iam workload-identity-pools providers describe "$PROVIDER_ID" \
  --project "$PROJECT" \
  --location global \
  --workload-identity-pool "$POOL_ID" >/dev/null 2>&1; then
  gcloud iam workload-identity-pools providers create-oidc "$PROVIDER_ID" \
    --project "$PROJECT" \
    --location global \
    --workload-identity-pool "$POOL_ID" \
    --display-name "GitHub Actions OIDC Provider" \
    --issuer-uri "https://token.actions.githubusercontent.com" \
    --attribute-mapping "google.subject=assertion.sub,attribute.actor=assertion.actor,attribute.repository=assertion.repository,attribute.ref=assertion.ref,attribute.job_workflow_ref=assertion.job_workflow_ref,attribute.environment=assertion.environment" \
    --attribute-condition "$CONDITION"
else
  gcloud iam workload-identity-pools providers update-oidc "$PROVIDER_ID" \
    --project "$PROJECT" \
    --location global \
    --workload-identity-pool "$POOL_ID" \
    --attribute-mapping "google.subject=assertion.sub,attribute.actor=assertion.actor,attribute.repository=assertion.repository,attribute.ref=assertion.ref,attribute.job_workflow_ref=assertion.job_workflow_ref,attribute.environment=assertion.environment" \
    --attribute-condition "$CONDITION"
fi

echo "6/6 Binding OIDC subject '${PRINCIPAL}' to '${DEPLOYER_SA_EMAIL}'..."
gcloud iam service-accounts add-iam-policy-binding "$DEPLOYER_SA_EMAIL" \
  --project "$PROJECT" \
  --role "roles/iam.workloadIdentityUser" \
  --member "$PRINCIPAL" \
  --quiet >/dev/null

echo ""
echo "================================================================================"
echo "OK  Keyless GitHub Actions OIDC -> GCP CD provisioned!"
echo "    Restricted strictly to: ${GITHUB_REPO} (refs/heads/main, deploy-gcp.yml, environment=production)"
echo ""
echo "Add these 3 GitHub Repository Variables (Settings -> Secrets and variables -> Actions -> Variables):"
echo "  GCP_PROJECT_ID   = ${PROJECT}"
echo "  GCP_WIF_PROVIDER = ${WIF_PROVIDER_NAME}"
echo "  GCP_DEPLOYER_SA  = ${DEPLOYER_SA_EMAIL}"
echo "================================================================================"
