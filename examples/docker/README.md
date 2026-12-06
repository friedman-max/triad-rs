# docker — bank-server, Postgres and Ministack in Compose

`make up` gives you the full local stack:

| Service | Image | Port (localhost only) |
|---|---|---|
| `app` | built from [`Dockerfile`](Dockerfile): static musl binary on `gcr.io/distroless/static-debian12:nonroot` | 8080 |
| `postgres` | `postgres:17-alpine` | 5432 |
| `ministack` | `ministackorg/ministack:1.5.46` (S3, SQS, …) | 4566 |

The image is the same one [aws-deploy](../aws-deploy) runs on ECS Fargate. The environment variable names are the same too; only the values change.

The bucket and queue are not created by Compose. `make up` applies [`examples/aws-deploy/envs/local`](../aws-deploy/envs/local) on the host (dummy key `test`, endpoint `http://127.0.0.1:4566`) after MiniStack is healthy, then starts the app. `make tf` reads `TRIAD_EXPORT_BUCKET` and `TRIAD_EVENTS_QUEUE_NAME` from `.env` (created from `.env.example`) and passes them to Terraform, so the app and the emulator use one pair of names. The app reaches that emulator as `http://ministack:4566`. `make reset` posts `/_ministack/reset`, drops the local state file, and applies again.

`COMPOSE` selects the CLI. `make up` uses `docker compose`. `COMPOSE='podman compose' make up` uses Podman.

> **Verification status (2026-12-06):** the image was built and the stack was started. Docker 29.1.3, Compose 2.40.3, MiniStack `ministackorg/ministack:1.5.46`, Postgres 17. `make up` applied `envs/local` (queue `http://127.0.0.1:4566/000000000000/triad-events`, bucket `triad-exports`) and `make demo` printed:
>
> ```text
> {"aggregate":"Account","events":[{"Opened":{"overdraft_limit_cents":0,"owner":"ada"}}],"id":"acc-1","state":{"balance_cents":0,"overdraft_limit_cents":0,"status":"Open"},"version":1}
> {"aggregate":"Account","events":[{"Deposited":{"amount_cents":500}}],"id":"acc-1","state":{"balance_cents":500,"overdraft_limit_cents":0,"status":"Open"},"version":2}
> {"aggregate":"Account","id":"acc-1","state":{"balance_cents":500,"overdraft_limit_cents":0,"status":"Open"},"version":2}
> {"bucket":"triad-exports","events":2,"key":"exports/Account/acc-1.json"}
> ```
>
> Postgres then had the `Opened` and `Deposited` rows. The same two events were on the Terraform queue, and `s3://triad-exports/exports/Account/acc-1.json` held the export. This is not a CI job.
>
> Also checked earlier, and still true: `docker compose config`, hadolint with no findings, and a static musl binary built outside Docker with `cargo zigbuild`.

## Quick start

```sh
cd examples/docker
cp .env.example .env        # local-only values; .env is git-ignored
make up                     # postgres + ministack, terraform apply, then the app image
```

Then, in another terminal:

```sh
make demo                   # open, deposit, read back, export to S3
docker compose exec postgres psql -U triad -c 'select aggregate, stream_id, version, event_type from triad_events'
```

To stop: `make down`, or `make clean` to also drop the database volume.

`make help` lists all targets:

| Target | What it does |
|---|---|
| `env` | Create `.env` from `.env.example` |
| `build` | Build the app image |
| `up` | Start Postgres and MiniStack, apply local Terraform, then the app |
| `tf` | Apply `examples/aws-deploy/envs/local` to the published MiniStack port |
| `reset` | Reset MiniStack, drop local state, apply again |
| `down` | Stop (keeps data) |
| `clean` | Stop and delete the database volume |
| `logs` | Follow app logs (JSON) |
| `ps` | Container health |
| `config` | Validate the compose file |
| `lint` | Run hadolint |
| `demo` | Run the curl walk-through above |

## What the image does

- **Build stage** (`rust:1.100-alpine3.22`):
  - `cargo build --release --locked -p bank-server` targeting musl, using BuildKit cache mounts.
  - TLS is rustls (ring / aws-lc-rs); there is no OpenSSL.
  - Downloads the [RDS CA bundle](https://truststore.pki.rds.amazonaws.com/global/global-bundle.pem) to `/etc/ssl/certs/rds-global-bundle.pem`. Use it with `DATABASE_URL=...?sslmode=verify-full&sslrootcert=/etc/ssl/certs/rds-global-bundle.pem`.
- **Runtime stage** (distroless static):
  - Contains the binary, CA certificates and tzdata; no shell and no package manager.
  - Runs as uid 65532 (non-root).
  - `HEALTHCHECK` runs `bank-server healthcheck`, because there is no curl.
- **Compose hardening:**
  - The app runs with `read_only: true`, `cap_drop: [ALL]` and `no-new-privileges`.
  - All ports are bound to `127.0.0.1`.
  - `POSTGRES_PASSWORD` is required: Compose refuses to start without it.

Build the image without Compose, from the repository root:

```sh
docker build -f examples/docker/Dockerfile -t triad-bank-server .
docker run --rm -p 8080:8080 triad-bank-server     # in-memory store
```

## Troubleshooting

- **`app` exits right away.** Run `docker compose logs app`. It is usually a bad `DATABASE_URL`: migrations run at startup and a failure is fatal.
- **Exports return 501.** `TRIAD_EXPORT_BUCKET` is empty.
- **No SQS messages.** `make tf` must have finished. The app's `TRIAD_EVENTS_QUEUE_URL` uses the hostname `ministack` and the queue name from `TRIAD_EVENTS_QUEUE_NAME` (default `triad-events`).
- **Port already in use.** Change `APP_PORT` in `.env`. Postgres and Ministack use 5432 and 4566.
