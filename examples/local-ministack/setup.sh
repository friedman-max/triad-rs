#!/usr/bin/env bash
# Applies examples/aws-deploy/envs/local to MiniStack. That Terraform environment is the
# source of truth for the export bucket and the events queue (and its dead-letter queue).
# Needs: MiniStack on $AWS_ENDPOINT_URL and terraform on PATH. Uses dummy credentials.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=examples/local-ministack/env.sh
. "$here/env.sh"

command -v terraform >/dev/null 2>&1 || {
  echo "setup.sh: terraform is not installed" >&2
  echo "         the bucket and queue come from examples/aws-deploy/envs/local" >&2
  exit 1
}

for _ in $(seq 1 60); do
  curl -fsS "$AWS_ENDPOINT_URL/_ministack/health" >/dev/null 2>&1 && break
  sleep 1
done
curl -fsS "$AWS_ENDPOINT_URL/_ministack/health" >/dev/null || {
  echo "Ministack is not answering on $AWS_ENDPOINT_URL" >&2
  exit 1
}

case "$AWS_ENDPOINT_URL" in
  *amazonaws.com*)
    echo "setup.sh: refusing AWS_ENDPOINT_URL=$AWS_ENDPOINT_URL" >&2
    exit 1
    ;;
esac

tf="$(cd "$here/../aws-deploy/envs/local" && pwd)"
export TF_IN_AUTOMATION=1
export TF_VAR_ministack_endpoint="$AWS_ENDPOINT_URL"
export TF_VAR_aws_region="${AWS_REGION}"
export TF_VAR_queue_name="$TRIAD_EVENTS_QUEUE_NAME"
export TF_VAR_bucket_name="$TRIAD_EXPORT_BUCKET"

echo "terraform: $tf"
echo "endpoint:  $TF_VAR_ministack_endpoint"

terraform -chdir="$tf" init -input=false -lockfile=readonly >/dev/null
terraform -chdir="$tf" apply -input=false -auto-approve -lock-timeout=180s

endpoint="$(terraform -chdir="$tf" output -raw ministack_endpoint)"
bucket="$(terraform -chdir="$tf" output -raw exports_bucket)"
queue_url="$(terraform -chdir="$tf" output -raw events_queue_url)"

case "$endpoint" in
  *amazonaws.com*)
    echo "setup.sh: terraform endpoint is not local: $endpoint" >&2
    exit 1
    ;;
esac

echo "bucket: $bucket"
echo "queue:  $queue_url"
echo "export TRIAD_EXPORT_BUCKET=$bucket"
echo "export TRIAD_EVENTS_QUEUE_URL=$queue_url"
