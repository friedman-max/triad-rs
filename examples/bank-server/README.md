# bank-server — the bank example as an HTTP service

The [`bank`](../bank) aggregate behind HTTP. It's one binary that runs:

- on your laptop with an in-memory store,
- against local Postgres + [Ministack](../local-ministack) (Docker or not), and
- on AWS (RDS + SQS + S3; see [aws-deploy](../aws-deploy)).

Only environment variables change between them.

> **Status:** works today, with an in-memory store, Postgres, SQS outbox relay, S3 export, health endpoints and JSON logs.
> **No authentication.** `x-actor` is an unauthenticated header. Put this behind something that authenticates before exposing it (see [docs/infra.md](../../docs/infra.md)).

## Run it (30 seconds, nothing else needed)

```sh
cargo run -p bank-server
# in another terminal
curl -s -X POST localhost:8080/accounts/acc-1/commands \
  -H 'content-type: application/json' \
  -d '{"Open":{"owner":"ada","overdraft_limit_cents":0}}'
curl -s -X POST localhost:8080/accounts/acc-1/commands \
  -H 'content-type: application/json' -d '{"Deposit":{"amount_cents":500}}'
curl -s localhost:8080/accounts/acc-1
```

A rejected command comes back as `application/problem+json` with the status and hint declared on the aggregate:

```sh
curl -s -X POST localhost:8080/accounts/acc-1/commands \
  -H 'content-type: application/json' -d '{"Withdraw":{"amount_cents":99999}}'
# 422 {"type":"...","code":"account.insufficient_funds",...}
```

## Routes

| Method & path | What it does |
|---|---|
| `POST /accounts/{id}/commands` | Run one command (`{"Open":{...}}`, `{"Deposit":{...}}`, `{"Withdraw":{...}}`) |
| `GET /accounts/{id}` | Current state and version (404 `triad.not_found` if never written) |
| `POST /accounts/{id}/export` | Write the event stream to `s3://$TRIAD_EXPORT_BUCKET/exports/Account/{id}.json` (501 if unset) |
| `GET /model` | The registry catalog (aggregates, commands, events, errors, schemas) |
| `GET /healthz` | Liveness: the process answers |
| `GET /readyz` | Readiness: pings Postgres when one is configured |

`bank-server healthcheck` exits 0 if `GET /healthz` on `$PORT` answers 200. Container images without a shell or curl (distroless) use it as their `HEALTHCHECK`.

`bank-server migrate` applies the embedded migrations and exits. It fails if `DATABASE_URL` is unset, so it cannot report success against the in-memory store. The AWS task definition `${name}-migrate` runs that command. App tasks still migrate on boot as well.

## Configuration

| Variable | Meaning | Default |
|---|---|---|
| `PORT` | Listen port | `8080` |
| `DATABASE_URL` | Postgres URL. Migrations run at startup. When unset, the store is in-memory and data is lost on restart | unset |
| `DATABASE_PASSWORD` | Password kept out of the URL. On AWS, ECS injects it from the RDS-managed Secrets Manager secret | unset |
| `TRIAD_EVENTS_QUEUE_URL` | SQS queue for the outbox relay. When unset, the relay is off and events stay in the outbox | unset |
| `TRIAD_EXPORT_BUCKET` | S3 bucket for exports | unset |
| `TRIAD_S3_FORCE_PATH_STYLE` | `true` for emulators such as Ministack | `false` |
| `AWS_ENDPOINT_URL`, `AWS_REGION`, credentials | Standard AWS SDK chain (ECS task role on AWS) | SDK default |
| `RUST_LOG` | Log filter. Logs go to stdout as JSON | `info` |

For RDS, use `sslmode=verify-full` and point `sslrootcert` at the RDS CA bundle (the Docker image ships it). See [docs/infra.md](../../docs/infra.md).

## How events leave the service

Each successful command writes its events **and** an outbox row in one database transaction. A background relay sends unpublished rows to SQS and then marks them published. Delivery is **at-least-once**: a crash between send and mark re-sends, so consumers must dedupe. `outbox_id` is stable across *re-sends of the same row*, but it is only unique within one database (Postgres) or one process (`MemoryStore` restarts ids at 1). After an in-memory restart or a rebuilt database, the same id can name a new event. For event-sourced aggregates, `(aggregate, stream_id, version)` is unique per event and is the safer key across process restarts. Postgres claims rows with a 30-second lease, so several replicas can run the relay; if a batch outlasts the lease, another replica may send the same row. SQS standard queues do not preserve order: order event-sourced messages by `version`. SNS fan-out is not built. To get it today, subscribe consumers through an SNS topic in front of the queue yourself.

Message body:

```json
{"outbox_id":2,"aggregate":"Account","stream_id":"acc-1","version":2,"event_type":"Deposited","payload":{"Deposited":{"amount_cents":500}}}
```

## Tests

```sh
cargo test -p bank-server                                  # in-memory, always runs
examples/local-ministack/smoke.sh                          # MiniStack + terraform + aws CLI
DATABASE_URL=postgres://... examples/local-ministack/smoke.sh   # also exercises Postgres
```

**Verified (2026-12-03):**

- `cargo test -p bank-server` passed.
- `smoke.sh` passed against Ministack 1.5.46 (pip install, not Docker) with both the in-memory store and PostgreSQL 17.

**Not verified:** a real AWS account (never used).

**Rust version:** this crate needs Rust 1.88+ because of the AWS SDK. The rest of the workspace builds on 1.85.
