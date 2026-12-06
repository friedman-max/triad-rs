# Unreleased (0.2.0)

This page is what is on `main` and not on crates.io. The [quickstart](quickstart.md) is the path that builds from the published 0.1.0 crates.

Checked on 2026-12-04 against `main`. The repository is private, so the git commands need read access. `cargo install --git` builds the current `main`, not a pinned commit.

## Install the tool and the libraries from git

```sh
cargo install --git https://github.com/justhamade/triad-rs cargo-triad
cargo triad new my-app --git https://github.com/justhamade/triad-rs
cd my-app
cargo triad check
cargo triad add aggregate Invoice
cargo triad check --strict
```

`check` prints `6 scenarios, 0 failed, PASS` before `add`, and `9 scenarios, 0 failed, PASS` after it.

`cargo triad new` with no `--git` pins `version = "=0.2.0"`. That version is not on crates.io, and `check` exits 2.

A project pinned to `triad-rs-core` 0.1.0 cannot use `add`, even with this binary. The command writes `src/invoice.rs`, then the build exits 101: `cannot find derive macro 'Variants'`. `--with`, OpenAPI and `mcp` need the 0.2.0 libraries too.

On the published 0.1.0 tool, `cargo triad add aggregate Invoice` exits 2. The first line is:

```text
error: unknown command `add`
```

## What this tree adds

| Command or feature | Notes |
|---|---|
| `new --version`, `new --with http\|web`, `add`, `dev`, `--workspace` | `cargo-triad` in this tree. `add` uses `Variants` and `DomainError` |
| Supply-chain files from `new` | `deny.toml`, `SECURITY.md`, Dependabot and GitHub Actions. Pull requests check licenses, bans and sources. A push to the default branch also checks RustSec advisories. The generated README has the commands |
| `describe --openapi`, `describe --mermaid`, `check --against`, `mcp` | the per-app `triad` binary |
| Declared projections and queries | `Lifecycle::Background` and `OnRequest`. `Inline` is refused. A version rebuild returns `503 triad.projection_rebuilding`. In-place table changes need `TRIAD_PROJECTION_AUTO_MIGRATE=1`. `check --against` uses that same switch. Each batch is a `triad.projection` span. `ProjectionRunner::stale_versions` lists leftover versions |
| Live queries | `QueryDecl::live()` then `WebApp::live_query`. The page is `GET {route}/live`. A wake re-runs the query and pushes SSE. Not a row delta |
| Web shutdown | `WebApp::shutdown_handle` and `triad_web::shutdown_signal`. The first Ctrl-C closes live streams so `serve` can return. A second signal exits. Default grace is 25 seconds |
| The event log | No global lock. A reader waits at a gap and skips it only when Postgres can prove the position is empty. The write benchmark has not been re-run since the lock was removed. `LogRecord::recorded_at_ms` is when the row was stored. `list_streams` is a keyset on stream id, `read_filtered`, `log_histogram` and `projection_rows_page` page the dev dashboard. A filtered page stops at an open hole, and a stream page names that hole (`waiting_at`) instead of replaying the stream. A live tail closes after two quiet minutes, and eight tails is the cap |
| Dev dashboard explorer | `/_triad/x` is server-rendered (Maud, Datastar). Streams, queries, projection rows, the log, the events feed and a causation trace are deep links. Pickers come from the catalog and the store |
| Dev dashboard redesign | `/_triad` itself is a hash-routed explorer over JSON: streams, a stream timeline, an event page, Log and Events with facets, a histogram and a live tail that stops after two quiet minutes, Trace, Queries and Projection rows (keyset pages). Light and dark themes. New routes `GET /_triad/streams` and `GET /_triad/projections/{name}/rows`. `/_triad/x` stays beside it, and its Try links open the `/_triad` composer |
| `triad-rs-web` | not published. `new --with web --git` the URL above |
| Self-contained blocks | `triad_core::blocks`: aggregate, command, event, projection, query, process. `triad_http::endpoint` for health and other odd routes. `examples/bank` is written this way. `triad test` runs the behaviors (same gate as `check`). [ADR 0005](adr/0005-self-contained-ddd-blocks.md) |

`cargo triad new my-api --with http --git https://github.com/justhamade/triad-rs` writes `src/bin/server.rs`. The published `triad-rs-http` 0.1.0 has `aggregate_routes`, not `Api`.

## Output this checkout prints

The blocks below are this repository's binary. `scripts/check-docs.sh` re-runs them. They are not what `cargo install cargo-triad` prints.

```console
$ cargo triad --version
cargo-triad 0.2.0
```

<!-- check-cwd: @tmp -->
```console
$ cargo triad new my-app
Created `my-app` in ./my-app (22 files; triad-core and triad-cli from crates.io =0.2.0).

Next:
  cd my-app
  cargo triad check
  cargo triad describe
```

That project does not build: crates.io has no `0.2.0`. `cargo triad new my-app --version 0.1.0` writes the pins the [quickstart](quickstart.md) uses by hand, and `check` then passes. Do not run `add` in that project.

<!-- check-cwd: @my-app -->
```console
$ cargo triad check
6 scenarios, 0 failed, PASS
```

<!-- check-cwd: @my-app -->
```console
$ cargo triad describe
my-app (fnv1a64:4765d08b0319e4b3)
- Task [state_stored]: A to-do task that can be completed.
    commands: Create, Complete
    events:   Created, Completed
scenario coverage: 2/2
```

<!-- check-cwd: @my-app -->
```console
$ cargo triad query uncovered_commands
[]
```
