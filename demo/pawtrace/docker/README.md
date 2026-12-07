# Pawtrace in Docker: the app and Postgres

One `make up` starts the shop, the back office and `/_triad` on Postgres, with every event in
the database.

| Service | Image | Port (localhost only) |
|---|---|---|
| `app` | built from [`Dockerfile`](Dockerfile): a static musl binary on `gcr.io/distroless/static-debian12:nonroot` | 3000 |
| `postgres` | `postgres:17-alpine`, data in the `pgdata` volume | 5433 |

> **Verified 2026-12-05, with one gap.** `docker compose up` was run with this
> `docker-compose.yml` and an image made from this Dockerfile's runtime stage. The app turned
> healthy, seeded Postgres in 4 seconds, and a restart kept the 1,027 events. `make events`
> worked, the browser suite (16 tests) passed against the container, and hadolint reports no
> findings. The image's binary was built outside Docker with the same command
> (`cargo build --profile demo --locked`, musl target), because the machine that checked this
> could not reach the Alpine package mirror, so the build stage itself has not run yet.

## Quick start

```sh
cd demo/pawtrace/docker
make up        # copies .env.example to .env once, builds the image, starts both services
```

With Podman: `make up COMPOSE="podman compose"`. What differs from Docker is in
[the Pawtrace README](../README.md#podman).

Open <http://127.0.0.1:3000> for the shop, `/admin` for the back office and `/_triad` for the
inspector. The first build takes several minutes.

The first start runs the store's migrations and seeds a month of history through the real
commands and processes. Later starts find the events and leave them alone, so whatever you do
in the shop is still there after `make down` and `make up`.

| Target | What it does |
|---|---|
| `make events` | Counts the stored events per aggregate and shows the newest ten |
| `make psql` | Opens `psql` on the demo database |
| `make logs` | Follows the app's logs |
| `make reseed` | Deletes the database volume and starts again with a fresh month |
| `make down` | Stops both services and keeps the database |
| `make config` | Validates `docker-compose.yml` without a Docker daemon |
| `make bench` | Times five requests each to `/`, `/admin` and `/_triad` with `curl`, to tell a slow server from a slow browser |

The seeded history counts back from the moment it was written, so after a few weeks the
dashboard's "last 30 days" thins out. `make reseed` brings it back.

## When it feels slow

Measure the server first: `make bench`, or one request at a time with
`curl -w '%{time_total}\n' -o /dev/null http://127.0.0.1:3000/`. The pages answer in a few
milliseconds. If `curl` is fast and the browser is slow, look at the browser's connections.

- **Connections.** The stack serves HTTP/1.1, and a browser opens at most six HTTP/1.1
  connections per site, shared by every tab. Each Pawtrace tab holds one live stream
  (`/_triad/web/live`, for every live part of the page), so the seventh tab waits. Close tabs
  you are not using; a hidden tab gives its stream back until you show it again. In DevTools,
  Network, a waiting request shows a long "Stalled" or "Queueing" time and a short wait for
  the server. HTTP/2 lifts the limit; in production a TLS load balancer serves it (see
  [infra.md](../../../docs/infra.md)).
- **Podman on macOS.** After the Mac sleeps, the `applehv` VM can lag or its clock can drift,
  and every request slows down. `podman machine stop && podman machine start` fixes it. Check
  with the `curl` line above before and after.

## The image

`PROFILE=demo` (the default, in `.env`) builds with the workspace's `demo` profile: optimized,
but with debug assertions on, so `/_triad`, the component gallery and the `[dev]` notes are
in. They are unauthenticated, so this image is for a laptop, not a server. `PROFILE=release`
builds without them.

The container runs as a non-root user on a read-only file system with every capability
dropped. Fonts, styles and Datastar are compiled into the binary. `pawtrace-web healthcheck`
is the image's health check, because distroless has no `curl`.

| Variable | Set by Compose | Meaning |
|---|---|---|
| `DATABASE_URL` | `postgres://pawtrace@postgres:5432/pawtrace` | The database. Unset, the app uses an in-memory store |
| `DATABASE_PASSWORD` | `POSTGRES_PASSWORD` from `.env` | Kept out of the URL |
| `PAWTRACE_SEED` | `1` | `0` starts with an empty database |
| `HOST`, `PORT` | `0.0.0.0`, `3000` | Where the app listens inside the container |

`.env` holds local values only and is git-ignored. Postgres is published on 5433 so that a
Postgres already running on 5432 is left alone.
