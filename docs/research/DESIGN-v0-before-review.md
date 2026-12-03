# triad-rs — design

> **Tagline:** *Your domain model, written once as ordinary Rust, is the spec, the test suite, the docs and the AI's context.*

| | |
|---|---|
| **Working name** | `triad-rs` (repo), crates `triad-*`, CLI `triad` (a per-app binary, see §5.4) |
| **Status** | Design exploration → M0 reference spike exists and is green. Not a TriadJS successor; a sibling that shares a model schema (§6). |
| **Doc date** | 2 Dec 2026 (America/Los_Angeles) |
| **Owner** | Justin Hamade |
| **Audience** | A coding agent (or human) who must build this without further questions. §12 says exactly what to build first; §15 lists every decision made on Justin's behalf. |
| **Inputs merged** | `docs/research/claude-opus.md` (shape), `docs/research/codex-astra.md` (cautions), `research.md` (prior art), `research-code-context.md` (agent context tooling), `research-infra-from-code.md` (infra + bundling), plus a compiled M0 spike (`docs/spike/`). |

**How to read this doc if you are the building agent.** (1) Read §1–§4 for intent, (2) read §12 (M0) and open `docs/spike/` — it is a compiled, tested implementation of M0 (rustc 1.100.1 stable, edition 2024, `cargo clippy --all-targets -- -D warnings` clean, `cargo fmt --check` clean, 13 tests passing, clean `cargo test` in ~5 s on 8 cores). Code in §9 is excerpted from it and is **verified to compile**. Code in §10 (M1+) is labelled **sketch, not compiled**. (3) Everything marked *Decision (D-n)* is final unless Justin overrides it; the full list is §15.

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
- **G3 Pure domain core.** Synchronous `decide`/`evolve`; the domain crate has no async, no I/O, no runtime dependency, enforced by the crate graph.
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
2. **Pure core, effectful edges.** `decide(&self, &Command, &Ctx) -> Result<Vec<Event>, Error>` and `evolve(&mut self, &Event)` are synchronous and pure. Time, ids and randomness are inputs (`Ctx` or the command), never ambient.
3. **A transition is the unit of truth, not an endpoint.** HTTP, queues, storage, tests, docs and agent context are projections of aggregate transitions (Codex's framing; TriadJS's endpoint-centric model is the sibling, §6).
4. **Aggregates always emit events; persistence is a per-aggregate choice.** Event-sourced: events are truth. State-stored: the state row is truth and events go to an outbox. Same `decide`/`evolve`, same scenarios. Switching later is a *migration*, not a config flag.
5. **Errors are domain data**: stable code, optional HTTP status, hint — in the catalog and rendered as `problem+json` at the edge.
6. **Declarations are checked contracts, not comments.** A command declares which events it may emit and which error codes it may return. The scenario harness (and later the runtime in debug/test/sim) fails on anything undeclared, naming the declaration.
7. **Explicit registration, one entry point.** `app()` in the domain crate is the map an agent reads first. No linker-section/`inventory` auto-discovery in v1 (hidden control flow, order-dependence, poor errors).
8. **Plain traits and ordinary Rust.** M0 uses no proc macros at all. M1 adds exactly one derive (`#[derive(Model)]`) that only *generates the declaration* you would otherwise write by hand — reflection, not behaviour. No attribute macros on `impl`/`fn`, no DSL.
9. **Every output is machine-readable first**, human-readable second (`--json` on every command; JSON-lines for tests from M1).
10. **Evidence over assertion.** Test results carry model hash, seed, and source locations. "Two scenarios cover it" is never reported as "complete".

## 3. How the two model answers were merged

Two independent designs were requested from Claude Code (Opus) and Codex (GPT-Astra) with the same prompt (`docs/research/prompt.md`). They agreed on far more than they differed. The merge keeps **Claude's shape** (concrete, buildable, agent-friendly API) and **Codex's cautions** (semantic honesty).

| Topic | Claude Opus | Codex | Merged decision |
|---|---|---|---|
| Language | Rust | Rust | Rust. |
| Definition style | Plain traits + exactly one reflection derive | Rust types + thin derives + typed registration API, small macros only for constrained expressions | Plain traits; **no macros in M0**; one derive (`Model`) from M1 that generates the declaration. |
| Core contract | `decide(&self,&Cmd,&Ctx)->Result<Vec<Event>,Err>`, `evolve(&mut self,&Event)` | `Decision::emit/reject`, `evolve -> Result<State, InvalidHistory>` | Claude's signatures (simpler for agents). Codex's concern about invalid histories is met by **invariants checked on every fold step in tests/sim** and `replay_checked` (D-5). |
| Persistence | `type Persistence = EventSourced` on the aggregate | Chosen at registration; "switching is a migration, not config" | **At registration** (domain crate stays storage-agnostic) with Codex's honesty about migration (D-4). |
| Invariants | Closures `fn(&State)->bool` with id+doc | `rule!` mini-expression language so the catalog shows the expression; arbitrary Rust is opaque | `fn(&State)->bool` with id+doc now; expression AST **deferred** (M3, only if agents need it). Catalog marks implementation `opaque_rust`. |
| Declared behaviour | `emits`/`errors` declared; enforced in debug/test/sim | Derive from typed decision outputs; narrower types are more precise | Declared + enforced (M0). Narrower per-command event types are a later option. |
| Catalog | `triad model --json`, committed, `triad diff` baseline | `triad inspect`, **catalog_version + build identity**, filtered views and dependency slices, **declared vs measured coverage** separate | Both: committed catalog + `model_hash`; sliced queries; `coverage.declared` in the catalog, `measured` only in `check` output. |
| Testing | Scenarios, auto property tests from schemas, contract tests, simulation | Scenarios first; run against both persistence adapters; **schemas alone cannot invent business laws** → user-supplied generators | Scenarios (M0) → property tests with **user-supplied strategies** (M1) → simulation (M2). Schema-derived generators are a later experiment. |
| Delivery | Outbox → broker | Atomic persist+outbox, **at-least-once + explicit dedupe, never exactly-once** | Codex's wording is policy (§4.5). |
| Gherkin | Output only | Output initially | Output only. |
| Leave out | Spec DSL, ORM, cross-aggregate txns, GraphQL, DI, frontend hooks in core | New language, custom async runtime, distributed txns, inference of business logic, mandatory ES | Union of both (§1.2). |
| Biggest risk | Compile times, macro ergonomics | Semantics before ergonomics; false confidence from generated artifacts | Both recorded in §14; false-confidence mitigation = measured vs declared + real-adapter tests. |

Questions both models asked, and how they were answered (by Justin earlier, or by decision here): same model schema as TriadJS → **yes** (§6); human user → TriadJS users moving to Rust *and* Rust teams wanting DDD; first broker → **deferred**, Postgres-only event store first (D-13); simulation reach → single process first (M2); `emits`/`errors` explicit → **yes**; agent harnesses first-class → MCP + generated `AGENTS.md` (§5.5, §5.6); "no separate docs" → **colocated explanations** (doc comments + declaration `doc` fields), not literally no prose.

## 4. Architecture

### 4.1 Layers

```
 ┌───────────────────────────── adapters (async, effectful) ───────────────────────────┐
 │ triad-http (axum)   triad-bus (outbox relay, NATS/SQS)   triad-store-* (memory, pg)  │
 │ triad-sim (virtual time, seeded faults)   triad-mcp (rmcp)   triad-infra (dev, IaC)   │
 └──────────────▲───────────────────────────────▲───────────────────────────────────────┘
                │ ports: EventStore, StateStore, Outbox, Clock, IdGen, Bus
 ┌──────────────┴───────────────────────────────┴───────────────────────────────────────┐
 │ triad-runtime (M1): load → decide → check declarations → persist+outbox → publish     │
 └──────────────▲───────────────────────────────────────────────────────────────────────┘
                │ trait Aggregate / Spec / App (erased registry)
 ┌──────────────┴───────────────────────────────────────────────────────────────────────┐
 │ triad-core (M0)  sync only; deps: serde, serde_json, schemars.  NO tokio/sqlx/axum.   │
 └──────────────────────────────────────────────────────────────────────────────────────┘
```

**Hard rule (enforced in CI, see §12):** `cargo tree -p triad-core -e normal` must not contain `tokio`, `async-std`, `futures`, `sqlx`, `axum`, `hyper`, `tower`. The domain crate of an application depends on `triad-core` (+ serde/thiserror), never on adapters.

### 4.2 The decider contract

An aggregate is a decider: `decide` turns *(current state, command, deterministic context)* into events or a domain error; `evolve` folds one event into state.

- **Initial state** is `Default::default()`. Lifecycle ("not created yet") is modelled as a state value (`Status::New`), not `Option`.
- **`Ctx`** carries `now_ms` and `actor`. Ids and randomness are generated by the caller and arrive in the command or `Ctx`. This keeps `decide` replayable and simulation honest.
- **`evolve` is total** (infallible). Replay of stored history must never fail. Corrupt or invalid histories are detected by invariants: `Aggregate::replay_checked(events)` folds with invariants checked before and after every event; the scenario harness does the same for `given` and for emitted events. The runtime (M1) uses plain `evolve` in production and `replay_checked` in test/sim/debug and in a `triad verify-history` command.
- **Commands and events are enums with serde's default external tagging**; the variant name is the tag (`naming::variant_name`). This is how the harness and catalog know names with zero macros. (`#[serde(tag = ...)]`/`untagged` are rejected by `check`; M0 task T9.)
- **Declarations** (`Aggregate::declaration()`): doc, commands (`emits`, `errors`, doc), events (version, doc), errors (code, HTTP status, hint). M1's `#[derive(Model)]` generates this from attributes on the enums; M0 writes it by hand. The harness verifies declaration ↔ behaviour at runtime, so drift is caught, not trusted.
- **Invariants** are `Invariant::new(id, doc, fn(&State) -> bool)` — non-capturing so they are listable and reusable by property tests and the runtime.
- **Scenarios** are data (`Spec::scenarios()`), executed by the harness and listed in the catalog.

### 4.3 Persistence per aggregate

Chosen at **registration**, not in the domain crate:

```rust
App::new("bank")
    .aggregate::<Account>(Persistence::EventSourced)
    .aggregate::<Ledger>(Persistence::StateStored)
```

| | EventSourced | StateStored |
|---|---|---|
| Truth | event stream (expected-revision append) | state row (expected row revision) |
| Events | the log | written to the **outbox** in the same transaction (not retained as truth) |
| Rehydrate | fold events (+ snapshot every N later) | load row |
| Scenarios | `given` events folded through `evolve` | identical: `given` events are folded from `Default`; optional `given_state` later |
| Catalog | `persistence: "event_sourced"` | `persistence: "state_stored"` |

Both write outgoing messages to an **outbox** atomically with the commit (M1). M1's adapter conformance suite runs every scenario against *each* persistence adapter and additionally tests revision conflicts, rollback and outbox atomicity.

### 4.4 Registry

`App` is a plain builder holding erased entries (`Box<dyn Registered>`). `App::aggregate::<A: Spec>(persistence)` records the call site (`#[track_caller]`), rejects duplicate names, and captures everything needed for `catalog()` and `run_scenarios()`. M1 adds `.projection::<P>()`, `.http(routes)`, `.resource(Resource::…)`, `.subscribe(…)`. One file, one function, readable top to bottom.

### 4.5 Async boundary, runtime, delivery semantics

- **Async only in adapters.** M1 `triad-runtime` uses native `async fn` in traits (stable) / return-position `impl Future + Send` where `Send` is required, with tokio. The framework erases generics at registration to avoid monomorphization bloat in handlers.
- **Runtime pipeline (M1):** authenticate/authorize (adapter) → decode (serde + schema) → load (store) → `decide` → **declaration check** (debug/test/sim: panic with pointer to the declaration; release: log + metric) → persist with expected revision + outbox → return. Handlers do not bypass this path (HTTP, queue consumers, channels all call `Runtime::execute`).
- **Idempotency:** commands may carry an idempotency key stored with the commit; duplicates return the original outcome.
- **Delivery:** atomic local persistence + outbox; **at-least-once** to brokers; consumers dedupe by `(aggregate, revision)`/event id. We never promise exactly-once processing.
- **External calls** happen outside aggregate transactions; workflows/process managers record outcomes as subsequent commands.
- **Simulation fidelity** depends on user code not calling `tokio::spawn`, `Instant::now`, `SystemTime::now`, or `rand` directly in adapters; the framework supplies `ctx.now()`, `Clock`, `IdGen`, `Spawner` ports and `triad check --lints` flags the direct calls (§7.5).

### 4.6 Event evolution

Events carry a declared `version`. M1: `triad diff <old.model.json> <new>` classifies changes (breaking: removed/renamed event or field, narrowed type, new required field without upcaster; non-breaking: added optional field, new command). Upcasters are explicit functions registered per event version; tests replay historical fixtures through them. New invariants must never silently invalidate old histories — a "new invariant" change requires either an explicit migration or a `since` revision marker.

## 5. One model, many outputs

```
 Rust types + Aggregate impls + Spec scenarios + App registry (+ Resources, Routes in M1)
                                 │  executed, not parsed
                                 ▼
                          Catalog (JSON, versioned, hashed)
   ┌────────────┬────────────────┼──────────────────┬───────────────┬───────────────┐
   ▼            ▼                ▼                  ▼               ▼               ▼
 describe    check (scenarios  MCP tools         Gherkin         OpenAPI 3.1 /   IaC / dev stack /
 --json      + coverage gate)  (sliced queries)  + AGENTS.md     AsyncAPI 3.0    compose (M1–M3)
```

### 5.1 Catalog schema (format version 1)

Produced by `App::catalog()`; pure (connects to nothing, runs no scenarios). Shown below as emitted by the M0 spike (`cargo run -q --bin triad -- describe --json --no-schemas`), abridged to one command/event/error/scenario. `model_hash` differs per build of the example.

```json
{
  "catalog_version": 1,
  "generator": "triad-rs 0.0.1",
  "app": "bank",
  "model_hash": "fnv1a64:f61f077449b4f5a7",
  "aggregates": [{
    "name": "Account",
    "doc": "A customer's bank account. The balance may go negative down to the overdraft limit.",
    "persistence": "event_sourced",
    "registered_at": "examples/bank/src/lib.rs:11",
    "commands": [{
      "name": "Withdraw",
      "doc": "Withdraw funds; rejected if the balance would drop below minus the overdraft limit.",
      "emits": ["Withdrawn"],
      "errors": ["account.not_open", "account.amount_too_large", "account.insufficient_funds"],
      "scenarios": ["Withdrawal within the overdraft succeeds", "Withdrawal beyond the overdraft is rejected",
                    "Withdrawal from an unopened account is rejected", "Withdrawal above the per-operation maximum is rejected"]
    }],
    "events": [{ "name": "Withdrawn", "doc": "Funds were withdrawn.", "version": 1 }],
    "errors": [{ "code": "account.insufficient_funds", "http": 422,
                 "hint": "Retry with an amount <= available_cents in the error." }],
    "invariants": [{ "id": "balance_within_overdraft",
                     "doc": "Balance never drops below minus the overdraft limit." }],
    "scenarios": [{
      "name": "Withdrawal within the overdraft succeeds",
      "source": "examples/bank/src/account.rs:338",
      "command": "Withdraw",
      "given": [{ "Opened": { "owner": "alice", "overdraft_limit_cents": 100 } },
                { "Deposited": { "amount_cents": 50 } }],
      "when": { "Withdraw": { "amount_cents": 120 } },
      "then": [{ "events": [{ "Withdrawn": { "amount_cents": 120 } }] },
               { "state": "balance is -70" }]
    }]
    /* also present unless --no-schemas: "schemas": { "state", "command", "event" }
       — JSON Schema 2020-12 from schemars, including doc comments as `description`
       and NonZeroU64 as {"minimum": 1} */
  }],
  "resources": [],
  "coverage": {
    "commands_with_scenarios": "3/3",
    "uncovered_commands": [],
    "errors_without_scenario": []
  }
}
```

Measured facts from the spike: the bank aggregate (3 commands, 11 scenarios) produces ~10 KB with `--no-schemas` and ~17 KB with schemas. A real application will be orders of magnitude bigger — **the full dump is never the default agent context; slices are** (§5.3).

**Field rules.**

- `catalog_version` bumps on breaking schema changes; consumers must reject unknown major versions.
- `model_hash` hashes the *static model* (aggregates + resources) with source locations stripped (moving code does not change it). M0 uses FNV-1a-64 (stable across Rust versions, unlike `DefaultHasher`); **M1 switches to SHA-256** (`sha256:`).
- `source` / `registered_at` are `file:line` from `#[track_caller]` (scenarios, registration). Command/event source locations arrive with the M1 derive.
- `schemas` use JSON Schema **2020-12** (schemars 1.x with `SchemaSettings::draft2020_12()` set explicitly, because schemars' docs warn the default may change). 2020-12 is what OpenAPI 3.1 expects.
- `resources` is reserved (empty array) in M0 and filled from M1 (§8.1).
- Anything the framework cannot see inside is marked opaque (M1: `"implementation": {"kind": "opaque_rust", "source": "src/account.rs:25"}`); we never claim to have inferred business logic.
- Commands/events are serialized with serde's external tagging, so `{"Withdraw": {...}}` is the wire shape in scenarios.

**M1 additions (reserved names, do not use for other things):** `routes[]`, `projections[]`, `subscriptions[]`, `channels[]`, `resources[]` (typed, §8.1), per-command `routes`, `authorization`, `idempotency`, `implementation`, per-event `consumed_by`/`topics`, `build` (git sha), `since` for invariants.

### 5.2 Declared vs measured coverage

| | Where | Meaning |
|---|---|---|
| **Declared** | `catalog.coverage` (static) | Computed from scenario data without running anything: commands with ≥1 scenario, `uncovered_commands`, error codes no scenario expects. |
| **Measured** | `check` output (`measured`) | Computed from an actual run: commands executed, events actually emitted, error codes actually returned, tied to `model_hash`. Later: seed + timestamp (property/sim runs). |
| **Code coverage** | not provided | Out of scope; use `cargo llvm-cov`. We never conflate it with scenario coverage. |

`uncovered_commands` is the agent's to-do list.

### 5.3 Sliced queries (library functions in M0; MCP in M1)

All are pure functions over `Catalog`, so the CLI, MCP server and tests share one implementation.

| Query | Returns | M |
|---|---|---|
| `list_aggregates()` | name, doc, persistence, command names, event names — the agent's first call | 0 ✅ |
| `aggregate(name)` / `slice_aggregate(name)` | full model (or a catalog containing only it) | 0 ✅ |
| `scenarios_for(aggregate, command)` | scenarios exercising a command | 0 ✅ |
| `uncovered_commands()` | `Aggregate.Command` with no scenario | 0 ✅ |
| `affected(id)` | everything that must be reviewed if `id` changes (reverse reachability over the dependency graph below), grouped by kind with the edge path as `reason` | 1 |
| `path(from, to)` | shortest labelled path between two nodes, e.g. `route:POST /accounts/{id}/withdrawals → command:Account.Withdraw → event:Account.Withdrawn → projection:AccountView` | 1 |
| `explain_error(code)` | declaration, hint, commands that may return it, scenarios that trigger it | 1 |
| `resources_for(node)` | infra resources a command/route depends on | 1 |

**Dependency graph (M1)** is derived from the catalog: node ids `aggregate:Account`, `command:Account.Withdraw`, `event:Account.Withdrawn`, `error:account.insufficient_funds`, `scenario:Account/<name>`, `route:POST /accounts/{id}/withdrawals`, `projection:AccountView`, `resource:database:pets`. Edges: `aggregate contains command|event`, `command emits event`, `command may_reject error`, `scenario exercises command`, `scenario expects event|error`, `route invokes command`, `event consumed_by projection`, `aggregate persisted_in resource`, `command uses resource`.

### 5.4 CLI: a per-app `triad` binary

Rust cannot load an application's registry without compiling it, so there is no generic `triad` that introspects arbitrary projects. Pattern (D-11):

```rust
// examples/bank/src/bin/triad.rs — the entire file
fn main() -> std::process::ExitCode {
    triad_cli::run(bank::app(), std::env::args().skip(1))
}
```

Run with `cargo run -q --bin triad -- <command>`. A later thin `cargo triad …` shim (M2) just forwards to the project's `triad` bin and hosts commands that don't need the app linked (`dev`, `new`, `diff`).

| Command (M0) | Behaviour |
|---|---|
| `describe [--json] [--aggregate NAME] [--no-schemas]` | Catalog (human summary without `--json`). |
| `check [--json] [--strict]` | Runs all scenarios, enforces declarations/invariants and the coverage gate; exit 1 on failure; `--strict` turns warnings (unexercised errors/events) into failures. |
| `query list_aggregates \| scenarios_for AGG.CMD \| uncovered_commands` | JSON. |

M1 adds: `test --json` (JSON lines), `mcp` (stdio MCP server), `query affected|path|explain_error`, `gherkin`, `agents-md`, `diff`, `schema catalog`. M0 hand-parses arguments (no `clap`) to keep compile time and dependencies minimal (D-10).

### 5.5 MCP tools (M1, crate `triad-mcp`, using the official Rust SDK `rmcp`)

Verified: `modelcontextprotocol/rust-sdk` is the official Rust SDK (4,186 stars on 2 Dec 2026; crate `rmcp` 3.12.1 published 2 Dec 2026; the repo's license file says the project is transitioning from MIT to Apache-2.0, so pin and re-check licensing at adoption). Transport: stdio (`triad mcp`), so any harness can launch it from the project root.

| Tool | Args | Returns |
|---|---|---|
| `list_aggregates` | – | summaries (§5.3) |
| `get_aggregate` | `name`, `include_schemas?` | aggregate model |
| `scenarios_for` | `aggregate`, `command` | scenarios (given/when/then) |
| `uncovered_commands` | – | to-do list |
| `affected` | `id` | impacted nodes with reasons |
| `path` | `from`, `to` | labelled path |
| `explain_error` | `code` | declaration + usage |
| `run_check` | `strict?` | `CheckReport` JSON (same as `check --json`) |
| `resources` | `node?` | declared infra (M1) |

Tool descriptions must state *when* to call them ("call `list_aggregates` first; call `affected` before editing a command") because the research found agents ignore tools they don't understand and fall back to grep. Generated `AGENTS.md` (§5.6) says the same in two lines. No LLM is involved anywhere; freshness equals the last compile.

### 5.6 Generated outputs

| Output | From | Milestone |
|---|---|---|
| `triad.model.json` (committed) | `describe --json --no-schemas` | M0 (manual), M1 (`triad sync` + CI check that it is current) |
| Gherkin `.feature` (never parsed back) | scenarios | M0 stretch / M1 |
| `AGENTS.md` / `CLAUDE.md` snippet (commands to run, how to query the model, conventions, the three most important rules) | catalog + a static template | M1 |
| OpenAPI 3.1 | routes + command/error schemas (JSON Schema 2020-12 maps directly; no utoipa needed) | M2 |
| AsyncAPI 3.0 | events/topics/channels | M2 |
| Mermaid/DOT of the dependency graph | graph | M2 |
| Docs site (markdown per aggregate) | catalog | M2 |
| Docker Compose + env wiring | resources | M1–M2 |
| Terraform/OpenTofu (Rust apps), CDK (TriadJS apps) | resources | M3 |

## 6. Relationship to TriadJS

Verified against `/home/box/triadjs` (main, up to date on 2 Dec 2026): TriadJS is **endpoint-centric** — one TypeScript definition drives validation, static types, OpenAPI 3.1, AsyncAPI 3.0, BDD behaviors, Gherkin, Drizzle schemas and frontend query hooks. Its CLI has `docs`, `gherkin`, `test`, `validate`, `fuzz`, `mock`, `new`, `frontend`, `db`; it has **no introspection-JSON command and no `triad dev`**, and its AWS deployment story is a hand-written cookbook (Lambda adapter is HTTP-only). TriadJS is MIT licensed.

**Decision (D-16): share a catalog envelope, not a type system.**

- **Shared envelope** (identical keys and semantics): `catalog_version`, `generator`, `app`, `model_hash`, `resources[]`, `coverage`, and the **scenario shape** `{name, source, given, when, then}`; types as **JSON Schema 2020-12**.
- **Rust-only sections:** `aggregates`, `events`, `invariants`, `persistence`.
- **TS-only sections (proposed):** `endpoints` (method/path/request/responses/behaviors), `channels`.
- A **`language`** field (`"rust"|"typescript"`) is added to the envelope in M1 so tools can branch.
- The envelope's own JSON Schema is emitted by `triad schema catalog` (M1; derive `JsonSchema` on `Catalog`), so TriadJS can validate/codegen against it.

What this buys: one MCP server implementation (`triad-mcp` semantics) and one set of agent instructions for both runtimes; a TriadJS frontend can consume the Rust service's **OpenAPI** (generated in M2) with the existing `@triadjs/frontend` hooks; `resources[]` use the same primitives (§8.1) so `triad dev` can later serve both. TriadJS side work (not part of this repo's M0–M2): add `triad describe --json` that dumps the router (it is already data), and an `resources` declaration mirroring §8.1.

## 7. Testing

Every layer reuses the same scenario vocabulary, and every failure is printed in that vocabulary.

### 7.1 Scenarios (M0)

```rust
Scenario::new("Withdrawal within the overdraft succeeds")
    .given([opened(100), Deposited { amount_cents: nz(50) }])
    .when(AccountCommand::Withdraw { amount_cents: nz(120) })
    .then_events([Withdrawn { amount_cents: nz(120) }])
    .then_state("balance is -70", |s| s.balance_cents == -70)
```

The harness, for each scenario: (1) folds `given` through `evolve` from `Default`, checking invariants after every event; (2) looks up the command declaration; (3) calls `decide`; (4) on success verifies every emitted event is declared **and** listed in the command's `emits`, folds the events and re-checks invariants; (5) on rejection verifies the error code is declared **and** listed in the command's `errors`, and that state is unchanged; (6) evaluates `then_events` / `then_no_events` / `then_error` / `then_state` (labelled predicate; `fn` pointer so it is listable). A scenario with no `when` or no expectation fails. Every scenario records its `file:line` via `#[track_caller]`.

Scenarios are **data**: the same value runs as a test, appears in the catalog (given/when/then as JSON), and renders as Gherkin.

### 7.2 Coverage gate (M0)

`check` fails (exit 1; `assert_passes` panics) when: any scenario fails; any declared command has no scenario (`command_without_scenario`); a command emits/returns something undeclared; invariants break. It **warns** (fails under `--strict`) when a declared error is never returned or a declared event never emitted by any scenario. A one-line test wires it into `cargo test`:

```rust
#[test] fn spec() { triad_core::assert_passes(&bank::app()); }
```

### 7.3 Failing tests print JSON context (M0)

Each failing scenario carries a `context` object, and `assert_passes` panics with all of them:

```json
{
  "aggregate": "Bad",
  "scenario": "reset wrongly emits Incremented",
  "source": "crates/triad-core/tests/gate.rs:118",
  "command": "Reset",
  "given": [],
  "state_before": { "n": 0 },
  "expected": [{ "events": ["WasReset"] }],
  "actual": { "events": ["Incremented"] },
  "failures": [
    "command `Reset` emitted `Incremented` but declares emits [\"WasReset\"]",
    "expected events [WasReset], got [Incremented]"
  ],
  "next": "cargo run --bin triad -- describe --json --aggregate Bad"
}
```
(real output of the negative test `crates/triad-core/tests/gate.rs::assert_passes_panics_with_context`, which also prints the enclosing `violations` array). `next` points at the slice an agent should read. M1 adds the same payload to `triad test --json` JSON-lines plus the relevant `affected` slice.

### 7.4 Property tests (M1, crate `triad-test`, built on `proptest` 1.12)

Per aggregate the user supplies a **strategy for commands** (optionally state-aware: `fn(&State) -> BoxedStrategy<Command>`), because schemas cannot encode business laws. The harness generates command sequences and, after every step, checks:

1. every invariant;
2. `decide` does not panic;
3. emitted events/errors are within the command's declaration;
4. determinism: same state+command+ctx → same result;
5. replay: folding all emitted events equals the incrementally evolved state;
6. serde round trip of every event and command; golden fixtures for old event versions (upcasters, §4.6).

A failing case shrinks and is **printed as a ready-to-paste `Scenario::new(...)` block**, so a counterexample becomes a regression test by pasting. Schema-derived generators (from the JSON Schema + `minimum`/enums) are an M3 experiment for the structural half only.

### 7.5 Deterministic simulation (M2, crate `triad-sim`)

- Runs the *runtime* (M1) with simulated ports: `SimClock` (virtual time), `SimIdGen`, in-memory `EventStore`/`Outbox`/`Bus` with **fault injection** (duplicate delivery, reorder, crash between commit and publish, revision conflicts, scripted store failures), and our own tiny seeded PRNG (SplitMix64; deterministic across dependency upgrades, unlike `rand` internals).
- Single-threaded: sim ports return immediately-ready or virtual-time-scheduled futures driven by a small `block_on`; no tokio reactor, so runs are reproducible.
- A failing run is `{seed, trace}`; `triad sim replay --seed 0x…` reproduces it and `triad sim reduce` shrinks the trace into a `Scenario`.
- **Honest scope (G6):** guarantees hold only for effects routed through framework ports. `triad check --lints` greps adapter/domain crates for `tokio::spawn`, `std::thread::spawn`, `Instant::now`, `SystemTime::now`, `rand::` and reports them (heuristic lint; it never feeds the catalog). Real-database and real-broker tests remain necessary (§7.6).
- `turmoil`/`madsim` remain options for *network-level* simulation of multi-service setups, deferred to M4 because they require runtime-shaped code; the port-based simulator covers single-process faults.

### 7.6 Adapter conformance and contract tests (M1–M2)

- **Conformance suite** (`triad-store-testkit`): any `EventStore`/`StateStore`/`Outbox` implementation must pass the same scenarios plus revision-conflict, rollback, outbox-atomicity and idempotency tests. Ships with memory and Postgres adapters; required before any other adapter is advertised.
- **Contract scenarios (M2):** real requests through the real axum router with in-memory stores (`.request(post(..).json(..)).expect_problem("account.insufficient_funds")`), responses validated against the generated OpenAPI/AsyncAPI. Policy scenarios test *who* may call, explicitly (schemas can't).
- **Fidelity ladder** for infra-backed tests: see §8.4.

## 8. Infrastructure from code, the `dev` command, and bundling

Everything here is **M1+**; M0 only reserves `resources: []` in the catalog. Evidence and verified facts are in `docs/research/research-infra-from-code.md`; this section is the decision.

### 8.1 Resource primitives

Encore's lesson (verified): declare *what the app needs* next to the domain code; static analysis/registration yields a model; the model drives local infra, docs, and agent context (Encore's `encore mcp`). Its trap is also verified: if you also own provisioning you become a cloud control plane, and hosted IfC can vanish (Shuttle's hosted platform shut down in early 2026; the repo is archived). **We copy the declaration model and the local-dev loop, and emit ordinary reviewable IaC instead of provisioning.**

| Primitive | Meaning | Local default | Prod mapping (AWS first, abstract by design) |
|---|---|---|---|
| `database` | SQL, Postgres first | official Postgres container, named volume, migrations applied | RDS/Aurora |
| `queue` | point-to-point jobs/commands | emulator SQS (or ElasticMQ) | SQS |
| `topic` | fan-out | emulator SNS | SNS |
| `stream` | event log / bus | **Postgres-backed event store on the same `database`** (default); Kinesis/EventBridge only if explicitly requested | Postgres, or Kinesis / EventBridge |
| `bucket` | objects | emulator S3 (or local dir) | S3 |
| `cache` | Redis-style | Redis container or in-memory | ElastiCache |
| `cron` | schedule → command/endpoint | declared, **never auto-fired in dev** (trigger via `triad dev trigger <cron>`) | EventBridge Scheduler |
| `secret` | named reference, never the value in git | `.env.local` / process env | Secrets Manager / SSM |
| `http_dependency` | outbound service the app calls | stub/recorded base URL from env | real URL |

Catalog entry (M1), e.g.: `{"kind":"database","name":"ledger","engine":"postgres","env":["DATABASE_URL"],"migrations":"migrations/","used_by":["aggregate:Account"]}`. A resource is *data* in the catalog; adapters bind it.

### 8.2 `triad dev` (M1 for Postgres; M2 for the AWS emulator and hot reload)

`triad dev` is a **process supervisor**, not a container runtime (D-14):

1. Read resources by running the app's own binary: `cargo run -q --bin triad -- describe --json --no-schemas` (so `triad dev` need not link user code).
2. Start **Postgres** (official image via `docker`/`podman` CLI; named volume; apply migrations). Always real Postgres — never "RDS inside an emulator" as the SQL engine.
3. If any AWS-shaped resource is declared, start **Ministack** (default) or **AWS Emulator** (`--emulator aws`).
4. Create buckets/queues/topics via the AWS SDK against the local endpoint (idempotent init).
5. Export the env contract (`DATABASE_URL`, `AWS_ENDPOINT_URL`, `AWS_REGION`, test credentials, `AWS_EC2_METADATA_DISABLED=true`; for AWS Emulator also `AWS_CA_BUNDLE`/`SSL_CERT_FILE`, `AWS_DISABLE_HOST_PREFIX_INJECTION=true`, endpoint host `127.0.0.1` not `localhost`).
6. Run the **app natively** (Encore's pattern — Encore runs the app natively and only Postgres in Docker; its pub/sub and cache are in-memory locally) with `cargo watch`-style reload.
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

- Rust apps: **OpenTofu/Terraform** first (language-neutral, reviewable, and Ministack is Terraform-compatible, so `tofu apply` against the local endpoint is itself a test). TriadJS apps: **AWS CDK (TypeScript)** first (the TriadJS deploy cookbook already uses CDK/SAM). SST remains an optional later target.
- Output is an `infra/` directory a human commits and edits (Nitric's model — it generates Pulumi/Terraform — rather than Encore Cloud's hidden provisioner). `triad dev` never applies to production.
- Resources stay abstract (`database`, `queue`, `bucket`); AWS is the first binding, so Cloudflare/Supabase bindings are possible later without changing declarations.

### 8.6 Bundling and the youki decision — **not in v1** (D-14)

Justin asked whether the Rust server could run in a container, kept as low-level and bundled as possible, possibly using youki so the whole thing "ships as one thing". Verified facts (2 Dec 2026): youki (`youki-dev/youki`) is a Rust OCI runtime (runc's peer), Apache-2.0, 7,733★, last commit 2 Dec 2026, CNCF Sandbox since 17 Oct 2024. Its `libcontainer` crate (0.8.0, Apache-2.0) **can be embedded** (`ContainerBuilder … container.start()`), and rootless mode exists. But youki is **Linux-only** (kernel ≥ 5.3; README: local build only on Linux, Vagrant elsewhere), so macOS/Windows developers still need a Linux VM (Docker Desktop/Colima/Lima/Podman Machine) — embedding it removes none of the VM requirement. A runtime also does not pull images, manage networks/volumes or give you Postgres.

**Decision:**

| Question | Answer |
|---|---|
| Is a static musl binary in `scratch`/distroless enough for the *app*? | **Yes.** Build `x86_64/aarch64-unknown-linux-musl` (e.g. `cargo-zigbuild`, MIT, 2,737★, or the `clux/muslrust` image) and copy into `gcr.io/distroless/static:nonroot` or Chainguard `static` (they add CA certs, a non-root user and tzdata; raw `scratch` often breaks outbound TLS). Avoid OpenSSL/libpq; use rustls-based TLS features (`sqlx`, `reqwest`, the AWS SDK) rather than OpenSSL. Typical small Rust servers land ~10–20 MB. |
| Can Postgres + emulator + app live in *one* image? | No — separate software with state; compose/supervisor is the honest "one thing" (`triad dev`). |
| Embed youki/libcontainer in `triad dev`? | **No for v1.** Large surface (image pull/unpack, rootfs, networking, volumes), Linux-only, still needs a VM elsewhere, and Encore (verified) does not do it — it shells out to Docker for Postgres; no surviving IfC tool examined in the research embeds a runtime. |
| runc / crun / containerd / Podman | Use whatever Docker/Podman provides; Podman (Apache-2.0, 33,445★) is the daemonless CLI choice; crun is GPL-2.0; containerd is too heavy to embed. |
| gVisor / Kata / Firecracker | Isolation technologies for multi-tenant hosting, not laptop dev (Firecracker is KVM/Linux). Out of scope. |
| Wasm (wasmtime, Spin) / unikernels (Unikraft, Nanos) | Can't host Postgres or an AWS emulator; poor fit for the whole stack. Wasm may suit stateless edge functions later. |
| Building OCI images without Docker | Dockerfile multi-stage is fine. In CI without a daemon: **Buildah** (9,215★), **apko** (1,713★), **Dagger** (16,668★), or Nix; `ko` is the Go precedent. None needed to *run* the app. |
| Precedent | Encore ships the **workflow** (one CLI), not a runtime: app native + Docker for Postgres. Shuttle bundled hosting and shut down. |

**Phased path:** (1) `triad dev` = process supervisor shelling out to docker/podman, generated compose; (2) app image = musl + distroless in CI (M2); (3) optional Nix flake/devcontainer for reproducible toolchains; (4) **revisit libcontainer only if** a proven need appears for a Linux-only daemonless supervisor (e.g. self-managed CI runners or an opt-in "no Docker socket" mode) *and* you accept supporting it as a product.

## 9. Verified M0 code (excerpts from `docs/spike/`, compiled and tested)

Toolchain used: rustc/cargo 1.100.1 stable, edition 2024, MSRV recorded as 1.85. Dependencies of `triad-core`: `serde`, `serde_json` (`preserve_order`), `schemars` 1.2.3. The bank example adds `thiserror` 2. 33 packages in the dependency tree. Clean `cargo check --all-targets` took 3.6 s and clean `cargo test` 4.6 s on an 8-core box (rough, one run). `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` are clean; 13 tests pass (6 in `examples/bank/tests/spec.rs`, 6 gate/negative tests in `crates/triad-core/tests/gate.rs`, 1 unit test).

### 9.1 The contract (`crates/triad-core/src/aggregate.rs`)

```rust
pub struct Ctx {
    /// Milliseconds since the Unix epoch, as seen by the caller.
    pub now_ms: i64,
    /// Authenticated actor, if any.
    pub actor: Option<String>,
}

pub trait DomainError: std::error::Error {
    /// Stable code, e.g. `account.insufficient_funds`. Must be listed in the declaration.
    fn code(&self) -> &'static str;
}

pub enum Persistence {
    /// Events are the source of truth; state is a fold.
    EventSourced,
    /// The state row is the source of truth; events go to an outbox.
    StateStored,
}

pub trait Aggregate: Default + Clone + Debug + Serialize + JsonSchema + 'static {
    /// Stable aggregate name used in the catalog.
    const NAME: &'static str;
    /// Command enum.
    type Command: Clone + Debug + Serialize + DeserializeOwned + JsonSchema;
    /// Event enum.
    type Event: Clone + Debug + PartialEq + Serialize + DeserializeOwned + JsonSchema;
    /// Error type.
    type Error: DomainError;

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

    /// Folds `events` into a fresh state, checking invariants before and after each event.
    ///
    /// # Errors
    /// Returns the first violated invariant.
    fn replay_checked(events: &[Self::Event]) -> Result<Self, InvariantViolation> {
        let invariants = Self::invariants();
        let mut state = Self::default();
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
}
```

Other core types: `Declaration`/`CommandDecl`/`EventDecl`/`ErrorDecl` (builders), `Invariant<A>` (`id`, `doc`, `holds: fn(&A) -> bool`), `Scenario<A>` (builder in `scenario.rs`: `new`, `given`, `at`, `when`, `then_events`, `then_no_events`, `then_error`, `then_state`), `App` (`new`, `aggregate::<A: Spec>(Persistence)`, `catalog()`), `Catalog` (+ `list_aggregates`, `aggregate`, `scenarios_for`, `uncovered_commands`, `slice_aggregate`), `check(&App, CheckOptions) -> CheckReport`, `assert_passes(&App)`.

### 9.2 Bank account (`examples/bank/src/account.rs`)

Amounts are integer cents. `NonZeroU64` makes "strictly positive" a type (serde rejects 0 and schemars emits `minimum: 1`). Guard constants keep `evolve` overflow-free so `decide` — not `evolve` — is where limits are enforced; `evolve` uses saturating arithmetic as a last resort and the invariants catch corrupt histories.

```rust
pub enum Status {
    /// Not opened yet (initial state).
    #[default]
    New,
    /// Open for deposits and withdrawals.
    Open,
}

pub struct Account {
    /// Lifecycle status.
    pub status: Status,
    /// Balance in cents (negative while overdrawn).
    pub balance_cents: i64,
    /// How far below zero the balance may go, in cents.
    pub overdraft_limit_cents: u64,
}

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
```

```rust
// inside `impl Aggregate for Account`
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

    fn evolve(&mut self, event: &AccountEvent) {
        match event {
            AccountEvent::Opened {
                overdraft_limit_cents,
                ..
            } => {
                self.status = Status::Open;
                self.overdraft_limit_cents = *overdraft_limit_cents;
            }
            AccountEvent::Deposited { amount_cents } => {
                self.balance_cents = self
                    .balance_cents
                    .saturating_add_unsigned(amount_cents.get());
            }
            AccountEvent::Withdrawn { amount_cents } => {
                self.balance_cents = self
                    .balance_cents
                    .saturating_sub_unsigned(amount_cents.get());
            }
        }
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![
            Invariant::new(
                "balance_within_overdraft",
                "Balance never drops below minus the overdraft limit.",
                |s| s.balance_cents >= -s.overdraft_limit_i64(),
            ),
            Invariant::new(
                "balance_within_cap",
                "Balance never exceeds the maximum balance.",
                |s| s.balance_cents <= MAX_BALANCE_CENTS,
            ),
        ]
    }
```

```rust
// declaration: what the catalog says about this aggregate (M1's derive generates this)
    fn declaration() -> Declaration {
        Declaration::new()
            .doc("A customer's bank account. The balance may go negative down to the overdraft limit.")
            .command(
                CommandDecl::new("Open")
                    .doc("Open the account with an overdraft limit.")
                    .emits(["Opened"])
                    .errors(["account.already_open", "account.amount_too_large"]),
            )
            .command(
                CommandDecl::new("Deposit")
                    .doc("Deposit funds into an open account.")
                    .emits(["Deposited"])
                    .errors([
                        "account.not_open",
                        "account.amount_too_large",
                        "account.balance_limit_exceeded",
                    ]),
            )
            .command(
                CommandDecl::new("Withdraw")
                    .doc("Withdraw funds; rejected if the balance would drop below minus the overdraft limit.")
                    .emits(["Withdrawn"])
                    .errors([
                        "account.not_open",
                        "account.amount_too_large",
                        "account.insufficient_funds",
                    ]),
            )
            .event(EventDecl::new("Opened").doc("The account was opened."))
            .event(EventDecl::new("Deposited").doc("Funds were deposited."))
            .event(EventDecl::new("Withdrawn").doc("Funds were withdrawn."))
            .error(ErrorDecl::new("account.not_open").http(409).hint("Send Open first."))
            .error(ErrorDecl::new("account.already_open").http(409).hint("The account exists; do not re-open it."))
            .error(
                ErrorDecl::new("account.insufficient_funds")
                    .http(422)
                    .hint("Retry with an amount <= available_cents in the error."),
            )
            .error(ErrorDecl::new("account.balance_limit_exceeded").http(422).hint("Deposit a smaller amount."))
            .error(ErrorDecl::new("account.amount_too_large").http(422).hint("Split the amount into smaller operations."))
    }
```

```rust
impl Spec for Account {
    fn scenarios() -> Vec<Scenario<Self>> {
        use AccountCommand as C;
        use AccountEvent as E;
        vec![
            Scenario::new("Open a new account")
                .when(C::Open {
                    owner: "alice".into(),
                    overdraft_limit_cents: 100,
                })
                .then_events([opened(100)])
                .then_state("account is open", |s| s.status == Status::Open),
            Scenario::new("Opening an open account is rejected")
                .given([opened(0)])
                .when(C::Open {
                    owner: "alice".into(),
                    overdraft_limit_cents: 0,
                })
                .then_error("account.already_open"),
            Scenario::new("Overdraft limit above the maximum is rejected")
                .when(C::Open {
                    owner: "alice".into(),
                    overdraft_limit_cents: MAX_AMOUNT_CENTS + 1,
                })
                .then_error("account.amount_too_large"),
            // … 8 more scenarios: every command and every error code is covered …
        ]
    }
}
```

```rust
// examples/bank/src/lib.rs — the one function an agent reads first
pub fn app() -> App {
    App::new("bank").aggregate::<Account>(Persistence::EventSourced)
}
```

```rust
// examples/bank/src/bin/triad.rs, and the one-line spec test
fn main() -> std::process::ExitCode { triad_cli::run(bank::app(), std::env::args().skip(1)) }

#[test] fn every_scenario_passes_and_every_command_is_covered() { triad_core::assert_passes(&bank::app()); }
```

Observed CLI output:

```text
$ cargo run -q --bin triad -- describe
bank (fnv1a64:f61f077449b4f5a7)
- Account [EventSourced]: A customer's bank account. The balance may go negative down to the overdraft limit.
    commands: Open, Deposit, Withdraw
    events:   Opened, Deposited, Withdrawn
scenario coverage: 3/3
$ cargo run -q --bin triad -- check
11 scenarios, 0 failed, PASS
```

### 9.3 Known limitations of the spike (what M0/M1 still have to address)

- Variant names depend on serde's default external tagging. Other representations are *detected* (clear failure message, test `non_externally_tagged_commands_get_a_clear_message`) but not supported; the M1 derive removes the dependency. Note: an internally tagged unit variant serializes as `{"type":"Inc"}`, so the harness reports the command as undeclared rather than "unnamed" — the message now says why.
- `then_state` predicates are opaque `fn` pointers (only the label reaches the catalog).
- Aggregate ids are not modelled in M0 (they belong to the runtime/store layer in M1).
- Scenario `source` strings come from `#[track_caller]`/`file!()` and are workspace-relative only when cargo runs from the workspace root.
- `Catalog` JSON key order relies on serde_json's `preserve_order` feature (kept on deliberately for readable, stable output).
- The FNV-1a model hash is not cryptographic; it is for change detection only (SHA-256 in M1).
- No Gherkin, MCP, `affected`/`path`, property tests or runtime yet (§12.3).

## 10. M1+ API sketches (**not compiled** — shapes to build toward, expect adjustments)

### 10.1 `#[derive(Model)]` (M1) — generates what M0 writes by hand

```rust
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, Model)]
pub enum AccountCommand {
    /// Withdraw funds; rejected if the balance would drop below minus the overdraft limit.
    #[model(emits(Withdrawn), errors(NotOpen, AmountTooLarge, InsufficientFunds))]
    Withdraw { amount_cents: NonZeroU64 },
    // …
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Model)]
#[model(version = 1)] // bump + register an upcaster on breaking change; `triad diff` enforces
pub enum AccountEvent { /* doc comments become catalog docs */ }

#[derive(Debug, thiserror::Error, Model)]
pub enum AccountError {
    #[error("account is not open")]
    #[model(code = "account.not_open", http = 409, hint = "Send Open first.")]
    NotOpen,
}
```

The derive implements a small `ModelEnum` trait (`variants() -> &'static [VariantInfo]` with name, doc, `file:line`, attribute data). `Aggregate::declaration()` becomes a **provided** method assembled from `Command`/`Event`/`Error`'s `ModelEnum` impls plus an optional `fn doc()`; hand-written declarations remain supported. Constraints: one derive, closed attribute set published by `triad describe --attrs`, `syn::Error`s spanned on the offending variant, expansion small (compile time), never generates behaviour.

### 10.2 Runtime and ports (M1, async lives only here)

```rust
pub trait EventStore: Send + Sync {
    fn load(&self, stream: &StreamId) -> impl Future<Output = Result<Loaded, StoreError>> + Send;
    /// Atomically appends events AND outbox rows if `expected` matches the stream revision.
    fn append(&self, stream: &StreamId, expected: Revision, batch: Batch)
        -> impl Future<Output = Result<Revision, StoreError>> + Send;
}
pub trait StateStore: Send + Sync { /* load/save with expected row revision + outbox, same shape */ }
pub trait Clock: Send + Sync { fn now_ms(&self) -> i64; }
pub trait IdGen: Send + Sync { fn next(&self) -> String; }

pub struct Runtime<S> { /* app, store, clock, idgen, bus */ }
impl<S: EventStore> Runtime<S> {
    pub async fn execute<A: Spec>(&self, id: &AggregateId, command: A::Command, meta: Meta)
        -> Result<Outcome<A>, ExecError<A::Error>>;
}
```

Pipeline: load → `decide` → declaration check → append (expected revision + outbox + idempotency key) → return events/new state. Postgres adapter (`sqlx`, `tokio`) first; `triad-store-testkit` conformance suite required for any adapter.

### 10.3 HTTP binding (M2, axum; commands map to routes, errors to `problem+json`)

```rust
Routes::new()
    .post("/accounts/{id}/withdrawals")
    .summary("Withdraw funds")
    .command::<Account>(|id: AccountId, body: WithdrawBody| (id, AccountCommand::Withdraw { amount_cents: body.amount_cents }))
    .returns::<AccountView>(200)           // declared errors map via ErrorDecl.http
```

The catalog records `routes[]` and per-command `routes`, so `affected`/`path` can answer "which routes break if I change `Withdraw`".

### 10.4 Property test (M1, `triad-test` on proptest)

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

### 10.5 Infra declarations (M1)

```rust
App::new("bank")
    .resource(Resource::database("ledger").postgres().migrations("migrations/"))
    .resource(Resource::bucket("statements"))
    .resource(Resource::queue("statement-jobs"))
    .resource(Resource::cron("nightly-interest", "0 2 * * *").invokes("Account.AccrueInterest"))
    .resource(Resource::secret("stripe-key"))
    .aggregate_in::<Account>(Persistence::EventSourced, "ledger")   // aggregate persisted_in resource
```

### 10.6 MCP server (M1)

`triad mcp` = `rmcp` stdio server whose handlers call the same `Catalog` query functions as the CLI (§5.3). One implementation, two front ends.

## 11. Crate and repository layout

```
triad-rs/
├── Cargo.toml                 # [workspace], shared [workspace.dependencies], [workspace.lints]
├── rust-toolchain.toml        # stable, components = ["clippy", "rustfmt"]
├── AGENTS.md                  # hand-written in M0; generated from the catalog in M1
├── README.md
├── scripts/check.sh           # fmt --check, clippy -D warnings, test, triad-core dependency denylist
├── crates/
│   ├── triad-core/            # M0  sync: Aggregate, Spec, Scenario, App, Catalog, check. deps: serde, serde_json, schemars
│   ├── triad-cli/             # M0  per-app binary entry: describe | check | query
│   ├── triad-derive/          # M1  #[derive(Model)] (proc-macro; syn/quote only here)
│   ├── triad-runtime/         # M1  async Runtime + ports (EventStore, StateStore, Clock, IdGen, Bus)
│   ├── triad-store-memory/    # M1
│   ├── triad-store-postgres/  # M1  sqlx (rustls), outbox, idempotency
│   ├── triad-store-testkit/   # M1  adapter conformance suite
│   ├── triad-test/            # M1  proptest harness, JSON-lines reporter, gherkin emitter
│   ├── triad-mcp/             # M1  rmcp stdio server over Catalog queries
│   ├── triad-http/            # M2  axum binding, problem+json, OpenAPI 3.1 / AsyncAPI 3.0
│   ├── triad-bus/             # M2  outbox relay; first broker decided then (NATS | SQS)
│   ├── triad-sim/             # M2  virtual clock, seeded PRNG, fault injection, replay
│   └── triad-infra/           # M1–M3 Resource types, `dev` supervisor, compose, IaC generators
├── examples/
│   ├── bank/                  # M0
│   └── …                      # M1 ledger (state-stored), M2 http+postgres demo
└── docs/
    ├── DESIGN.md              # this file
    ├── spike/                 # the compiled M0 reference (promote to crates/ + examples/ in M0)
    └── research/              # research.md, research-code-context.md, research-infra-from-code.md, claude-opus.md, codex-astra.md, review-design.md
```

Dependency rules: `triad-core` → (serde, serde_json, schemars) only. Domain crates → `triad-core` (+ `triad-derive` in M1). Adapters → anything. Nothing depends on `triad-infra` except the `cargo triad` shim.

## 12. Milestone M0 — what to build tonight

**State:** the reference implementation already exists in `docs/spike/` and is green. M0 = *promote the spike to the real repo layout and harden it*, not rewrite it. Acceptance is a checklist, not a feeling.

### 12.1 Scope (all verified in the spike unless marked ☐)

| # | Item | Status |
|---|---|---|
| T1 | Cargo workspace (`triad-core`, `triad-cli`, `examples/bank`), shared `[workspace.dependencies]` and lints (`unsafe_code = "forbid"`, `missing_docs = "warn"`, clippy `all`) | ✅ spike |
| T2 | Core traits: `Aggregate` (decide/evolve/invariants/declaration/replay_checked), `Spec`, `DomainError`, `Ctx`, `Persistence` | ✅ |
| T3 | In-memory scenario harness: given/when/then, declaration enforcement, invariant checks, state-unchanged-on-reject, JSON failure context | ✅ |
| T4 | Registry `App` + `Catalog` (`catalog_version`, `model_hash`, schemas 2020-12, declared coverage) + `triad describe [--json] [--aggregate] [--no-schemas]` | ✅ |
| T5 | Coverage gate: fails on scenario failure, command without scenario, undeclared emit/error, dangling declaration reference; warnings (strict-able) for unexercised errors/events | ✅ |
| T6 | Sliced queries as library fns + `triad query list_aggregates \| scenarios_for \| uncovered_commands` | ✅ |
| T7 | `examples/bank`: `Account` (3 commands, 5 errors, 3 events, 2 invariants, 11 scenarios), strict check passes | ✅ |
| T8 | Negative tests: gate fails when a command has no scenario; undeclared emit; dangling refs; non-externally-tagged enum message; duplicate registration | ✅ |
| T9 | Hint for non-externally-tagged enums | ✅ |
| T10 | Dangling `emits`/`errors` references reported | ✅ |
| T11 | ☐ Move to repo root layout (`crates/`, `examples/`), keep `cargo test` green | to do |
| T12 | ☐ `rust-toolchain.toml`, `scripts/check.sh` (fmt --check; clippy --all-targets -D warnings; test; `cargo tree -p triad-core -e normal` denylist: tokio, async-std, futures, sqlx, axum, hyper, tower) | to do |
| T13 | ☐ Hand-written root `AGENTS.md`: how to run `check`/`describe`/`query`, the 5 rules (domain crate stays sync; every command needs a scenario; declare emits/errors; names come from serde external tagging; never edit `triad.model.json` by hand) | to do |
| T14 | ☐ Committed `examples/bank/triad.model.json` + a snapshot test that fails (and prints the diff command) when the catalog changes without regenerating — the precursor of `triad diff` | to do |
| T15 | ☐ *(stretch)* `triad gherkin` emitting `.feature` text from scenarios (output only) | optional |

### 12.2 Acceptance criteria

1. From a clean checkout: `cargo test` is green (≥ 13 tests), `cargo clippy --all-targets -- -D warnings` clean, `cargo fmt --check` clean, `scripts/check.sh` exits 0.
2. `cargo run -q --bin triad -- check` prints PASS for bank and exits 0; `check --strict` exits 0.
3. Deleting any one bank scenario that is the sole coverage of a command makes `check` exit 1 and name the command (`command_without_scenario`).
4. `triad describe --json --no-schemas` output deserializes into `triad_core::Catalog` (round-trip test) and `model_hash` is identical across two runs and unchanged by moving code (source locations excluded).
5. A deliberately wrong scenario fails with a JSON context object containing `aggregate`, `scenario`, `source`, `command`, `given`, `state_before`, `expected`, `actual`, `failures`, `next`.
6. `cargo tree -p triad-core -e normal` contains none of the denylisted async/web crates.

### 12.3 Not in M0 (explicitly cut)

Proc macros, async/runtime/stores, HTTP, MCP, property tests, simulation, infra/`dev`, Gherkin (stretch), `affected`/`path`, SHA-256 hashing, `clap`, CI services, license files. Each has a milestone below.

## 13. Later milestones (rough effort assumes one capable agent plus a reviewing human; treat as order-of-magnitude guesses)

| M | Theme | Contents | Rough effort |
|---|---|---|---|
| **M1a** | Agent surface | `#[derive(Model)]` (generates declaration, command/event source locations); `affected`/`path`/`explain_error`; `triad mcp` via `rmcp`; generated `AGENTS.md`; SHA-256 `model_hash`; `language` field; `triad schema catalog`; `triad diff`; JSON-lines `test --json`; Gherkin emitter | 2–3 weeks |
| **M1b** | Runtime | `triad-runtime`, ports, memory + Postgres stores (sqlx), outbox, idempotency, `triad-store-testkit`, `ledger` example (state-stored); property tests (`triad-test`) with user strategies | 3–5 weeks |
| **M1c** | Dev loop v1 | `Resource` types in the catalog; `triad dev` supervisor for Postgres (+ compose output) | 1–2 weeks |
| **M2** | Edges & simulation | `triad-http` (axum, problem+json, OpenAPI 3.1, AsyncAPI 3.0), `triad-bus` (outbox relay, first broker chosen then), `triad-sim` (virtual time, seeded faults, replay), `triad dev` + Ministack + AWS Emulator opt-in, musl/distroless image recipe, `cargo triad` shim, docs/mermaid output | 6–10 weeks |
| **M3** | Infra & polish | IaC generation (OpenTofu for Rust; CDK for TriadJS), AWS Emulator embedded tests, optional invariant-expression AST, schema-derived generators experiment, TriadJS-side `describe --json` + shared schema validation | 4–8 weeks |
| **M4** | Scale-out | network-level simulation (turmoil/madsim), multi-service catalogs, Kafka/NATS adapters, snapshots (every N), KurrentDB adapter *only if* Postgres proves insufficient | open-ended |

Revisit youki/libcontainer **only** at M4 if its trigger conditions (§8.6) have occurred.

## 14. Risks and mitigations

| Risk | Why it matters | Mitigation |
|---|---|---|
| **Compile times** | Agents run many check loops; a heavy domain crate slows every one | `triad-core` deps minimal (measured clean `cargo test` ≈ 5 s for the spike); async/web only in adapters; derive expansion kept small; type-erase at registration; recommend `cargo nextest` and a fast linker; later cache model JSON by hash |
| **Macro ergonomics** | Hidden control flow and bad errors are the worst case for agents | M0 has zero macros; M1 one derive with a closed attribute set and spanned `syn::Error`s; never generate behaviour |
| **Serde-tag naming convention** | Variant names come from external tagging; other representations break naming | Detected and reported with a clear message (T9); derive in M1 removes reliance on runtime serialization for names |
| **Declared vs actual drift** | `emits`/`errors` could lie | Enforced by harness (and runtime in debug/test/sim); dangling references flagged (T10); measured coverage reported separately |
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

## 15. Decisions made without Justin (reversible unless noted)

| ID | Decision | Rationale (short) |
|---|---|---|
| D-1 | Working name **triad-rs**; crates `triad-*`; CLI `triad`; private repo `justhamade/triad-rs` | Continuity with TriadJS; name matches the repo requested. |
| D-2 | **Rust** | Both model answers + research: sum types, exhaustive match, compiler as reviewer. |
| D-3 | Plain traits + hand-written `declaration()` in M0; **one** derive (`Model`) in M1; no attribute macros, no DSL | Agents have training data for Rust, not a new DSL; derive only removes duplication. |
| D-4 | Persistence chosen **at registration**, not as an associated type | Domain crate stays storage-agnostic; matches Codex; honest that switching is a migration. |
| D-5 | `evolve` is **infallible**; bad history detected via invariants (`replay_checked`) | Replay must be total; simpler signature for agents; Codex's concern addressed differently. |
| D-6 | `Ctx { now_ms, actor }` carries deterministic inputs; ids/randomness come from the caller | Keeps `decide` pure and simulation honest. |
| D-7 | Variant names come from serde external tagging convention (M0) | Zero macros in M0; fragility detected; derive replaces it in M1. |
| D-8 | `schemars` 1.x with `SchemaSettings::draft2020_12()` explicit | Matches OpenAPI 3.1; schemars docs warn the default may change. |
| D-9 | Coverage gate: command-without-scenario, scenario failure, undeclared behaviour, dangling refs = **errors**; unexercised error/event = **warnings** (`--strict` escalates) | Strict-by-default on unexercised errors would make early adoption painful. |
| D-10 | No `clap` in M0 (hand-parsed args) | Compile time and dependency minimalism; revisit in M1. |
| D-11 | Per-app `triad` binary (`src/bin/triad.rs`); `cargo triad` shim later | Rust must compile the app to introspect it. |
| D-12 | `model_hash` = FNV-1a-64 over canonical JSON **without** source locations in M0; SHA-256 in M1 | Stable across Rust versions; locations would make diffs noisy. |
| D-13 | First store/outbox = Postgres via `sqlx`; broker choice (NATS vs SQS vs Kafka) deferred to M2; delivery = at-least-once + dedupe | Smallest real adapter; Codex's delivery stance. |
| D-14 | `triad dev` = process supervisor shelling out to docker/podman + generated compose; **Postgres (official image) + Ministack default; AWS Emulator opt-in; LocalStack/MinIO not used; youki/libcontainer not in v1** | Research §8; youki is Linux-only and removes no VM requirement; Encore's precedent. |
| D-15 | Gherkin is output only; invariants stay opaque `fn(&State)->bool` through M2 (no expression AST) | Avoid two editable specs; expression AST is costly and speculative. |
| D-16 | Share a catalog **envelope** and scenario shape with TriadJS (JSON Schema 2020-12 types); `language` field from M1; TriadJS gets its own `describe --json` later | Claude's recommendation, confirmed by checking TriadJS has no model dump today. |
| D-17 | Manifests say `MIT OR Apache-2.0`; **no license files added yet — Justin to confirm** | Rust convention; compatible with TriadJS's MIT. |
| D-18 | MCP via official `rmcp` over stdio; pin version; re-check license at adoption | Official SDK, active; license is mid-transition. |
| D-19 | Edition 2024, MSRV 1.85; installed a rustup stable toolchain (1.100.1, clippy + rustfmt) in the box's home to build/verify | The box's system rustc had no clippy/rustfmt. |
| D-20 | The compiled spike ships under `docs/spike/` in the design branch (not as workspace crates) | Gives the next agent a green reference without pre-empting the repo layout decision. |
| D-21 | Property tests use **user-supplied** strategies first; schema-derived generators are an experiment | Codex's caution: schemas can't invent business laws. |
| D-22 | Simulation is **port-based with our own seeded PRNG**; turmoil/madsim deferred to M4 | Reproducibility across dependency upgrades; narrower first scope. |
| D-23 | IaC: OpenTofu/Terraform first for Rust apps, CDK first for TriadJS apps; commit generated `infra/`, never auto-apply | Ministack is Terraform-compatible; reviewable output; no control plane. |
| D-24 | The `stream` primitive defaults to a Postgres-backed event store on the declared `database` | One fewer moving part; best scenario-test ergonomics. |
| D-25 | GitHub repo created **private**, work pushed to branch `design-doc` only, no PR, nothing merged or published | Instruction from Justin (via the parent). |

## 16. Parked questions (for Justin; none block M0)

1. Which real service should be the first demo to prove agents do better than on a conventional Rust stack (Codex's question)? Suggested: a small "ledger + statements" service.
2. Broker first: NATS, SQS, or Kafka? (default plan: decide at M2 by the demo's needs; SQS aligns with Ministack.)
3. Multi-tenancy/authorization rules that belong in the domain model rather than middleware?
4. Licensing (D-17) and whether the repo eventually becomes public alongside TriadJS.
5. Is `triad-rs` the final name, or should it share the `triad` brand with a different crate name (the crates.io name `triad` / `triad-core` availability was **not checked**)?
6. How far should the TriadJS ↔ triad-rs catalog sharing go (envelope only, or a shared `triad mcp` binary)?

## 17. Sources and verification notes

- Prior art, stats and licenses: `docs/research/research.md`, `research-code-context.md`, `research-infra-from-code.md` (each fact there was verified from GitHub/official docs on 2 Dec 2026 PT; anything unverified is marked in those files).
- Facts verified for this document: `modelcontextprotocol/rust-sdk` (official Rust MCP SDK, 4,186★, `rmcp` 3.12.1 on crates.io, license text notes MIT→Apache-2.0 transition); crates.io latest stable versions on 2 Dec 2026: `schemars` 1.2.3, `serde` 1.0.229, `serde_json` 1.0.154, `thiserror` 2.0.21, `proptest` 1.12.0; `libcontainer` 0.8.0 (Apache-2.0, `edition = "2024"`, `rust-version = "1.85.0"`); schemars' default `SchemaSettings` is currently draft 2020-12 (docs advise setting it explicitly); `cargo-zigbuild` 2,737★ MIT; muslrust and Chainguard/distroless guidance on `static` vs `scratch`.
- Not verified: crates.io name availability for `triad*`; actual numbers for runtime/simulation performance (none are claimed); effort estimates in §13 are guesses.
