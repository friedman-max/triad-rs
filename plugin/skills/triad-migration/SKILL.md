---
name: triad-migration
description: Use when the user wants to move an existing service to triad-rs: migrate, port, rewrite or strangle a CRUD/Postgres service, an Axum or Actix app, a TypeScript/Node service or a monolith; inventory endpoints and tables, pick a bounded context, write characterization scenarios, backfill events, run side by side, cut over or roll back.
---

# Migrating an existing system to triad-rs

Full guide: `docs/migration.md`. Procedure for the agent, one **bounded context at a time**, legacy system still running.

## Rules

- **Never modify the legacy system.** Read its files; do not edit, delete or write to them, and never run destructive commands or writes against its databases, queues or services. Ask before any request that could change state there.
- Mark something migrated only with fresh evidence from this session (`cargo triad check --json --strict` exit 0, a clean diff run).
- **No tooling exists** for importing code or schemas, recording and replaying traffic, upcasting events or snapshots, process managers, or projections. Do not call or invent them; do that work by hand and say so. Planned items are listed in `docs/status.md`.
- One writer per fact: never let two systems write the same data.
- Ask one decision at a time; record decisions in `migration/PLAN.md` in the new project.
- **Never write inside the legacy repository or directory.** Before anything else, ask for a working directory outside it (and outside any Cargo workspace), run `cargo triad new <context>` there, and put INVENTORY/PLAN/scenarios in the new project. Refuse to scaffold if the current directory is inside the legacy checkout or its git repository.

## Workflow

0. **Set up outside the legacy tree.** Agree the project name and directory; check `cargo triad --version` (install: `cargo install --git https://github.com/justhamade/triad-rs cargo-triad`; until merged to `main` add `--branch docs-examples`; if Cargo cannot authenticate, ask before running `gh auth setup-git`, which edits `~/.gitconfig`); run `cargo triad new <context>`.
1. **Inventory (read-only on legacy).** Endpoints (verb, path, shapes, status codes, callers), tables (columns, constraints, triggers, status columns), rules (handlers, ORM hooks, constraints, cron jobs), side effects (queues, email, webhooks), tests and traffic. List open questions. Write `migration/INVENTORY.md`.
2. **Propose bounded contexts** from the language used and tables that change together (see `triad-discovery`). Show a table: context, endpoints, tables, risk, dependencies, complexity. Recommend one first: low risk, high value, clearly bounded, mostly behaviour. Get a yes.
3. **Characterization scenarios first.** From real examples (tests, logs, rows before/after), write Given (events) / When (command) / Then (events or error) for each, including rejections. Name suspected defects `LEGACY BUG: ...` and ask whether to reproduce or fix; record the answer. Write a black-box diff script (legacy vs new) outside triad if a legacy instance can be run safely.
4. **Project.** Already created in step 0 for the first context; for another context run `cargo triad new <context>` again, in the same directory outside the legacy tree.
5. **Model it.** Endpoints that change something become commands (find the intent behind each `PUT`); validation becomes coded errors in `decide`; constraints and triggers become `Invariant`s; `updated_at` becomes `ctx.now_ms`; failure statuses become `ErrorDecl::http`. Load `triad-aggregate` and `triad-scenarios`. Small aggregates.
6. **Persistence.** Start `StateStored`. State in new tables (`triad-store-postgres`, seeded once through an anti-corruption layer) is the default. Over legacy tables needs a hand-written `Store` adapter (not provided). Use `EventSourced` only where history is valuable; backfill with one synthetic opening event per instance. The strict gate needs a command that emits it (`Import`, with a scenario), and that command is reachable over unauthenticated HTTP: make `decide` reject it unless `ctx.actor` is the migration actor behind an authenticating proxy, or backfill with a one-off `Store::append_events` job and accept the gate warning. Never rename or remove stored event variants (upcasting is planned).
7. **Verify.** Loop on `cargo triad check --json --strict` until it exits 0, then `cargo test`. `cargo triad query uncovered_commands` must print `[]`.
8. **Side by side, cut over, roll back.** Describe, do not perform: routing layer by path or tenant; shadow reads and safe requests first (never shadow writes into the live new service: replay them against an isolated copy with the outbox relay off), then a small slice; the new service publishes nothing before cut-over; wire-shape translation (Triad uses `POST /{base}/{id}/commands` with tagged bodies and problem+json errors); outbox for downstream consumers; legacy write path disabled at cut-over; a written rollback plan with a time box. Do not deploy or change production routing unless the user asked for exactly that.

## By source

- **CRUD + Postgres:** split update endpoints into intent commands; statuses become states; expect 2 to 3 aggregates first.
- **Axum/Actix (Rust):** rules move from handlers into the domain crate (synchronous, no axum/tokio/sqlx). `triad_http::aggregate_routes` returns an axum `Router` that can be nested into an existing router (written, not yet run); Actix has no adapter. Keep the existing auth middleware (Triad has none).
- **TypeScript/Node:** either stay in TypeScript with the sibling TriadJS, or port one context to Rust behind the proxy and exchange only HTTP and events. TriadJS does not emit the shared catalog today.
- **Monolith:** make seams first, then strangle one context out at a time; do not start with the most entangled one.

## Done means (per context)

Inventory and plan written and approved; characterization scenarios present; `cargo triad check --json --strict` exits 0 and `cargo test` passes; the system-of-record decision and rollback plan written down; everything not built labelled **planned**.
