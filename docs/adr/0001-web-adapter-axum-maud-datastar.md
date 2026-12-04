# ADR 0001: Build the UI on the server (Axum + Maud + Datastar)

- **Status:** Accepted. Built in `crates/triad-web` and `examples/bank-web`; the guide is
  [web.md](../web.md), and [status.md](../status.md) lists what works today.
- **Date:** 2026-12-04

## Why

**The problem.** The usual web app has a JSON API in the middle: a backend team on one side, a
frontend team (React, TypeScript) on the other. Every feature is split in two. Types get written
twice, the browser keeps its own copy of the data that drifts out of sync, and every change needs a
handoff. Conway's law says the software ends up shaped like that split.

**The goal.** One person (or one AI agent) builds a whole feature, from the business rule to what
appears on screen, in one language. If a domain type changes, the Rust compiler points at every
screen that has to change.

**The options.**

| Option | What happens to the split |
|---|---|
| **1. The server renders the HTML** | **Removed.** The browser only shows HTML; it never holds the data |
| 2. A Rust app in the browser (WASM) using the same types | Still there, but type-safe |
| 3. Generated client code from a schema (e.g. Protobuf) | Still there, but generated |

Options 2 and 3 make the split safer. Only option 1 removes it, so **we choose option 1**.

## What

1. **The server builds every page.** Templates are written in Rust with **Maud**, using the real
   domain types (for example `bank::Account`). A renamed field or a new enum variant is a compile
   error in every template that uses it.
2. **Datastar updates the page.** A small JS library (about 10–15 KB) swaps in HTML sent by the
   server, and keeps a live connection (server-sent events) so a change made in one tab shows up
   in every other tab watching it.
3. **The browser sends forms, not JSON.** Each command is an HTML form. There's no JSON API and
   no extra layer of request types for the UI.
4. **Two new crates:**
   - `triad-rs-web`, in this repository: shared plumbing. It turns a form into a command, streams
     live updates and serves the JS and CSS from inside the binary. It depends on Maud, includes
     the Datastar JS file, and writes Datastar's events itself (see "Dependencies").
   - One web crate per app (for example `examples/bank-web`), organised by feature.
5. **The domain doesn't change.** Business rules stay in the pure domain crates. The web crate only
   turns forms into commands and data into HTML.

**What stays the same:** events are still stored as JSON in Postgres, the catalog stays JSON, and
`triad-http`'s JSON routes stay for outside integrations (see the open question below). None of
these is a boundary between teams.

## How

### One click, end to end

1. The user submits a form, for example "Deposit 25.00".
2. The form goes to `POST /accounts/{id}/commands/Deposit`.
3. `triad-rs-web` turns the form fields into `AccountCommand::Deposit` and runs it through the
   existing `Runtime`.
4. On success, the page's Maud view is rendered again and sent back. On a business error, the
   error's message appears next to the form. Debug builds also show its code and the hint
   declared in the catalog.
5. Every other browser watching that account gets the new HTML over its live connection.

### Where the code lives

```text
examples/bank-web/src/
  main.rs              starts the server
  lib.rs               mounts the features
  layout.rs            the page shell
  features/
    accounts/
      mod.rs           the Feature: routes, auth, example states for the form check
      views.rs         Maud templates using bank types
```

Live updates need no code per feature. One task per app follows the store's log and renders
each changed view again, once, for everyone watching it.

A feature is the aggregate in the domain crate plus one folder under `features/`, owned by the
same person.

### Dependencies: what we depend on, and what we include

| Piece | Decision | Why |
|---|---|---|
| **Maud** (`maud` 0.27, MIT OR Apache-2.0) | **Depend on it**, re-exported as `triad_web::maud` | It's a template compiler (a procedural macro). Copying it means maintaining an HTML parser. Apps write `html!` themselves, so a copy would give them a `Markup` type that doesn't work with other crates using Maud. Because `html!` expands to `extern crate maud`, an app lists `maud = "0.27"` too; Cargo resolves it to the version we tested, and `cargo triad doctor` checks it |
| **Datastar JS** (MIT) | **Include the file** in the repo, pinned, with its licence header, version and checksum | Served from inside the binary: no CDN, no third-party fetch at runtime, works offline |
| **Datastar Rust crate** (`datastar` 0.4.3) | **Don't use it; write our own** small module in `triad-rs-web` (roughly 150–250 lines) | It's pre-1.0 and still changing. Most of its ~3,000 lines are adapters for other frameworks and code for reading JSON signals, which we don't use. We only send one or two event types, tested against the pinned JS version |

Including code doesn't make it faster; the compiled program is the same. We include code only
when it's small, we use a fraction of it, and upstream keeps changing.

### Rules

- No JSON for our own UI: the web crate returns HTML and reads form fields.
- No business logic in the web crate.
- Templates use domain types directly and `match` on domain enums, so nothing is missed.
- Templates format values through domain types (for example a `Money` type with `Display`), never
  with arithmetic: `(total_cents / 100)` shows $12 for 1,299 cents.
- A test checks every form against the catalog: the command exists and the field names match.
- List pages read projections; they never load every aggregate one by one.

## Performance

We measured whether a faster data format would help (bank crate, release build):

| Step | Time |
|---|---|
| Decoding a command (JSON) | 0.05–0.1 µs |
| Decoding the same command (postcard, the fastest binary format tested) | 0.01–0.04 µs |
| Running one command on a stream with 1 event | 3 µs |
| Running one command on a stream with 20,000 events | 26 ms |

The data format makes almost no difference: it's a tiny part of a request, and the network takes
milliseconds anyway. What matters:

- **Cache aggregate state** so a page view doesn't replay every event. This is the big one.
- **Compress the live stream.** The standard axum compression skips it, so we add our own.
- **Use HTTP/2**, so live connections don't block other requests.

## Trade-offs

- **Security settings.** Datastar needs `'unsafe-eval'` in the Content Security Policy.
  State-changing requests must be protected against cross-site request forgery (a required header,
  an `Origin` check, `SameSite` cookies).
- **We own the Datastar event code.** Datastar's JS is at 1.0, but we write the server side
  ourselves (see "Dependencies"). When we upgrade the JS file, we check our events against it.
- **Not for everything.** Offline apps, canvas drawing or heavy editors don't suit server-rendered
  HTML (see "Later, if needed").
- **Server load.** Every click is a round trip, and every open tab holds a connection. This needs a
  place in capacity planning.

## Plan

The state cache came with the core work in issues #6 and #7. `Store::changes` (issue #8) tells the
web layer that the log moved: a watch channel in `MemoryStore`, `LISTEN`/`NOTIFY` in Postgres.

1. Done: build `triad-rs-web`, with forms to commands, live updates, embedded assets and
   compression.
2. Done: build `examples/bank-web` with one feature, an account page with a live balance.
3. Still to do: measure round trips and live updates under load (issue #3).
4. Done: add `cargo triad new --with web`. Each piece is marked "works today" in
   [status.md](../status.md).

## Later, if needed

Each of these gets its own ADR when a real feature needs it, not before.

- **A Rust app in the browser (option 2)** for offline use or a canvas. Our domain crates already
  compile to WebAssembly, so the browser could run the same business rules, with the server still
  checking every command.
- **Generated clients for outside teams (option 3).** The schema would be generated from the Rust
  types, so the domain crate stays the only place types are defined.

## Open question for the owner

Keep `triad-http`'s JSON routes (released in 0.1.0) for outside integrations such as webhooks,
curl and TriadJS? **Recommendation: yes**, but never use them for our own UI. Every request body is
a domain type described by the catalog, not a hand-written DTO.

## Alternatives considered

| Option | Why not |
|---|---|
| JSON API + React SPA | This is the split we're removing |
| htmx | Fine for simple swaps, but live updates need add-ons. A good fallback if Datastar stalls |
| Leptos or Dioxus | Needs a WebAssembly build and download, and duplicates the command layer we already have |
| Askama templates | Templates live in separate files, away from the feature's code |
| A binary format for requests | Measured above: saves almost nothing, and needs extra JS in the browser |

## References

- Datastar: [actions](https://data-star.dev/reference/actions),
  [backend requests](https://data-star.dev/guide/backend_requests),
  [security](https://data-star.dev/reference/security),
  [Rust crate](https://docs.rs/crate/datastar/latest) (not used; a reference for the event format)
- [Compressing SSE streams in axum](https://github.com/tokio-rs/axum/discussions/2728)
- [htmx 4.0.0](https://four.htmx.org/announcements/2026-08-28-htmx-4.0.0-is-released),
  [Leptos 0.8.0](https://github.com/leptos-rs/leptos/releases/tag/v0.8.0),
  [Dioxus server 0.7](https://docs.rs/crate/dioxus-server/0.7.10)
