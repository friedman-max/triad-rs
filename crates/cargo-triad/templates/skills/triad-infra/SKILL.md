---
name: triad-infra
description: Use when serving a triad-rs model over HTTP or persisting it - triad-runtime (Runtime, Store, MemoryStore), triad-store-postgres (PostgresStore, migrations, outbox), triad-http (aggregate_routes, model_routes, problem+json), bank-server env vars, the SQS outbox relay, S3 export, Ministack, Docker/Compose, or the Terraform AWS stack (ECS Fargate, RDS, ALB, SQS, S3).
---

# Runtime, persistence, HTTP and infrastructure

All of this is **adapter** code. It lives in crates marked `[package.metadata.triad] role = "adapter"` and never in a domain crate.

## Runtime and stores (works today)

```rust
use triad_runtime::{MemoryStore, Runtime, Store};
use triad_store_postgres::PostgresStore;

let store = PostgresStore::connect(&url).await?;          // or connect_with_password(&url, Some(pw))
store.migrate().await?;                                   // embedded, idempotent
let rt = Runtime::new(&my_app::app(), store);             // persistence + allowed behaviour from the catalog
let done = rt.execute::<Task>(&id, &command, &Ctx::new(now_ms)).await?; // done.version, .events, .state
let loaded = rt.load::<Task>(&id).await?;                 // version 0 = never written
```

`ExecError` codes:

| Code | Cause |
|---|---|
| the domain's own code | `decide` rejected the command |
| `triad.conflict` | Optimistic concurrency. **No retry**; the caller reloads |
| `triad.undeclared_behaviour` | `decide` emitted or returned something undeclared. Nothing is saved |
| `triad.invariant_violated` | The new state breaks an invariant. Nothing is saved |
| `triad.corrupt` | Stored data no longer deserializes or replays |
| `triad.unregistered` | The aggregate is not in `app()` |
| `triad.store_unavailable` | Database error |

Postgres tables: `triad_events`, `triad_states`, `triad_outbox`. The outbox is written in the same transaction as the change, and delivery is at-least-once. `outbox_id` (in the SQS body) is unique within one database or one `MemoryStore` process (ids restart at 1); for event-sourced aggregates, `(aggregate, stream_id, version)` is unique per event and survives a process restart. Postgres claims rows with a 30 s lease (`FOR UPDATE SKIP LOCKED`), so several replicas can run a relay; a lease can expire mid-batch. SQS standard queues do not preserve order.

## HTTP (works today)

```rust
let rt = Arc::new(Runtime::new(&my_app::app(), store));
let router = triad_http::aggregate_routes::<Task, S>("/tasks")
    .merge(triad_http::model_routes())
    .with_state(rt);
```

| Route | Behaviour |
|---|---|
| `POST /tasks/{id}/commands` | Body is one command: `{"Create":{"title":"x"}}` or `"Complete"`. 200 returns `{aggregate, id, version, events, state}` |
| `GET /tasks/{id}` | 200 returns `{aggregate, id, version, state}`. 404 `triad.not_found` if the id was never written |
| `GET /model` | The catalog |

Errors are `application/problem+json` with `{type, title, status, code, detail, hint?, error?}`. `error` is the serialized domain error (read its fields instead of parsing `detail`); 5xx store failures get a generic `detail`, and the full error goes to the server log:

- domain errors use the declared `.http()` status (default 422);
- `triad.invalid_id` and `triad.invalid_command` are 400;
- `triad.conflict` is 409;
- `triad.store_unavailable` is 503;
- bugs are 500.

There is **no authentication**: `x-actor` is an unauthenticated header that becomes `ctx.actor`, and `ctx.now_ms` comes from the server clock.

## bank-server (the reference service)

`examples/bank-server`:

- in-memory or Postgres store;
- outbox relay to SQS;
- `POST /accounts/{id}/export` to S3;
- `/healthz` and `/readyz`;
- a `bank-server healthcheck` subcommand;
- JSON logs and SIGTERM handling.

It needs Rust 1.88+ because of the AWS SDK.

| Env | Meaning |
|---|---|
| `PORT` | default 8080 |
| `DATABASE_URL` | unset means in-memory |
| `DATABASE_PASSWORD` | optional; kept out of the URL |
| `TRIAD_EVENTS_QUEUE_URL` | unset means the relay is off |
| `TRIAD_EXPORT_BUCKET` | unset means export returns 501 |
| `TRIAD_S3_FORCE_PATH_STYLE` | `true` for emulators |
| `AWS_ENDPOINT_URL`, `AWS_REGION` | standard AWS SDK settings |
| `RUST_LOG` | log filter |

## Environments

| Where | How | Verified? |
|---|---|---|
| In memory | `cargo run -p bank-server` | yes |
| Postgres | `DATABASE_URL=postgres://… cargo run -p bank-server` | yes (PG 17) |
| Ministack (S3 + SQS on :4566) | `examples/local-ministack/setup.sh` applies `examples/aws-deploy/envs/local` (dummy key `test`, local endpoint only), then `smoke.sh`. Use `awsl` (`aws --endpoint-url …`), **never** plain `aws`: CLI v1 ignores `AWS_ENDPOINT_URL` for SQS | yes (MiniStack 1.5.46 via pip; Terraform apply is the source of truth for the queue and bucket) |
| Docker Compose (app + postgres:17 + ministack) | `cd examples/docker && cp .env.example .env && make up` (`COMPOSE='podman compose'` works the same). `make up` applies the same local Terraform before the app starts | yes, manually on 2026-12-06 (`make demo`); not in CI |
| AWS | `envs/dev` and `envs/prod` call `modules/aws_platform` (separate S3 state keys). `envs/bootstrap` is the state bucket and the GitHub OIDC plan role. `.github/workflows/aws-plan.yml` only plans | `terraform validate` only; **never applied** to a real account |

## Safety rules for agents

- **Never** run `terraform apply`/`destroy` of `examples/aws-deploy/terraform`, `envs/dev`, `envs/prod` or `envs/bootstrap`, `aws` commands against real AWS, or `docker push` to a real registry unless the human asked for exactly that action. `terraform fmt`/`init -backend=false`/`validate` are safe and need no credentials. `terraform apply` of `examples/aws-deploy/envs/local` is the MiniStack path; its validation refuses any endpoint that is not local. `.github/workflows/aws-plan.yml` only plans.
- **Never** put real secrets in `.env`, Compose files or task definitions. On AWS the DB password comes from the RDS-managed Secrets Manager secret.
- `alb_ingress_cidrs` has **no default**. Do not set it to `0.0.0.0/0` while there is no authentication.

## Planned (not built)

- a dev loop that starts Postgres and the emulators (`cargo triad dev` reruns the gate and restarts the server only);
- an SNS or other broker abstraction (`triad-bus`);
- authentication;
- RDS password-rotation handling;
- IaC generated from the model.
