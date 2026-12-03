#!/usr/bin/env bash
# Creates the S3 bucket and SQS queue bank-server uses, in Ministack (idempotent).
# Needs: Ministack on $AWS_ENDPOINT_URL (default http://localhost:4566) and the `aws` CLI.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=examples/local-ministack/env.sh
. "$here/env.sh"

for _ in $(seq 1 30); do
  curl -fsS "$AWS_ENDPOINT_URL/_ministack/health" >/dev/null 2>&1 && break
  sleep 1
done
curl -fsS "$AWS_ENDPOINT_URL/_ministack/health" >/dev/null || {
  echo "Ministack is not answering on $AWS_ENDPOINT_URL" >&2
  exit 1
}

awsl s3api head-bucket --bucket "$TRIAD_EXPORT_BUCKET" 2>/dev/null \
  || awsl s3api create-bucket --bucket "$TRIAD_EXPORT_BUCKET" >/dev/null
queue_url="$(awsl sqs create-queue --queue-name "$TRIAD_EVENTS_QUEUE_NAME" --query QueueUrl --output text)"

echo "bucket: $TRIAD_EXPORT_BUCKET"
echo "queue:  $queue_url"
echo "export TRIAD_EVENTS_QUEUE_URL=$queue_url"
