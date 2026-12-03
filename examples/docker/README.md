# docker — bank-server, Postgres and Ministack in Compose

One `docker compose up` gives you the full local stack:

| Service | Image | Port (localhost only) |
|---|---|---|
| `app` | built from [`Dockerfile`](Dockerfile): static musl binary on `gcr.io/distroless/static-debian12:nonroot` | 8080 |
| `postgres` | `postgres:17-alpine` | 5432 |
| `ministack` | `ministackorg/ministack:1.5.46` (S3, SQS, …) | 4566 |
| `aws-init` | `amazon/aws-cli:2.43.2`: one-shot job that creates the bucket and queue | none |

The image is the same one [aws-deploy](../aws-deploy) runs on ECS Fargate. The environment variable names are the same too; only the values change.

> **Verification status (2026-12-03):** **Docker was not available on the machine that wrote this.** None of these containers has been built or started yet.
>
> What *was* checked:
>
> - `docker compose config` passes (docker-compose v5.8.1, no daemon needed).
> - `hadolint Dockerfile` reports no findings.
> - The image tags above were confirmed on Docker Hub / gcr.io.
> - Outside Docker, the same `cargo build --release --locked -p bank-server` for `x86_64-unknown-linux-musl` (via `cargo zigbuild`) produced a statically linked binary.
> - That binary served requests against Postgres 17, `bank-server healthcheck` returned 0 (and 1 with no server), and it shut down cleanly on SIGTERM.
> - The app + Postgres + Ministack wiring was exercised without Docker by [local-ministack/smoke.sh](../local-ministack/smoke.sh).
>
> Please report the first real `docker compose up` result.

## Quick start

```sh
cd examples/docker
cp .env.example .env        # local-only values; .env is git-ignored
docker compose up --build   # first build takes several minutes (AWS SDK)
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
| `up` | Start everything, detached |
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
- **No SQS messages.** Check that `aws-init` finished: `docker compose ps -a`.
- **Port already in use.** Change `APP_PORT` in `.env`. Postgres and Ministack use 5432 and 4566.
