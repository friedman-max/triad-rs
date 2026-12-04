# triad-rs — design

> **Tagline:** *Your domain model, written once as ordinary Rust, is the spec, the test suite, the docs and the AI's context.*

| | |
|---|---|
| **Working name** | `triad-rs` (repo), crates `triad-*`, CLI `triad` (a per-app binary in its own crate, see §5.4) |
| **Status** | Design exploration → M0 reference spike exists and is green (reviewed by Claude Code Opus; see Review log). Not a TriadJS successor; a sibling that shares a catalog envelope (§6). |
| **Doc date** | 2 Dec 2026 (America/Los_Angeles) |
| **Owner** | Justin Hamade |
| **Audience** | A coding agent (or human) who must build this without further questions. §12 says exactly what to build first; §15 lists every decision made on Justin's behalf; §18 records the review. |
| **Inputs merged** | `docs/research/claude-opus.md` (shape), `docs/research/codex-astra.md` (cautions), `docs/research/research.md` (prior art), `research-code-context.md` (agent context tooling), `research-infra-from-code.md` (infra + bundling), `review-design.md` (Opus review), plus the compiled M0 prototype (workspace root of the `m0-prototype` branch: `crates/`, `examples/`). |

**How to read this doc if you are the building agent.** (1) Read §1–§4 for intent and §4.7/§4.8 for the rules and the runtime contract; (2) read §12 (M0) and open the workspace root (`crates/`, `examples/`) on the `m0-prototype` branch — a compiled, tested implementation of M0 (`scripts/check.sh`; 76 tests; clippy `-D warnings` and `fmt --check` clean). Code in §9 is **abridged** from it (the files are the source of truth). Code in §10 (M1+) is labelled **sketch, not compiled**. (3) Everything marked *Decision (D-n)* is final unless Justin overrides it; the full list is §15. Paths: the prototype lives at the repo root on `m0-prototype` (on `design-doc` only this document and the research exist); research files at `docs/research/`. Later review rounds are recorded in `docs/REVIEW-LOG.md`.

---

## 1. What we are building

A Rust backend framework in which one executable domain model — aggregates, commands, events, errors, invariants, scenarios, and (from M1) routes and infrastructure resources — produces, by *running* it rather than parsing source:

1. a machine-readable **catalog** (`triad describe --json`), sliceable for agents and served over MCP;
2. **given/when/then scenario tests** that double as documentation and Gherkin output;
3. a **coverage gate** that fails the build when a command has no scenario;
4. (M1+) property tests, deterministic simulation, OpenAPI/AsyncAPI, an outbox-based runtime with pluggable persistence per aggregate, and a `triad dev` local stack.

The bet: AI agents work best when the *framework itself* can answer "what exists, what changes if I touch X, what is untested, and why did this fail" with structured data, and when the compiler guards the rest. This is the gap found in the prior-art research: the pieces exist (Decider/fmodel, cqrs-es, schemars, proptest, Encore's application model, MCP), but nobody ships them assembled around a coverage-gated, agent-queryable domain catalog.

### 1.1 Goals

- **G1 Agent-legible by construction.** `triad describe --json`, sliced queries, and failure output that includes the relevant model slice. No separate prose docs required to learn what the system does.
- **G2 One source of truth.** Catalog, scenarios, Gherkin, OpenAPI, docs, IaC all derive from the registered model. Nothing hand-maintained in parallel.
- **G3 Pure domain core.** Synchronous `decide`/`evolve`; the domain crate has no async, no I/O, no runtime dependency, enforced by the crate graph and a dependency denylist in `scripts/check.sh`.
- **G4 Pluggable persistence per aggregate** (event-sourced or state-stored) with the same domain code and the same scenarios.
- **G5 Easy testing at every level**: scenarios (M0), property tests (M1), deterministic simulation (M2), adapters conformance tests (M1+).
- **G6 Honest guarantees.** Declared coverage is separate from measured coverage; simulation guarantees apply only to effects routed through framework ports; delivery is at-least-once with dedupe, not "exactly once".
- **G7 Infra from code without becoming Encore Cloud**: declare resources next to the domain, run them locally (`triad dev`), generate reviewable IaC later.
- **G8 Fast agent loop.** Small dependency footprint in the domain crate; `cargo check`/`cargo test` obvious and quick.

### 1.2 Non-goals (deliberately left out)

- A new spec language, or Gherkin as *input* (Gherkin is an output only — two editable specs drift).
- A new async runtime, a DI container, a plugin system, runtime-configurable domains, GraphQL.
- An ORM or query builder. Read models are projections or plain SQL (sqlx). State-stored aggregates default to a JSON(B) row.
- Mandatory event sourcing; distributed transactions or commands spanning aggregates (use process managers/eventual consistency).
- An auth framework (use tower middleware + `Ctx.actor`; authorization *policies* may be declared later but are not M0–M2).
- Frontend hook generation in Rust. TriadJS (or any TS tooling) consumes the catalog/OpenAPI instead (§6).
- Exactly-once processing claims; automatic business-logic inference from code.
- Provisioning customer cloud accounts (Encore Cloud's model), a custom container runtime (youki) in v1 (§8).
- Configurable snapshot strategies (one default later: every N events).

## 2. Principles

1. **The running program is the source of truth.** An explicit `App` registry is executed to produce the catalog. We never parse Rust source to build the model (we may lint source heuristically, §7.5, but the model never depends on it).
2. **Pure core, effectful edges.** `decide(&self, &Command, &Ctx) -> Result<Vec<Event>, Error>` and `evolve(&mut self, &Event)` are synchronous and pure. Time and randomness are inputs (`Ctx` or the command), ids are minted at the edge; none are ambient.
3. **A transition is the unit of truth, not an endpoint.** HTTP, queues, storage, tests, docs and agent context are projections of aggregate transitions (Codex's framing; TriadJS's endpoint-centric model is the sibling, §6).
4. **Aggregates always emit events; persistence is a per-aggregate choice.** Event-sourced: events are truth. State-stored: the state row is truth and events go to an outbox. Same `decide`/`evolve`, same scenarios. Switching later is a *migration*, not a config flag (the runtime records the mode and refuses to start on a mismatch, §4.3).
5. **Errors are domain data**: stable code, optional HTTP status, hint — in the catalog and rendered as `problem+json` at the edge.
6. **Declarations are checked contracts, not comments.** A command declares which events it may emit and which error codes it may return. The scenario harness (and later the runtime in debug/test/sim) fails on anything undeclared, naming the declaration.
7. **Explicit registration, one entry point.** `app()` in the domain crate is the map an agent reads first. No linker-section/`inventory` auto-discovery in v1 (hidden control flow, order-dependence, poor errors).
8. **Plain traits and ordinary Rust.** M0 uses no proc macros *of ours* (serde/schemars/thiserror derives are used, as in any Rust project). M1a adds exactly one derive (`#[derive(Model)]`) that only *generates the declaration* you would otherwise write by hand — reflection, not behaviour. No attribute macros on `impl`/`fn`, no DSL.
9. **Every output is machine-readable first**, human-readable second (`--json` on every command; JSON-lines for tests from M1).
10. **Evidence over assertion.** Test results carry model hash, seed, and source locations. "Two scenarios cover it" is never reported as "complete".

## 3. How the two model answers were merged

Two independent designs were requested from Claude Code (Opus) and Codex (GPT-Astra) with the same prompt (`docs/research/prompt.md`). They agreed on far more than they differed. The merge keeps **Claude's shape** (concrete, buildable, agent-friendly API) and **Codex's cautions** (semantic honesty).

| Topic | Claude Opus | Codex | Merged decision |
|---|---|---|---|
| Language | Rust | Rust | Rust. |
| Definition style | Plain traits + exactly one reflection derive | Rust types + thin derives + typed registration API, small macros only for constrained expressions | Plain traits; **no macros of ours in M0**; one derive (`Model`) from M1a that generates the declaration. |
| Core contract | `decide(&self,&Cmd,&Ctx)->Result<Vec<Event>,Err>`, `evolve(&mut self,&Event)` | `Decision::emit/reject`, `evolve -> Result<State, InvalidHistory>` | Claude's signatures (simpler for agents). Codex's concern about invalid histories is met by **invariants checked on every fold step in tests/sim** and `replay_checked` (D-5). |
| Persistence | `type Persistence = EventSourced` on the aggregate | Chosen at registration; "switching is a migration, not config" | **At registration** (domain crate stays storage-agnostic) with Codex's honesty about migration (D-4, hardened by the runtime refusing a persistence-mode mismatch). |
| Invariants | Closures `fn(&State)->bool` with id+doc | `rule!` mini-expression language so the catalog shows the expression; arbitrary Rust is opaque | `fn(&State)->bool` with id+doc now; expression AST **deferred** (dropped: the catalog needs only id + doc). Catalog marks implementation `opaque_rust`. |
| Declared behaviour | `emits`/`errors` declared; enforced in debug/test/sim | Derive from typed decision outputs; narrower types are more precise | Declared + enforced (M0). Narrower per-command event types are a later option. |
| Catalog | `triad model --json`, committed, `triad diff` baseline | `triad inspect`, **catalog_version + build identity**, filtered views and dependency slices, **declared vs measured coverage** separate | Both: committed catalog + `model_hash`; sliced queries; `coverage.declared` in the catalog, `measured` only in `check` output. |
| Testing | Scenarios, auto property tests from schemas, contract tests, simulation | Scenarios first; run against both persistence adapters; **schemas alone cannot invent business laws** → user-supplied generators | Scenarios (M0) → property tests with **user-supplied strategies** (M1) → simulation (M2c). Schema-derived generators are a later experiment. |
| Delivery | Outbox → broker | Atomic persist+outbox, **at-least-once + explicit dedupe, never exactly-once** | Codex's wording is policy (§4.5). |
| Gherkin | Output only | Output initially | Output only. |
| Leave out | Spec DSL, ORM, cross-aggregate txns, GraphQL, DI, frontend hooks in core | New language, custom async runtime, distributed txns, inference of business logic, mandatory ES | Union of both (§1.2). |
| Biggest risk | Compile times, macro ergonomics | Semantics before ergonomics; false confidence from generated artifacts | Both recorded in §14; false-confidence mitigation = measured vs declared + real-adapter tests. |

Questions both models asked, and how they were answered (by Justin earlier, or by decision here): same model schema as TriadJS → **yes** (§6); human user → TriadJS users moving to Rust *and* Rust teams wanting DDD; first broker → **deferred**, Postgres-only event store first (D-13); simulation reach → single process first (M2); `emits`/`errors` explicit → **yes**; agent harnesses first-class → CLI queries + generated `AGENTS.md`, with a thin MCP shim later (§5.5, §5.6); "no separate docs" → **colocated explanations** (doc comments + declaration `doc` fields), not literally no prose.


## 4. Architecture

### 4.1 Layers

```
 ┌───────────────────────────── adapters (async, effectful) ───────────────────────────┐
 │ triad-http (axum)   triad-bus (outbox relay, NATS/SQS)   triad-store-* (memory, pg)  │
 │ triad-sim (virtual time, seeded faults)   triad-infra (dev supervisor, IaC)           │
 └──────────────▲───────────────────────────────▲───────────────────────────────────────┘
                │ ports (dyn-compatible, boxed futures): EventStore, StateStore, Clock, IdGen, Bus
 ┌──────────────┴───────────────────────────────┴───────────────────────────────────────┐
 │ triad-runtime (M1b): decode → load → decide → check → persist+outbox → publish        │
 └──────────────▲───────────────────────────────────────────────────────────────────────┘
                │ trait Aggregate / Spec / App (erased registry)
 ┌──────────────┴───────────────────────────────────────────────────────────────────────┐
 │ triad-core (M0)  sync only; deps: serde, serde_json, schemars.  NO tokio/sqlx/axum.   │
 └──────────────────────────────────────────────────────────────────────────────────────┘
```

**Hard rule (enforced by `scripts/check.sh`):** `cargo tree -p <crate> -e normal` for `triad-core` **and every domain crate** must not contain `tokio`, `async-std`, `futures`, `sqlx`, `axum`, `hyper`, `tower`, `clap`. The domain crate of an application depends on `triad-core` (+ serde/thiserror, later `triad-derive`), never on adapters. The per-app `triad` binary lives in a **sibling crate** (`bank-triad`), not in the domain crate, so adding the MCP/CLI/async dependencies later never touches the domain crate (review A2).

### 4.2 The decider contract

An aggregate is a decider: `decide` turns *(current state, command, deterministic context)* into events or a domain error; `evolve` folds one event into state. The real trait is in §9.1; the rules:

- **Bounds are decided now because changing them later breaks every user** (review D1): the aggregate, `Command`, `Event`, `Error` and `Id` are `Send + Sync + 'static` (so M1 axum futures compile); the state is `Serialize + DeserializeOwned` (state-stored rows must load); `Command`/`Event`/`Error`/`Id` are `JsonSchema` (they are public API); the **state is not required to be `JsonSchema`** (it is internal; opt in with `state_schema()`), so `uuid`/`chrono`/`rust_decimal` fields do not force schemars features.
- **Initial state** is `fn initial() -> Self` (not `Default`), so authors can use either a status field or `enum Account { New, Open { .. } }`. Lifecycle ("not created yet") is modelled as a state value, not `Option`.
- **Identity.** `type Id` is the aggregate's identity; the stream key is `"{NAME}/{id}"`. Ids are **minted at the edge** (`IdGen`, UUIDv7 in M1b), never by `decide`. Commands do not carry their own target id; the runtime envelope does. `decide` does not see its own id in M0; M1b adds `ctx.aggregate_id` (non-breaking because `Ctx` is `#[non_exhaustive]`). New ids needed *inside* a decision (e.g. a child entity) arrive in the command.
- **`Ctx`** is `#[non_exhaustive]`, built with `Ctx::new(now_ms).with_actor(..)`. It carries `now_ms` and `actor` in M0; M1 adds aggregate id, tenant, correlation id. Time and randomness are inputs, never ambient.
- **`evolve` is total** (infallible). Corrupt histories are detected by invariants: `Aggregate::replay_checked(events)` folds with invariants checked before and after every event; the harness does the same for `given` and emitted events. Production (M1b) **also checks invariants on the post-decision state before commit**, in release builds too (microseconds next to I/O): a violation commits nothing and returns `triad.invariant_violated` (review B11). The bank example's `evolve` saturates to stay total, which can quietly absorb corruption; that is exactly why the invariant check (and the pre-commit check) exist and why M0's `replay_checked` test uses a corrupt history.
- **Commands and events are enums with serde's default external tagging**; the variant name is the tag. M0 detects other representations and reports `unsupported_representation`; the derive (M1a) removes the dependence on serialization for names. Rules are in §4.7.
- **Declarations** (`Aggregate::declaration()`): doc, commands (`emits`, `errors`, doc), events (version, doc), errors (code, HTTP status, hint). M0 writes them by hand; **the gate checks the declaration against the enums in both directions** (§7.2) so drift is caught, not trusted. M1a's derive generates them.
- **Invariants** are `Invariant::new(id, doc, fn(&State) -> bool)` — non-capturing `fn` pointers so they are `Copy`, listable and reusable by property tests and the runtime.
- **Scenarios** are data (`Spec::scenarios()`), executed by the harness and listed in the catalog. `Spec` is a separate trait on purpose (the runtime needs only `Aggregate`), but note that scenario code ships in release binaries.

### 4.3 Persistence per aggregate

Chosen at **registration**, not in the domain crate:

```rust
App::new("bank")
    .aggregate::<Account>(Persistence::EventSourced)
    .aggregate::<Ledger>(Persistence::StateStored)
```

| | EventSourced | StateStored |
|---|---|---|
| Truth | event stream (expected-revision append) | state row (expected row revision; row = serde JSON of the state) |
| Events | the log | written to the **outbox** in the same transaction (not retained as truth) |
| Rehydrate | fold events (+ snapshot every N later) | load row (hence `DeserializeOwned` on the state) |
| Scenarios | `given` events folded through `evolve` from `initial()` | identical |
| Evolution | event versions + upcasters (§4.6) | `state_version` + state upcasters (§4.6): the serde shape of the state **is** the table schema |
| Catalog | `persistence: "event_sourced"` | `persistence: "state_stored"` |

Switching an existing aggregate's mode is a **migration**, and the API is a flag, so the runtime enforces it (review A7): each aggregate's persistence mode is recorded in store metadata at first start, and the runtime **refuses to start on a mismatch**. It also refuses to start if a registered aggregate's persistence has no configured store. M1's adapter conformance suite runs every scenario against *each* persistence adapter and additionally tests revision conflicts, rollback and outbox atomicity.

### 4.4 Registry

`App` is a plain builder holding erased entries (`Box<dyn Registered>`; dyn-compatible, no async). `App::aggregate::<A: Spec>(persistence)` records the call site (`#[track_caller]`) and captures everything needed for `catalog()` and `run_all()`. **Registration problems (duplicate aggregate name) do not panic**: they are recorded and reported as `registration_error` violations by `check` and visible in `describe`, so an agent gets structured output instead of a backtrace. `App::runner("cargo run -q -p bank-triad --")` sets the command prefix used in failure-context `next` hints. M1 adds `.projection::<P>()` (§10.7), `.http(routes)`, `.resource(Resource::…)`. One file, one function, readable top to bottom.

M1b extends the erasure point for name-based dispatch: `Registered::execute_json(&self, rt: &Runtime, id: &str, command: Value, meta: Meta) -> BoxFut<Result<Value, ExecError>>`. This is why `Command: DeserializeOwned`: HTTP, queue consumers and CLI tools dispatch `("Account", "42", {"Withdraw": {…}})` without static types. The typed `Runtime::execute::<A>` is a thin wrapper over the same path.

### 4.5 Async boundary and delivery semantics

- **Async only in adapters.** `triad-runtime` (M1b) uses tokio. Ports are **dyn-compatible traits returning boxed futures** (`type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>`) so one `Runtime` can hold an `Arc<dyn EventStore>` *and* an `Arc<dyn StateStore>` (per-aggregate persistence needs both). One boxed allocation per I/O call is noise next to the I/O. (Native `async fn` in traits is not dyn-compatible; the doc's earlier claim that generics are "erased at registration" with return-position `impl Future` was wrong — review A3.)
- **Delivery:** atomic local persistence + outbox; **at-least-once** to brokers; consumers dedupe by event id (`event_id` is the dedupe key; `(aggregate, aggregate_id, revision)` is the unique position). Never exactly-once.
- **External calls** happen outside aggregate transactions; process managers record outcomes as subsequent commands (§10.7; until M2a, external calls are out of scope and `http_dependency` is a declaration only).
- **Simulation fidelity** depends on user code not calling `tokio::spawn`, `Instant::now`, `SystemTime::now`, or `rand` directly in adapters; the framework supplies `ctx.now()`, `Clock`, `IdGen`, `Spawner` ports and `triad check --lints` flags the direct calls (§7.5).

The full runtime semantics (envelope, idempotency, conflicts, errors, tenancy) are specified in §4.8 **before** any M1b code is written.

### 4.6 Event and state evolution

Events carry a declared `version` **per variant** (`EventDecl::version`; in the derive, `#[model(version = N)]` on the *variant*, not on the enum). M1c: `triad diff <old.model.json> <new.model.json>` is deliberately small — it reports added/removed commands, events and errors; an **event schema changed without a version bump → error**; a **state schema changed for a StateStored aggregate → warning** (needs `state_schema`). The committed `triad.model.json` therefore **includes schemas** (still location-free) so the diff has the shapes to compare; `--no-schemas` remains a CLI flag for a smaller agent context, not for the snapshot. Full JSON-Schema-compatibility classification (`$ref`, `oneOf`, narrowing) is out of scope until proven necessary. Upcasters are explicit functions registered per event version; tests replay historical fixtures through them. StateStored aggregates get `state_version` plus state upcasters on load. New invariants must never silently invalidate old histories: a new invariant requires either an explicit migration or a `since` revision marker.

### 4.7 Names and codes (the join keys of the whole catalog)

These rules are enforced by `check` in M0 (violation kinds in parentheses):

- Aggregate names, command variants, event variants: PascalCase identifiers. **The serde wire name is canonical**: the catalog, scenarios, the graph and (M1) HTTP all use it. M0 sees whatever serde serializes, so `#[serde(rename)]` changes the name everywhere consistently; the M1 derive must honour serde's `rename`/`rename_all` or forbid them (forbid, D-27). **A hole in M0:** `#[schemars(skip)]` or `#[serde(skip)]` / `skip_serializing` / `other` on a command or event variant hides it from the schema the gate reads, so the variant can slip through undeclared and untested; AGENTS.md rule 4 forbids those attributes. The M1a derive closes the hole.
- Command/event enums must be externally tagged (`unsupported_representation` if the schema says otherwise; a scenario that exercises an internally tagged unit variant also fails with an explanatory message).
- **Every enum variant must be declared, and every declared name must exist as a variant** (`command_not_declared`, `event_not_declared`, `declared_without_variant`).
- Error codes match `^[a-z][a-z0-9_]*\.[a-z][a-z0-9_]*$` and are **unique per application** (`invalid_error_code`, `duplicate_error_code`). Codes in the `triad.*` namespace are reserved for the framework (§4.8).
- Scenario names are unique per aggregate (`duplicate_scenario_name`) because they are graph ids (`scenario:Account/<name>`).
- Measured coverage is **qualified by aggregate** (`Account.Withdraw`, `Account/account.not_open`), so one aggregate cannot hide another's unexercised error.
- Helper functions that build scenarios need `#[track_caller]`, or the reported `source` is the helper's line.

### 4.8 Runtime contract (M1b — write the code against this)

- **Identity & streams:** `StreamKey = "{aggregate}/{id}"`; revision starts at 0 (empty) and increases by 1 per event. **Tenancy decision (D-28): v1 is single-tenant.** `Meta` and `Ctx` reserve `tenant: Option<String>`, and the stream-key format reserves an optional `"{tenant}:"` prefix, so adding tenancy later is not a storage migration.
- **Envelope / outbox row:** `{event_id (UUIDv7), stream, aggregate, aggregate_id, revision, type, version, occurred_at_ms, correlation_id, causation_id, actor, tenant?, idempotency_key?, payload}`. `event_id` is the consumer dedupe key.
- **Dispatch:** `Runtime::execute_json(aggregate, id, command_json, meta)` (name-based, via the registry) and typed `execute::<A: Aggregate>(id, command, meta)`; both run the same pipeline: decode (serde; failure → `triad.invalid_command`) → load → `decide` → **declaration check** → **invariant check on the post-state** → append with expected revision + outbox + idempotency record → return events and new revision.
- **Fail closed in release:** an undeclared emitted event/error, or a violated invariant, **commits nothing** (`triad.invariant_violated`, 500; undeclared behaviour → `triad.undeclared_behaviour`, 500). Committing an undeclared event would poison every consumer that trusts the catalog, so we do not "log + metric" and continue.
- **Optimistic concurrency:** on a revision conflict `decide` is pure, so the runtime reloads and retries automatically (default 3 attempts, jittered) and then returns `triad.conflict` (409).
- **Idempotency:** `Meta.idempotency_key`, scoped per `(aggregate, aggregate_id)`, stored **in the same transaction** as the commit; the stored outcome covers both success (revision + event ids) and **domain rejection** (error code); a repeated key with a different payload hash returns `triad.idempotency_mismatch` (409); keys expire after a configurable TTL (default 24 h).
- **Framework errors (reserved `triad.*` namespace, listed in the catalog and rendered as problem+json):** `triad.conflict` 409, `triad.invalid_command` 400, `triad.unknown_aggregate` 404, `triad.idempotency_mismatch` 409, `triad.invariant_violated` 500, `triad.undeclared_behaviour` 500, `triad.unavailable` 503, `triad.unauthorized` 401/403. `ExecError<E> = Domain(E) | Framework(TriadError)`.
- **Hot-path naming:** the runtime needs `variant_name(&self) -> &'static str` without serializing; the derive provides it (`ModelEnum`), which is one reason the derive precedes the runtime.

## 5. One model, many outputs

```
 Rust types + Aggregate impls + Spec scenarios + App registry (+ Resources, Routes, Projections in M1)
                                 │  executed, not parsed
                                 ▼
                          Catalog (JSON, versioned, hashed)
   ┌────────────┬────────────────┼──────────────────┬───────────────┬───────────────┐
   ▼            ▼                ▼                  ▼               ▼               ▼
 describe    check (scenarios  query CLI /       Gherkin         OpenAPI 3.1 /   IaC / dev stack /
 --json      + coverage gate)  thin MCP shim     + AGENTS.md     AsyncAPI 3.0    compose (M1–M3)
```

**What actually changes agent behaviour, honestly (review F).** In M0 the win is `assert_passes` panicking with JSON *inside `cargo test`*, because that is the loop agents already run. `describe` and `query` barely matter at M0 scale (the whole bank domain is one ~400-line file an agent will simply read). The catalog pays off on **cross-cutting questions** — `affected`, `path`, route → command → event → projection → resource — which arrive in M1/M2. We build the catalog now because the gate and the failure context are built on it and because its shape is a shared contract (§6), not because `describe` is the M0 headline.

### 5.1 Catalog schema (format version 1)

Produced by `App::catalog()`; pure (connects to nothing, runs no scenarios). Shown below as **actually emitted** by the spike (`cargo run -q -p bank-triad -- describe --json --no-schemas`), abridged to one command/event/error/invariant/scenario (arrays truncated, values unchanged). Key order in real output is alphabetical inside embedded values (`serde_json::Value` maps) and field-declaration order elsewhere. `model_hash` is **deterministic**: it changes only when the model changes, never with source locations or build.

```json
{
  "catalog_version": 1,
  "generator": "triad-rs 0.0.1",
  "language": "rust",
  "app": "bank",
  "model_hash": "fnv1a64:a439da156be8c9a4",
  "aggregates": [
    {
      "name": "Account",
      "doc": "A customer's bank account. The balance may go negative down to the overdraft limit.",
      "persistence": "event_sourced",
      "registered_at": "examples/bank/src/lib.rs:13",
      "rust_types": {
        "state": "bank::account::Account",
        "command": "bank::account::AccountCommand",
        "event": "bank::account::AccountEvent",
        "error": "bank::account::AccountError"
      },
      "commands": [
        {
          "name": "Withdraw",
          "doc": "Withdraw funds; rejected if the balance would drop below minus the overdraft limit.",
          "emits": [
            "Withdrawn"
          ],
          "errors": [
            "account.not_open",
            "account.amount_too_large",
            "account.insufficient_funds"
          ],
          "scenarios": [
            "Lifecycle: open, deposit, then overdraw is rejected",
            "Withdrawal within the overdraft succeeds",
            "Withdrawal beyond the overdraft is rejected",
            "Withdrawal from an unopened account is rejected",
            "Withdrawal above the per-operation maximum is rejected"
          ]
        }
      ],
      "events": [
        {
          "name": "Withdrawn",
          "doc": "Funds were withdrawn.",
          "version": 1
        }
      ],
      "errors": [
        {
          "code": "account.insufficient_funds",
          "http": 422,
          "hint": "Retry with an amount <= available_cents in the error."
        }
      ],
      "invariants": [
        {
          "id": "balance_within_overdraft",
          "doc": "Balance never drops below minus the overdraft limit."
        }
      ],
      "scenarios": [
        {
          "name": "Withdrawal within the overdraft succeeds",
          "source": "examples/bank/src/account.rs:366",
          "kind": "command",
          "given": [
            {
              "Opened": {
                "overdraft_limit_cents": 100,
                "owner": "alice"
              }
            },
            {
              "Deposited": {
                "amount_cents": 50
              }
            }
          ],
          "steps": [
            {
              "command": "Withdraw",
              "when": {
                "Withdraw": {
                  "amount_cents": 120
                }
              },
              "then": [
                {
                  "events": [
                    {
                      "Withdrawn": {
                        "amount_cents": 120
                      }
                    }
                  ]
                },
                {
                  "state": "balance is -70"
                }
              ]
            }
          ]
        }
      ]
    }
  ],
  "resources": [],
  "coverage": {
    "commands_with_scenarios": "3/3",
    "uncovered_commands": [],
    "errors_without_scenario": []
  }
}
```

Measured on the spike: the bank aggregate (3 commands, 12 scenarios) is 14 KB with `--no-schemas` and 23 KB with schemas. A real application will be orders of magnitude bigger — **the full dump is never the default agent context; slices are** (§5.3).

**Field rules.**

- `catalog_version` bumps on breaking schema changes; consumers must reject unknown major versions. **Catalog structs carry `#[serde(default)]` on fields added after v1 (`resources`, `coverage`, `kind`, …)** so newer readers load older files; `catalog_version` is not yet validated on load (M1a) (and `schemas` is `Option`, omitted by `--no-schemas`, so CLI output round-trips into `Catalog`: tested).
- `language` (`"rust"` here, `"typescript"` for TriadJS) is part of the envelope from M0.
- `model_hash` is FNV-1a-64 over the serialized **static model** (aggregates incl. schemas, resources). It is computed by serializing a **location-free copy of the structs** (`registered_at`, scenario `source` and `rust_types` blanked) — not by deleting keys from JSON (an earlier version deleted every key named `source`/`registered_at` at any depth, which also deleted user fields in scenario data; review D12; unit test `hash_ignores_source_locations_but_not_user_fields_named_source`). Canonical order comes from struct field order plus `serde_json`'s sorted maps for embedded values (**no `preserve_order` feature**: it would be unified across the user's whole dependency graph). **Decision D-12 stands: FNV, no SHA-256 switch** (change detection does not need cryptography; a format switch would churn every committed `triad.model.json`). Because schemas are hashed, a schemars upgrade that changes its output changes the hash; that is the intended signal. A *slice* keeps the whole app's `model_hash` (it identifies the model the slice came from).
- `source` / `registered_at` are `file:line` from `#[track_caller]` (scenarios, registration). Command/event source locations arrive with the derive. Locations are **not** part of the hash.
- `schemas` use JSON Schema **2020-12** (schemars 1.x with `SchemaSettings::draft2020_12()` set explicitly, because schemars' docs warn the default may change): `id`, `command`, `event`, `error`, plus `state` only when the aggregate opts in. 2020-12 is what OpenAPI 3.1 expects.
- Scenarios have a **`kind`** (`"command"` in M0; `"projection"`, `"reactor"` reserved) and **`steps[]`** (`{command, when, then[]}`); a single-step scenario is the common case. The shape is shared with TriadJS (§6), so these are reserved now rather than added later.
- `then` entries are `{events: [...]}` (`then_no_events` is `{events: []}`), `{error: "code"}`, `{state_eq: {...}}` (serializable expected state) or `{state: "label"}` (opaque predicate; only the label reaches the catalog).
- `resources` is reserved (empty array) in M0 and filled from M1 (§8.1).
- Anything the framework cannot see inside is marked opaque (invariants: `fn` pointers; M1 adds `"implementation": {"kind": "opaque_rust", "source": "…"}`); we never claim to have inferred business logic.
- `rust_types` (type paths from `std::any::type_name`) is informational, for tooling that generates stubs; it is not part of the hash.

**Reserved names (do not use for other things):** `routes[]`, `projections[]`, `subscriptions[]`, `channels[]`, `resources[]` (typed, §8.1), per-command `routes`, `authorization`, `idempotency`, `implementation`, per-event `consumed_by`/`topics`, `build` (git sha), `since` for invariants.

### 5.2 Declared vs measured coverage

| | Where | Meaning |
|---|---|---|
| **Declared** | `catalog.coverage` (static) | Computed from scenario data without running anything: commands with ≥1 scenario, `uncovered_commands`, error codes no scenario expects. |
| **Measured** | `check` output (`measured`) | Computed from an actual run, **qualified by aggregate**: commands executed (`Account.Withdraw`), events emitted, error codes returned (`Account/account.not_open`), tied to `model_hash`. Later: seed + timestamp (property/sim runs). |
| **Code coverage** | not provided | Out of scope; use `cargo llvm-cov`. We never conflate it with scenario coverage. |

`uncovered_commands` is the agent's to-do list, and each `command_without_scenario` violation carries a **ready-to-paste scenario stub** (`stub` field), the same trick §7.4 uses for property-test counterexamples.

### 5.3 Sliced queries (library functions in M0; CLI in M0; thin MCP later)

All are pure functions over `Catalog`, so the CLI, the MCP shim and tests share one implementation.

| Query | Returns | M |
|---|---|---|
| `list_aggregates()` | name, doc, persistence, command names, event names — the agent's first call | 0 ✅ |
| `aggregate(name)` / `slice_aggregate(name)` | full model (or a catalog containing only it) | 0 ✅ |
| `scenarios_for(aggregate, command)` | scenarios exercising a command | 0 ✅ |
| `uncovered_commands()` | `Aggregate.Command` with no scenario | 0 ✅ |
| `affected(id)` | everything that must be reviewed if `id` changes (reverse reachability over the dependency graph below), grouped by kind with the edge path as `reason` | 1a |
| `path(from, to)` | shortest labelled path between two nodes, e.g. `route:POST /accounts/{id}/withdrawals → command:Account.Withdraw → event:Account.Withdrawn → projection:AccountView` | 1a (routes: 1b) |
| `explain_error(code)` | declaration, hint, commands that may return it, scenarios that trigger it | 1a |
| `resources_for(node)` | infra resources a command/route depends on | 1c |

**Dependency graph (M1a)** is derived from the catalog: node ids `aggregate:Account`, `command:Account.Withdraw`, `event:Account.Withdrawn`, `error:account.insufficient_funds`, `scenario:Account/<name>`, `route:POST /accounts/{id}/withdrawals`, `projection:AccountView`, `resource:database:pets`. Edges: `aggregate contains command|event`, `command emits event`, `command may_reject error`, `scenario exercises command`, `scenario expects event|error`, `route invokes command`, `event consumed_by projection`, `aggregate persisted_in resource`, `command uses resource`.

### 5.4 CLI: a per-app `triad` binary in its own crate

Rust cannot load an application's registry without compiling it, so there is no generic `triad` that introspects arbitrary projects. Pattern (D-11): a **tiny sibling crate** next to the domain crate, so the domain crate never depends on CLI/MCP/async crates:

```rust
// examples/bank-triad/src/main.rs — the entire file
fn main() -> std::process::ExitCode {
    triad_cli::run(bank::app(), std::env::args().skip(1))
}
```

Run with `cargo run -q -p bank-triad -- <command>` (always `-q -p <pkg>`: with several apps, `--bin triad` alone is ambiguous). A thin `cargo triad …` shim (M1c) forwards to the project's per-app binary and hosts the commands that don't need the app linked (`dev`, `new`, `diff`).

| Command (M0) | Behaviour |
|---|---|
| `describe [--json] [--aggregate NAME] [--no-schemas] [--no-locations]` | Catalog (human summary without `--json`). |
| `check [--json [--all-results]] [--strict]` | Runs all scenarios, enforces declarations/invariants/naming and the coverage gate; exit 1 on failure; `--strict` turns warnings (unexercised errors/events) into failures. |
| `query list_aggregates \| scenarios_for AGG.CMD \| uncovered_commands` | JSON. |

**Argument parsing is hand-written (no `clap`, D-10) but strict:** an unknown flag, a flag missing its value, or a stray argument is an error with usage text and **exit code 2** (agents mistype flags; silently ignoring `--strcit` is how a check "passes"). M1a adds: `test --json` (JSON lines), `query affected|path|explain_error`, `gherkin`, `agents-md`, `schema catalog`. M1c adds (shim): `dev`, `diff`.

### 5.5 Agent access: CLI queries and `AGENTS.md` first, MCP as a thin shim later

A long-lived MCP process **linked to the app** would serve a stale model after the agent edits code ("freshness equals the last compile" is false for a running process; a confidently wrong catalog is worse than none — review F). So:

- **M0–M1a:** CLI `query`/`describe` (always fresh: each call compiles-and-runs) + a ~15-line `AGENTS.md` (§12 T13; generated from M1a). This gives Claude Code and Codex the same capability with guaranteed freshness.
- **M1c/M2a:** `triad mcp`, a stdio MCP server **in the `cargo triad` shim, not linked to the app**, built on the official Rust SDK `rmcp`. Each tool call re-runs `cargo run -q -p <pkg> -- describe --json --no-schemas` (cached by source mtime/hash) and answers from the result.

Verified: `modelcontextprotocol/rust-sdk` is the official Rust SDK (4,186 stars on 2 Dec 2026; crate `rmcp` 3.12.1 published 2 Dec 2026; the repo's license file says the project is transitioning from MIT to Apache-2.0, so pin and re-check licensing at adoption).

| Tool | Args | Returns |
|---|---|---|
| `list_aggregates` | – | summaries (§5.3) |
| `get_aggregate` | `name`, `include_schemas?` | aggregate model |
| `scenarios_for` | `aggregate`, `command` | scenarios (given/when/then) |
| `uncovered_commands` | – | to-do list with scenario stubs |
| `affected` | `id` | impacted nodes with reasons |
| `path` | `from`, `to` | labelled path |
| `explain_error` | `code` | declaration + usage |
| `run_check` | `strict?` | `CheckReport` JSON (same as `check --json`) |
| `resources` | `node?` | declared infra |

Tool descriptions must state *when* to call them ("call `list_aggregates` first; call `affected` before editing a command") because the research found agents ignore tools they don't understand and fall back to grep. No LLM is involved anywhere.

### 5.6 Generated outputs

| Output | From | Milestone |
|---|---|---|
| `triad.model.json` (committed, location-free) | `describe --json --no-schemas` | M0 (T14), M1c (`triad sync` + CI check that it is current) |
| `AGENTS.md` / `CLAUDE.md` snippet (commands to run, how to query the model, conventions, the most important rules) | catalog + a static template | hand-written M0, generated M1a |
| Gherkin `.feature` (output only, never parsed back) | scenarios | M1a |
| OpenAPI 3.1 | routes + command/error schemas (JSON Schema 2020-12 maps directly; no utoipa needed) | M1b (basic), M2a |
| AsyncAPI 3.0 | events/topics/channels | M2b |
| Mermaid/DOT of the dependency graph | graph | M2a |
| Docs site (markdown per aggregate) | catalog | M2a |
| Docker Compose + env wiring | resources | M1c |
| Terraform/OpenTofu (Rust apps), CDK (TriadJS apps) | resources | M3 |

## 6. Relationship to TriadJS

Verified against `/home/box/triadjs` (main, up to date on 2 Dec 2026): TriadJS is **endpoint-centric** — one TypeScript definition drives validation, static types, OpenAPI 3.1, AsyncAPI 3.0, BDD behaviors, Gherkin, Drizzle schemas and frontend query hooks. Its CLI has `docs`, `gherkin`, `test`, `validate`, `fuzz`, `mock`, `new`, `frontend`, `db`; it has **no introspection-JSON command and no `triad dev`**, and its AWS deployment story is a hand-written cookbook (Lambda adapter is HTTP-only). TriadJS is MIT licensed.

**Decision (D-16): share a catalog envelope, not a type system or scenario semantics.** (Review A15: TriadJS scenarios are request/response behaviours, ours are event-given/command-when; a shared shape without shared meaning would promise interop that doesn't exist.)

- **Shared envelope** (identical keys and semantics): `catalog_version`, `generator`, `language`, `app`, `model_hash`, `resources[]`, `coverage`; types as **JSON Schema 2020-12**; scenarios share only the outer fields `{name, source, kind}` and a `steps[]` container. The **`kind` discriminator** says how to read the rest (`"command"` = given events/when command/then events|error|state; a TriadJS `"request"` kind would be request/response).
- **Rust-only sections:** `aggregates`, `events`, `invariants`, `persistence`.
- **TS-only sections (proposed):** `endpoints` (method/path/request/responses/behaviors), `channels`.
- The envelope's own JSON Schema is emitted by `triad schema catalog` (M1a; derive `JsonSchema` on `Catalog`), so TriadJS can validate/codegen against it.

What this buys: one set of agent instructions and (later) one MCP shim for both runtimes; a TriadJS frontend can consume the Rust service's **OpenAPI** (M1b+) with the existing `@triadjs/frontend` hooks; `resources[]` use the same primitives (§8.1) so `triad dev` can later serve both. TriadJS-side work (not part of this repo's M0–M2): add `triad describe --json` that dumps the router (it is already data), and a `resources` declaration mirroring §8.1.

## 7. Testing

Every layer reuses the same scenario vocabulary, and every failure is printed in that vocabulary.

### 7.1 Scenarios (M0)

A scenario is `given` events, then one or more **steps** (`when` a command, `then` expectations). Inside `impl Spec for Account`, always start with `Self::scenario(..)` (it pins the aggregate type so closures in `then_state` infer; `Scenario::new` still works when no closure is used). Real code from the spike (`examples/bank/src/account.rs`):

```rust
Self::scenario("Withdrawal within the overdraft succeeds")
    .given([opened(100), E::Deposited { amount_cents: nz(50) }])
    .when(C::Withdraw { amount_cents: nz(120) })
    .then_events([E::Withdrawn { amount_cents: nz(120) }])
    .then_state("balance is -70", |s| s.balance_cents == -70),

// multiple steps: each `.when` starts a new step; `then_*` attach to the last one
Self::scenario("Lifecycle: open, deposit, then overdraw is rejected")
    .when(C::Open { owner: "alice".into(), overdraft_limit_cents: 0 })
    .then_events([opened(0)])
    .as_actor("alice")
    .when(C::Deposit { amount_cents: nz(50) })
    .then_events([E::Deposited { amount_cents: nz(50) }])
    .when(C::Withdraw { amount_cents: nz(51) })
    .then_error("account.insufficient_funds"),
// `.at(now_ms)` / `.as_actor(..)` apply to the *next* `when` and then carry forward;
// write them before the `when` they apply to (between `when` and `then_*` is a build error).
```

Expectation vocabulary: `then_events`, `then_no_events`, `then_error(code)`, `then_state_eq(&expected_state)` (**serializable**: the expected state appears in the catalog and in failure context), `then_state(label, closure)` (arbitrary predicate; boxed `Fn`, so capturing closures work; only the label reaches the catalog). Builders: `.given`, `.at(now_ms)`, `.as_actor(..)`. Contradictory expectations (`then_error` + `then_events`) and steps with no expectation are reported as failures.

For each scenario the harness: (1) folds `given` through `evolve` from `initial()`, checking invariants after every event and **serde round-tripping each event**; then, per step, (2) round-trips the command; (3) looks up the command declaration; (4) calls `decide` **twice and compares** (a cheap determinism *smoke check*: it reliably catches counters, interior mutability and RNG use, but not a clock read twice within the same tick; the real defence is a lint pass over domain crates (`clippy.toml` `disallowed-methods`/`disallowed-types` for clock, RNG, fs, net, thread and env access, plus `triad check --lints`; **not built in M0, scheduled for M1a**) and the M2c simulation); (5) on success verifies every emitted event is declared, listed in the command's `emits` and round-trips, folds the events and re-checks invariants; (6) on rejection verifies the error code is declared and listed in the command's `errors`; (7) evaluates the expectations. (The earlier "state unchanged on rejection" check was dropped: `decide(&self)` cannot mutate, so it verified nothing.) Every scenario records its `file:line` via `#[track_caller]`; helper functions that return scenarios need `#[track_caller]` too.

Scenarios are **data**: the same value runs as a test, appears in the catalog (given/steps as JSON), and (M1a) renders as Gherkin.

### 7.2 Coverage gate (M0)

`check` fails (exit 1; `assert_passes` panics) with structured violations (`kind` is a closed, published enum):

| Kind | Severity | Meaning |
|---|---|---|
| `scenario_failed` | error | a scenario failed (message + JSON context) |
| `command_without_scenario` | error | a declared command has no scenario (carries a stub) |
| `command_not_declared`, `event_not_declared` | error | an enum variant exists but is missing from `declaration()` — **this closes the "add a variant, gate stays green" hole** (variant names are read from the schemars `oneOf` of the command/event schemas) |
| `declared_without_variant` | error | `declaration()` names a command/event the enum doesn't have |
| `unsupported_representation` | error | command/event enum is not externally tagged |
| `dangling_reference` | error | `emits`/`errors` of a command names something undeclared |
| `invalid_error_code`, `duplicate_error_code`, `duplicate_scenario_name` | error | naming rules (§4.7) |
| `registration_error` | error | e.g. aggregate registered twice |
| `no_aggregates`, `aggregate_without_scenarios` | error | nothing registered, or a registered aggregate has no scenarios (a forgotten `.aggregate::<X>()` is never tested) |
| `duplicate_declaration` | error | the same command or event is declared twice |
| `invalid_name`, `reserved_error_code` | error | PascalCase names (§4.7); `triad.*` codes are reserved for the framework |
| `todo_scenario_name` | error | a scenario is still named `TODO…` (the framework's own stubs are; any case) |
| `spec_panicked` | error | any `Aggregate`/`Spec` associated function (`declaration`, `scenarios`, `invariants`, `state_schema`, or a `JsonSchema` impl) panicked while the model was built |
| `error_declaration_mismatch` | warning (error with `--strict`) | error-enum variant count differs from the declared codes |
| `error_never_exercised`, `event_never_emitted` | warning (error with `--strict`) | declared but no scenario triggers it |
| `command_error_never_exercised`, `command_emit_never_observed` | warning (error with `--strict`) | a command declares an error/event that no scenario *of that command* produces (per-command, not per-aggregate) |

Error-enum completeness is only approximated in M0: the gate warns (`error_declaration_mismatch`) when the number of variants in the error schema differs from the number of declared codes; exact variant→code completeness arrives with the derive, because codes are not variant names. A one-line test wires the gate into `cargo test`. `assert_passes` is **strict** (warnings fail too, so the agent's main loop sees them); `assert_passes_with(&app, CheckOptions::lenient())` opts out:

```rust
#[test] fn spec() { triad_core::assert_passes(&bank::app()); }
```

### 7.3 Failing tests print JSON context (M0)

Context is built **on failure only** (passing scenarios add nothing to `check --json` unless `--all-results` is given). `assert_passes` panics with the error violations and each failing scenario's context. Real output of the negative test `crates/triad-core/tests/gate.rs::assert_passes_panics_with_context` (abridged: one failing scenario, one of two violations):

```json
{
  "failing_scenarios": [
    {
      "aggregate": "Bad",
      "failures": [
        "command `Reset` emitted `Incremented` but declares emits [\"WasReset\"]",
        "expected events [WasReset], got [Incremented]"
      ],
      "given": [],
      "next": "cargo run -q -p bank-triad -- describe --json --no-schemas --aggregate Bad",
      "scenario": "reset wrongly emits Incremented",
      "source": "crates/triad-core/tests/gate.rs:127",
      "state_before": {
        "n": 0
      },
      "steps": [
        {
          "detail": {
            "actual": {
              "events": [
                "Incremented"
              ]
            },
            "command": "Reset",
            "ctx": {
              "actor": null,
              "now_ms": 0
            },
            "declaration": {
              "emits": [
                "WasReset"
              ],
              "errors": []
            },
            "expected": [
              {
                "events": [
                  "WasReset"
                ]
              }
            ],
            "state_after": {
              "n": 0
            },
            "state_before": {
              "n": 0
            }
          },
          "step": 1
        }
      ]
    }
  ],
  "violations": [
    {
      "aggregate": "Bad",
      "command": "Reset",
      "kind": "scenario_failed",
      "message": "scenario `reset wrongly emits Incremented` (crates/triad-core/tests/gate.rs:127) failed: command `Reset` emitted `Incremented` but declares emits [\"WasReset\"]; expected events [WasReset], got [Incremented]",
      "scenario": "reset wrongly emits Incremented",
      "severity": "error",
      "source": "crates/triad-core/tests/gate.rs:127"
    },
    {
      "aggregate": "Bad",
      "kind": "command_not_declared",
      "message": "command variant `Inc` exists on the enum but is not in `Bad::declaration()`; declare it (and give it a scenario)",
      "severity": "error"
    }
  ]
}
```

`next` is runnable as printed when the app sets `App::runner(..)` (the bank does: `cargo run -q -p bank-triad -- …`); it points at a **schema-free slice** of the aggregate. M1a adds the same payload to `triad test --json` JSON lines plus the relevant `affected` slice.

### 7.4 Property tests (M1a, crate `triad-test`, built on `proptest` 1.12 and `proptest-state-machine` 0.9)

Per aggregate the user supplies a **strategy for commands** (optionally state-aware: `fn(&State) -> BoxedStrategy<Command>`), because schemas cannot encode business laws. State-dependent command generation with shrinking is **not a one-liner**: build on `proptest-state-machine`'s `ReferenceStateMachine` (crates.io 0.9.0, 10 Oct 2026) with the aggregate as the system under test, rather than hand-rolling it. Property tests depend only on `triad-core`, are high-value for agents, and so sit in M1a, before the runtime. The harness generates command sequences and, after every step, checks:

1. every invariant;
2. `decide` does not panic;
3. emitted events/errors are within the command's declaration;
4. determinism: same state+command+ctx → same result (already checked per scenario in M0);
5. replay: folding all emitted events equals the incrementally evolved state;
6. serde round trip of every event and command (already per scenario in M0); golden fixtures for old event versions (upcasters, §4.6).

A failing case shrinks and is **printed as a ready-to-paste `Scenario::new(...)` block**, so a counterexample becomes a regression test by pasting. Schema-derived generators (from the JSON Schema + `minimum`/enums) are an M3 experiment for the structural half only.

### 7.5 Deterministic simulation (M2c, crate `triad-sim`)

- Runs the *runtime* (M1b) with simulated ports: `SimClock` (virtual time), `SimIdGen`, in-memory `EventStore`/`Outbox`/`Bus` with **fault injection** (duplicate delivery, reorder, crash between commit and publish, revision conflicts, scripted store failures), and our own tiny seeded PRNG (SplitMix64; deterministic across dependency upgrades, unlike `rand` internals).
- Single-threaded: sim ports return immediately-ready or virtual-time-scheduled futures driven by a small `block_on`; no tokio reactor, so runs are reproducible.
- A failing run is `{seed, trace}`; `triad sim replay --seed 0x…` reproduces it and `triad sim reduce` shrinks the trace into a `Scenario`.
- **Honest scope (G6):** guarantees hold only for effects routed through framework ports. `triad check --lints` greps adapter/domain crates for `tokio::spawn`, `std::thread::spawn`, `Instant::now`, `SystemTime::now`, `rand::` and reports them (heuristic lint; it never feeds the catalog). Real-database and real-broker tests remain necessary (§7.6).
- `turmoil`/`madsim` remain options for *network-level* simulation of multi-service setups, deferred to M4 because they require runtime-shaped code; the port-based simulator covers single-process faults.

### 7.6 Adapter conformance and contract tests (M1b–M2)

- **Conformance suite** (`triad-store-testkit`): any `EventStore`/`StateStore`/`Outbox` implementation must pass the same scenarios plus revision-conflict, rollback, outbox-atomicity and idempotency tests. Ships with memory and Postgres adapters; required before any other adapter is advertised.
- **Contract scenarios (M1b):** real requests through the real axum router with in-memory stores (`.request(post(..).json(..)).expect_problem("account.insufficient_funds")`), responses validated against the generated OpenAPI/AsyncAPI. Policy scenarios test *who* may call, explicitly (schemas can't).
- **Fidelity ladder** for infra-backed tests: see §8.4.


## 8. Infrastructure from code, the `dev` command, and bundling

Everything here is **M1c+** (it needs something to run, i.e. after the M1b vertical slice); M0 only reserves `resources: []` in the catalog. Evidence and verified facts are in `docs/research/research-infra-from-code.md`; this section is the decision.

### 8.1 Resource primitives

Encore's lesson (verified): declare *what the app needs* next to the domain code; static analysis/registration yields a model; the model drives local infra, docs, and agent context (Encore's `encore mcp`). Its trap is also verified: if you also own provisioning you become a cloud control plane, and hosted IfC can vanish (Shuttle's hosted platform shut down in early 2026; the repo is archived). **We copy the declaration model and the local-dev loop, and emit ordinary reviewable IaC instead of provisioning.**

| Primitive | Meaning | Local default | Prod mapping (AWS first, abstract by design) |
|---|---|---|---|
| `database` | SQL, Postgres first | official Postgres container, named volume, migrations applied | RDS/Aurora |
| `queue` | point-to-point jobs/commands | Postgres-backed or in-memory by default; emulator SQS (or ElasticMQ) when `--emulator` or when adapters use the AWS SDK directly | SQS |
| `topic` | fan-out | Postgres-backed/in-memory by default; emulator SNS under the same rule | SNS |
| `stream` | event log / bus | **Postgres-backed event store on the same `database`** (default); Kinesis/EventBridge only if explicitly requested | Postgres, or Kinesis / EventBridge |
| `bucket` | objects | emulator S3 (or local dir) | S3 |
| `cache` | Redis-style | Redis container or in-memory | ElastiCache |
| `cron` | schedule → command/endpoint | declared, **never auto-fired in dev** (trigger via `triad dev trigger <cron>`) | EventBridge Scheduler |
| `secret` | named reference, never the value in git | `.env.local` / process env | Secrets Manager / SSM |
| `http_dependency` | outbound service the app calls | stub/recorded base URL from env | real URL |

Catalog entry (M1), e.g.: `{"kind":"database","name":"ledger","engine":"postgres","env":["DATABASE_URL"],"migrations":"migrations/","used_by":["aggregate:Account"]}`. A resource is *data* in the catalog (the `Resource` types live in `triad-core`, §10.5); adapters bind it.

**How the primitives relate to the domain (review G2).** The outbox relay publishes domain events to **topics**; the binding is declared (`.topic("account-events").carries::<Account>()`, default **one topic per aggregate**). `stream` is the event log itself (Postgres by default, D-24), not a second transport. `queue` is for commands/jobs from outside the aggregate model. `cron` has no aggregate id, so it invokes a registered **handler/process manager** that fans out to commands (needs M2a; until then cron is declaration-only). `http_dependency` likewise is declaration-only until process managers exist.

### 8.2 `triad dev` (M1c for Postgres; M2b for the AWS emulator; hot reload later)

`triad dev` is a **process supervisor**, not a container runtime (D-14):

1. Read resources by running the app's own binary: `cargo run -q -p <app>-triad -- describe --json --no-schemas` (so `triad dev` need not link user code).
2. Start **Postgres** (official image via `docker`/`podman` CLI; named volume; apply migrations). Always real Postgres — never "RDS inside an emulator" as the SQL engine.
3. Only if an AWS-SDK-backed resource is in use (or `--emulator` is passed), start **Ministack** (the default emulator) or **AWS Emulator** (`--emulator aws`). Otherwise queue/topic/stream stay Postgres-backed or in-memory: one container fewer in the default loop.
4. Create buckets/queues/topics via the AWS SDK against the local endpoint (idempotent init).
5. Export the env contract (`DATABASE_URL`, `AWS_ENDPOINT_URL`, `AWS_REGION`, test credentials, `AWS_EC2_METADATA_DISABLED=true`; for AWS Emulator also `AWS_CA_BUNDLE`/`SSL_CERT_FILE`, `AWS_DISABLE_HOST_PREFIX_INJECTION=true`, endpoint host `127.0.0.1` not `localhost`).
6. Run the **app natively** (Encore's pattern — Encore runs the app natively and only Postgres in Docker; its pub/sub and cache are in-memory locally, which is why our default for queue/topic is also non-emulator) with `cargo watch`-style reload.
7. Also write a generated `docker-compose.dev.yml` for transparency/CI; `triad dev --compose-only` prints it.

Requirement: a Docker-compatible engine on the developer machine (Docker Desktop, Colima, Lima, Podman Machine on macOS/Windows; native Docker/Podman on Linux). If the app declares only a `database`, only Postgres is started. If it declares nothing, `triad dev` just runs the app.

### 8.3 Local stack choice (verified 2 Dec 2026)

| Component | Role | Why / caveat |
|---|---|---|
| **PostgreSQL (official image)** | The database the app really uses | Not emulated. |
| **Ministack** (`ministackorg/ministack`, MIT, 5,192★, last commit 2 Dec 2026 4:18 PM PT) — **default** | AWS API emulator on `:4566`; image `ministackorg/ministack` | No account/token; `PERSIST_STATE=1`+`STATE_DIR` persistence; `POST /_ministack/reset` for CI; Terraform/CDK/Pulumi compatible; 60+ services but only ~10 "fully featured" by their own catalog (rest partial) — read `https://ministack.org/docs/limitations` before relying on a service; S3/Aurora DSQL were not region-isolated at last check. |
| **AWS Emulator** (`aws/aws-emulator`, official AWS, CC0-1.0, 10,391★, created 11 Sep 2026) — **opt-in** | Official emulator; control-plane fidelity scored against real AWS per release; `aws_emulator_embedded` runs **in-process for Rust SDK tests** | **In-memory only** (no persistence; issue #20), one account/region per process, **does not evaluate IAM/resource policies** (not for security testing), unimplemented ops return 501, HTTPS on `127.0.0.1:9297` with a self-signed CA, **anonymous telemetry on by default** (Triad's wrapper must pass `--telemetry off`), macOS/Windows via a Docker image you build from AWS's Dockerfile (none published), no PRs accepted. |
| LocalStack | **Not default** | GitHub repo archived 23 Mar 2026; current releases need `LOCALSTACK_AUTH_TOKEN` incl. CI; free tier is non-commercial only. |
| Floci (`floci-io/floci`, MIT, 32,296★) | Alternative to Ministack on `:4566` | Fidelity not audited here; evaluate later if Ministack gaps bite. |
| DynamoDB Local (`amazon/dynamodb-local`), ElasticMQ (Apache-2.0) | Thin single-service fakes | Use when only that one API is needed. (`aws/dynamodb-local` is **not** a GitHub repo.) |
| MinIO | **Avoid** | GitHub repo archived; AGPLv3; community edition source-only. |

### 8.4 Test fidelity ladder

| Rung | What runs | Used for |
|---|---|---|
| 1 | In-memory ports/fakes (same traits) | `cargo test`, scenarios, property tests, simulation (default; milliseconds) |
| 2 | Real Postgres + Ministack (or AWS Emulator embedded in Rust tests) | `triad dev`, integration job, adapter conformance |
| 3 | Real AWS sandbox account (generated IaC applied to a throwaway stage) | IAM/policy, KMS, anything an emulator 501s or documents as partial |

Promote a test to a higher rung only when the lower one cannot catch the bug.

### 8.5 Generated IaC (M3)

- Rust apps: **OpenTofu/Terraform** first (language-neutral, reviewable, and Ministack is Terraform-compatible, so applying S3/SQS/SNS/IAM-shaped resources against the local endpoint is a useful smoke test; this does **not** extend to RDS/Aurora — the database is always real Postgres, and Ministack is only partial outside roughly ten services). TriadJS apps: **AWS CDK (TypeScript)** first (the TriadJS deploy cookbook already uses CDK/SAM). SST remains an optional later target.
- Output is an `infra/` directory a human commits and edits (Nitric's model — it generates Pulumi/Terraform — rather than Encore Cloud's hidden provisioner). `triad dev` never applies to production.
- Resources stay abstract (`database`, `queue`, `bucket`); AWS is the first binding, so Cloudflare/Supabase bindings are possible later without changing declarations.

### 8.6 Bundling and the youki decision — **not in v1** (D-14)

Justin asked whether the Rust server could run in a container, kept as low-level and bundled as possible, possibly using youki so the whole thing "ships as one thing". Verified facts (2 Dec 2026): youki (`youki-dev/youki`) is a Rust OCI runtime (runc's peer), Apache-2.0, 7,733★, last commit 2 Dec 2026, CNCF Sandbox since 17 Oct 2024. Its `libcontainer` crate (0.8.0, Apache-2.0) **can be embedded** (`ContainerBuilder … container.start()`), and rootless mode exists. But youki is **Linux-only** (kernel ≥ 5.3; README: local build only on Linux, Vagrant elsewhere), so macOS/Windows developers still need a Linux VM (Docker Desktop/Colima/Lima/Podman Machine) — embedding it removes none of the VM requirement. A runtime also does not pull images, manage networks/volumes or give you Postgres.

**Decision:**

| Question | Answer |
|---|---|
| Is a static musl binary in `scratch`/distroless enough for the *app*? | **Yes.** Build `x86_64/aarch64-unknown-linux-musl` (e.g. `cargo-zigbuild`, MIT, 2,737★, or the `clux/muslrust` image) and copy into `gcr.io/distroless/static:nonroot` or Chainguard `static` (**allocator caveat:** musl's allocator degrades under multi-threaded tokio load, so musl builds should set `mimalloc` or `jemalloc` as the global allocator; the simpler default is `gcr.io/distroless/cc` with glibc, also ~20 MB with no allocator issue, keeping static+musl as the size-optimised option) (they add CA certs, a non-root user and tzdata; raw `scratch` often breaks outbound TLS). Avoid OpenSSL/libpq; use rustls-based TLS features (`sqlx`, `reqwest`, the AWS SDK) rather than OpenSSL. Typical small Rust servers land ~10–20 MB. |
| Delivering "ships as one thing" for **dev** without Docker? | Evaluate in M3: an embedded/managed Postgres binary (e.g. the `postgresql_embedded` crate, 0.22.0 on crates.io, updated 21 Oct 2026; **not evaluated**) for the database-only case, which is the common one. This is not a reason to revisit youki. |
| Can Postgres + emulator + app live in *one* image? | No — separate software with state; compose/supervisor is the honest "one thing" (`triad dev`). |
| Embed youki/libcontainer in `triad dev`? | **No for v1.** Large surface (image pull/unpack, rootfs, networking, volumes), Linux-only, still needs a VM elsewhere, and Encore (verified) does not do it — it shells out to Docker for Postgres; no surviving IfC tool examined in the research embeds a runtime. |
| runc / crun / containerd / Podman | Use whatever Docker/Podman provides; Podman (Apache-2.0, 33,445★) is the daemonless CLI choice; crun is GPL-2.0; containerd is too heavy to embed. |
| gVisor / Kata / Firecracker | Isolation technologies for multi-tenant hosting, not laptop dev (Firecracker is KVM/Linux). Out of scope. |
| Wasm (wasmtime, Spin) / unikernels (Unikraft, Nanos) | Can't host Postgres or an AWS emulator; poor fit for the whole stack. Wasm may suit stateless edge functions later. |
| Building OCI images without Docker | Dockerfile multi-stage is fine. In CI without a daemon: **Buildah** (9,215★), **apko** (1,713★), **Dagger** (16,668★), or Nix; `ko` is the Go precedent. None needed to *run* the app. |
| Precedent | Encore ships the **workflow** (one CLI), not a runtime: app native + Docker for Postgres. Shuttle bundled hosting and shut down. |

**Phased path:** (1) `triad dev` = process supervisor shelling out to docker/podman, generated compose; (2) app image = distroless/cc (glibc) or musl+distroless with a non-musl allocator, in CI (M3); (3) optional Nix flake/devcontainer for reproducible toolchains; (4) **revisit libcontainer only if** a proven need appears for a Linux-only daemonless supervisor (e.g. self-managed CI runners or an opt-in "no Docker socket" mode) *and* you accept supporting it as a product.


## 9. Verified M0 code (excerpts from the prototype, compiled and tested)

**These excerpts are abridged** (derives, `use` lines and bodies elided where marked); the files under `crates/` and `examples/` on `m0-prototype` are the source of truth (the excerpts below are from the first spike and have since been hardened; see `docs/REVIEW-LOG.md`) and are what "verified to compile" refers to. Copy from the files, not from this document.

Toolchain: stable rustc/cargo 1.100.1 (rustup, in `~/.cargo`), edition 2024, MSRV 1.85 **verified** by running the full test suite with the box's system cargo 1.85.1. Dependencies of `triad-core`: `serde`, `serde_json` (no `preserve_order`), `schemars` 1.2.3 (the lockfile has 25 packages including the 6 workspace members; `syn`/`quote`/`proc-macro2` come in through serde/schemars derives). Clean `cargo test --workspace` took about 4.5 s on an 8-core box (one run). `scripts/check.sh` (fmt, clippy `-D warnings`, test, denylist) passes; **76 tests pass** (also with `--locked` on 1.85.1); `crates/*/src` is about 2900 lines (core + cli).

### 9.1 The contract (`crates/triad-core/src/aggregate.rs`)

```rust
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Ctx {
    /// Milliseconds since the Unix epoch, as seen by the caller.
    pub now_ms: i64,
    /// Authenticated actor, if any.
    pub actor: Option<String>,
}

impl Ctx
}
// … Ctx::new(now_ms), Ctx::with_actor(actor)

pub trait DomainError: std::error::Error + Send + Sync + 'static {
    /// Stable code, e.g. `account.insufficient_funds`. Must be listed in the declaration.
    fn code(&self) -> &'static str;
}


pub trait Aggregate: Clone + Debug + Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Stable aggregate name used in the catalog and in stream keys (`"{NAME}/{id}"`).
    const NAME: &'static str;
    /// Aggregate identity. Minted at the edge (never by `decide`); the catalog lists its schema.
    type Id: Clone
        + Display
        + FromStr
        + Serialize
        + DeserializeOwned
        + JsonSchema
        + Send
        + Sync
        + 'static;
    /// Command enum.
    type Command: Clone + Debug + Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static;
    /// Event enum.
    type Event: Clone
        + Debug
        + PartialEq
        + Serialize
        + DeserializeOwned
        + JsonSchema
        + Send
        + Sync
        + 'static;
    /// Error enum (public API: serialized into problem+json and described in the catalog).
    type Error: DomainError + Serialize + JsonSchema;

    /// The state before any event. Model lifecycle explicitly (`Status::New`, or an enum with a
    /// `New` variant) rather than with `Option`.
    fn initial() -> Self;

    /// Pure decision. No clocks, randomness, I/O: use `ctx` and the command for inputs.
    ///
    /// # Errors
    /// Returns a domain error when the command is rejected.
    fn decide(&self, command: &Self::Command, ctx: &Ctx) -> Result<Vec<Self::Event>, Self::Error>;

    /// Pure, total fold step. Replay must never fail; use [`Invariant`]s to detect bad history.
    fn evolve(&mut self, event: &Self::Event);

    /// What this aggregate publicly declares (docs, commands, events, errors).
    fn declaration() -> Declaration;

    /// Invariants that must hold after every event.
    fn invariants() -> Vec<Invariant<Self>> {
        Vec::new()
    }

    /// Optional JSON Schema of the state (state is internal; opt in with
    /// `Some(triad_core::schema_for::<Self>())` when `Self: JsonSchema`).
    fn state_schema() -> Option<Value> {
        None
    }

    /// Folds `events` into the initial state, checking invariants before and after each event.
    ///
    /// # Errors
    /// Returns the first violated invariant.
    fn replay_checked(events: &[Self::Event]) -> Result<Self, InvariantViolation> {
        let invariants = Self::invariants();
        let mut state = Self::initial();
        check_invariants(&state, &invariants, None)?;
        for (index, event) in events.iter().enumerate() {
            state.evolve(event);
            check_invariants(&state, &invariants, Some(index))?;
        }
        Ok(state)
    }
}

pub trait Spec: Aggregate {
    /// Scenarios: given events, when a command, then events / error / state.
    fn scenarios() -> Vec<Scenario<Self>>;

    /// Starts a scenario for `Self`. Prefer `Self::scenario("..")` over `Scenario::new("..")`
    /// inside [`Spec::scenarios`]: it pins the aggregate type, so closures passed to
    /// `then_state` can infer their argument type.
    #[track_caller]
    fn scenario(name: impl Into<String>) -> Scenario<Self> {
        Scenario::new(name)
    }
}

```

### 9.2 Bank account (`examples/bank/src/account.rs`, `examples/bank/src/lib.rs`)

```rust
// --- types (abridged: doc comments on fields omitted by the file; see source) ---
/// Lifecycle of an account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Status {
    /// Not opened yet (initial state).
    #[default]
    New,
    /// Open for deposits and withdrawals.
    Open,
}

/// A customer's bank account. The balance may go negative down to the overdraft limit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Account {
    /// Lifecycle status.
    pub status: Status,
    /// Balance in cents (negative while overdrawn).
    pub balance_cents: i64,
    /// How far below zero the balance may go, in cents.
    pub overdraft_limit_cents: u64,
}

/// Commands accepted by [`Account`].
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub enum AccountCommand {
    /// Open the account with an overdraft limit.
    Open {
        /// Owner reference.
        owner: String,
        /// Allowed overdraft in cents.
        overdraft_limit_cents: u64,
    },
    /// Deposit funds.
    Deposit {
        /// Strictly positive amount in cents.
        amount_cents: NonZeroU64,
    },
    /// Withdraw funds.
    Withdraw {
        /// Strictly positive amount in cents.
        amount_cents: NonZeroU64,
    },
}

/// Events emitted by [`Account`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum AccountEvent {
    /// The account was opened.
    Opened {
        /// Owner reference.
        owner: String,
        /// Allowed overdraft in cents.
        overdraft_limit_cents: u64,
    },
    /// Funds were deposited.
    Deposited {
        /// Amount in cents.
        amount_cents: NonZeroU64,
    },
    /// Funds were withdrawn.
    Withdrawn {
        /// Amount in cents.
        amount_cents: NonZeroU64,
    },
}

/// Domain errors for [`Account`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum AccountError {
    /// The account has not been opened.
    #[error("account is not open")]
    NotOpen,
    /// The account is already open.
    #[error("account is already open")]
    AlreadyOpen,
    /// Not enough funds, including overdraft.
    #[error("withdrawing {requested_cents} exceeds available {available_cents}")]
    InsufficientFunds {
        /// Requested amount in cents.
        requested_cents: u64,
        /// Currently available amount in cents (balance plus overdraft).
        available_cents: i64,
    },
    /// The deposit would exceed the maximum balance.
    #[error("balance limit exceeded")]
    BalanceLimitExceeded,
    /// An amount exceeds the per-operation maximum.
    #[error("amount exceeds {MAX_AMOUNT_CENTS} cents")]
    AmountTooLarge,
}

impl DomainError for AccountError {
    fn code(&self) -> &'static str {
        match self {
            Self::NotOpen => "account.not_open",
            Self::AlreadyOpen => "account.already_open",
            Self::InsufficientFunds { .. } => "account.insufficient_funds",
            Self::BalanceLimitExceeded => "account.balance_limit_exceeded",
            Self::AmountTooLarge => "account.amount_too_large",
        }
    }
}

fn amount_i64(amount: NonZeroU64) -> Result<i64, AccountError> {
    if amount.get() > MAX_AMOUNT_CENTS {
        return Err(AccountError::AmountTooLarge);
    }
    i64::try_from(amount.get()).map_err(|_| AccountError::AmountTooLarge)
}

// --- the Aggregate impl (`decide` shown in full; `evolve`, `declaration`, `invariants` elided) ---
impl Aggregate for Account {
    const NAME: &'static str = "Account";
    /// Account ids are minted at the edge (UUIDv7 in M1); a plain string is enough here.
    type Id = String;
    type Command = AccountCommand;
    type Event = AccountEvent;
    type Error = AccountError;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(
        &self,
        command: &AccountCommand,
        _ctx: &Ctx,
    ) -> Result<Vec<AccountEvent>, AccountError> {
        use AccountCommand as C;
        use AccountEvent as E;
        match (self.status, command) {
            (
                Status::New,
                C::Open {
                    owner,
                    overdraft_limit_cents,
                },
            ) => {
                if *overdraft_limit_cents > MAX_AMOUNT_CENTS {
                    return Err(AccountError::AmountTooLarge);
                }
                Ok(vec![E::Opened {
                    owner: owner.clone(),
                    overdraft_limit_cents: *overdraft_limit_cents,
                }])
            }
            (Status::Open, C::Open { .. }) => Err(AccountError::AlreadyOpen),
            (Status::New, _) => Err(AccountError::NotOpen),
            (Status::Open, C::Deposit { amount_cents }) => {
                let amount = amount_i64(*amount_cents)?;
                if self.balance_cents + amount > MAX_BALANCE_CENTS {
                    return Err(AccountError::BalanceLimitExceeded);
                }
                Ok(vec![E::Deposited {
                    amount_cents: *amount_cents,
                }])
            }
            (Status::Open, C::Withdraw { amount_cents }) => {
                let amount = amount_i64(*amount_cents)?;
                let available = self.balance_cents + self.overdraft_limit_i64();
                if amount > available {
                    return Err(AccountError::InsufficientFunds {
                        requested_cents: amount_cents.get(),
                        available_cents: available,
                    });
                }
                Ok(vec![E::Withdrawn {
                    amount_cents: *amount_cents,
                }])
            }
        }
    }
    // … evolve, declaration, invariants (see the file) …
}

// --- one scenario inside `impl Spec for Account` ---
            Self::scenario("Withdrawal within the overdraft succeeds")
                .given([
                    opened(100),
                    E::Deposited {
                        amount_cents: nz(50),
                    },
                ])
                .when(C::Withdraw {
                    amount_cents: nz(120),
                })
                .then_events([E::Withdrawn {
                    amount_cents: nz(120),
                }])
                .then_state("balance is -70", |s| s.balance_cents == -70),

// --- examples/bank/src/lib.rs ---
mod account;

pub use account::{Account, AccountCommand, AccountError, AccountEvent, Status};

use triad_core::{App, Persistence};

/// The one function an agent reads first: everything registered in this application.
pub fn app() -> App {
    App::new("bank")
        .runner("cargo run -q -p bank-triad --")
        .aggregate::<Account>(Persistence::EventSourced)
}
```

The domain crate has **no** binary; `examples/bank-triad/src/main.rs` is the 3-line per-app CLI (§5.4). The one-line gate test (`examples/bank/tests/spec.rs`): `#[test] fn every_scenario_passes_and_every_command_is_covered() { triad_core::assert_passes(&app()); }`.

### 9.3 Known limitations of the spike (what M1 still has to address)

- Variant names depend on serde's default external tagging. Other representations are *detected* when the gate runs (`unsupported_representation`; a scenario exercising an internally tagged unit variant fails with an explanatory message) but not supported; the M1a derive removes the dependency. A related M0 hole: a variant hidden from JSON Schema with `#[schemars(skip)]` or `#[serde(skip)]` is invisible to variant-completeness checks (documented in §4.7; closed by the derive).
- `then_state` predicates are opaque closures (only the label reaches the catalog); prefer `then_state_eq`.
- Aggregate ids exist as a type (`Aggregate::Id`) but nothing uses them until the runtime (M1b); `Ctx` has no aggregate id yet.
- Scenario `source` strings come from `#[track_caller]` and are workspace-relative only when cargo runs from the workspace root; they are excluded from the model hash.
- The FNV-1a model hash is not cryptographic; it is for change detection only (kept deliberately, D-12).
- Error-enum variant completeness (every error variant declared) is checked by code only; the derive will check variants.
- No Gherkin, MCP, `affected`/`path`, property tests, runtime, projections yet (§12.3).

## 10. M1+ API sketches (**not compiled** — shapes to build toward, expect adjustments)

### 10.1 `#[derive(Model)]` (M1a) — generates what M0 writes by hand

```rust
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, Model)]
#[model(events = AccountEvent, errors = AccountError)]   // lets the derive reference the sibling enums
pub enum AccountCommand {
    /// Withdraw funds; rejected if the balance would drop below minus the overdraft limit.
    #[model(emits(Withdrawn), errors(NotOpen, AmountTooLarge, InsufficientFunds))]
    Withdraw { amount_cents: NonZeroU64 },
    // …
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Model)]
pub enum AccountEvent {
    /// Funds were withdrawn.
    #[model(version = 1)]   // per VARIANT: upcasters are per event; `triad diff` enforces bumps
    Withdrawn { amount_cents: NonZeroU64 },
}

#[derive(Debug, thiserror::Error, Serialize, JsonSchema, Model)]
pub enum AccountError {
    #[error("account is not open")]
    #[model(code = "account.not_open", http = 409, hint = "Send Open first.")]
    NotOpen,
}
```

What the derive does that plain M0 cannot:

- **Compile-checked references.** A proc macro on `AccountCommand` cannot see `AccountEvent`/`AccountError` by itself, hence `#[model(events = …, errors = …)]` naming the sibling types. For every `emits(X)` it generates `const _: fn(&AccountEvent) -> bool = |e| matches!(e, AccountEvent::X { .. });`, so a typo is a compile error with a span on the identifier; likewise `errors(Y)` against the error enum. (M0 declares by **code string**, checked at test time.)
- **Single source for error codes.** It implements `DomainError::code` from `#[model(code = …)]`, so `code()` and the declaration cannot drift (today they are two copies of each string).
- **Names without serialization.** It implements `ModelEnum::variant_name(&self) -> &'static str` (the runtime's hot path needs this; M0's `variant_name` serializes the value, which is fine in tests only), plus `variants()` with name, doc, `file:line`, attribute data.
- **Serde `rename`/`rename_all` on model enums are rejected with a spanned error** (D-27): one canonical name, no divergence between M0 and the derive.
- `Aggregate::declaration()` becomes a **provided** method assembled from the three `ModelEnum` impls plus an optional `fn doc()`; hand-written declarations remain supported. Constraints: one derive, closed attribute set published by `triad describe --attrs`, `syn::Error`s spanned on the offending variant, small expansion, never generates behaviour.

### 10.2 Runtime and ports (M1b, async lives only here)

```rust
pub type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

pub trait EventStore: Send + Sync {
    fn load<'a>(&'a self, stream: &'a StreamKey) -> BoxFut<'a, Result<Loaded, StoreError>>;
    /// Atomically appends events AND outbox rows if `expected` matches the stream revision.
    fn append<'a>(&'a self, stream: &'a StreamKey, expected: Revision, batch: Batch)
        -> BoxFut<'a, Result<Revision, StoreError>>;
}
pub trait StateStore: Send + Sync { /* load/save row (JSON) + revision + outbox, same shape */ }
pub trait Clock: Send + Sync { fn now_ms(&self) -> i64; }
pub trait IdGen: Send + Sync { fn next(&self) -> String; }

pub struct Runtime {
    app: Arc<App>,
    events: Option<Arc<dyn EventStore>>,   // one runtime holds BOTH kinds (per-aggregate persistence)
    states: Option<Arc<dyn StateStore>>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGen>,
}
impl Runtime {
    /// Typed path. Needs only `Aggregate`, not `Spec`.
    pub async fn execute<A: Aggregate>(&self, id: &A::Id, command: A::Command, meta: Meta)
        -> Result<Outcome<A>, ExecError<A::Error>>;
    /// Name-based path used by HTTP/queues/CLI; goes through `Registered::execute_json`.
    pub async fn execute_json(&self, aggregate: &str, id: &str, command: serde_json::Value, meta: Meta)
        -> Result<serde_json::Value, ExecError<serde_json::Value>>;
}
```

`Runtime::start` fails if a registered aggregate's persistence has no configured store or if the stored persistence mode differs from the registered one (§4.3). Semantics are in §4.8. Postgres adapter (`sqlx`, tokio) first; `triad-store-testkit` conformance suite required for any adapter.

### 10.3 HTTP binding (M1b basic; M2a OpenAPI; axum; commands map to routes, errors to `problem+json`)

```rust
Routes::new()
    .post("/accounts/{id}/withdrawals")
    .summary("Withdraw funds")
    .command::<Account>(|body: WithdrawBody| AccountCommand::Withdraw { amount_cents: body.amount_cents })
    // the id comes from the path and goes in the envelope, not in the command
    .returns::<AccountView>(200)           // requires projections (§10.7); until M2a returns the emitted events
```

The catalog records `routes[]` and per-command `routes`, so `affected`/`path` can answer "which routes break if I change `Withdraw`".

### 10.4 Property test (M1a, `triad-test` on proptest + proptest-state-machine)

```rust
#[test]
fn account_properties() {
    triad_test::properties::<Account>()
        .commands(|state: &Account| prop_oneof![
            (1..=MAX_AMOUNT_CENTS).prop_map(|n| AccountCommand::Deposit { amount_cents: nz(n) }),
            (1..=MAX_AMOUNT_CENTS).prop_map(|n| AccountCommand::Withdraw { amount_cents: nz(n) }),
        ].boxed())
        .max_steps(40)
        .run(); // checks §7.4 list; prints a ready-to-paste Scenario on failure
}
```

### 10.5 Infra declarations (M1c)

`Resource` is **plain data defined in `triad-core`** (so `app()` in the domain crate can declare it without depending on `triad-infra`); the supervisor/IaC code lives in `triad-infra`.

```rust
App::new("bank")
    .resource(Resource::database("ledger").postgres().migrations("migrations/"))
    .resource(Resource::bucket("statements"))
    .resource(Resource::queue("statement-jobs"))
    .resource(Resource::secret("stripe-key"))
    .aggregate_in::<Account>(Persistence::EventSourced, "ledger")        // aggregate persisted_in resource
    .topic("account-events").carries::<Account>()                       // event → topic binding (default: one topic per aggregate)
    .resource(Resource::cron("nightly-interest", "0 2 * * *").invokes_handler("accrue-interest"))
```

Cron has no aggregate id, so it **invokes a registered handler / process manager** (§10.7) that fans out to commands, never a command directly. `http_dependency` is a declaration only until process managers exist (M2a).

### 10.6 MCP shim (M1c/M2a)

`triad mcp` = `rmcp` stdio server inside the `cargo triad` shim that answers each tool call from a fresh `describe --json --no-schemas` of the app (cached by source hash), using the same `Catalog` query functions as the CLI (§5.3, §5.5). Not linked to the app, so never stale.

### 10.7 Projections and process managers (M2a; sketch)

The hard typing problem is one consumer handling events from several aggregates. Sketch:

```rust
pub trait Projection: Send + Sync + 'static {
    const NAME: &'static str;
    type State: Default + Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static;
}
/// One impl per aggregate this projection reads from.
pub trait Handles<A: Aggregate>: Projection {
    fn apply(state: &mut Self::State, event: &Envelope<A::Event>);
}
// Registration captures a typed decoder per source in an erased entry:
App::new("bank").projection::<AccountView>().from::<Account>().from::<Ledger>()

/// A process manager is a handler that returns commands to dispatch.
pub trait Reacts<A: Aggregate>: Send + Sync + 'static {
    fn react(&self, event: &Envelope<A::Event>) -> Vec<Dispatch>;   // Dispatch = (aggregate, id, command JSON) or typed
}
```

Scenario kinds lower to the same `ScenarioModel` with `kind`: `ProjectionScenario<P>` (given envelopes → then state) and `ReactorScenario<R>` (given/when event → then dispatched commands). `Scenario<A: Aggregate>` deliberately does not stretch to cover them. Until M2a, **no catalog or API mentions `projections` except as reserved names**.

## 11. Crate and repository layout

Target layout (the `m0-prototype` branch already has the `crates/` and `examples/` parts, plus `scripts/`, `rust-toolchain.toml`, `AGENTS.md`):

```
triad-rs/
├── Cargo.toml                 # [workspace], shared [workspace.dependencies], [workspace.lints]
├── rust-toolchain.toml        # stable, components = ["clippy", "rustfmt"]
├── AGENTS.md                  # hand-written in M0; generated from the catalog in M1a
├── README.md
├── scripts/check.sh           # fmt --check, clippy -D warnings, test, dependency denylist
├── crates/
│   ├── triad-core/            # M0  sync: Aggregate, Spec, Scenario, App, Catalog, check, Resource (plain data). deps: serde, serde_json, schemars
│   ├── triad-cli/             # M0  library: strict arg parsing + describe | check | query (no async)
│   ├── triad-derive/          # M1a #[derive(Model)] (proc-macro; the only crate of ours that depends on syn/quote directly)
│   ├── triad-test/            # M1a proptest + proptest-state-machine harness, JSON-lines reporter, gherkin emitter
│   ├── triad-runtime/         # M1b async Runtime + dyn ports (EventStore, StateStore, Clock, IdGen, Bus)
│   ├── triad-store-memory/    # M1b
│   ├── triad-http/            # M1b axum binding, problem+json (OpenAPI in M1b basic / M2a full)
│   ├── triad-store-postgres/  # M1c sqlx (rustls-based TLS features), outbox, idempotency
│   ├── triad-store-testkit/   # M1c adapter conformance suite
│   ├── triad-infra/           # M1c `dev` supervisor, compose; M3 IaC generators
│   ├── cargo-triad/           # M1c shim binary: dev, new, diff, mcp (not linked to any app)
│   ├── triad-bus/             # M2b outbox relay; first broker decided then (NATS | SQS)
│   └── triad-sim/             # M2c virtual clock, seeded PRNG, fault injection, replay
├── examples/
│   ├── bank/                  # M0  domain crate (depends on triad-core, serde, schemars, thiserror, serde_json only)
│   ├── bank-triad/            # M0  the per-app `triad` binary (3 lines; depends on bank + triad-cli)
│   ├── ledger/                # M0  state-stored second example (+ ledger-triad)
│   └── …                      # M1b HTTP demo; M1c Postgres demo
└── docs/
    ├── DESIGN.md              # this file
    ├── REVIEW-LOG.md          # Opus review rounds on the prototype: found / fixed / rejected
    └── research/              # research*.md, claude-opus.md, codex-astra.md, prompt.md, review-design.md
```

Dependency rules: `triad-core` → (serde, serde_json, schemars) only. Domain crates → `triad-core` (+ serde, schemars, thiserror, `triad-derive` in M1a). Adapters → anything. The per-app binary crate → domain crate + `triad-cli`. Nothing depends on `triad-infra` except the `cargo-triad` shim and adapters. `scripts/check.sh` runs the denylist (§4.1) on every workspace crate except `triad-cli` and the per-app `*-triad` binaries (the list is derived from `cargo metadata`, so new domain crates are covered automatically). (Honest note: `syn`/`quote`/proc macros are already in the M0 tree through serde, schemars and thiserror derives; "no macros" in M0 means *no macros of ours*.)

## 12. Milestone M0 — what to build tonight

**State:** the reference implementation exists at the repo root on `m0-prototype` and is green. M0 = *finish the ☐ items on top of it*, not rewrite it. Acceptance is a checklist, not a feeling. **M0 contains nothing that needs async, I/O or a macro of ours.**

Everything below marked ✅ is implemented and tested on `m0-prototype` (run `scripts/check.sh`).

### 12.1 Scope

| # | Item | Status |
|---|---|---|
| T1 | Cargo workspace (`triad-core`, `triad-cli`, `examples/bank`, `examples/bank-triad`), shared `[workspace.dependencies]` and lints (`unsafe_code = "forbid"`, `missing_docs = "warn"`, clippy `all`); edition 2024, MSRV 1.85 | ✅ |
| T2 | Core traits with the final bounds (§4.2): `Aggregate` (`Id`, `initial`, decide/evolve/invariants/declaration/state_schema/replay_checked), `Spec` (+ `Spec::scenario`), `DomainError`, `#[non_exhaustive] Ctx`, `Persistence` | ✅ |
| T3 | In-memory scenario harness: given/steps/then, declaration enforcement, invariant checks, determinism + serde round-trip checks, contradictory-expectation detection, JSON failure context (on failure only) | ✅ |
| T4 | `App` registry (registration errors recorded, `runner`) + `Catalog` (`catalog_version`, `language`, location-free `model_hash`, schemas 2020-12 as `Option`, `rust_types`, scenarios with `kind`/`steps`, declared coverage) + `describe [--json] [--aggregate] [--no-schemas] [--no-locations]` | ✅ |
| T5 | Coverage gate with the violation kinds of §7.2 (including variant completeness in both directions, naming rules, qualified measured coverage, scenario stubs) | ✅ |
| T6 | Sliced queries as library fns + `query list_aggregates \| scenarios_for \| uncovered_commands` | ✅ |
| T7 | `examples/bank`: `Account` (3 commands, 5 errors, 3 events, 2 invariants, 12 scenarios incl. one multi-step and one `then_state_eq`), strict check passes | ✅ |
| T8 | Negative tests (`crates/triad-core/tests/gate.rs`): command without scenario; undeclared emit; dangling refs; enum/declaration drift both ways; invalid code; duplicate scenario name; registration error; internally tagged enum; strict vs lenient | ✅ |
| T9 | Strict CLI argument parsing (unknown flag / missing value / stray argument → exit 2), tested through `execute()` | ✅ |
| T10 | `scripts/check.sh` (fmt, clippy -D warnings, test, `triad-core` dependency denylist), `rust-toolchain.toml` | ✅ |
| T11 | Root `AGENTS.md` (how to run `check`/`describe`/`query`, the rules of §4.7 and "start scenarios with `Self::scenario`") | ✅ (in spike) |
| T12 | Committed `examples/bank/triad.model.json` (location-free, **with schemas**, so M1c `triad diff` can see shape changes) + snapshot test that prints the regenerate command when stale | ✅ |
| T13 | Promote the spike to the repo root layout of §11 (spike moved to the root, `docs/DESIGN.md` and `docs/research/` kept; done on branch `m0-prototype`) | ✅ |
| T14 | GitHub Actions workflow running `scripts/check.sh` (`.github/workflows/check.yml`; manual + pull_request triggers only, never run so far) | ✅ (unrun) |
| T15 | Second tiny example that is `StateStored` (`examples/ledger`, `ledger-triad`) passing the same strict gate; denylist extended to every domain crate | ✅ |

**Explicitly cut from M0:** Gherkin emitter (M1a), SHA-256 hashing (never; D-12), `preserve_order`, JSON Schema on the state (opt-in only), any tautological checks, `clap`, MCP, async, derive.

### 12.2 Acceptance criteria

1. From a clean checkout: `scripts/check.sh` exits 0 (`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, denylist). The prototype has 76 tests.
2. `cargo run -q -p bank-triad -- check --strict` prints PASS and exits 0.
3. Deleting **all** scenarios for `Withdraw` makes `check` exit 1 with a `command_without_scenario` violation naming `Account.Withdraw` and carrying a stub (test: `gate_fails_when_a_command_has_no_scenario`).
4. Adding a `Close` variant to `AccountCommand` without touching `declaration()` makes `check` exit 1 with `command_not_declared` (test: `enum_and_declaration_drift_is_caught_in_both_directions`).
5. `describe --json --no-schemas` output deserializes into `triad_core::Catalog` (test in `crates/triad-cli/tests/cli.rs`) and `model_hash` is identical across two runs and **unchanged when only source locations change** (unit test in `catalog.rs`); user fields named `source` still affect it.
6. A deliberately wrong scenario fails with a JSON context object containing `aggregate`, `scenario`, `source`, `given`, `state_before`, `steps[].detail.{command, declaration, expected, actual, state_before, state_after}`, `failures`, `next` (§7.3), and `check --json` for a passing app contains no `context` objects.
7. `cargo tree -p triad-core -e normal` contains none of the denylisted async/web/CLI crates; `examples/bank` (domain crate) does not depend on `triad-cli`.
8. An unknown flag (`describe --jsno`) exits with code 2 and prints usage.

### 12.3 Not in M0 (explicitly cut)

Proc macros of ours, async/runtime/stores, HTTP, MCP, property tests, simulation, infra/`dev`, Gherkin, `affected`/`path`, SHA-256, `clap`, license files, projections/process managers. Each has a milestone below.

## 13. Later milestones (effort assumes one capable agent plus a reviewing human; **order-of-magnitude guesses**, re-estimated after review: the original M1b and M2 were about 2× too small)

Re-sequenced around a **vertical slice**, so a real agent trial (§16 Q1) can start after M1b instead of after ~4 months.

| M | Theme | Contents | Rough effort |
|---|---|---|---|
| **M1a** | Agent surface | `#[derive(Model)]` (§10.1); property tests (`triad-test`, proptest-state-machine); `affected`/`path`/`explain_error` queries; generated `AGENTS.md`; `triad test --json` (JSON lines); Gherkin emitter; `triad schema catalog` | 2–3 weeks |
| **M1b** | **Vertical slice** | `Id`/envelope/erased dispatch (§4.8), `triad-runtime`, memory store, `triad-http` (one route per command, problem+json, basic OpenAPI), `ledger` example (state-stored), **first agent trial** | 4–6 weeks |
| **M1c** | Real persistence + dev loop | Postgres store (sqlx), outbox, idempotency, `triad-store-testkit`, `cargo-triad` shim, `triad dev` (Postgres only, + compose), cut-down `triad diff` (§4.6), thin MCP shim | 3–4 weeks |
| **M2a** | Projections & graph | Projections + process managers (§10.7), `ProjectionScenario`/`ReactorScenario`, routes in the graph, full OpenAPI, mermaid/docs output | 4–6 weeks |
| **M2b** | Bus | `triad-bus` outbox relay + first broker (decided then), AsyncAPI, AWS emulator opt-in in `triad dev` | 3–4 weeks |
| **M2c** | Simulation | `triad-sim` (virtual time, seeded faults, replay) | 3–4 weeks |
| **M3** | Infra & polish | IaC generation (OpenTofu for Rust; CDK for TriadJS), AWS Emulator embedded tests, schema-derived generators experiment, TriadJS-side `describe --json` + shared schema validation, musl/distroless recipe, embedded-Postgres evaluation (§8.6) | 4–8 weeks |
| **M4** | Scale-out | network-level simulation (turmoil/madsim), multi-service catalogs, Kafka/NATS adapters, snapshots (every N), KurrentDB adapter *only if* Postgres proves insufficient | open-ended |

(The earlier "invariant expression AST" is dropped, not deferred: the catalog needs only id + doc.) Revisit youki/libcontainer **only** at M4 if its trigger conditions (§8.6) have occurred.

## 14. Risks and mitigations

| Risk | Why it matters | Mitigation |
|---|---|---|
| **Compile times** | Agents run many check loops; a heavy domain crate slows every one | `triad-core` deps minimal (measured clean `cargo test` ≈ 5 s for the spike); async/web only in adapters; derive expansion kept small; type-erase at registration; recommend `cargo nextest` and a fast linker; later cache model JSON by hash |
| **Macro ergonomics** | Hidden control flow and bad errors are the worst case for agents | M0 has no macros of ours; M1a one derive with a closed attribute set and spanned `syn::Error`s; never generate behaviour |
| **Serde-tag naming convention** | Variant names come from external tagging; other representations break naming | Detected by the gate (`unsupported_representation`, variant completeness in both directions); the derive in M1a removes reliance on runtime serialization for names |
| **Declared vs actual drift** | `emits`/`errors` could lie | Enforced by the harness, by variant-completeness checks against the enum schemas (adding a variant without declaring it fails the gate), and by the runtime **fail-closed in release** (§4.8); dangling references flagged; measured coverage reported separately |
| **False confidence** | Generated artifacts share assumptions; two scenarios ≠ complete | Declared vs measured split; property tests with user-written laws; real-adapter conformance; real-infra rung on the fidelity ladder; docs say so |
| **Catalog size** | A full dump overflows an agent's context (bank ≈ 17 KB for 3 commands) | Slices by default; `--no-schemas`; MCP tools return minimal summaries first |
| **Agents ignore the tool** | Research found agents fall back to grep | Short generated `AGENTS.md`, precise tool descriptions, failing tests print the relevant JSON slice and `next` command |
| **Async model** | `Send` bounds, trait objects, boxing | Sync domain; native async-fn-in-trait in adapters; erase at registration; ports are small |
| **Simulation fidelity** | Only effects through ports are simulated | Lint for direct `tokio::spawn`/time/rand; state the scope; keep real-DB tests |
| **Emulator drift / AWS lock-in** | Emulators lag; AWS-shaped primitives | Ladder (fakes → emulator → real sandbox); abstract primitives with AWS as first binding; Ministack default but AWS Emulator opt-in for fidelity |
| **Scope creep into Encore** | Control planes are businesses, not libraries | Stop at declare + run locally + generate reviewable IaC (§8) |
| **Ecosystem churn** | schemars 1.x, rmcp (license transition to Apache-2.0), sqlx, axum move fast | Pin versions; isolate each in one crate; set `SchemaSettings` explicitly |
| **Rust vs agent ergonomics** (Ronacher prefers Go for agent iteration; Matsakis argues Rust's type system keeps agents on track) | Language bet can fail on iteration speed | Make `cargo check`/`cargo test`/`triad check` obvious (AGENTS.md), keep domain code value-oriented (clone freely, no lifetimes in public API), fast in-memory tests; revisit after the first real agent trial (§16) |
| **Bus factor / solo maintainer** | Large surface | Cut ruthlessly (§1.2); each milestone shippable alone |
| **Handlers outside registration are invisible** | The catalog is only as complete as the registry | Runtime refuses commands for unregistered aggregates; `triad check --lints` flags `Runtime::execute` of unregistered types (M1) |
| **Stale model served to agents** | A long-lived MCP process linked to the app would answer from the old binary after an edit | CLI queries recompile on each call; MCP only as a thin shim that re-runs `describe` (§5.5) |
| **Runtime contract invented ad hoc** | M1b needs ids, envelope, erased dispatch, idempotency, errors; agents would improvise | Specified up front in §4.8 and §10.2; M0 already fixed the bounds that are expensive to change later |
| **Shared catalog shape without shared meaning** | Promising TriadJS interop that doesn't exist | Envelope + `kind` discriminator only (§6) |

## 15. Decisions made without Justin (reversible unless noted)

| ID | Decision | Rationale (short) |
|---|---|---|
| D-1 | Working name **triad-rs**; crates `triad-*`; CLI `triad`; private repo `justhamade/triad-rs` | Continuity with TriadJS; name matches the repo requested. |
| D-2 | **Rust** | Both model answers + research: sum types, exhaustive match, compiler as reviewer. |
| D-3 | Plain traits + hand-written `declaration()` in M0; **one** derive (`Model`) in M1a; no attribute macros, no DSL | Agents have training data for Rust, not a new DSL; derive only removes duplication. |
| D-4 | Persistence chosen **at registration**, not as an associated type | Domain crate stays storage-agnostic; matches Codex; honest that switching is a migration; the runtime records the mode and refuses a mismatch. |
| D-5 | `evolve` is **infallible**; bad history detected via invariants (`replay_checked`) | Replay must be total; simpler signature for agents; Codex's concern addressed differently. |
| D-6 | `#[non_exhaustive] Ctx { now_ms, actor }` carries deterministic inputs; randomness comes from the caller or command; ids are minted at the edge | Keeps `decide` pure and simulation honest; M1 can add fields without breaking users. |
| D-7 | Variant names are the serde wire names from external tagging (M0); naming rules in §4.7 are enforced by `check` | No macros of ours in M0; fragility detected; derive replaces it in M1a. |
| D-8 | `schemars` 1.x with `SchemaSettings::draft2020_12()` explicit | Matches OpenAPI 3.1; schemars docs warn the default may change. |
| D-9 | Coverage gate: command-without-scenario, scenario failure, undeclared behaviour, dangling refs = **errors**; unexercised error/event = **warnings** (`--strict` escalates) | Strict-by-default on unexercised errors would make early adoption painful. |
| D-10 | No `clap` in M0 (hand-parsed but **strict** args: unknown flag → exit 2) | Compile time and dependency minimalism; revisit in M1. |
| D-11 | Per-app `triad` binary in a **sibling crate** (`examples/bank-triad`), never in the domain crate; `cargo triad` shim in M1c | Rust must compile the app to introspect it. |
| D-12 | `model_hash` = FNV-1a-64 over a **location-free copy of the model structs**; **kept in M1 (no SHA-256 switch)** | Stable across Rust versions; locations would make diffs noisy; a format switch would churn committed model files for no benefit (review D12). |
| D-13 | First store/outbox = Postgres via `sqlx`; broker choice (NATS vs SQS vs Kafka) deferred to M2; delivery = at-least-once + dedupe | Smallest real adapter; Codex's delivery stance. |
| D-14 | `triad dev` = process supervisor shelling out to docker/podman + generated compose; **Postgres (official image) + Ministack default emulator, started only when an AWS-SDK-backed resource is in use; queue/topic/stream default to Postgres-backed/in-memory; AWS Emulator opt-in; LocalStack/MinIO not used; youki/libcontainer not in v1** | Research §8; youki is Linux-only and removes no VM requirement; Encore's precedent (in-memory pub/sub locally). |
| D-15 | Gherkin is output only; invariants stay opaque `fn(&State)->bool` through M2 (no expression AST) | Avoid two editable specs; expression AST is costly and speculative. |
| D-16 | Share a catalog **envelope** and scenario shape with TriadJS (JSON Schema 2020-12 types); `language` field from M1; TriadJS gets its own `describe --json` later | Claude's recommendation, confirmed by checking TriadJS has no model dump today. |
| D-17 | License | Originally reserved as MIT OR Apache-2.0 pending files. Resolved 2026-12-03: **MIT**, matching TriadJS, copyright Justin Hamade 2026. See `LICENSE` and `docs/publishing.md`. |
| D-18 | MCP via official `rmcp` over stdio **as a thin shim that re-runs `describe`, not linked to the app** (M1c/M2a); CLI queries + `AGENTS.md` first; pin version; re-check license at adoption | Avoids a stale model; official SDK, license is mid-transition. |
| D-19 | Edition 2024, MSRV 1.85; installed a rustup stable toolchain (1.100.1, clippy + rustfmt) in the box's home to build/verify | The box's system rustc had no clippy/rustfmt. |
| D-20 | The compiled spike ships under `docs/spike/` in the design branch (not as workspace crates); the `m0-prototype` branch promotes it to the repo root | Gives the next agent a green reference without pre-empting the repo layout decision. |
| D-21 | Property tests use **user-supplied** strategies first; schema-derived generators are an experiment | Codex's caution: schemas can't invent business laws. |
| D-22 | Simulation is **port-based with our own seeded PRNG**; turmoil/madsim deferred to M4 | Reproducibility across dependency upgrades; narrower first scope. |
| D-23 | IaC: OpenTofu/Terraform first for Rust apps, CDK first for TriadJS apps; commit generated `infra/`, never auto-apply | Ministack is Terraform-compatible; reviewable output; no control plane. |
| D-24 | The `stream` primitive defaults to a Postgres-backed event store on the declared `database` | One fewer moving part; best scenario-test ergonomics. |
| D-25 | GitHub repo created **private**, work pushed to branch `design-doc` only, no PR, nothing merged or published | Instruction from Justin (via the parent). |
| D-26 | `Aggregate` bounds fixed in M0: `Send + Sync + 'static`, state `DeserializeOwned`, `type Id`, `fn initial()`, `Error: Serialize + JsonSchema`, state schema opt-in | Breaking changes later; axum futures and state-stored rows need them (review D1). |
| D-27 | The derive rejects serde `rename`/`rename_all` on model enums | One canonical name; no M0/derive divergence (review D8). |
| D-28 | v1 is **single-tenant**; `tenant: Option<String>` reserved in `Meta`/`Ctx` and in the stream-key format | Stream-key format is a storage contract (review B8). |
| D-29 | Runtime fails closed in release: invariant violation or undeclared behaviour commits nothing | A poisoned event stream poisons every consumer (review B11). |
| D-30 | Ports are dyn-compatible traits with boxed futures; one `Runtime` holds both store kinds | Per-aggregate persistence needs both; native async-fn-in-trait is not dyn-compatible (review A3/D7). |
| D-31 | Scenarios have `kind` + `steps[]` reserved in the catalog from M0; projections/process managers designed (§10.7) and scheduled in M2a | Shared shape with TriadJS; avoids later breaking change (review D4/B5). |
| D-32 | Milestones re-sequenced around a vertical slice (§13); `diff` cut to names/versions; MCP deferred to a thin shim | Earlier agent trial; realistic effort (review C/F). |
| D-33 | Default app image is distroless/cc (glibc); musl+static is the size-optimised option with a non-musl allocator | musl allocator under tokio load (review G6). |
| D-34 | The invariant expression AST is dropped, not deferred | Catalog needs only id + doc (review D10). |
| D-35 | `Spec::scenario("..")` is the documented way to start scenarios | Closure type inference in `then_state` (found while fixing the review issues). |

## 16. Parked questions (for Justin; none block M0)

1. Which real service should be the first demo to prove agents do better than on a conventional Rust stack (Codex's question)? Suggested: a small "ledger + statements" service.
2. Broker first: NATS, SQS, or Kafka? (default plan: decide at M2 by the demo's needs; SQS aligns with Ministack.)
3. Multi-tenancy/authorization rules that belong in the domain model rather than middleware?
4. Licensing (D-17) and whether the repo eventually becomes public alongside TriadJS.
5. Is `triad-rs` the final name, or should it share the `triad` brand with a different crate name (the crates.io name `triad` / `triad-core` availability was **not checked**)?
6. How far should the TriadJS ↔ triad-rs catalog sharing go (envelope only, or a shared `triad mcp` shim)?
7. Single-tenant v1 (D-28) acceptable, or is multi-tenancy a day-one requirement for the first demo?
8. Should we run a real agent trial (same task on triad-rs vs a conventional Rust stack) right after M1b to validate the bet?

## 17. Sources and verification notes

- Prior art, stats and licenses: `docs/research/research.md`, `research-code-context.md`, `research-infra-from-code.md` (each fact there was verified from GitHub/official docs on 2 Dec 2026 PT; anything unverified is marked in those files).
- Facts verified for this document (2 Dec 2026 PT): `proptest-state-machine` 0.9.0 and `postgresql_embedded` 0.22.0 exist on crates.io; MSRV 1.85 verified by running the suite with cargo 1.85.1; `modelcontextprotocol/rust-sdk` (official Rust MCP SDK, 4,186★, `rmcp` 3.12.1 on crates.io, license text notes MIT→Apache-2.0 transition); crates.io latest stable versions on 2 Dec 2026: `schemars` 1.2.3, `serde` 1.0.229, `serde_json` 1.0.154, `thiserror` 2.0.21, `proptest` 1.12.0; `libcontainer` 0.8.0 (Apache-2.0, `edition = "2024"`, `rust-version = "1.85.0"`); schemars' default `SchemaSettings` is currently draft 2020-12 (docs advise setting it explicitly); `cargo-zigbuild` 2,737★ MIT; muslrust and Chainguard/distroless guidance on `static` vs `scratch`.
- Not verified: crates.io name availability for `triad*`; actual numbers for runtime/simulation performance (none are claimed); effort estimates in §13 are guesses.

## 18. Review log

**Reviewer:** Claude Code (Opus, high effort, plan mode), 2 Dec 2026, over DESIGN.md v0 and the first spike (`review-design.md`, kept in `docs/research/`; it found 5 blockers in §A, 5 in §B and a top-10 change list). The spike and this document were revised in the same pass; everything marked ✅ is in the prototype and tested.

### Accepted and applied

| Review item | Change |
|---|---|
| H1 / E1 / D13 variant completeness, determinism, round-trip | ✅ `check` reads variant names from the schemars `oneOf` of the command/event schemas and fails with `command_not_declared`, `event_not_declared`, `declared_without_variant`, `unsupported_representation`; per-scenario determinism (`decide` twice) and serde round-trip checks; violations are a closed enum with `command`/`scenario`/`source`/`stub` fields; context is built on failure only (§7.1–7.3). |
| A1 / H2 / D12 `schemas` optional, hash bug | ✅ `schemas: Option`, `#[serde(default)]` policy, CLI-output round-trip test; hash computed from a location-free struct copy (no key stripping; unit test with a user field named `source`); `preserve_order` dropped; FNV kept (§5.1). |
| A2 / H5 bin out of the domain crate | ✅ `examples/bank-triad`; domain crate no longer depends on `triad-cli`; denylist note extended (§4.1, §5.4, §11). |
| H4 / D1 / D2 bounds | ✅ `Send + Sync + 'static`, `DeserializeOwned` state, `type Id`, `fn initial()`, `Error: Serialize + JsonSchema`, state schema opt-in, `#[non_exhaustive] Ctx` (§4.2). |
| D3 / D4 / A9 / A10 scenario API | ✅ `steps[]` with multiple `.when`, boxed closures for `then_state`, serializable `then_state_eq`, `.as_actor`, contradictory expectations rejected, `kind`/`steps` reserved in the catalog, tautological state-unchanged check dropped (§7.1). Found while fixing: closures in `then_state` cannot infer their argument type after `Scenario::new`, so `Spec::scenario(..)` was added and documented (D-35). |
| B10 / D8 naming rules | ✅ §4.7; error-code pattern, per-app uniqueness, per-aggregate scenario-name uniqueness enforced; measured coverage qualified by aggregate. |
| D5 duplicate registration panic | ✅ recorded as a `registration_error` violation. |
| D14 hand-rolled argument parsing | ✅ strict parser, exit code 2, tested. (A 30-line parser, not `lexopt`, to keep M0 dependency-free.) |
| E4 snapshot | ✅ `examples/bank/triad.model.json` is location-free (`describe --no-locations`); snapshot test prints the regenerate command. |
| E5 failure context / `next` | ✅ context inlines the declaration, `state_before/after`, expected vs actual; `next` uses `-q -p <pkg>` via `App::runner` and a schema-free slice; uncovered commands carry a scenario stub. |
| A3 / D7 / B1–B4 / B6–B9 / B11 runtime | Spec'd, not built (M1b): §4.2 identity, §4.8 runtime contract (envelope, erased `execute_json`, dyn ports with boxed futures, one runtime for both store kinds, retry-on-conflict, idempotency incl. rejections, `triad.*` errors, single-tenant decision, fail-closed release checks, mode-mismatch refusal), §10.2. |
| A4 / B5 / G3 / G8 projections | Sketched in §10.7 (`Projection` + `Handles<A>`, `Reacts<A>`, scenario kinds), scheduled in M2a; references elsewhere reworded as dependent on it. |
| A5 / G4 `dev` placement, `Resource` location | `Resource` types are plain data in `triad-core`; `dev`/`diff` live in the `cargo-triad` shim (M1c), after HTTP exists. |
| A6 / C / H7 milestone order and estimates | §13 re-sequenced (M1a derive+property tests, M1b vertical slice + agent trial, M1c Postgres+dev, M2a/b/c); estimates raised; `diff` cut to names/versions/state warning. |
| F MCP staleness | CLI queries + `AGENTS.md` first; MCP only as a thin shim re-running `describe` (§5.5). |
| A8 | Event `version` is per variant. A11 | `Ctx`/id rule stated in §4.2. A12 | "rejected" reworded to "detected when the gate runs". A13 | paths, package count (23 lockfile entries incl. members), determinism wording, "no macros of ours", abridged-excerpt note. A14 | criterion reworded (delete all scenarios of `Withdraw`). A15 | TriadJS sharing limited to envelope + `kind`. |
| A7 / D11 | Runtime refuses a persistence-mode mismatch (§4.3). |
| G1 / G2 / G5 / G6 / G7 | Infra defaults: queue/topic/stream Postgres-backed or in-memory unless an AWS-SDK resource is used; event→topic binding; IaC smoke-test claim limited to S3/SQS/SNS/IAM-shaped resources; musl allocator caveat and distroless/cc default; embedded-Postgres row (M3). |
| D10 / M3 | Invariant expression AST dropped. |

### Rejected or deferred (with reason)

- **Split the doc into a ~250-line `BUILD-M0.md` plus a rationale doc (F10):** deferred. §12 (plus §9 and §4.7) is written to be self-sufficient; splitting is cheap later and would double the maintenance now. The §8 star counts remain because Justin asked for them.
- **Switch the hash to SHA-256:** rejected (the reviewer agreed: keep FNV, no churn).
- **`invariants()` returning `&'static [Invariant<Self>]`:** kept `Vec<Invariant<Self>>`; the closures are non-capturing `fn` pointers anyway and the allocation is negligible. Revisit if profiling says otherwise.
- **`ctx.aggregate_id` in M0:** deferred to M1b (non-breaking because `Ctx` is `#[non_exhaustive]`).
- **Error-enum variant completeness in M0:** only code-level checks (codes are not variant names); derive covers it in M1a.
- **Full compile-checked derive (D9) and `ModelEnum::variant_name`:** specified (§10.1), built in M1a.
- **`slice_of`/slice hash field:** documented instead (a slice keeps the app hash).
- **`lexopt` for arguments:** hand-written strict parser instead.
