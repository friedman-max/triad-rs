# bank-web

The bank example as a server-rendered web app, built with
[`triad-rs-web`](../../crates/triad-web) (Axum + Maud + Datastar).

```bash
cargo run -p bank-web
```

Open <http://127.0.0.1:3000>, then **Open a new account**. Open the same account page in a
second window. A deposit in one window shows in both. Nothing else to install: the store is in
memory unless `DATABASE_URL` names a Postgres database (migrations run at start).

| Variable | Meaning | Default |
|---|---|---|
| `PORT` | Port on 127.0.0.1 | `3000` |
| `DATABASE_URL` | Postgres URL; unset = in-memory store, lost on restart | unset |
| `TRIAD_STATE_CACHE` | Aggregate states kept in memory; `0` turns the cache off | `10000` |

| Path | What it is |
|---|---|
| `src/features/accounts/mod.rs` | The feature: routes, the states the form check renders |
| `src/features/accounts/views.rs` | Maud templates over `bank::Account`; amounts shown as `bank::Money` |
| `src/layout.rs` | The page shell and the home page |
| `tests/web.rs` | The form contract test and the open → deposit → withdraw flow |
| `tests/browser.rs` | Runs the browser suite (ignored by default) |
| `e2e/*.test.js` | Playwright in headless Chromium: two windows, a deposit, a business error, one live stream per tab |
| `e2e/bench.sh` | Round trips and fan-out to N tabs, state cache on and off ([web.md](../../docs/web.md#measured)) |

The JSON API is mounted under `/api/accounts`. Debug builds also serve the dev dashboard at
`/_triad`.

## The compiler checks the templates

The templates use `bank`'s types, not strings. Renaming `Account::overdraft_limit` to
`overdraft` and the state field `overdraft_limit_cents` to `overdraft_cents` in `bank` (checked
by hand on 2026-12-06) stops `cargo check -p bank-web` with:

```text
error[E0599]: no method named `overdraft_limit` found for reference `&Account` in the current scope
  --> examples/bank-web/src/features/accounts/views.rs:19:47
help: there is a method `overdraft` with a similar name
error[E0560]: struct `Account` has no field named `overdraft_limit_cents`
  --> examples/bank-web/src/features/accounts/mod.rs:21:17
help: a field with a similar name exists
```

A renamed *command* field is not a Rust error, because a form names its inputs in HTML. The
form contract test (`every_form_matches_the_catalog` in `tests/web.rs`) catches that one and
suggests the new name.

## Browser tests

Node 20+ and Playwright's Chromium, once per machine:

```bash
cd examples/bank-web/e2e && npm ci && npx playwright install chromium && cd -
```

Then either command builds the server, starts it on a free port, runs the suite and stops it:

```bash
examples/bank-web/e2e/run.sh
cargo test -p bank-web --test browser -- --ignored
```

Each window records a video and a Playwright trace into `$BANK_WEB_ARTIFACTS` (default
`<tmp>/bank-web-artifacts`); open a trace with `npx playwright show-trace trace-1.zip`. CI runs
the same suite in the check workflow's `bank-web-e2e` job and uploads that folder.

Measurements, release build, in-memory store and optionally Postgres (use a throwaway database
or schema; the bench writes `bench-*` accounts):

```bash
examples/bank-web/e2e/bench.sh
BENCH_DATABASE_URL='postgres://triad:triad@localhost:5432/triad?options=-csearch_path%3Dbench' \
  examples/bank-web/e2e/bench.sh
```
