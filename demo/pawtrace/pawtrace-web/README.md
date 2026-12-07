# Pawtrace web

Pawtrace is a pet shop and its back office, built on `triad-rs-web`. Every page is rendered on
the server with Maud, and the only JavaScript in the browser is Datastar. The domain lives in
[`../pawtrace`](../pawtrace). The plan, and what changed while it was built, are in
[PORT_PLAN.md](../PORT_PLAN.md).

## Run it

```bash
cargo run -p pawtrace-web
```

Open <http://127.0.0.1:3000>. The store is in memory and comes seeded with a month of orders.
Set `PAWTRACE_SEED=0` to start empty, and `PORT` to choose another port.

### On Postgres

Set `DATABASE_URL` and the same binary keeps everything in Postgres: the event log, the
projections' read tables and checkpoints, and the process driver's checkpoint.

```bash
createdb pawtrace
DATABASE_URL=postgres://localhost/pawtrace cargo run -p pawtrace-web
```

The first start runs the store's migrations and seeds a month of history, about 1,000 events,
through the same commands the pages send. Later starts find the events and seed nothing. To
start over, drop and create the database.

### With Docker

[`../docker`](../docker) runs Postgres and the app together:

```bash
cd demo/pawtrace/docker
make up
```

`make events` counts the stored events per aggregate, `make psql` opens the database, and
`make reseed` deletes the database and seeds a fresh month. The image keeps `/_triad` and the
component gallery; see [`../docker/README.md`](../docker/README.md).

### See the events

Every event is a row in `triad_log`, in the order it was written:

```sql
select position, aggregate, stream_id, event_type, actor
from triad_log order by position desc limit 20;
```

`actor` is `Sam Rivera` for the seed and a process name (`process:checkout`, `process:stock`,
`process:restock`) for what the processes sent. The seed's dates are inside the payloads
(`at_ms`); `recorded_at` is when the row was written.

| Where | What |
|---|---|
| `/`, `/products`, `/products/{slug}` | The shop. Categories and products share `/products/{slug}`. `/c/{slug}` redirects there |
| `/cart`, `/checkout`, `/account`, `/account/orders`, `/account/orders/{id}`, `/account/addresses` | Cart, checkout and the account. `/orders/{id}` redirects to the account order |
| `/login`, `/signup`, `/login/forgot`, `/admin/login` | Sign-in pages. They do not use the shop or admin nav. `next` is a same-origin path |
| `/admin`, `/admin/orders`, `/admin/customers`, `/admin/payments`, `/admin/inventory`, `/admin/purchase-orders`, `/admin/suppliers`, `/admin/analytics`, `/admin/audit` | The back office. Filters and pages stay in the query string (`/admin/orders?status=Placed&page=2`) |
| `/_triad` | The dev dashboard (debug builds only). Its **Components** tab is the gallery at `/_triad/components`. The nav links to the shop and the back office |
| `/_triad/tour` | The walkthrough (debug builds only): the guide, then five journeys such as add to cart or a declined card, told beside the code that runs them, with a link to each journey's trace. It uses the explorer's own header and breadcrumbs (`Explorer / Tour`), the same component as `/_triad`. `/_triad#guide` and `/_triad#tour` open it |

Sign in at `/login` (shop) or `/admin/login` (staff). The seeded passwords are fake and are
listed in the [Pawtrace README](../README.md). At checkout, card `4242 4242 4242 4242` is
approved after a short delay, `4000 0000 0000 0002` is declined, and `4000 0000 0000 0003`
times out. The order page shows "Awaiting approval" until the provider answers. A
declined card cancels the order and reopens the cart so the shopper can retry. A timeout
cancels the order, releases the reserved stock and clears the cart.

## How it is built

- **Components:** in `src/components/`, one file per component. Each one is a typed props
  struct, a function that returns `Markup`, and named examples, all registered in the gallery.
  Pages are built only from these components.
- **Forms:** every form is a `CommandForm` posting to a triad command route. Validation lives
  in `decide`. A rejection comes back as a Datastar patch with the message beside the field.
- **Reads:** pages read declared queries over projections (`src/read.rs`). The parts that change
  on their own are live queries or live views, and they close on `WebApp::shutdown_handle`.
- **Processes:** checkout, stock, restock and merge are `Process` blocks in the domain.
  `src/driver.rs` runs their command intents in the web process.
- **Tour:** `src/tour.rs`. The code it shows is marked in its own file with `// region: tour-…`
  and `// endregion` and read with `include_str!` and `triad_web::teach`, never copied. Its tests
  fail if a named region is missing or empty, or if a marked region is not shown.
- **Styles:** design tokens and the stylesheet are `assets/tokens.css` and `assets/app.css`.
  Fonts are self-hosted (`assets/fonts`), icons are inline SVG, and charts are SVG rendered on
  the server. The shop and the back office both have light and dark themes. Motion follows the
  design and sits behind `prefers-reduced-motion: no-preference`, so nothing moves when motion
  is reduced.

## Tests

```bash
cargo test -p pawtrace-web
```

This runs the tests below. With `TRIAD_TEST_DATABASE_URL` set, `tests/postgres.rs` also seeds a
database of its own (the role needs `CREATEDB`), checks that a second seed writes nothing, and
renders the pages from it. To run the browser suite on Postgres, give `e2e/run.sh` a
`DATABASE_URL` that points at an empty database.

This runs:

- an `insta` snapshot for every gallery example (`tests/components.rs`);
- one test per page, shop and back office (`tests/shop.rs`, `tests/admin.rs`), which renders the
  page, posts its forms and checks the page weight. Each page must stay under 50 KB of gzipped
  HTML plus CSS.

The browser suite runs separately with Playwright and Chromium:

```bash
demo/pawtrace/pawtrace-web/e2e/run.sh
```

It builds the server, starts it on a free port with a fresh seed, and runs `e2e/*.test.js`:

- axe on every gallery component page and example frame, and on every shop and back office
  page, in light and dark;
- the interactive paths: the cart, approved and declined checkout, stock limits, the theme
  toggle, a phone layout, sorting and filtering tables in place, the panels that load as they
  scroll in, live KPIs, shipping, notes and follow-ups, prices, purchase orders and suppliers;
- catalog creation, variants, receiving, editing, adjustments, archiving, live shop updates
  and conflicting price edits (`catalog.test.js`). See the [catalog guide](../README.md#catalog-and-inventory-back-office).

Pass a file name to run one file, for example `run.sh admin.test.js`. It needs Node 22 and
Playwright with Chromium. axe-core is installed from `e2e/package-lock.json` on the first run.
