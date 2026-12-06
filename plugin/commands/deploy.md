---
description: Run a triad-rs service locally (memory or Postgres), against Ministack, with Docker Compose, or prepare the AWS Terraform stack. Never touches real AWS without explicit approval.
---

Load the `triad-infra` skill first.

Target environment (`local`, `postgres`, `ministack`, `docker`, or `aws`): $ARGUMENTS

## Steps by target

- **local:** for the bundled example, `cargo run -p bank-server` (or `tasks-server`), then `curl` the routes from that example's README. For a service you wrote, `cargo run` in its adapter crate (the binary that builds the axum router). The env vars are the same names as `docs/infra.md`. `/healthz` is liveness; `/readyz` pings Postgres and fails within the pool's acquire timeout (2 seconds by default).
- **postgres:** start Postgres, for example with `docker compose up postgres` in `examples/docker`. Then `DATABASE_URL=postgres://… cargo run -p bank-server`. Optionally run `TRIAD_TEST_DATABASE_URL=… cargo test -p triad-store-postgres`.
- **ministack:** start MiniStack (`docker run -p 4566:4566 ministackorg/ministack:1.5.46`, or `pip install ministack && ministack`). Then run `examples/local-ministack/smoke.sh`. That applies `examples/aws-deploy/envs/local` (dummy key `test`, local endpoint only) and must print `SMOKE PASSED`. Use `awsl`, never plain `aws`.
- **docker:** `cd examples/docker && cp .env.example .env && make up && make demo`. `make up` starts Postgres and MiniStack, applies the same local Terraform, then builds the app. Report anything that fails, with logs (`make logs`). `make reset` wipes MiniStack and reapplies.
- **aws:** only prepare and validate:
  1. `terraform fmt -check -recursive examples/aws-deploy`, then in both `examples/aws-deploy/terraform` and `examples/aws-deploy/envs/local`: `terraform init -backend=false && terraform validate`.
  2. Explain the variables. `alb_ingress_cidrs` and `image_tag` are required. The local env does not take them.
  3. Explain the costs and the teardown steps from the README.
  4. **Stop.** Do **not** run `terraform apply` of the AWS root, `aws ecr`, `docker push` or anything with real AWS credentials unless the user explicitly asks for that exact step in this conversation. Applying `envs/local` to MiniStack is the ministack target, not this one.

Finish with what ran, its output, and what was **not** run.
