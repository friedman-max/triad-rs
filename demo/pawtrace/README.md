# Pawtrace

Pawtrace is a pet shop and its back office, built on triad-rs. It is the framework's demo:
the shop, the admin and the inspector at `/_triad` all run on one event log.

| Folder | What it is |
|---|---|
| [`pawtrace`](pawtrace) | The domain: 9 aggregates, 4 processes, projections and queries. Pure Rust, no IO |
| [`pawtrace-triad`](pawtrace-triad) | The model binary, for `cargo triad -p pawtrace-triad describe` or `check` |
| [`pawtrace-web`](pawtrace-web) | The web app: Maud pages, Datastar, the component gallery ([README](pawtrace-web/README.md)) |
| [`docker`](docker) | A Dockerfile and Compose for the app and Postgres ([README](docker/README.md)) |
| [`design`](design) | The design files the pages were built from |
| [`PORT_PLAN.md`](PORT_PLAN.md) | The plan, and what changed while it was built |

## Ways to run it

| Way | Store | Status |
|---|---|---|
| [Cargo, in memory](#cargo-in-memory) | Memory, seeded at every start | Works |
| [Cargo on Postgres](#cargo-on-postgres) | Your Postgres | Works |
| [Docker Compose](#docker-compose) | Postgres in a container | Works (see the note on the image build) |
| [Podman](#podman) | Postgres in a container | Works |
| [Terraform and Ministack](#terraform-and-ministack) | | Not built yet |
| [AWS with Terraform](#aws-with-terraform) | | Not built yet |

Wherever it runs, open the shop at `/`, the back office at `/admin` and the inspector at
`/_triad`. Each of those links to the other two. Debug builds serve one walkthrough at
`/_triad/tour` (the guide, then five journeys through the code) under the explorer's own header
and breadcrumbs.
A guest can browse and check out. An account is optional: sign up at `/signup` or
log in at `/login`. Logging in merges the guest cart into the account cart (same SKU quantities
are summed, capped at 20, and only the units stock can spare are kept). The session cookie is
rotated. A decline reopens that cart so the shopper can retry; a timeout releases the stock
and clears the cart.

The shop cookie (`pt_session`) and the staff cookie (`pt_admin`) are separate. A shopper
session cannot open `/admin`. The server listens on plain HTTP. `Secure` is set when
`PAWTRACE_TRUST_PROXY=1` and the proxy sends `x-forwarded-proto: https`. A browser request
does not carry a URI scheme, and a client-supplied header without that flag is ignored, so
local `http://127.0.0.1` still stores the cookie.
Passwords are Argon2id hashes in the web process, not on the
event log. These seeded passwords are fake demo values:

| Who | Email | Password | Role |
|---|---|---|---|
| Maya Chen | `maya@pawtrace.demo` | `demo-shopper` | shopper |
| Sam Rivera | `sam@pawtrace.demo` | `demo-admin` | admin (prices, suppliers, roles) |
| Riley Chen | `riley@pawtrace.demo` | `demo-ops` | ops (inventory, purchase orders, shipping) |
| Jules Park | `jules@pawtrace.demo` | `demo-support` | support (customers, notes, follow-ups, orders) |

Cards, after a configurable delay (`PAWTRACE_PAYMENT_DELAY_MS`, default 1500): `4242 4242
4242 4242` is approved, `4000 0000 0000 0002` is declined, and `4000 0000 0000 0003` waits
until `PAWTRACE_PAYMENT_TIMEOUT_MS` (default 20000) and then times out. Other cards follow
`PAWTRACE_PAYMENT_DECLINE_BPS` (default 0). Pending charges are listed at `/admin/payments`.
The order page stays on "Awaiting approval" and updates live.

## Catalog and inventory back office

**Works today:** `/admin/inventory` searches and pages all, listed, archived or low-stock
products. **Add product** chooses an immutable SKU, then sends `Product.List` with name,
description, category, dollar price, usual supplier, reorder point and static image paths.
The supplier picker lists registered suppliers; the adapter verifies that the chosen supplier
and optional parent SKU exist. Category is an enum; the domain rejects blank names, invalid
prices, images, thresholds and duplicate listings. Form errors stay on the page.

Admin can edit listing details, change prices and archive. Admin or ops can receive stock
with a reference, adjust it with damage/count/return and set the reorder point. Damage is
negative, returns positive, and counts go either way. A decrease cannot consume units held
by carts. Receiving a purchase order still uses the existing restock process. Support can read
the inventory pages but is offered no form, and each command checks the role again.

A variant is another `Product` stream, grouped by `variant_of` under an existing parent SKU:
its price, stock and cart reservations are independent. Product pages link other sizes.
SKU renaming means creating a new SKU and archiving the old one. Archive hides the SKU from
shop lists and prevents new reservations; existing holds can still release or check out.
Stock remains at one location. Archived products can receive already-ordered stock and be
adjusted, but never appear in reorder suggestions.

The product page shows every on-hand movement and every price, ten rows per page, including
actor and command time. Its **Full event history** link also pages and searches the original
log, including every reservation, release, edit and archive, with recorded actor/time.
Existing version-1 events upcast without rewriting stored payloads. Unknown historical
payload timestamps are labelled; the full event log keeps the original recording metadata.
`CatalogView` version 2 rebuilds the listing fields from events.

Shop catalog grids, product details and the admin stock/price history update through the
shared page stream. Edit forms retain the version rendered: a stale submit reports a conflict
and re-renders the form with current values. Review those values before retrying. Other forms
on the same page may also need refreshing after a command.

Static paths stay under `/assets/products/`. The seed uses the embedded `paw-v1.svg`;
unknown paths use that same fallback. Add other static assets through `WebApp::asset` when
customizing the demo. There is no upload service. **Not included:** optional CSV import and
multiple warehouses. The browser workflow is `pawtrace-web/e2e/catalog.test.js`, run by the
existing `pawtrace-web/e2e/run.sh` script (which respects `CARGO_TARGET_DIR`).

## Cargo, in memory

The quickest way. You need Rust (the version in the root `Cargo.toml`) and nothing else.

```sh
cargo run -p pawtrace-web
```

Open <http://127.0.0.1:3000>. The store lives in memory and is seeded with a month of history
at every start, so every restart begins fresh. `PAWTRACE_SEED=0` starts empty and `PORT`
picks another port.

## Cargo on Postgres

Set `DATABASE_URL` and the same binary keeps everything in Postgres: the events, the read
tables and their checkpoints.

```sh
createdb pawtrace
DATABASE_URL=postgres://localhost/pawtrace cargo run -p pawtrace-web
```

The first start runs the migrations and seeds a month of history, about 1,000 events. Later
starts find the events and leave them alone. A restart keeps those events and the read
tables. Passwords and sessions live in the web process, not in Postgres, and are rebuilt
only for the seeded accounts, so a shopper who signed up has to sign up again. To start
over, drop and create the database. `DATABASE_PASSWORD` keeps a password out of the URL.

To look at the events:

```sh
psql pawtrace -c "select position, aggregate, stream_id, event_type, actor from triad_log order by position desc limit 20"
```

## Docker Compose

You need Docker with Compose v2. From this folder:

```sh
cd docker
make up
```

`make up` copies `.env.example` to `.env` once, builds the image and starts Postgres and the
app. Open <http://127.0.0.1:3000>. The first build takes several minutes.

| Command | What it does |
|---|---|
| `make events` | Counts the events per aggregate and shows the newest ten |
| `make psql` | Opens `psql` on the demo database |
| `make logs` | Follows the app's logs |
| `make reseed` | Deletes the database and seeds a fresh month |
| `make down` | Stops everything and keeps the database |

Without `make`: `cp .env.example .env && docker compose up --build`. Postgres is published on
port 5433, so a Postgres on 5432 is left alone. More in [docker/README.md](docker/README.md),
including how the image was checked.

## Podman

The same Compose file runs on Podman. You need:

- Podman 4 or later. On macOS and Windows, start its VM first: `podman machine init`, then
  `podman machine start`.
- A Compose provider for `podman compose`. `pip install podman-compose` is the simplest;
  `docker-compose` also works.

```sh
cd docker
make up COMPOSE="podman compose"
make events COMPOSE="podman compose"
```

Or directly: `cp .env.example .env && podman compose up --build`.

Things that differ from Docker:

- **Health checks need systemd.** Podman runs them on systemd timers. A normal Linux desktop
  and a `podman machine` have it. In a container or a CI job without systemd they never run,
  and the app waits for Postgres forever. Run `podman healthcheck run pawtrace_postgres_1`
  once and the app starts.
- **Image format.** Podman builds OCI images by default, which drop the Dockerfile's
  `HEALTHCHECK`. The Compose file repeats the check, so `podman compose` does not need it. To
  build the image yourself, pass `--format docker`:

  ```sh
  podman build --format docker -f demo/pawtrace/docker/Dockerfile -t pawtrace-web .
  ```

- **Rootless works.** The ports are above 1024 and bound to `127.0.0.1`.

Checked on 2026-12-05 with Podman 4.9.3 and podman-compose 1.6.0: the app seeded Postgres,
the pages and `/_triad` answered, and `make events COMPOSE="podman compose"` worked. As with
Docker, that machine could not reach the Alpine package mirror, so the image was made from the
Dockerfile's runtime stage around a binary built outside the container.

## Terraform and Ministack

**Not built yet for Pawtrace.** [Ministack](https://github.com/ministackorg/ministack)
emulates AWS on your machine. It covers ECS, ECR, RDS, load balancers, IAM, Secrets Manager
and CloudWatch Logs, and with a Docker socket it runs real task containers and a real
Postgres. Applying the AWS Terraform to Ministack would be a free rehearsal of a deploy, but
no Terraform for Pawtrace exists yet.

What exists today is [examples/local-ministack](../../examples/local-ministack), which runs
`bank-server`'s S3 and SQS calls against Ministack. Pawtrace uses neither.

## AWS with Terraform

**Not built yet for Pawtrace.** [examples/aws-deploy](../../examples/aws-deploy) is Terraform
for `bank-server`: ECS Fargate behind a load balancer, RDS PostgreSQL, SQS and S3. It has
never been applied to a real AWS account. It cannot run Pawtrace unchanged:

- it expects the app on port 8080 and creates an SQS queue and an S3 bucket Pawtrace does not
  use;
- its database URL verifies TLS with the RDS certificate bundle, which the Pawtrace image
  does not include;
- the Pawtrace image keeps `/_triad` and the gallery, which have no login, so a public deploy
  must build with `PROFILE=release` or put authentication in front.

## Ask the model

The model binary answers questions about the domain without reading the code:

```sh
cargo triad -p pawtrace-triad describe --json --no-schemas
cargo triad -p pawtrace-triad check --json --strict
cargo triad -p pawtrace-triad query scenarios_for Order.Place
```

## Tests

```sh
cargo test -p pawtrace -p pawtrace-web            # domain, components, pages
demo/pawtrace/pawtrace-web/e2e/run.sh            # the browser suite
```

With `TRIAD_TEST_DATABASE_URL` set, the Postgres test runs too. Details in
[pawtrace-web/README.md](pawtrace-web/README.md#tests).
