# shellcheck shell=bash
# Source this file: `. examples/local-ministack/env.sh`
#
# Points the AWS SDK and CLI at Ministack with dummy credentials. It deliberately overrides any
# credentials, profile or session token already in your shell, so a mistake here can never
# reach a real AWS account: real AWS rejects the key "test", and the endpoint guard below
# refuses anything that is not local.
case "${AWS_ENDPOINT_URL:-http://localhost:4566}" in
  http://localhost:* | http://127.0.0.1:* | http://ministack:* | http://host.docker.internal:*) ;;
  *)
    if [ "${TRIAD_ALLOW_NONLOCAL_ENDPOINT:-}" != 1 ]; then
      echo "env.sh: refusing non-local AWS_ENDPOINT_URL=$AWS_ENDPOINT_URL" >&2
      echo "        (set TRIAD_ALLOW_NONLOCAL_ENDPOINT=1 if this really is an emulator)" >&2
      return 1
    fi
    ;;
esac
export AWS_ENDPOINT_URL="${AWS_ENDPOINT_URL:-http://localhost:4566}"
unset AWS_PROFILE AWS_DEFAULT_PROFILE AWS_SESSION_TOKEN AWS_SECURITY_TOKEN
unset AWS_IGNORE_CONFIGURED_ENDPOINT_URLS AWS_ENDPOINT_URL_SQS AWS_ENDPOINT_URL_S3 AWS_ENDPOINT_URL_SNS
export AWS_ACCESS_KEY_ID=test
export AWS_SECRET_ACCESS_KEY=test
export AWS_REGION="${AWS_REGION:-us-east-1}"
export AWS_DEFAULT_REGION="$AWS_REGION"
export TRIAD_S3_FORCE_PATH_STYLE=true
export TRIAD_EXPORT_BUCKET="${TRIAD_EXPORT_BUCKET:-triad-exports}"
export TRIAD_EVENTS_QUEUE_NAME="${TRIAD_EVENTS_QUEUE_NAME:-triad-events}"
export TRIAD_EVENTS_QUEUE_URL="${TRIAD_EVENTS_QUEUE_URL:-$AWS_ENDPOINT_URL/000000000000/$TRIAD_EVENTS_QUEUE_NAME}"

# Always pass the endpoint explicitly: AWS CLI v1 ignores AWS_ENDPOINT_URL for some services
# (SQS), and would otherwise send requests to real AWS.
awsl() { aws --endpoint-url "$AWS_ENDPOINT_URL" "$@"; }
