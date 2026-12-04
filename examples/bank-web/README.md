# bank-web

The bank example as a server-rendered web app, built with
[`triad-rs-web`](../../crates/triad-web) (Axum + Maud + Datastar).

```bash
cargo run -p bank-web
```

Open <http://127.0.0.1:3000>, then **Open a new account**. Open the same account page in a
second window. A deposit in one window shows in both.

| Path | What it is |
|---|---|
| `src/features/accounts/mod.rs` | The feature: routes, the states the form check renders |
| `src/features/accounts/views.rs` | Maud templates over `bank::Account`; amounts shown as `bank::Money` |
| `src/layout.rs` | The page shell and the home page |
| `tests/web.rs` | The form contract test and the open → deposit → withdraw flow |
| `e2e/smoke.mjs` | Two real browser windows, run by hand (needs Playwright) |

The JSON API is mounted under `/api/accounts`. Debug builds also serve the dev dashboard at
`/_triad`.

Browser smoke test, with the server running on port 3000:

```bash
node examples/bank-web/e2e/smoke.mjs http://127.0.0.1:3000
```
