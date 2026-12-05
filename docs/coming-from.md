# Coming from another framework

If you know one of these, this page maps its words onto triad-rs. For a deeper comparison of the CQRS parts (projections, sagas, outbox, upcasting) with Marten, Wolverine and Axon, see [cqrs-comparison.md](cqrs-comparison.md). Every triad-rs entry links to something that **works today** unless it says otherwise ([status.md](status.md)).

What triad-rs adds to all of them: the declaration is checked. A command can only emit the events and return the errors it declares, the runtime refuses anything else at run time, and `cargo triad check --strict` fails while any command, event or error has no scenario. The same model is also the catalog that `describe --json`, `mcp` and `/openapi.json` serve.

## The vocabulary

| You know it as | In triad-rs | Notes |
|---|---|---|
| Aggregate / entity with command handlers | `impl Aggregate` with `decide(&self, &Command, &Ctx) -> Result<Vec<Event>, Error>` | One enum of commands per aggregate. `decide` is synchronous and pure: no IO, no clock (time arrives in `Ctx::now_ms`) |
| Apply / event-sourcing handler / `when` | `evolve(&mut self, &Event)` | Must be total: it never fails, so replay cannot break halfway |
| Decider (`decide`, `evolve`, `initialState`) | The same three functions: `decide`, `evolve`, `initial` | triad-rs is a Decider plus a declaration and scenarios |
| Command / event / error types | Enums: `A::Command`, `A::Event`, `A::Error` | Wire names are the serde variant names. `#[derive(Variants)]` gives you constants for them |
| Error codes, problem details | `DomainError::code()` (`account.insufficient_funds`) plus `ErrorDecl { http, hint }` | `#[derive(DomainError)]` declares code, status and hint on the variant. HTTP errors are RFC 9457 problem+json |
| Given / when / then test fixture | `Self::scenario("...").given([..]).when(cmd).then_events([..])` or `.then_error(code)` | Scenarios are data: they run as tests, count toward coverage and appear in the catalog |
| Event store with optimistic concurrency | `Store` (`MemoryStore`, `PostgresStore`) with expected versions | `409 triad.conflict` on a race. `ExecuteOptions::retrying` retries for you |
| State-stored (non-event-sourced) aggregate | `Persistence::StateStored` in `App::aggregate` | Same `decide`/`evolve` code; one row instead of a stream. Events still go to the log and outbox |
| Command bus / mediator / gateway | `Runtime::execute::<A>(&id, &cmd, &ctx)` | Typed per aggregate; no message routing by type name |
| Projection / read model / query handler | `Projection` + `QueryDecl`, run by `ProjectionRunner` | Unreleased (0.2.0). Background and on request. `Lifecycle::Inline` is refused. A version rebuild makes typed queries return `503 triad.projection_rebuilding`. In-place table changes need `TRIAD_PROJECTION_AUTO_MIGRATE=1`. `project()` remains for a fold that is not a declared row ([patterns.md](patterns.md)) |
| Process manager / saga | `Policy` + `drive_policy` (react to events, issue commands) | Checkpointed and at-least-once; see [patterns.md](patterns.md) |
| Deadline / scheduled message | `schedule` / `fire_due` (durable timers on your clock) | |
| Transactional outbox | Every write adds outbox rows in the same transaction; `pending_outbox` / `mark_published` | At-least-once. One consumer cursor. No inbox |
| Upcaster | `EventDecl::new("X").version(2).upcast_from(1, f)` | Applied on load; `check --against triad.model.json` catches breaking changes |
| Snapshots | `Runtime::with_state_cache` (in memory) | Persistent snapshots are **planned** |
| Idempotent command / dedupe key | `Idempotency-Key` header, `ExecuteOptions::idempotent(key)` | Stored with the commit; replays the committed result |
| API definitions, service catalog | `App` registry plus `describe --json` / `GET /model` | The registry is a plain function, `app()` |
| Generated OpenAPI | `describe --openapi`, `GET /openapi.json` from `triad_http::Api` | unreleased (0.2.0). 0.1.0 has no `--openapi` flag and no `Api` |
| Local dev dashboard | `Api::dev_dashboard()` at `/_triad` | unreleased (0.2.0). Model browser, command forms, stream viewer, log tail. Local only |
| MCP server for agents | `cargo triad mcp` | unreleased (0.2.0). Tools only (describe, check, query, openapi, mermaid) |

## From cqrs-es (Rust)

`cqrs-es` is the closest Rust library. The aggregate shape carries over almost line for line:

| cqrs-es | triad-rs |
|---|---|
| `async fn handle(&self, command, services) -> Result<Vec<Event>, Error>` | `fn decide(&self, &Command, &Ctx) -> Result<Vec<Event>, Error>`: synchronous, and no services. Anything that needs IO happens before the command (put the result in the command) or after it (a policy reacting to the event) |
| `fn apply(&mut self, event)` | `fn evolve(&mut self, &Event)` |
| `DomainEvent::event_type()` / `event_version()` | The serde variant name; `EventDecl::version` |
| `TestFramework::with(services).given(..).when(..).then_expect_events(..)` | `scenario(..).given(..).when(..).then_events(..)`, also checked for coverage |
| `CqrsFramework::execute(id, command)` | `Runtime::execute::<A>(&id, &command, &ctx)` |
| `Query::dispatch` (views updated after commit) | `project` over `read_all` (separate loop, checkpointed) |
| `postgres-es` | `triad-store-postgres` |

What you lose: async `handle` with injected services. That is deliberate (purity is what makes scenarios, the gate and replay cheap), but it does change how you write a command that needs a lookup. See [patterns.md](patterns.md#commands-that-need-data-from-elsewhere).

## From Encore (Go / TypeScript)

Encore and triad-rs share the idea that the framework parses your code into a model, and that the model drives docs, the local dashboard and AI context. They differ in what the model is about. Encore models **infrastructure and APIs** (services, endpoints, databases, Pub/Sub, cron). triad-rs models **domain behaviour** (commands, events, errors, invariants, scenarios). triad-rs does not provision infrastructure from code: its Terraform is hand-written, and generated IaC is **planned**.

| Encore | triad-rs |
|---|---|
| `encore run` | `cargo triad dev` (unreleased, 0.2.0: gate plus server restart; it does not start databases) |
| Local development dashboard, API explorer | `/_triad` (`Api::dev_dashboard`, unreleased, 0.2.0) |
| Service catalog / architecture diagrams | `describe` (0.1.0). `describe --mermaid` is unreleased (0.2.0) |
| Generated OpenAPI / clients | `describe --openapi` (unreleased, 0.2.0); no client generation |
| MCP server | `cargo triad mcp` (unreleased, 0.2.0) |
| Pub/Sub topics | Outbox plus a relay you run (`examples/bank-server` sends to SQS) |
| Cron jobs | `schedule` / `fire_due` timers (you call `fire_due` on a loop) |

## From Axon, Marten or Wolverine

See [cqrs-comparison.md](cqrs-comparison.md). In short: aggregates, given/when/then tests, declared projections (background and on request; inline is refused), queries, process managers, timers, an outbox and upcasting exist in this repository and are unreleased (0.2.0) where the crates.io 0.1.0 crates do not have them. An inbox, sagas with correlation, persistent snapshots, live subscription queries and a broker abstraction do not. Writers do not take a global log lock ([ADR 0002](adr/0002-ordered-log-without-a-global-lock.md)).
