#!/usr/bin/env bash
# Docs + examples checks that need no Docker daemon, database or AWS account.
# Optional tools (docker compose / docker-compose, hadolint, terraform, shellcheck) are used
# when installed and reported as SKIPPED otherwise; CI installs all of them.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== markdown links + documented CLI output"
python3 scripts/check_docs.py

echo "== shell scripts"
for f in scripts/*.sh examples/*/*.sh; do bash -n "$f"; done
if command -v shellcheck >/dev/null; then shellcheck -x scripts/*.sh examples/*/*.sh; else echo "SKIPPED shellcheck (not installed)"; fi

echo "== docker compose config"
compose=""
if docker compose version >/dev/null 2>&1; then compose="docker compose"; elif command -v docker-compose >/dev/null; then compose="docker-compose"; fi
if [ -n "$compose" ]; then
  for dir in examples/docker demo/pawtrace/docker; do
    (
      cd "$dir"
      trap 'rm -f .env.check' EXIT
      cp .env.example .env.check
      $compose --env-file .env.check config --quiet
    )
    echo "compose config OK ($dir)"
  done
else
  echo "SKIPPED compose config (no docker compose / docker-compose)"
fi

echo "== hadolint"
if command -v hadolint >/dev/null; then hadolint examples/docker/Dockerfile demo/pawtrace/docker/Dockerfile && echo "hadolint OK"; else echo "SKIPPED hadolint (not installed)"; fi

echo "== terraform"
if command -v terraform >/dev/null; then
  terraform fmt -check -recursive examples/aws-deploy
  for dir in examples/aws-deploy/terraform examples/aws-deploy/envs/local examples/aws-deploy/envs/dev examples/aws-deploy/envs/prod examples/aws-deploy/envs/bootstrap; do
    echo "-- validate $dir"
    (cd "$dir" && terraform init -backend=false -input=false >/dev/null && terraform validate -no-color)
  done
else
  echo "SKIPPED terraform (not installed)"
fi
echo "DOCS CHECKS PASSED"
