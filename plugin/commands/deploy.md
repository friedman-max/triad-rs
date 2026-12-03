---
description: Run a triad-rs service locally (memory or Postgres), against Ministack, with Docker Compose, or prepare the AWS Terraform stack. Never touches real AWS without explicit approval.
---

Load the `triad-infra` skill first.

Target environment (`local`, `postgres`, `ministack`, `docker`, or `aws`): $ARGUMENTS

## Steps by target

- **local:** for the bundled example, `cargo run -p bank-server` (or `tasks-server`), then `curl` the routes from that example's README. For a service you wrote, `cargo run` in its adapter crate (the binary that builds the axum router). The env vars are the same names as `docs/infra.md`. `/healthz` is liveness; `/readyz` pings Postgres and fails within the pool's acquire timeout (2 seconds by default).
- **postgres:** start Postgres, for example with `docker compose up postgres` in `examples/docker`. Then `DATABASE_URL=postgres://… cargo run -p bank-server`. Optionally run `TRIAD_TEST_DATABASE_URL=… cargo test -p triad-store-postgres`.
- **ministack:** start Ministack (`docker run -p 4566:4566 ministackorg/ministack:1.5.46`, or `pip install ministack && ministack`). Then run `examples/local-ministack/smoke.sh`, which must print `SMOKE PASSED`. Use `awsl`, never plain `aws`.
- **docker:** `cd examples/docker && cp .env.example .env && make up && make demo`. This stack has not been run before, so report anything that fails, with logs (`make logs`).
- **aws:** only prepare and validate:
  1. `cd examples/aws-deploy/terraform && terraform fmt -check && terraform init -backend=false && terraform validate`.
  2. Explain the variables. `alb_ingress_cidrs` and `image_tag` are required.
  3. Explain the costs and the teardown steps from the README.
  4. **Stop.** Do **not** run `terraform apply`, `aws ecr`, `docker push` or anything with real AWS credentials unless the user explicitly asks for that exact step in this conversation.

Finish with what ran, its output, and what was **not** run.
