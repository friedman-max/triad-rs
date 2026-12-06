# Web UI: server-rendered pages where forms are commands

`triad-rs-web` puts a UI on a triad app without adding a JSON API or keeping state in the
browser:

- **Views** are [Maud](https://maud.lambda.xyz) templates over your aggregate's state.
- **Forms** are commands. They post with [Datastar](https://data-star.dev). The server decodes
  them with the command's JSON Schema from the catalog and runs them through the `Runtime`.
- **Every open page updates live** over server-sent events (SSE), whichever window or process
  made the change.

The crate **works today in this repository** (see [status.md](status.md)). It is **unreleased (0.2.0)**: `triad-rs-web` is not on crates.io, and `cargo triad new --with web` is not in the published tool. Why this design: [ADR 0001](adr/0001-web-adapter-axum-maud-datastar.md).

## In 5 minutes

Unreleased (0.2.0). The tool and the libraries both come from git ([unreleased.md](unreleased.md)). The repository is private.

```sh
cargo install --git https://github.com/justhamade/triad-rs cargo-triad
cargo triad new my-app --with web --git https://github.com/justhamade/triad-rs
cd my-app
cargo run --bin web          # then open http://127.0.0.1:3000/tasks/new
```

Create a task, then open the same URL in a second window. Click **Mark done** in one window and
both windows update.

`--with web` against `version = "=0.1.0"` does not work: 0.1.0 has no `triad-rs-web`. `cargo triad dev` below is the same unreleased tool.

Keep the gate and the app running while you edit:

```sh
cargo triad dev              # gate on every save, restarts the web app; open pages reload
```

## What you get

```text
src/
  lib.rs                       the domain (pure, unchanged)
  bin/triad.rs                 the model binary (describe, check, query)
  bin/web/
    main.rs                    the web app, plus the form check test
    app.css                    your styles
    features/
      tasks/
        mod.rs                 the Feature: routes, auth, example states
        views.rs               Maud templates over `Task`
```

Each folder under `features/` is one aggregate's UI. The same team owns the aggregate and its
folder.

## A view

A view takes a `View` (the id, the state and the version) and returns markup. The forms it
renders are the commands a user can send from that state:

```rust
use triad_web::prelude::*;
use my_app::{Status, Task};

pub fn task(view: View<'_, Task>) -> Markup {
    match view.state.status {
        Status::New => {
            let create = CommandForm::new::<Task>(view.id, "Create");
            html! {
                (create.render(html! {
                    label { "Title" input name="title" required maxlength="200"; }
                    button data-attr:disabled=(busy(&create)) { "Create task" }
                }))
            }
        }
        Status::Open => {
            let complete = CommandForm::new::<Task>(view.id, "Complete");
            html! {
                h2 { (view.state.title) }
                (complete.render(html! { button { "Mark done" } }))
            }
        }
        Status::Done => html! { h2 { s { (view.state.title) } } p { "Done." } },
    }
}
```

- **Input names are the command's field names.** `Create { title }` takes `input name="title"`.
  Numbers and booleans are converted using the schema. An empty optional field is `null`. An
  unchecked checkbox is `false`.
- **A command with no fields** (`Complete`) is a form with only a button.
- **Format values through the domain.** Add a method or a type to the domain crate and call it
  from the template, for example `bank::Money` (`(account.balance())` shows `$12.34`). Do not do
  arithmetic in a template.
- **`busy(&form)`** is a signal that is `true` while that form's request is in flight. Use it to
  disable the button.
- With `#[derive(Variants)]` on the command enum, write `TaskCommand::CREATE` instead of
  `"Create"`. A typo then fails to compile.

The crate that writes templates lists `maud = "0.27"` in its `[dependencies]`, because `html!`
expands to `extern crate maud`. `cargo triad doctor` checks this.

## A feature

```rust
use triad_runtime::Store;
use triad_web::Feature;

pub fn feature<S: Store + 'static>() -> Feature<Task, S> {
    Feature::new(views::task)
        .example("new", Task::default())
        .example("open", Task { status: Status::Open, title: "Write a scenario".into(), completed_at_ms: None })
}
```

| Route | What it does |
|---|---|
| `GET /tasks/{id}` | The page: your view inside a live region. `.page(...)` replaces the layout around it |
| `GET /tasks/{id}/live` | SSE. It sends the view again after every change to this task |
| `POST /tasks/{id}/commands/{Variant}` | Decodes the form, runs the command, patches the page |

A block command also has its own JSON route, for example `POST /accounts/{id}/withdraw`, whose body is the command struct rather than `{"Withdraw": {..}}`. The form above does not use that route: it still posts the fields to `POST /accounts/{id}/commands/Withdraw`. Both call the same `decide`. The generic `POST /accounts/{id}/commands` route stays for clients that send the tagged envelope.

`.at("/todo")` mounts the feature under another path. Forms then use
`CommandForm::new::<Task>(id, "Create").at("/todo")`.

## More than one view of an aggregate

A page often shows one aggregate in several places, for example a cart badge in the header
and the cart itself. `Feature::view(name, f)` adds a named view next to the main one:

```rust
Feature::new(views::cart)
    .view("badge", views::badge)
    .example("empty", Cart::default())
```

| Piece | What it does |
|---|---|
| `live_view::<A>(base, id, view, version, markup)` | Puts a view on a page you render yourself, kept live at `GET {base}/{id}/live?view={name}` |
| `view_frame::<A>(id, view, version, markup)` | The same frame with no stream. The view changes only when a form asks for it back |
| `named_view_id::<A>(id, view)` | The frame's element id (`cart-c1--badge`) |
| `CommandForm::view(name)` | The form gets that named view back instead of the main one. Use it for a form outside the view it changes, such as "Add to cart" on a product page |
| `CommandForm::instance(name)` | Separates forms for the same command on one page (a "Remove" button on every cart line). Each gets its own element id, error slot and idempotency key |

Each `live_view` keeps one SSE connection open. Over HTTP/1.1 a browser allows six
connections per site, so a page with many views should use `view_frame` for the views that
only their own forms change. `demo/pawtrace` follows this rule: the order page keeps the
order's actions live and renders the rest as frames.

A form can also create a record that is not on the page yet. Give it a fresh id, ask for
a view (say `created`), and embed an empty `view_frame` of that view for the same id. The
answer fills the frame in.

A field whose schema is a `oneOf` of string constants becomes a `<select>`. This is how a
unit enum with doc comments on its variants comes through `schemars`. A `null` member makes
the choice optional.

## The app

```rust
let runtime = Arc::new(Runtime::new(&my_app::app(), MemoryStore::new()).with_state_cache(10_000));
let app = WebApp::new(runtime)
    .stylesheet(include_str!("app.css"))       // served at a content-hashed URL
    .feature(features::tasks::feature())
    .merge(other_routes)                        // your home page, or a triad-http Api under /api
    .build();
axum::serve(listener, app).await
```

`WebApp::build` also serves `/_triad/web/*`:

- the Datastar bundle (version 1.0.4, MIT, checked against its SHA-256 in a test), cached
  forever and gzipped;
- the base styles;
- in debug builds, the auto-reload script.

Nothing is loaded from a CDN.

`.favicon(include_bytes!("favicon.svg"), include_bytes!("favicon.ico"))` adds an icon: `page`
links the SVG at a content-hashed URL and the `.ico` at `/favicon.ico`. Without it, pages declare
an empty icon and `/favicon.ico` is not a route.

Swap `MemoryStore` for `PostgresStore` and nothing else changes. Live updates then use Postgres
`LISTEN`/`NOTIFY`, so a command run by another server process, or by a worker, shows on every
open page.

## What the user sees

| Outcome | On the page |
|---|---|
| Success | The view is replaced with the new state. The form clears and gets a new idempotency key |
| Double click | The second request carries the same key, so the command runs once |
| Domain error (`decide` said no) | The error's message (its `Display`) appears under the form. Debug builds add the code and the hint from the declaration |
| The form does not match the command | Release builds show "This form could not be sent. Reload the page and try again." Debug builds say which field is wrong and suggest a fix (`did you mean amount_cents?`) |
| Two writers at the same moment | The command is retried. If it still conflicts, the form says so |
| Store down, or a bug | A generic message. The details go to the server log |

Every command response is `200 text/event-stream`. Datastar applies only 200 responses.

## The form check

A form is a contract with the command it sends. `WebApp::assert_forms()` renders every
feature's view in every `example` state and checks each form against the catalog:

- the command exists;
- every input is a field of the command;
- every required field has an input.

`cargo triad new --with web` puts it in a test:

```rust
#[test]
fn every_form_matches_the_model() {
    super::web(runtime).assert_forms();
}
```

Rename `title` to `heading` in `TaskCommand::Create`:

- the compiler finds every Rust use;
- `cargo test` finds the form:

```text
1 form(s) do not match the model:
  - Task example `new`: form for Task.Create: input `title` is not a field of Task.Create, and required field `heading` has no input; was `title` renamed to `heading`?
```

Add an `example` for each state that shows different forms. A form that no example renders
is not checked.

`triad_web::check_forms(catalog, label, html)` checks markup you render some other way.

## Live updates

One task per `WebApp` follows the store's global log (`Store::read_all`, woken by
`Store::changes`). For each changed aggregate that someone is watching, it renders the view
once and sends it to every open page for that aggregate. A page holds one SSE connection per
live view. That connection is:

- gzipped, with a flush after every event;
- sent with `x-accel-buffering: no`, so proxies pass events straight through;
- kept open with a comment every 15 s.

Datastar reconnects after a drop, and the first event after a reconnect is the current view.

Unreleased (0.2.0), same as the rest of this crate. That connection does not end while the tab is open. `axum::serve` waits for every connection
on shutdown, so a future that only listens for Ctrl-C never finishes, and a second Ctrl-C
does nothing because the first one already fired. Take `WebApp::shutdown_handle` and pass
`triad_web::shutdown_signal` to `with_graceful_shutdown` (as `examples/bank-web` and
`cargo triad new --with web` do). The first Ctrl-C or SIGTERM closes every live stream,
including the dev reload stream, and `serve` then returns. The process exits 0 once `main`
returns.

`shutdown_signal` may still end the process itself. A second Ctrl-C or SIGTERM exits
immediately (status 130 after SIGINT, 143 after SIGTERM). If connections or later cleanup
are still running when the grace elapses, it exits with the code of the first signal. The
grace starts when that signal arrives, so work `main` does after `serve` returns (flushing
a relay, closing a pool) counts against the same budget. The default is 25 seconds
(`shutdown_signal_for` takes another duration). On Windows only Ctrl-C is handled.

A store with no global log (`read_all` not implemented) serves pages and forms, but they are
not live. A warning is logged.

A lost `triad.conflict` replaces the view with the state that was saved. The values just
typed are discarded. If that state still shows the form, the message goes in the form's
error slot. If the form is gone, the message is placed at the top of the view.

## Live queries

Unreleased (0.2.0). Not on crates.io. A declared query marked `.live()` can push its answer the same way. The page renders
[`query_host`](../crates/triad-web/src/lib.rs) for the query's route plus `/live`. One task per
app wakes on `Store::changes` — a log append, and again when a projection batch commits —
re-runs `Runtime::query`, and sends the markup through the same SSE writer. The wake is not a
row. If one is missed, or two arrive as one, the next run reads the rows as they are now, so
the page ends current. A reconnect's first event is that current answer.

The same `WebApp::shutdown_handle` that ends a live view ends a live query. The first Ctrl-C
or SIGTERM closes both, so an open balance tab does not keep `serve` running.

`examples/bank-web` draws the account balance from the `Balance` query this way, and runs a
`ProjectionRunner` so the row exists. The forms on the same page stay the aggregate's live view.

```rust
WebApp::new(runtime).live_query_rendered(
    QueryRoute::new("Balance"),
    |element_id, _params, result| {
        let text = result
            .as_ref()
            .map(|row| row.to_string())
            .unwrap_or_default();
        html! { div id=(element_id) { (text) } }
    },
);
```

`QueryDecl::live()` records that the query can be subscribed to. The route exists only after
`WebApp::live_query` or `live_query_rendered`. Those take a [`QueryRoute`](../crates/triad-http/src/api.rs),
so `authorize` and `scope` run on every connection before the subscription is keyed. The element
id comes from `query_element_id`, and the path from `live_query_path`. A parameter the query
does not declare is rejected.

## Security

- **Content-Security-Policy** on every response. Scripts come only from this origin. It allows
  `'unsafe-eval'`, which Datastar needs to evaluate `data-*` expressions. The full value is
  `triad_web::CONTENT_SECURITY_POLICY`.
- **CSRF check:** a POST must carry `Datastar-Request: true`, which a cross-site `<form>`
  cannot send. When an `Origin` header is present, it must match `Host`. Other requests get
  403.
- **Authentication** is a hook, as in triad-http:
  - `Feature::authorize(|headers| -> Result<Ctx, Denied>)` builds the `Ctx` from your session;
  - `Feature::map_id` scopes ids to the signed-in tenant.

  The default reads the unauthenticated `x-actor` header.
- Templates escape every value. `PreEscaped` is the only way around that; keep it for markup
  you control.

## Component gallery

A component is a plain function from a typed props struct to `Markup`. Its examples sit next to
it, and a `Gallery` lists the components. Debug builds serve it at `/_triad/components`, and the
`/_triad` dashboard shows a **Components** tab when it is there. Release builds mount nothing.

```rust
use triad_web::gallery::{Component, Gallery};

pub fn component() -> Component<BadgeProps> {
    Component::new("badge", badge)
        .group("Base")
        .notes("Short status text. Pair the colour with words.")
        .example("ok", BadgeProps { label: "In stock".into(), tone: Tone::Ok })
        .example("warn", BadgeProps { label: "Low stock".into(), tone: Tone::Warn })
}

WebApp::new(runtime).gallery(Gallery::new().component(component()))
```

Each component page renders every example in its own `<iframe>`. That gives real media queries
and no style leaks. The page also has:

- a props panel whose controls come from the props' JSON Schema, so the server renders the
  component again on every change;
- light and dark themes, and mobile, tablet and desktop widths;
- a Rust usage snippet and the notes.

The props derive `Serialize`, `Deserialize`, `JsonSchema`, `Debug` and `Clone`.

The same declarations drive tests:

- `Gallery::examples()` renders every example for `insta` snapshots (`snapshot_name()`,
  `pretty()`);
- `Gallery::frame_html(..)` returns the exact document a browser loads, for page-weight and
  accessibility checks.

`cargo triad add component <name>` writes a component with two examples and a snapshot test
([cli.md](cli.md#cargo-triad-add-component)).

Fonts and images go through `WebApp::asset(path, bytes, content_type)`, which caches them for a
year. Put a version in the path. Pages, JSON and problem+json are gzipped when the browser accepts
it.

## Teaching pages

A page that explains how the app works should show the app's own code, so it cannot drift
from what runs. `triad_web::teach` does that in three parts:

- `region(src, name)` takes the code between `// region: name` and `// endregion`, the markers
  rust-analyzer folds on, and removes the indentation they share;
- `rust(code)` highlights it as `Markup` with `<span class="hl-…">` (keywords `hl-k`, strings
  `hl-s`, comments `hl-c`, numbers `hl-n`, types `hl-t`, functions `hl-f`, macros `hl-m`,
  attributes `hl-a`, lifetimes `hl-l`); you style the classes;
- `flow(id, stages)` draws the request → command → decide → log → processes and projections →
  queries → live pages diagram with some stages highlighted. Copy `FLOW_CSS` into your stylesheet
  and set the `--flow-*` colors.

```rust
use triad_web::teach;

const CART: &str = include_str!("../../domain/src/cart.rs");

let code = teach::region(CART, "add-item").expect("cart.rs marks `add-item`");
html! {
    pre { code { (teach::rust(&code)) } }
    (teach::flow("add-item", &[teach::Stage::Decide, teach::Stage::Log]))
}
```

Add a test that every region the page names is found, so moving or renaming the code fails the
build instead of leaving the page wrong. Mount teaching pages in debug builds only. The dev
dashboard's Guide is one walkthrough at `/_triad/x/guide`. `Api::walkthrough` points that entry
at the app's own page, and `Api::dashboard_link` adds a nav link only for a path the app has.
`/_triad#guide` and `/_triad#tour` redirect there. The component gallery is still framed: send
`FRAMEABLE_CONTENT_SECURITY_POLICY` on `/_triad/components`, because the default policy forbids
framing.

Pawtrace's walkthrough is the worked example: `demo/pawtrace/pawtrace-web/src/tour.rs` serves
`/_triad/tour` (the guide, then the journeys) under `triad_http::explorer_banner`: the same
header and `Explorer / Tour` breadcrumbs as every other `/_triad` page, not the shop header.

## Writing your own events

`triad_web::sse` writes Datastar's `datastar-patch-elements` and `datastar-patch-signals`
events, for streams you build yourself:

```rust
use triad_web::sse::{Mode, PatchElements};

let event = PatchElements::new("<li>new</li>").selector("#list").mode(Mode::Append).to_event();
```

Signals are for UI state only (an open panel, a preview). Domain data travels as HTML.

## Example

[`examples/bank-web`](../examples/bank-web) is an account page with a live balance. It has
deposit and withdraw forms, and amounts are formatted by `bank::Money`. Its tests cover:

- the form check;
- open → deposit → overdraft → rejected withdrawal;
- the JSON API and dev dashboard mounted next to it. The dashboard (`/_triad`) and its
  server-rendered explorer (`/_triad/x`) list streams, projection rows and the log without
  asking for an id you could not have known. Query Run and command Try still go through the
  application's route, so `authorize` and `scope` apply.

`e2e/smoke.mjs` drives two real browser windows.

```sh
cargo run -p bank-web        # http://127.0.0.1:3000
```

## Limits

- **Lists:** a list page reads a projection ([patterns.md](patterns.md)). It does not load
  every aggregate. `Feature` covers one aggregate per page; render list pages with `page(...)`
  in your own route.
- **Field types:** nested objects and lists cannot come from a form. Split them into simple
  fields or separate commands.
- **Uploads:** multipart forms are refused with a clear message.
- **Not built yet:** time travel in the dev dashboard and `cargo triad query ui_for` are
  planned.
- **Load:** round-trip and live-update numbers under load are still to be measured.
