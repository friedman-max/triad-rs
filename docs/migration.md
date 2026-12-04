# Migrating an existing system to triad-rs

You do not need a rewrite. This guide shows how to move an existing service to triad-rs **one bounded context at a time**, with the old system still running, and how to know each step is safe. It is modelled on the structure of Encore's [migration guide](https://encore.dev/docs/platform/migration/migrate-to-encore) (why incremental, which strategy, practical steps, integration patterns) and on its [agent migration playbook](https://encore.dev/agents/migrate.md) (inventory, units, order, one verified unit at a time).

**Read this first: what exists and what does not.**

- **Works today:** `cargo triad` (scaffold, `describe`, `check`, `query`), the model, scenarios and the gate; the async runtime with memory and Postgres stores (event-sourced and state-stored) and the transactional outbox; axum routes for an aggregate (`triad-http`).
- **Written, not yet run in this repository:** nesting `triad-http` routes into an existing axum router (it is an ordinary `axum::Router`; see Axum below). Nothing else on this page was executed against a real legacy system; the commands that are shown are the ones in the [quickstart](quickstart.md).
- **Planned, not built:** snapshots, a broker abstraction, and **any tool that reads an existing codebase or database and generates a model** (there is no importer, no `cargo triad migrate`, and no record-and-replay tool). Upcasters, projections and process managers exist; see [patterns.md](patterns.md) and [upgrading.md](upgrading.md). The inventory, the characterization scenarios and the comparison script are work you or your agent do, with the [`triad-migration`](../plugin/skills/triad-migration/SKILL.md) skill or `/triad-rs:migrate`.
- Authentication and authorization are not built. Keep yours in front.

## Why incremental

- **Lower risk.** A small change is easy to roll back. A big-bang rewrite is not.
- **Ship value sooner.** The first context you move already gets a model that is its own test suite, a coverage gate and a catalog an agent can query.
- **Learn on something small.** You find out how your domain maps to aggregates on one context before you bet the system on it.

## Choose your strategy

1. **Context by context (recommended).** Move one bounded context at a time. Old and new run side by side, split at the routing layer. This is the **strangler fig** pattern ([Fowler](https://martinfowler.com/bliki/StranglerFigApplication.html), [Azure Architecture Center](https://learn.microsoft.com/en-us/azure/architecture/patterns/strangler-fig)): the new system grows around the old one until the old one can be removed.
2. **Forklift (not available).** Encore can wrap a whole existing router in one catch-all handler and move everything at once. triad-rs has no equivalent, because the model must be written. The nearest honest thing is to proxy everything you have not moved to the legacy system, which is what strategy 1 does.

Where the two systems meet, put an **anti-corruption layer** ([pattern](https://learn.microsoft.com/en-us/azure/architecture/patterns/anti-corruption-layer)): a thin translation so legacy vocabulary and data shapes do not leak into the new model. Without it your new aggregates slowly acquire the old system's shape.

## The steps

### 1. Assess

Inventory the legacy system before choosing anything (an agent can do this read-only):

| Inventory | Look at |
|---|---|
| Endpoints | routes, verbs, request and response shapes, status codes, who calls them |
| Tables | columns, constraints, foreign keys, triggers, status columns, soft deletes |
| Rules | validation in handlers, ORM hooks, DB constraints, cron jobs, "never do X" comments |
| Side effects | emails, queues, webhooks, files, calls to other services |
| Tests and traffic | existing tests, access logs, a staging copy |

Mark what you do not understand as an open question; do not guess.

### 2. Pick one bounded context

Group what you found by the language it uses (see [discovery.md](discovery.md), Step 5) and by tables that change together. Prefer a context that is:

- **low risk, high value**: it hurts to change today, but a mistake is not catastrophic;
- **clearly bounded**: few foreign keys and calls into the rest of the system;
- **mostly behaviour**, not reports: reporting-heavy areas gain little from aggregates.

Write the choice and the exclusions down. Migrate the context's *writes* (commands) first; reads can keep hitting the legacy database for a long time.

### 3. Characterization scenarios first

Before writing the aggregate, record **what the legacy system does today**. Michael Feathers calls tests like this [characterization tests](https://michaelfeathers.silvrback.com/characterization-testing): they pin down actual behaviour, bugs included, so you can change the code with confidence.

1. Collect real examples: recorded requests and responses, rows before and after, test cases. Include the rejections, not only the successes.
2. Turn each into a scenario: **Given** the events that would have produced the prior state, **When** the command the request represents, **Then** the events or the error that resulted.
3. Name a scenario `LEGACY BUG: ...` when the old behaviour looks wrong. Decide, and record the decision, whether the new model reproduces it or fixes it (Encore's playbook asks the same question: reproduce exactly, or fix toward a contract).
4. Keep a second, **black-box** check outside Triad: a small script that sends the same requests to the legacy service and the new one and diffs the responses. Triad does not provide one.

### 4. Build the model beside the legacy code

Create the new project in a directory **outside** the legacy repository (and outside any Cargo workspace: `cargo triad new` refuses to create a project inside one). The inventory, the plan and the characterization scenarios live in the new project, so the legacy repo is never written to:

```sh
cd ~/work                      # not inside the legacy checkout
cargo triad new billing        # a standalone project
cd billing
```

Write the aggregate, its declaration and the characterization scenarios, and loop on `cargo triad check --json --strict` (see [quickstart](quickstart.md), [tutorial](tutorial.md)). Rules and constraints found in step 1 become `decide` checks with coded errors or `Invariant`s. `cargo triad query uncovered_commands` is your to-do list. The gate does not say the model matches the legacy system, only that your scenarios pass; that is why step 3 comes first.

### 5. Wrap the existing data with a state-stored aggregate first

Start with `Persistence::StateStored`: one current-state row per aggregate, no history to reconstruct, closest to what a CRUD system already has. Then decide where the state lives:

| Option | How | Status |
|---|---|---|
| **A. New tables** (recommended to start) | The service owns `triad_states` (JSONB) and the outbox in its own database (`triad-store-postgres`). Seed it from the legacy tables once, through the ACL | works today (the store); the seeding script is yours |
| **B. Your existing tables** | Implement the `Store` trait from `triad-runtime` over the legacy schema (`load_state`/`save_state`, with the outbox written in the same transaction) | the trait exists; **an adapter over a legacy schema is not provided** and has not been tried |
| **C. Both** | Triad owns the truth; an outbox consumer keeps the legacy tables current for the parts of the old system still reading them (one direction only) | outbox works today; the consumer is yours |

Never let both systems write the same data. One system of record per context at any moment.

### 6. Event-source only where it earns it

Switch an aggregate to `Persistence::EventSourced` when its history has value (audit, disputes, undo, many consumers). Changing `app()` does not convert data, so you must **backfill**:

- Write one synthetic **opening event** per instance that carries the legacy state (for example `Imported { balance_cents, as_of_ms }`), then continue with real events. The strict gate fails on a declared event that no scenario emits (`event_never_emitted`), and a `given` list does not count. So the opening event needs a command that emits it (an `Import` command with a scenario), **and that command is reachable over HTTP**: `aggregate_routes` mounts every command of the aggregate, and `x-actor` is not authenticated. Make `decide` reject `Import` unless `ctx.actor` is your migration actor, and let only your authenticating proxy set `x-actor` (Triad does not authenticate it). Or backfill with a one-off job that calls `Store::append_events` directly, and accept that the gate then warns about the undeclared-in-scenarios event.
- Reconstructing *real* past events from audit logs is possible only if the logs are complete. Prefer the opening event over fiction.
- **Upcasting** (reading old event shapes as new ones) works today ([upgrading.md](upgrading.md), [patterns.md](patterns.md)); `check --against triad.model.json` catches a breaking change to a stored event. Persistent **snapshots** are **planned**; long streams can use `Runtime::with_state_cache` meanwhile.

### 7. Run side by side

Put a routing layer (reverse proxy, API gateway, or a feature flag in the legacy app) in front. Route one slice of traffic, by path or tenant, to the new service; everything else stays on the legacy system.

- Triad's HTTP shape is `POST /{base}/{id}/commands` with a serde-externally-tagged body (`{"Deposit":{"amount_cents":500}}`) and `application/problem+json` errors with the statuses you declared. Legacy clients do not send that. Either translate in the ACL (a thin handler or the proxy) or update the clients.
- Shadow **reads and safe requests** first: send them to both, serve the legacy answer, and diff. Do **not** shadow writes into the live new service: it would save them and publish them through the outbox while the legacy system is still the system of record (a dual write, with duplicate side effects downstream). To compare writes, replay them against an isolated copy (its own database, outbox relay switched off), re-seeded from legacy before each comparison run. The new system publishes nothing downstream before cut-over. GitHub's [Scientist](https://github.com/github/scientist) library is the well-known example of the idea; it is not part of triad-rs.
- Use the outbox for anything downstream that must react (at-least-once; consumers dedupe on the outbox id).

### 8. Cut over

Do it per context, per slice, with a written checklist: the scenarios and the black-box diff are green on production-like data; the backfill is verified (counts and checksums); alerts exist; the legacy write path is **disabled or read-only** at the moment the new one becomes the system of record. Then widen the slice.

### 9. Have a rollback plan before you cut over

Decide in advance what "back" means. Flipping the route back only works if the legacy data is still current. So either keep the outbox consumer (option C above) feeding the legacy tables until the new system has been trusted for long enough, or accept that rollback after the cut-over means restoring from a snapshot and losing writes. Write the choice, the flip procedure and who may order it. Time-box the period in which both exist, then delete the legacy path.

### 10. Expand

Next context: repeat from step 2. Order by dependency (contexts nothing else depends on first), and build new features in the new system from now on.

## Mapping tables

| In the legacy system | In triad-rs |
|---|---|
| `POST`/`PUT`/`DELETE` handler that changes something | a **command** (a variant), with declared `emits` and `errors` |
| `GET` handler for one record | the aggregate's state via `GET /{base}/{id}` today; richer queries need a projection (`triad_runtime::project`, see [patterns.md](patterns.md)) |
| Table row, status column | aggregate state (a `State` enum plus fields) |
| Validation in a handler or ORM | a check in `decide` returning a coded error (`area.snake_case`) |
| DB constraint, trigger | `Invariant`, or a `decide` check |
| `updated_at = now()` | `ctx.now_ms` (time comes from the context, never read inside `decide`) |
| HTTP status of a failure | `ErrorDecl::new("code").http(409).hint("...")` |
| Domain event published to a queue | the event, delivered through the outbox (at-least-once; the relay in `bank-server` publishes to SQS) |
| Cron job "remind if overdue" | `schedule` / `fire_due` (the caller's clock) or a policy; see [patterns.md](patterns.md) |
| Service-to-service call | an event over the outbox, or a command sent over HTTP by your adapter |
| Existing tests | characterization scenarios (step 3) plus the gate |

## Guidance by source

### A CRUD service with Postgres

Most "update" endpoints hide several commands. A single `PUT /orders/:id` that sets `status = 'shipped'` is a `Ship` command; one that changes the address is `ChangeAddress`. Find them by asking what the user was trying to do. Make each status value a state, forbid impossible transitions in `decide`, and make constraints into invariants. Start with option A or C of step 5. Expect the first model to have **two or three** aggregates, not twenty.

### An Axum or Actix Rust service

You already have the host language and the runtime, so you can migrate **inside the process**:

1. Move the business rules out of handlers into an aggregate (`decide`/`evolve`); the handler becomes: parse request, build a command, call `Runtime::execute`, map the result. The domain crate must stay synchronous and free of axum/tokio/sqlx; the handlers live in an adapter crate (see [AGENTS.md](../AGENTS.md) rule 11).
2. `triad-http::aggregate_routes` returns an axum `Router`; with `.with_state(...)` it is an ordinary `Router<()>`, which axum can `nest` or `merge` into your existing router. That is **written, not yet run**: the repository's own servers (`examples/tasks-server`) run triad-http as the whole app.
3. Actix has no adapter. Call `Runtime` from your Actix handlers (it is plain async Rust) or run the triad service beside it.
4. Keep your auth middleware. Triad's `x-actor` header is unauthenticated.

### A TypeScript/Node service

Two honest options, and the right one depends on the team:

- **Stay in TypeScript and use [TriadJS](https://github.com/justhamade/triadjs)**, triad-rs's sibling. It is endpoint-centric (a definition drives validation, types, OpenAPI and behaviours) rather than event-sourced aggregates, and its own docs cover that migration. triad-rs and TriadJS aim to share a catalog envelope (`catalog_version`, `language`, `model_hash`), but **TriadJS does not emit it today**, so do not plan on tooling that spans both.
- **Port one context to Rust.** Run the Rust service beside the Node app, split at the proxy. Characterize the Node behaviour with recorded HTTP traffic (step 3) and move the writes first. Exchange only HTTP and events; share no code.

### A monolith, incrementally

Make the seams first: identify contexts inside the monolith and make them talk through narrow interfaces. Then strangle one context out at a time (step 7): the monolith keeps its routes for everything else and calls the new service, or is bypassed by the proxy. Give each extracted context its own database eventually; until then follow the one-writer rule. Do not extract the most entangled context first.

## Checklist (per context)

- [ ] Endpoints, tables, rules and side effects inventoried; open questions written down
- [ ] Context chosen, with what is out of scope
- [ ] Characterization scenarios from real examples, including rejections; `LEGACY BUG` decisions recorded
- [ ] Black-box diff script ready
- [ ] `cargo triad check --json --strict` exits 0; `cargo test` passes
- [ ] System of record decided (one writer); ACL in place
- [ ] Backfill written, verified with counts and checksums
- [ ] Shadow run clean (reads, and writes only against an isolated copy with the relay off); the new service publishes nothing before cut-over
- [ ] A small slice served by the new service
- [ ] Rollback plan written, with a time box
- [ ] Legacy write path disabled at cut-over; legacy code deleted when the time box ends

## Pitfalls

- **Dual writes.** Two systems writing one fact will diverge. One writer; feed the other from the outbox.
- **Big aggregates.** Modelling a whole table cluster as one aggregate recreates the god object (see Vernon's rules in [discovery.md](discovery.md)).
- **CRUD in disguise.** A single `Update { all fields }` command throws away the point. Find the intent.
- **Copying the legacy schema into the model.** Let the ACL absorb the old shape.
- **Event-sourcing everything.** Start state-stored; event-source what earns it.
- **Skipping characterization.** A new model that passes only its own scenarios proves nothing about the old behaviour.
- **Forgetting that wire shapes differ.** Tagged bodies, problem+json errors and the `/commands` route will break legacy clients.
- **Assuming tooling exists.** There is no importer, no replay tool and no upcasting yet. Plan the work.

## Have an agent do the legwork

`/triad-rs:migrate <path or description>` loads the `triad-migration` skill: it inventories the legacy code read-only, proposes bounded contexts and an order for your approval, generates characterization scenarios for the first context, scaffolds the project with `cargo triad new`, and verifies with `cargo triad check --json --strict`. It never edits the legacy repository and never writes to a legacy database. See [skills.md](skills.md).

## Further reading

- Encore: [Migrating an existing system to Encore](https://encore.dev/docs/platform/migration/migrate-to-encore), [the agent migration guide](https://encore.dev/agents/migrate.md).
- Martin Fowler, [Strangler Fig Application](https://martinfowler.com/bliki/StranglerFigApplication.html); Microsoft, [Strangler Fig pattern](https://learn.microsoft.com/en-us/azure/architecture/patterns/strangler-fig) and [Anti-corruption Layer pattern](https://learn.microsoft.com/en-us/azure/architecture/patterns/anti-corruption-layer).
- Michael Feathers, [Characterization Testing](https://michaelfeathers.silvrback.com/characterization-testing).
- Martin Fowler, [Event Sourcing](https://martinfowler.com/eaaDev/EventSourcing.html).
- [discovery.md](discovery.md) for finding the contexts, and [DESIGN.md](../design/DESIGN.md) for the planned upcasters and snapshots.
