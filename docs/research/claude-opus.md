# A Rust framework for AI coding agents, modelled on TriadJS

I'll call it `triad` (the Rust crate) to keep continuity with TriadJS.

## 1. Recommended design and principles

**Language: Rust.** Sum types, exhaustive `match`, newtypes and `serde` make it the best language for domain modelling at this level of performance. Go has no sum types. Zig has no ecosystem and no derive. The compiler also acts as a reviewer for the agent, which matters more than the learning curve.

**Definition style: plain traits and types, plus exactly one derive macro (`#[derive(Model)]`) that only adds reflection.** No attribute macros on `impl` blocks or functions, and no separate spec language. Why:

- **Separate spec language.** Agents have no training data for a new DSL. You'd also have to build an LSP, and the agent would have two languages to keep in sync. TriadJS doesn't need this because TypeScript is already its DSL. In Rust, Rust is the DSL.
- **Heavy attribute macros** (`#[aggregate] impl ...`). They hide control flow, give rust-analyzer trouble, and produce errors that point into generated code. That's the worst case for an agent.
- **Plain traits with a reflection-only derive.** All behaviour is ordinary Rust an agent can read, edit and debug. The derive works like `serde` or `schemars`: well-known, boring, and its errors point at your fields. It also captures `///` doc comments, constraints and `file:line`. **The doc comments become the AI's context.**

**Principles**

1. **The running program is the source of truth.** You build an `App` registry explicitly. Everything else is produced by executing that registry, never by parsing source or writing docs by hand: the JSON model, OpenAPI 3.1, AsyncAPI 3.0, Gherkin and coverage. Because nothing is written separately, nothing can drift.
2. **Pure core, effectful edges.** Aggregates have two synchronous pure functions:
   - `decide(&State, &Cmd, &Ctx) -> Result<Vec<Event>, Error>`
   - `evolve(&mut State, &Event)`

   The domain crate has no async code. It doesn't depend on tokio, sqlx or axum, and the crate graph enforces that. Async exists only in adapters.
3. **Aggregates always emit events; persistence is a per-aggregate choice.** With `EventSourced`, events are the source of truth. With `StateStored`, the state row is the truth and events go to a transactional outbox. The same `decide`/`evolve` code and the same scenarios work for both, which is what keeps the choice cleanly pluggable.
4. **Errors are domain data.** Each error has a stable code, an HTTP mapping and a hint. They appear in the model and are rendered as `problem+json`.
5. **Declarations are checked contracts, not comments.** A command declares which events it can emit and which errors it can return. In debug, test and simulation builds, returning anything undeclared panics with a pointer to the declaration.
6. **Explicit registration, one entry file.** `domain/src/lib.rs::app()` is the map an agent reads first. There is no linker-section auto-discovery.
7. **Every output can be read by a machine.** That covers `triad model --json`, `triad test --json`, `triad explain <code>`, and `triad mcp`, which serves the model over MCP.

## 2. Code sketch: a bank account

```rust
// domain/src/account.rs — no async, no I/O, only triad-core + serde
use triad::prelude::*;

/// Amount in minor units (cents). May be negative (overdraft).
#[derive(Model, Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct Money(pub i64);

/// Strictly positive amount; validated at every boundary (HTTP, bus, replay).
#[derive(Model, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[model(min = 1)]
pub struct Amount(pub i64);

#[derive(Model, Clone, Copy, Debug, Default, PartialEq)]
pub enum Status { #[default] New, Open }

/// A customer's bank account. Balance may go negative down to the overdraft limit.
#[derive(Model, Clone, Debug, Default)]
pub struct Account { pub status: Status, pub balance: Money, pub overdraft_limit: Money }

#[derive(Model, Debug, Deserialize)]
pub enum AccountCommand {
    /// Open the account. Overdraft limit is a non-negative amount.
    #[model(emits(Opened), errors(AlreadyOpen))]
    Open { owner: CustomerId, overdraft_limit: Money },
    /// Deposit funds into an open account.
    #[model(emits(Deposited), errors(NotOpen))]
    Deposit { amount: Amount },
    /// Withdraw funds. Rejected if balance would drop below -overdraft_limit.
    #[model(emits(Withdrawn), errors(NotOpen, InsufficientFunds))]
    Withdraw { amount: Amount },
}

#[derive(Model, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[model(version = 1)] // bump + register an upcaster on breaking change; `triad diff` enforces
pub enum AccountEvent {
    Opened { owner: CustomerId, overdraft_limit: Money },
    Deposited { amount: Amount },
    Withdrawn { amount: Amount },
}

#[derive(Model, Debug, thiserror::Error)]
pub enum AccountError {
    #[error("account is not open")]
    #[model(code = "account.not_open", http = 409)]
    NotOpen,
    #[error("account is already open")]
    #[model(code = "account.already_open", http = 409)]
    AlreadyOpen,
    #[error("withdrawing {requested:?} exceeds available {available:?}")]
    #[model(code = "account.insufficient_funds", http = 422,
            hint = "GET /accounts/{id} returns `available`; retry with a smaller amount")]
    InsufficientFunds { requested: Money, available: Money },
}

impl Aggregate for Account {
    const NAME: &'static str = "Account";
    type Id = AccountId;
    type Command = AccountCommand;
    type Event = AccountEvent;
    type Error = AccountError;
    type Persistence = EventSourced; // swap to `StateStored` — nothing else changes

    fn decide(&self, cmd: &AccountCommand, _ctx: &Ctx) -> Result<Vec<AccountEvent>, AccountError> {
        use {AccountCommand as C, AccountEvent as E, AccountError as X};
        match (self.status, cmd) {
            (Status::New, C::Open { owner, overdraft_limit }) =>
                Ok(vec![E::Opened { owner: *owner, overdraft_limit: *overdraft_limit }]),
            (Status::Open, C::Open { .. }) => Err(X::AlreadyOpen),
            (Status::Open, C::Deposit { amount }) => Ok(vec![E::Deposited { amount: *amount }]),
            (Status::Open, C::Withdraw { amount }) => {
                let available = Money(self.balance.0 + self.overdraft_limit.0);
                if amount.0 > available.0 {
                    return Err(X::InsufficientFunds { requested: Money(amount.0), available });
                }
                Ok(vec![E::Withdrawn { amount: *amount }])
            }
            (Status::New, _) => Err(X::NotOpen),
        }
    }

    fn evolve(&mut self, event: &AccountEvent) {
        match event {
            AccountEvent::Opened { overdraft_limit, .. } => {
                self.status = Status::Open;
                self.overdraft_limit = *overdraft_limit;
            }
            AccountEvent::Deposited { amount } => self.balance.0 += amount.0,
            AccountEvent::Withdrawn { amount } => self.balance.0 -= amount.0,
        }
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![Invariant::new(
            "balance_within_overdraft",
            "Balance never drops below the negative overdraft limit",
            |s| s.balance.0 >= -s.overdraft_limit.0,
        )]
    }
}

// Scenarios are data: run as tests, emitted as Gherkin, listed in the model.
impl Spec for Account {
    fn scenarios() -> Scenarios<Self> {
        use AccountEvent::*;
        Scenarios::new()
            .scenario("Withdrawal within overdraft succeeds")
                .given([Opened { owner: alice(), overdraft_limit: Money(100) }, Deposited { amount: Amount(50) }])
                .when(AccountCommand::Withdraw { amount: Amount(120) })
                .then_events([Withdrawn { amount: Amount(120) }])
                .then_state(|s| s.balance == Money(-70))
            .scenario("Withdrawal beyond overdraft is rejected")
                .given([Opened { owner: alice(), overdraft_limit: Money(100) }])
                .when(AccountCommand::Withdraw { amount: Amount(101) })
                .then_error("account.insufficient_funds")
    }
}
```

```rust
// app/src/http.rs — the adapter layer (async lives here)
pub fn routes() -> Routes {
    Routes::new()
        .add(http::post("/accounts/{id}/withdrawals")
            .summary("Withdraw funds")
            .command::<Account, _>(|id: AccountId, body: WithdrawBody| {
                (id, AccountCommand::Withdraw { amount: body.amount })
            })
            .returns::<AccountView>(200)) // errors auto-mapped from AccountError
        .add(http::get("/accounts/{id}").query(AccountView::by_id))
        .add(ws::channel("/accounts/{id}/live").stream::<AccountView>())
        .add(bus::publish::<AccountEvent>("bank.accounts.v1")) // outbox -> broker
}

// domain/src/lib.rs — the one file an agent reads first
pub fn app() -> App {
    App::new("bank")
        .aggregate::<Account>()
        .projection::<AccountView>()
        .routes(app::http::routes())
}
```

The only test boilerplate is one line per crate: `#[test] fn spec() { triad::test::run(app()) }`.

## 3. The introspection JSON

`triad model --json` builds the app, calls `app().model()` and prints the result. You commit it as `triad.model.json`, which gives you a PR review artifact, a `triad diff` baseline for breaking-change detection, and a single file that gives an agent its context.

```json
{
  "triad": "0.1", "app": "bank", "model_hash": "b3:9f1c…",
  "aggregates": [{
    "name": "Account", "doc": "A customer's bank account. Balance may go negative…",
    "source": "domain/src/account.rs:22", "persistence": "event_sourced",
    "id": { "type": "AccountId", "schema": { "type": "string", "format": "uuid" } },
    "state": { "$ref": "#/types/Account" },
    "commands": [{
      "name": "Withdraw", "doc": "Withdraw funds. Rejected if…",
      "schema": { "type": "object", "properties": { "amount": { "$ref": "#/types/Amount" } } },
      "emits": ["Withdrawn"], "errors": ["account.not_open", "account.insufficient_funds"],
      "routes": ["POST /accounts/{id}/withdrawals"], "scenarios": 2
    }],
    "events": [{ "name": "Withdrawn", "version": 1, "topics": ["bank.accounts.v1"], "consumed_by": ["AccountView"] }],
    "errors": [{ "code": "account.insufficient_funds", "http": 422, "hint": "GET /accounts/{id}…" }],
    "invariants": [{ "id": "balance_within_overdraft", "doc": "Balance never drops below…" }],
    "scenarios": [{ "name": "Withdrawal beyond overdraft is rejected",
                    "given": [{ "Opened": { "overdraft_limit": 100 } }],
                    "when": { "Withdraw": { "amount": 101 } },
                    "then": { "error": "account.insufficient_funds" }, "last_result": "pass" }]
  }],
  "types": { "Amount": { "type": "integer", "minimum": 1, "doc": "Strictly positive amount…" } },
  "projections": [], "channels": [], "topics": [],
  "coverage": {
    "commands_with_scenarios": "3/3", "error_codes_exercised": "2/3",
    "uncovered": ["account.already_open"], "events_without_consumer": [],
    "property_runs": { "Account": { "cases": 10000, "seed": "0x5eed" } }
  }
}
```

The `uncovered` list gives an agent its to-do list.

## 4. How testing works end to end

Every layer reuses the same scenario vocabulary, and every failure is printed in that vocabulary.

1. **Aggregate scenarios** (given events, when command, then events, error or state). These are pure and take microseconds, with no runtime involved. State-stored aggregates use the same scenarios: the "given" events are folded through `evolve`, or you can use `given_state(...)`.
2. **Property tests, generated automatically.**
   - **Generators.** The model's schemas and constraints (`min = 1`, enums) produce generators for random histories and command sequences.
   - **Checks.** After every step, the framework checks:
     - every invariant;
     - `decide` never panics;
     - emitted events and errors match what the command declared;
     - replaying the events reproduces the same state as the snapshot;
     - every event survives a serde round trip;
     - upcasters cover every old version.
   - **Shrinking.** A failure shrinks to a minimal sequence and is **printed as a ready-to-paste `.scenario(...)` block**. The agent turns a counterexample into a regression test with one paste.
3. **Projection and process-manager scenarios.** Given events, then a read-model state, or then the commands dispatched.
4. **Contract scenarios.** Real requests go through the real axum router with in-memory adapters, for example `.request(post(...).json(...)).expect_problem("account.insufficient_funds")`. Responses are automatically validated against the generated OpenAPI and AsyncAPI.
5. **Deterministic simulation** (`triad sim --seed 0xABCD`). The whole app runs on a single-threaded runtime with paused time, a seeded RNG and a simulated clock and ID source. The in-memory store and bus inject faults: duplicate or reordered delivery, crashes between commit and publish, and concurrency conflicts. This is honest only because all I/O and time go through framework ports (`Ctx`, `EventStore`, `Bus`). The domain crate can't reach anything else because it has no such dependencies.
6. **Outputs.** `triad test --json` emits JSON lines with the scenario name, `file:line`, a diff and a reproduction command. Gherkin `.feature` files are *emitted* for humans and never parsed back.

## 5. Risks and tradeoffs

- **Compile times.** This is the biggest day-to-day cost for agents, which run many check loops.
  - Keep the domain crate's dependencies light (triad-core, serde, thiserror) so `cargo check` stays fast.
  - Type-erase at registration (`Box<dyn ErasedAggregate>`) so routes and handlers don't cause generic code bloat.
  - Keep the `Model` derive's expansion small.
  - Recommend nextest and the Cranelift backend for dev.
  - Cache the model JSON keyed on a build hash.
- **Macro ergonomics.** Use one derive with a closed set of attribute keys, which the model publishes (`triad model --attrs`). Return `syn::Error`s spanned on the offending field. Never generate code the user has to read to understand behaviour.
- **Async model.** Keeping the domain sync removes most async pain (`Send` bounds, pinning, async traits). Adapters use tokio and native `async fn` in traits, and the framework handles boxing. The risk is that sim fidelity depends on user code not calling `tokio::spawn` or `SystemTime::now` in adapters. A `triad check` lint flags those calls, and the framework provides `ctx.spawn` and `ctx.now()` instead.
- **Ecosystem lock-in.** Bet on axum and tower, sqlx with Postgres, schemars (JSON Schema 2020-12 matches OpenAPI 3.1), proptest, and async-nats or rdkafka behind a `Bus` trait. Don't invent a reflection system. Watch `facet` as a possible future replacement for schemars.
- **Declared vs. actual behaviour.** If the `emits` and `errors` declarations could drift, they'd be dangerous. The debug/test/sim enforcement and coverage reporting are what make them trustworthy.
- **Event schema evolution.** Versioned events, required upcasters, and `triad diff` against the committed model make CI fail on breaking changes.
- **Rust difficulty for agents.** The domain code is value-oriented and clones freely, so borrow-checker problems stay in adapters, which are templated by `triad scaffold`.

## 6. What I'd deliberately leave out

- A spec DSL, or Gherkin as input.
- An ORM or query builder. Read models come from projections or plain sqlx. State-stored aggregates default to a JSONB row.
- Commands that span aggregates or use distributed transactions. Use process managers and eventual consistency instead.
- GraphQL, a DI container, a plugin system, support for more than one async runtime, and runtime-configurable domains.
- Frontend hook generation in the Rust core. Instead, **make TriadJS consume `triad.model.json`** (or the OpenAPI/AsyncAPI) to generate typed hooks. That gives you one ecosystem with two runtimes.
- Configurable snapshotting strategies. Ship one default (every N events) with no other options.
- An auth framework. Use tower middleware plus `ctx.actor()`.

## 7. Questions I'd ask before building

1. Should `triad.model.json` use **the same schema as TriadJS's model**, so tooling, MCP server and codegen are shared? I'd strongly push for yes.
2. Who is the human user: TriadJS users moving to Rust, or Rust teams wanting DDD?
3. Which broker comes first (NATS, Kafka or SQS)? Is Postgres-only acceptable for the event store in v1?
4. How far should simulation reach: one process, or several services with a simulated network?
5. Are you comfortable with explicit `emits`/`errors` declarations, or would you accept them being inferred from scenarios and simulation, which is weaker but less verbose?
6. Which agent harnesses should be first-class (an MCP server, `CLAUDE.md`/`AGENTS.md` generated from the model)?
7. Are there multi-tenancy or authorization rules that belong in the domain model rather than in middleware?
