# Infrastructure: local, Ministack, Docker, AWS

This page explains how a triad-rs service runs in each environment. One binary, [`bank-server`](../examples/bank-server), and one set of environment variable names cover all of them.

| Environment | Database | Events / files | How | Status |
|---|---|---|---|---|
| Laptop, nothing installed | in-memory | off | `cargo run -p bank-server` | works today, verified |
| Laptop + Postgres | PostgreSQL | off | `DATABASE_URL=… cargo run -p bank-server` | works today, verified with PG 17 |
| Laptop + Ministack | memory or PG | SQS + S3 (emulated) | [examples/local-ministack](../examples/local-ministack/README.md): `setup.sh` applies [envs/local](../examples/aws-deploy/envs/local) | works today, verified (Ministack 1.5.46 via pip, Terraform) |
| Docker Compose | Postgres container | Ministack container | [examples/docker](../examples/docker/README.md): `make up` applies the local Terraform, then the app | works today, verified manually on 2026-12-06 (`make demo`; not in CI) |
| AWS | RDS PostgreSQL | SQS + S3 | [examples/aws-deploy](../examples/aws-deploy/README.md) (`envs/dev` and `envs/prod`, separate S3 state keys; GitHub plan via OIDC) | **written, not yet run**: validated; never applied (no AWS account used) |
| `cargo triad dev` (gate + server restart on save) | your choice | off | [cli.md](cli.md#cargo-triad-dev) | **unreleased (0.2.0)** in this tree; not in crates.io 0.1.0. Starting Postgres and emulators from code is **planned (M1c/M2b)** |
| IaC generated from the model | — | — | — | **planned (M3)**; today's Terraform is hand-written |

## The environment contract

| Variable | Meaning | Local | AWS |
|---|---|---|---|
| `PORT` | Listen port | 8080 | 8080 (ALB target) |
| `DATABASE_URL` | Postgres URL. Unset means in-memory | `postgres://triad:…@localhost:5432/triad` | `postgres://triad@<rds>:5432/triad?sslmode=verify-full&sslrootcert=/etc/ssl/certs/rds-global-bundle.pem` |
| `DATABASE_PASSWORD` | Password kept out of the URL | unset | ECS secret from RDS-managed Secrets Manager |
| `TRIAD_EVENTS_QUEUE_URL` | Outbox relay target. Unset means the relay is off | Ministack queue URL | SQS queue URL |
| `TRIAD_EXPORT_BUCKET` | Export bucket. Unset means 501 | `triad-exports` | generated bucket |
| `TRIAD_S3_FORCE_PATH_STYLE` | Path-style S3 (emulators) | `true` | unset |
| `AWS_ENDPOINT_URL` | AWS SDK endpoint override | `http://localhost:4566` | unset |
| `AWS_REGION`, credentials | SDK chain | dummy `test`/`test` | task role (no keys) |
| `RUST_LOG` | Log filter. Logs are JSON on stdout | `info` | `info` → CloudWatch |

## The projection runner

`bank-server` starts one `ProjectionRunner` in the process. Each pass takes a Postgres session
advisory lock for that projection, on a connection checked out of the pool, and releases the
lock and the connection when the pass finishes. It does not hold the connection for the life
of the process. Another server takes the lock when this process dies. A pass needs one free
pool connection while it runs (`PoolConfig::max_connections`, default 5, is enough for a
single runner plus commands). PgBouncer in transaction mode drops session advisory locks at
the end of each transaction, so the runner needs a direct connection or PgBouncer in session
mode. `migrate()` has the same constraint.

`TRIAD_PROJECTION_AUTO_MIGRATE` is off when unset. Set it to `1` to add columns and apply casts
Postgres accepts. Dropping a column is a separate opt-in,
`ProjectionRunner::allow_drop_columns(true)`, and a table triad did not create is never
altered. Prefer bumping `VERSION`. Drop the old table after `stale_versions` shows it is no
longer the one reads use. A query whose projection is still rebuilding returns
`503 triad.projection_rebuilding`.

## PostgreSQL

`triad-store-postgres` (sqlx 0.8, rustls, no OpenSSL) runs its embedded migrations on `migrate()`; `bank-server` calls it at startup. Migrations are recorded in `triad_schema_migrations`, not in sqlx's `_sqlx_migrations`, so an application can run `sqlx::migrate!` against the same database. They are idempotent and safe to run at every start. Your own tables go in your own sqlx migrations; the bullets under "How writes behave" say how.

| Table | Used for | Key |
|---|---|---|
| `triad_events` | Event-sourced aggregates, plus schema version, event id and actor/tenant/correlation | `(aggregate, stream_id, version)`, the concurrency guard |
| `triad_states` | State-stored aggregates | `(aggregate, stream_id)` plus a `version` column |
| `triad_outbox` | Every event, written in the same transaction | `id` (bigserial), `published_at` |
| `triad_log` | Global order of every event, including state-stored ones, for projections | `position` (bigserial) |
| `triad_schema_migrations` | Triad's own migration history | `version` |

How writes behave:

- **Concurrency.** The writer that loaded an old version gets `StoreError::Conflict`, which becomes HTTP `409 triad.conflict`. `Runtime::execute` does not retry unless the caller passes `ExecuteOptions::retrying`.
- **Migrations.** `PostgresStore::migrate` applies the embedded SQL to `triad_schema_migrations` and is safe on every start. It holds its own session advisory lock for the duration (not sqlx's `_sqlx_migrations` lock). A database migrated by 0.1.0 keeps those rows in `_sqlx_migrations`; `migrate()` creates `triad_schema_migrations` and re-runs the idempotent SQL. See [upgrading.md](upgrading.md) and [ADR 0004](adr/0004-migrations.md). Run one `migrate()` at process start rather than from every request.
- **Pool.** `PostgresStore::connect` uses a 5-connection pool and a 2-second acquire timeout, so a database outage fails a request (and `/readyz`) in about 2 seconds rather than sqlx's 30-second default. `connect_with` / `connect_configured` take a `PoolConfig` (`max_connections`, `acquire_timeout`, `idle_timeout`). `/healthz` does not touch the database; point a load balancer that would kill tasks at `/healthz`, and use `/readyz` as a dependency probe.
- **Sizing the pool.** A command holds one connection for one short transaction (a few milliseconds), so a small pool goes far: start with `max_connections` ≈ 2 × the CPU cores of the *database* divided by the number of replicas, and keep the sum over all replicas well below the server's `max_connections` (100 by default on PostgreSQL and on small RDS classes). Raise it when requests wait for `acquire` (they fail after `acquire_timeout` with `503 triad.store_unavailable`), not before. Behind PgBouncer in transaction mode, triad works because it uses only transaction-scoped advisory locks for writes; `migrate()` takes a session lock, so run it over a direct connection.
- **Commit order of the global log.** `triad_log.position` is a `BIGSERIAL`. Postgres hands the number out when the row is inserted, not when the transaction commits, so a lower position can commit after a higher one. Writers do not take a global lock. `read_all(after, n)` stops at the first missing position and returns only the rows before it. It skips that position only once Postgres can prove no transaction that was running when the hole was first seen is still open (`pg_snapshot_xmin(now) >= pg_snapshot_xmax(noted)`). Until then a projection's lag stays above zero. The holes a reader is waiting on are kept in memory and found again from the reader's checkpoint after a restart. See [ADR 0002](adr/0002-ordered-log-without-a-global-lock.md).
- **Open transactions stall readers.** Anything that still has a transaction id keeps every reader at the hole until it ends: a session left idle in a transaction, a long write, a prepared transaction, or a transaction in another database on the same server (the snapshot is for the whole cluster). Set `idle_in_transaction_session_timeout` (for example `60000` milliseconds, one minute) so an idle session is cancelled. A reader that has been waiting 10 seconds logs a warning. The dev dashboard (`/_triad`, log tab) shows `waiting at position N for Xs` next to the projection lag. A rollback does not `NOTIFY`; the store wakes log readers itself when the hole can move. The Terraform parameter group sets the timeout; that stack has not been applied.
- **Other writers of `triad_log`.** The gap check is safe only if a transaction already has an id before it takes a position. `deliver_and_commit` calls `pg_current_xact_id()` before the insert. Anything else that inserts into `triad_log` must do that first.
- **Batched writes.** A command's events go into `triad_events` with one `INSERT ... SELECT FROM UNNEST(...)`, and into `triad_log` and `triad_outbox` with one statement, whatever the number of events. The outbox row stores `log_position` and reads the payload through the log, so each event's JSON is stored twice (events and log), not three times. `examples/write_bench.rs` in the crate measures it (`DATABASE_URL=... cargo run --release -p triad-rs-store-postgres --example write_bench`).
- **Event ids.** Every event gets a UUIDv7 `event_id` (time-ordered, unique across processes), enforced by unique indexes on `triad_events` and `triad_log`. The 0.2.0 migration backfills and dedupes ids written by 0.1.0, which were only unique within one process.
- **Outbox retention.** Published rows stay until you delete them. Call `PostgresStore::prune_published_outbox(older_than)` from a periodic task (for example hourly with `Duration::from_secs(7 * 24 * 3600)`); an index on `published_at` keeps it cheap. Unpublished rows are never pruned.
- **Own tables.** Add them with your own `sqlx::migrate!("./migrations")` against the same pool. Triad will not see those rows, and your migrator will not see triad's. Do not create tables inside `triad_schema_migrations`. Your tables are yours; triad-rs migrates only its own. See [ADR 0004](adr/0004-migrations.md).
- **TLS to RDS.** Use `sslmode=verify-full` and the RDS CA bundle. The Docker image ships it at `/etc/ssl/certs/rds-global-bundle.pem`. The Terraform parameter group sets `rds.force_ssl = 1`, so plain connections are refused.

The TLS path to a real RDS instance is **not verified**: no AWS was used, and no TLS database connection was tested.

## Outbox → SQS, export → S3

```text
POST /accounts/a/commands ──▶ one DB transaction: events (or state row) + outbox rows
                                       │
                        relay (every 1s, in bank-server) ──▶ SQS SendMessage ──▶ mark published
```

- **At-least-once.** A crash after the send but before the mark re-sends the message. `outbox_id` is stable across re-sends of the *same row*, but it is only unique within one database (Postgres `BIGSERIAL`) or one process (`MemoryStore` restarts ids at 1). Each stored event also has a globally unique UUIDv7 `event_id` on `triad_events` / `triad_log`; projections reading `read_all` get it on every `LogRecord`. For event-sourced aggregates, `(aggregate, stream_id, version)` is unique per event; for state-stored aggregates all events of one save share the row's new version, so `version` alone is not a dedupe key. Projections should read `triad_log` via `read_all`, not the outbox: `mark_published` is one global cursor.
- **Several replicas.** The Postgres store claims rows for a 30-second lease (`FOR UPDATE SKIP LOCKED`), so two relays do not normally send the same row at the same time. If a batch (up to 100 sends) outlasts the lease — for example under SQS throttling — another replica may re-claim unmarked rows. SQS standard queues do not preserve order; consumers should order event-sourced messages by `version`.
- **Messages are sent one by one**, each marked right after its send.
- **SNS fan-out is not built.** Put an SNS topic in front yourself if you need fan-out. A broker abstraction is **planned** (M2b).
- **Export.** `POST /accounts/{id}/export` writes the event stream to `s3://$TRIAD_EXPORT_BUCKET/exports/Account/{id}.json`. The IAM task role only allows `s3:PutObject` under `exports/`.

## Ministack (local AWS)

[Ministack](https://github.com/ministackorg/ministack) emulates S3, SQS and many more services on port 4566. Two ways to run it, both pinned to image or package `1.5.46`:

- with Docker: `docker run -p 4566:4566 ministackorg/ministack:1.5.46`;
- without Docker: `pip install ministack==1.5.46 && ministack`.

`examples/local-ministack/setup.sh` is a thin wrapper around `terraform apply` in [`examples/aws-deploy/envs/local`](../examples/aws-deploy/envs/local). That directory uses the shared messaging module (the same queue, dead-letter queue and export bucket the AWS stack uses) with the provider pointed only at the emulator: dummy key `test`, the three `skip_*` flags, path-style S3, and an `endpoints` block. The endpoint variable rejects anything that is not `localhost`, `127.0.0.1`, `ministack` or `host.docker.internal`. VPC, NAT, RDS, ALB, ECS and Secrets Manager are not applied locally; Postgres is a real database via `DATABASE_URL`. The TLS-only bucket policy is off because the emulator speaks plain HTTP.

Watch out for the **AWS CLI v1**: it ignores `AWS_ENDPOINT_URL` for SQS and would call real AWS. Our scripts always pass `--endpoint-url`, through the `awsl` helper in `env.sh`. The Rust SDK honours `AWS_ENDPOINT_URL`; the smoke test proves it, because the messages arrived in MiniStack.

## Containers

The [Dockerfile](../examples/docker/Dockerfile) builds in two stages:

1. `rust:1.100-alpine3.22` builds a static musl binary.
2. `gcr.io/distroless/static-debian12:nonroot` runs it: no shell, uid 65532.

The image's `HEALTHCHECK` is `bank-server healthcheck`, which calls `GET /healthz` and needs no curl. Compose adds `read_only`, `cap_drop: [ALL]` and `no-new-privileges`, and binds ports to 127.0.0.1 only.

What was checked:

- `docker compose config` and hadolint pass;
- the static musl build, done with `cargo zigbuild` outside Docker, works;
- on 2026-12-06 the image was built with `make up` (Docker 29.1.3, Compose 2.40.3) and `make demo` opened an account. Postgres stored the events, MiniStack's queue received them, and the export object was in `triad-exports`. That run is not in CI.

## AWS (Terraform)

| Concern | What the stack does |
|---|---|
| Network | VPC with 2 AZs: public subnets (ALB, NAT) and private subnets (tasks, RDS). The default SG is emptied. Flow logs record rejects |
| Database | RDS PostgreSQL 17: private, encrypted, TLS forced, 7-day backups, deletion protection. The password is **managed by RDS in Secrets Manager**, so it is never in Terraform state |
| Secrets | ECS injects `DATABASE_PASSWORD` from that secret. It never appears in the task definition or the image |
| Compute | ECS Fargate in private subnets, no public IP, read-only root FS, non-root, health check, circuit-breaker rollback |
| Ingress | Public ALB that only accepts `alb_ingress_cidrs`, which is **required, with no default**. HTTPS when `certificate_arn` is set |
| IAM | Execution role: this repo, this log group, this secret. Task role: `sqs:SendMessage` on this queue and `s3:PutObject` on `exports/*`. The only `*` is `ecr:GetAuthorizationToken`, which AWS cannot scope |
| Storage | S3 bucket: public access blocked, SSE, versioning, TLS-only policy. SQS queue with SSE and a DLQ |
| Logs | CloudWatch. 30 days in dev, 90 in prod. Container Insights is on |

`envs/dev` and `envs/prod` call the same module with different sizes and different S3 state keys (`dev/terraform.tfstate`, `prod/terraform.tfstate`). The bucket is described in `envs/bootstrap` and has not been created. `.github/workflows/aws-plan.yml` can plan either environment with GitHub OIDC. It does not apply, and the repository stores no AWS access key. The ALB idle timeout is 120 seconds so a 15-second SSE keep-alive can miss one beat. HTTPS negotiates HTTP/2; port 80 stays HTTP/1.1. `bank-server migrate` is a one-off ECS task; app tasks still migrate on boot. `PostgresStore::migrate` takes `pg_advisory_lock` ([ADR 0004](adr/0004-migrations.md)).

The cost estimate, the teardown order and the accepted scanner findings are in [examples/aws-deploy/README.md](../examples/aws-deploy/README.md). The first apply has not happened.

## Web UI in front of a load balancer

`triad-rs-web` sets these on every response. A proxy that replaces them has to keep the same allowances. Details and the form rules are in [web.md](web.md#security).

- **Content security policy.** Scripts come from this origin, and `'unsafe-eval'` stays, because Datastar evaluates `data-*` expressions. Dropping either one blocks the page. The value is `triad_web::CONTENT_SECURITY_POLICY`.
- **Cross-site requests.** A command POST must send `Datastar-Request: true`. When `Origin` is present it must match `Host`. Anything else is 403. A cross-site form cannot set that header.
- **HTTP/2.** The web crate enables axum's `http2` feature, so a direct TLS connection can multiplex the page and a live stream. Browsers do not speak cleartext HTTP/2 to the app. This stack's target group is `protocol = "HTTP"` with no `protocol_version`, so the hop from the load balancer to the task is HTTP/1.1. Multiplexing in front of that load balancer is its HTTPS listener, not the crate feature.
- **Connections per task.** One browser tab holds one server-sent-events connection, `GET /_triad/web/live`, for every live view and live query on its page (at most 32 regions per stream). A hidden tab closes it until the tab is shown again. The process follows the log once and fans the rendered fragment out. Size the task for open tabs, not for one database poll per tab.
- **Browsers and HTTP/1.1.** A browser opens at most six HTTP/1.1 connections per site, shared by every tab. Each open tab holds one, so the seventh tab's page load waits. Serve browsers HTTP/2 to lift that: the ALB's HTTPS listener negotiates it (above), as does any TLS proxy in front of the app. Behind such a proxy the hop to the task can stay HTTP/1.1; it is not limited per site. Locally, `demo/pawtrace`'s Compose stack is plain HTTP/1.1, so keep to a few tabs or close the ones you are not using.
- **Idle timeout.** Live connections send a comment every 15 seconds and set `x-accel-buffering: no`. The ALB idle timeout is 60 seconds when the stack does not set one, which is above that keep-alive. If you lower it, keep it above 15 seconds or the stream drops and the browser reconnects.

## Security checklist before exposing anything

1. **Add authentication.** Nothing in triad-rs authenticates callers, and `x-actor` is just a header. Use, for example, an ALB with OIDC/Cognito, or middleware in your server.
2. Keep `alb_ingress_cidrs` narrow until step 1 is done, and set `certificate_arn`.
3. Never put real secrets in `.env` files or in Compose. `.env` is git-ignored, and `.env.example` holds local-only values.
4. Restart tasks after an RDS password rotation (`aws ecs update-service --force-new-deployment`). Rotation-aware connection handling is **planned**.
5. Review the plan of the first `terraform apply`. The stack has never been applied.

## First AWS deployment: Justin's decisions (#45)

The reference architecture remains ECS Fargate + ALB. Lambda and App Runner are
outside this first deployment. The Terraform is written, statically validated,
and **never applied to AWS**. Justin must supply or approve:

- **Account:** the dedicated dev account, region, allowed operators, ingress CIDRs,
  and domain/ACM certificate (if using HTTPS); choose the image and test budget.
- **State bucket:** a globally unique bucket name and approval to create the
  private, encrypted, versioned bootstrap bucket with locking. Keep dev and prod
  on separate keys; put real backend settings and account values outside git.
- **OIDC role:** approve the GitHub trust subject and least-privilege plan role,
  create/configure it, then set `AWS_PLAN_ROLE_ARN`, `AWS_REGION`, `TF_STATE_BUCKET`,
  `IMAGE_TAG` and `ALB_INGRESS_CIDR` in the matching GitHub environment. The workflow
  is plan-only; an actual role assumption has not been verified.
- **Apply yes:** review the concrete bootstrap and environment plans and explicitly
  authorize each real apply and image push. Agree on teardown or retention before
  spending money. No existing docs approval authorizes an AWS operation.

After approval, the owner records health, command → SQS and export → S3 smoke
results, HTTPS/SSE behavior across a deployment, and teardown or retention in the
[AWS runbook](../examples/aws-deploy/README.md). Keep this status unchanged until
that evidence exists. The app DB role split, password rotation/restart behavior
and migrate-on-boot limitations in that runbook still need review before production.
