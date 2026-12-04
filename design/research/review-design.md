Here is the full review. I read every file in the spike and all of DESIGN.md. Nothing was modified; a short summary is also saved in the plan file.

# triad-rs design review

## Overall verdict

1. **The core idea is good and the M0 spike is honest.** A pure decider, data-first scenarios, a coverage gate and JSON failure context is a small, buildable kernel. The Rust is clean and I expect it compiles as claimed.
2. **The gate's main promise is false today.** A command variant that is added to the enum but left out of `declaration()` passes the gate, and `check` reports 3/3. Fix this before anything else.
3. **Two M0 acceptance items fail as written.** Criterion 4's `--no-schemas` round-trip and the T14 snapshot both break, and the model hash silently deletes user fields named `source`.
4. **Everything past M0 is underspecified where it counts.** There are no aggregate ids, no event envelope, no erased dispatch and no projection design. The `Runtime<S>` sketch contradicts per-aggregate persistence, and its store traits can't be type-erased as the doc says they will be.
5. **The milestones are out of order and too big.** MCP and `diff` come before anything can serve a request, `triad dev` arrives before there's an app to run, and M2 is a quarter of work. The per-app MCP server would hand agents stale data. Re-sequence around a vertical slice.

---

## A. Contradictions

| # | Sev | Finding | Fix |
|---|---|---|---|
| A1 | **BLOCKER** | §12.2 criterion 4 (line 1022) says `describe --json --no-schemas` deserializes into `Catalog`. It can't: `AggregateModel.schemas: Schemas` is required (`catalog.rs:45`, no `#[serde(default)]`), and `strip_schemas` (`triad-cli/src/lib.rs:57-66`) removes the key. The spike test `catalog_json_round_trips_and_is_deterministic` round-trips the full catalog, not the CLI output. The same flaw breaks T14 (committed `triad.model.json` is `--no-schemas`) and any later `triad diff` that loads that file. | Make it `schemas: Option<Schemas>` with `skip_serializing_if`, and run the round-trip test on actual CLI output. |
| A2 | **BLOCKER** | §11 line 991: "Domain crates → `triad-core` (+ `triad-derive`)". The spike's domain crate depends on `triad-cli` (`examples/bank/Cargo.toml:12`), because §5.4 puts `src/bin/triad.rs` there. M1 adds `triad mcp` (rmcp, so tokio) to the same binary, which pulls tokio into the domain crate. That breaks G3 and §4.1's hard rule, and CI won't notice because the denylist only checks `triad-core`. | Put the bin in a sibling crate (`bank-triad/`) or behind a `cli` feature. Extend the denylist to every domain crate. |
| A3 | **BLOCKER** | §4.5 line 145 says "the framework erases generics at registration", while §10.2 uses return-position `impl Future + Send` traits. Those aren't dyn-compatible, so there's no `Arc<dyn EventStore>`. §10.2 line 907 `Runtime<S: EventStore>` has a single store type, which contradicts per-aggregate EventSourced/StateStored (§4.3). | See D7: an erased `dyn` layer with boxed futures, and one runtime holding both stores. |
| A4 | **BLOCKER** | Projections and subscriptions show up in §4.4 (`.projection::<P>()`, `.subscribe(…)` "M1"), the §5.3 graph, §10.3 (`.returns::<AccountView>`) and §1.2 ("read models are projections"). No row of §13 contains them and no trait is sketched. Process managers are the doc's answer to cross-aggregate work (§1.2, §4.5), yet they have no design or milestone. | See B5. |
| A5 | SHOULD-FIX | Where does `triad dev` live? §5.4 line 272 puts `dev`/`new`/`diff` in the `cargo triad` shim, which is **M2**. §13 M1c ships `triad dev`. §5.4 line 280 also lists `diff` as an **M1** command of the per-app binary. §11 line 991 says nothing depends on `triad-infra` except the shim, but §10.5's `Resource::database(…)` is called inside `app()` in the domain crate, so the resource types can't live in `triad-infra`. | Put the `Resource` declaration types (plain data) in `triad-core`. Put the supervisor in `triad-infra`, run through the shim. Move the shim to M1c. Put `diff` in the shim only, since it compares two JSON files and doesn't need the app linked. |
| A6 | SHOULD-FIX | §8.2 step 6 says "run the app natively", but there's no server until `triad-http` in M2. M1c `triad dev` would supervise Postgres for an app that can't accept requests. | Move `dev` to after HTTP (see C). |
| A7 | SHOULD-FIX | §4.2 / D-4 say "switching persistence is a migration, not a config flag", but the API is literally a flag passed at registration (`.aggregate::<A>(Persistence::…)`). Nothing stops someone from flipping it against existing data. | The runtime records each aggregate's persistence mode in store metadata and refuses to start on a mismatch. Say so in §4.3. |
| A8 | SHOULD-FIX | §10.1 line 881 puts `#[model(version = 1)]` on the event **enum**. M0's `EventDecl::version` is per **event** (`aggregate.rs:249`), which is what upcasters (§4.6) need. | Make it a per-variant `#[model(version = N)]`. |
| A9 | SHOULD-FIX | §7.1 line 342 and §4.2 justify the `fn` pointer for `then_state` as "listable". Only the label reaches the catalog (`scenario.rs:312`); a boxed closure would be equally listable. The rationale is wrong and the cost is real (D3). | Fix the rationale or the API. |
| A10 | SHOULD-FIX | §7.1 step 5 / T3 say the harness checks that state is unchanged on rejection. `decide(&self…)` can't mutate state without interior mutability, so `scenario.rs:223` is a tautology. It's harmless but overclaims verification. | Drop it, or describe it as a guard against interior mutability. |
| A11 | SHOULD-FIX | §4.2 says ids and randomness arrive "in the command or `Ctx`", but `Ctx` has no id or random field (`aggregate.rs:152-158`). | Pick one. My recommendation is in B1. |
| A12 | SHOULD-FIX | §4.2: "`tag`/`untagged` are rejected by `check`". This is only per scenario at runtime, and it misfires: `naming.rs:129` returns `"type"` as the name of an internally tagged unit variant, and an untagged newtype `Rename(String)` returns the **payload string** as its name. §9.3 admits half of this. | The derive fixes it in M1. In M0, call it "detected when a scenario exercises it", not "rejected". |
| A13 | NICE | Factual slips the building agent will trip on: (a) the doc refers to `docs/spike/` and `docs/research/`, but the files are at `./spike` and `./research*.md`. (b) §9 line 489 claims "33 packages", but `Cargo.lock` has 26 entries, workspace members included. (c) §5.1 line 171 says "`model_hash` differs per build", which contradicts criterion 4's determinism. (d) The §9 excerpts drop derives and `use` lines (`#[default]` without `#[derive(Default)]`, `#[error]` without `#[derive(Error)]`), so "verified to compile" applies to the files, not the excerpts. (e) Principle 8 says "no proc macros at all", but serde, schemars and thiserror derives are proc macros, and syn/quote are already in the M0 tree (which also weakens §11's "syn/quote only in triad-derive"). | Fix the wording. Mark the excerpts "abridged; copy from spike/". |
| A14 | NICE | §12.2 criterion 3 ("deleting any bank scenario that is the sole coverage of a command") is vacuous: Open has 3 scenarios, Deposit 4, Withdraw 4. | Reword to "delete all scenarios for `Withdraw`". |
| A15 | NICE | D-16 shares the scenario **shape** with TriadJS. TriadJS scenarios are request/response behaviours, while these are event-given/command-when, and `{"state": "label"}` means nothing across languages. A shared shape without shared meaning promises interop that doesn't exist. | Share the envelope only, plus a `kind` discriminator (D5). |

## B. Missing pieces (what a building agent would have to invent)

| # | Sev | Missing | Concrete proposal |
|---|---|---|---|
| B1 | **BLOCKER (M1)** | **Aggregate identity.** There's no `Id` type, no stream-key format, no rule for who mints ids on create, and §10.3 uses an `AccountId` that doesn't exist. | Add `type Id: Clone + Display + FromStr + Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static` to `Aggregate` now; the catalog lists its schema. Stream key = `"{NAME}/{id}"`. Ids are minted at the edge (`IdGen`, UUIDv7) and never by `decide`. Commands don't carry their target id; the envelope does. Decide whether `decide` sees its own id (I'd say yes: add `ctx.aggregate_id: &Id`, or make `Ctx` generic). |
| B2 | **BLOCKER (M1)** | **Event envelope / outbox row.** | Specify `{event_id, stream, aggregate, aggregate_id, revision, type, version, occurred_at_ms, correlation_id, causation_id, actor, tenant?, idempotency_key?, payload}` and which fields are dedupe keys. §4.5 says dedupe uses "`(aggregate, revision)`/event id"; pick one. |
| B3 | **BLOCKER (M1)** | **Routing by name.** MCP, queues and HTTP-from-catalog need to dispatch `("Account", "42", {"Withdraw": {...}})` without static types. | Add `Registered::execute_json(&self, store, id: &str, cmd: Value, meta) -> BoxFuture<Result<Value, ExecError>>`. This is why `Command: DeserializeOwned` exists, so say so. Keep the typed `execute::<A>` as a thin wrapper. |
| B4 | **BLOCKER (M1)** | **Framework error model.** Only domain errors are defined. Missing: concurrency conflict, deserialization/validation failure, unknown aggregate or command, invariant violated, idempotency mismatch, store unavailable, unauthorized. | Reserve a `triad.*` code namespace (`triad.conflict` 409, `triad.invalid_command` 400, `triad.idempotency_mismatch` 409, `triad.invariant_violated` 500, `triad.unavailable` 503) in the catalog and in problem+json. Define `ExecError<E> = Domain(E) \| Framework(TriadError)`. |
| B5 | **BLOCKER (M1/M2)** | **Projections and process managers.** This is the hard Rust typing problem the doc skips: one consumer handling events from several aggregates. | Sketch it. `trait Projection { const NAME; type State: Default + Serialize + DeserializeOwned; }` plus `trait Handles<A: Aggregate>: Projection { fn apply(state: &mut Self::State, e: &Envelope<A::Event>); }`, registered as `.projection::<AccountView>().from::<Account>().from::<Ledger>()` (each `.from` captures a typed decoder in an erased entry). A process manager is `Handles<A>` returning `Vec<Dispatch>`, where `Dispatch` = (aggregate, id, command JSON) or a typed variant. Scenario kinds: `ProjectionScenario` (given envelopes → then state) and `ReactorScenario` (given/when event → then dispatched commands). Either do this in M1b or explicitly remove projections from M1–M2 and drop `.returns::<AccountView>` from §10.3. |
| B6 | SHOULD-FIX | **Idempotency.** §4.5 is one sentence. | Key in `Meta.idempotency_key`; scope per (aggregate, id) or per app (pick one); stored in the same transaction; store the outcome for **both** success (revision and event ids) and domain rejection (code); a payload-hash mismatch returns `triad.idempotency_mismatch`; set a TTL. |
| B7 | SHOULD-FIX | **Optimistic concurrency.** The doc doesn't say what happens on a revision conflict. | `decide` is pure, so the runtime reloads and retries automatically, up to N times (default 3), then returns `triad.conflict`. |
| B8 | SHOULD-FIX | **Tenancy.** It's parked in §16, but the stream-key format is a storage contract that's painful to change later. | Decide now: either v1 is single-tenant (state it), or reserve `tenant: Option<String>` in `Meta`/`Ctx` and prefix stream keys. |
| B9 | SHOULD-FIX | **State-stored schema evolution.** §4.6 covers events only. With StateStored, the serde shape of the state struct **is** the table row. Also, `Aggregate` lacks `DeserializeOwned` (`aggregate.rs:348`), so StateStored can't load rows at all, and because persistence is a runtime enum the bound can't be conditional. | Add `DeserializeOwned` to `Aggregate` in M0. Add `state_version` and state upcasters to §4.6, and have `diff` classify state-schema changes for StateStored aggregates. |
| B10 | SHOULD-FIX | **Naming rules.** None are written down or enforced. Error codes are effectively global (graph node `error:account.insufficient_funds`), but declared per aggregate, and `check.rs:426` collects observed codes **unqualified**: if aggregate A triggers `not_found`, the warning for B's unexercised `not_found` disappears. Scenario names are graph ids (`scenario:Account/<name>`), but duplicates are allowed and `CommandModel.scenarios` lists them by name. | Add a §4.7 "Names" section: aggregate and variant names are PascalCase and are the **serde wire names**; error codes match `^[a-z][a-z0-9_]*\.[a-z][a-z0-9_]*$` and are unique per app; scenario names are unique per aggregate. `check` enforces all of these. Qualify the measured sets by aggregate. |
| B11 | SHOULD-FIX | **Invariants in production.** They're checked only in test, sim and debug, and the bank's `evolve` saturates, so corruption gets quietly absorbed. | Have the runtime check invariants on the post-decision state **before commit** in release too. It costs microseconds next to the I/O. A failure returns `triad.invariant_violated` and nothing is committed. Likewise make the release-mode declaration check (§4.5 "log + metric") **fail closed**: committing an undeclared event poisons every consumer that trusts the catalog. |
| B12 | NICE | **Authorization inputs in scenarios.** `Ctx.actor` exists, but `Scenario` has `.at()` and no `.as_actor()`. | Add it. |

## C. Scope and estimates

- **M0** (T11–T14 plus fixes A1/A2/E-adds): about a day. Realistic.
- **M1a (2–3 weeks): too much, and in the wrong order.** `triad diff` with breaking-change classification over JSON Schema (`$ref`, `oneOf`, narrowed types, upcaster awareness) is a project of its own. **Cut it to:** added/removed commands, events and errors; event schema changed without a version bump → error; state schema changed for StateStored → warning. Defer the MCP server (see F). The derive plus `explain_error` plus generated `AGENTS.md` plus JSON-lines test output is a fair 2–3 weeks.
- **M1b (3–5 weeks): underestimated by about 2×,** because B1–B9 aren't designed yet. Property tests depend only on `triad-core` and are high-value for agents, so **move them to M1a** (or "M0.5"). Build them on `proptest-state-machine` (`ReferenceStateMachine`): state-dependent command generation with shrinking is not a one-liner, and §10.4's `.commands(|state| …)` hides that.
- **M1c:** `dev` before HTTP is pointless (A6). Move it.
- **M2 (6–10 weeks): unrealistic as one milestone.** HTTP, OpenAPI, AsyncAPI, the bus, the simulator, the emulators, musl, the shim and docs are three milestones. Simulation alone is 3–4 weeks.
- **Structural problem:** the stated bet is "agents build backends better on this", but no real agent trial (§16 Q1) is possible until something serves HTTP, roughly 3–4 months in.

**Proposed order:**

| M | Contents |
|---|---|
| M1a | Derive, property tests, `explain_error`, generated AGENTS.md, JSON-lines `test --json`, Gherkin |
| M1b | **Vertical slice:** id/envelope/erased dispatch, memory store, `triad-http` with one route per command and problem+json, `ledger` example, first agent trial |
| M1c | Postgres store, outbox, idempotency, testkit, `cargo triad` shim, `triad dev` (Postgres only), `diff` (cut down) |
| M2a | Projections and process managers, `affected`/`path`, OpenAPI |
| M2b | Bus and broker, AsyncAPI, emulator opt-in |
| M2c | Simulation |
| M3 | Unchanged (IaC etc.), minus the invariant AST (drop it, see D) |

## D. API soundness

**D1. `Aggregate` bounds — SHOULD-FIX, do it in M0 because changing later breaks users.**
- Add `Send + Sync + 'static` to `Self`, `Command`, `Event` and `Error`. Without them, `Runtime::execute` futures that hold state across `.await` aren't `Send`, and axum handlers fail with "future cannot be sent between threads safely".
- Add `DeserializeOwned` to the state (B9).
- Drop `JsonSchema` from the **state**: it's internal, and it forces schemars features on every `uuid`, `chrono` or `rust_decimal` field. Make the state schema opt-in. Put `JsonSchema + Serialize` on **`Error`** instead, since errors are public API (problem+json, OpenAPI). Today the catalog has state, command and event schemas but no error schema.
- `DomainError: std::error::Error` with `code()` is fine. Add `Serialize` so the error's fields reach clients. The bank hint "Retry with an amount <= available_cents in the error" (`account.rs:237`) points at a field that is only present inside a Display string.

Proposed signature:

```rust
pub trait Aggregate: Clone + Debug + Serialize + DeserializeOwned + Send + Sync + 'static {
    const NAME: &'static str;
    type Id: Clone + Display + FromStr + Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static;
    type Command: Clone + Debug + Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static;
    type Event: Clone + Debug + PartialEq + Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static;
    type Error: DomainError + Serialize + JsonSchema + Send + Sync + 'static;
    fn initial() -> Self;                       // replaces the Default bound
    fn decide(&self, cmd: &Self::Command, ctx: &Ctx) -> Result<Vec<Self::Event>, Self::Error>;
    fn evolve(&mut self, event: &Self::Event);
    fn declaration() -> Declaration;
    fn invariants() -> &'static [Invariant<Self>] { &[] }   // Invariant::new is already const fn
}
```

**D2. `Default` as the initial state — NICE.** It works, but it pushes authors toward "struct plus status plus fields that are only valid when Open", which is weaker than `enum Account { New, Open { .. } }`. `fn initial()` costs nothing and allows either style. `Ctx` should be `#[non_exhaustive]` with a constructor, because M1 will add fields (id, tenant, correlation) and every struct literal would break.

**D3. `fn` pointers — keep for invariants, change for `then_state` — SHOULD-FIX.**
- Invariants should be non-parametric, and `fn` gives `Copy` plus `const`. Fine.
- `then_state(fn(&A) -> bool)` (`scenario.rs:95`) rejects capturing closures. Agents **will** write `for amt in [..] { …then_state(…, |s| s.balance == amt) }` and get "expected fn pointer, found closure", which is a confusing error. Use `impl Fn(&A) -> bool + 'static` boxed; scenarios aren't stored in `App`, so `Send` isn't needed.
- More important, add **serializable** expectations: `then_state_eq(expected: A)` (needs `A: PartialEq`) and/or `then_state_json(json!({...}))` as a partial match. Then the catalog and failure context contain the **expected state**, not just a label an agent can't read.
- Side note: `#[derive(Clone, Copy)] struct Invariant<A>` (`aggregate.rs:177`) adds an `A: Copy` bound, so `Invariant<Account>` is never `Copy`. Write the impls by hand.

**D4. Scenario extensibility — SHOULD-FIX.**
- Calling `.when()` twice silently overwrites the first command. Mixing `then_error` with `then_events` builds an impossible scenario, which fails confusingly at runtime.
- Proposal: `Scenario { given, steps: Vec<Step { command, ctx, expect }> }`. Each `.when()` pushes a step and `then_*` attaches to the last one. The catalog gets `steps[]`, with the single-step form as sugar.
- Reject contradictory outcome expectations at build time.
- **Reserve `kind` ("command" | "projection" | "reactor") and `steps` in `ScenarioModel` now.** It's a shared shape (D-16), and adding fields later breaks TS consumers.
- Projections and process managers need separate types (`ProjectionScenario<P>`, `ReactorScenario<R>`) that lower to the same `ScenarioModel`. `Scenario<A: Aggregate>` can't stretch to cover them, which is fine as long as the model shape is ready.
- Add two cheap M0 checks per scenario: (a) **determinism**, by calling `decide` twice and comparing JSON; (b) **serde round-trip** of every given, when and emitted value. Both are already in §7.4 for M1, but they need only existing bounds and catch common agent mistakes (`#[serde(skip)]`, non-round-tripping types).

**D5. `App` / `Box<dyn Registered>` — fine.** It's the right erasure point; extend it for B3. `App::aggregate` panics on duplicates (`app.rs:476`), so `describe` dies with a backtrace. Better: record a registration error and report it as a `check` violation and in `describe`. NICE.

**D6. `Spec` as a separate trait — SHOULD-FIX (small).** §10.2's `execute<A: Spec>` wrongly makes the runtime depend on scenarios; it should be `A: Aggregate`. Keeping `Spec` separate is otherwise OK. Accept and document that scenario code and helpers ship in the release binary.

**D7. The M1 store sketch — BLOCKER (see A3).** Use:

```rust
pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub trait EventStore: Send + Sync { fn load<'a>(&'a self, s: &'a StreamKey) -> BoxFut<'a, Result<Loaded, StoreError>>; fn append<'a>(&'a self, s: &'a StreamKey, expected: Revision, batch: Batch) -> BoxFut<'a, Result<Revision, StoreError>>; }
pub trait StateStore: Send + Sync { /* load/save row(Value)+revision+outbox */ }
pub struct Runtime { app: Arc<App>, events: Option<Arc<dyn EventStore>>, states: Option<Arc<dyn StateStore>>, clock: Arc<dyn Clock>, ids: Arc<dyn IdGen> }
```

Startup fails if a registered aggregate's persistence has no store. One boxed allocation per I/O call is noise. Alternatively, keep return-position-`impl Future` traits plus a blanket `DynEventStore` adapter, but say which.

**D8. Naming via serde external tagging — OK for M0, but write the rule (B10).**
- `#[serde(rename/rename_all)]` changes the name M0 sees. The M1 derive must either honor serde's rename attributes or forbid them, or M0 and M1 names diverge (the claim at `naming.rs:5` would be false).
- `variant_name` serializes the whole value to find its name. That's fine in tests, but don't use it on the release hot path. The derive's `ModelEnum::variant_name(&self) -> &'static str` should be required by the runtime.

**D9. The derive (§10.1).** `#[model(errors(NotOpen…))]` names error **variants**, while M0 declarations use **codes**, and a proc macro on `AccountCommand` can't see `AccountEvent` or `AccountError`. As sketched, the derive therefore gives **no compile-time checking**. Fix: `#[model(events = AccountEvent, errors = AccountError)]` on the enum, and generate `const _: fn(&AccountEvent) -> bool = |e| matches!(e, AccountEvent::Withdrawn { .. });` for each `emits` entry. That's compile-checked existence, with spans on the bad identifier. Have the derive implement `DomainError::code` from `#[model(code=…)]`. That's still reflection, and it removes the second copy of each code string (today `code()` and `ErrorDecl` can drift until a scenario happens to hit the mismatch).

**D10. `evolve` infallible plus invariants — right call,** with B11's production pre-commit check. `&mut self` is fine. Drop the M3 "invariant expression AST": it's speculative and the catalog only needs id plus doc.

**D11. Persistence at registration — right call,** provided A7 (runtime refuses a mode mismatch) and B9 (`DeserializeOwned`) are fixed. A type-level variant (`.event_sourced::<A>()` / `.state_stored::<A>()`) would only be needed for mode-specific bounds; with `DeserializeOwned` always required, the enum is fine.

**D12. Catalog and hash — mostly SHOULD-FIX.**
- `strip_locations` (`catalog.rs:237-247`) deletes **every** key named `source` or `registered_at` at any depth. That includes user payload fields in given/when JSON and schema `properties.source`. An event with a `source` field (common in transfers) gets hashed without it. **Bug.** Hash a location-free struct instead of post-processing JSON.
- The hash runs over `to_value` output whose key order depends on `preserve_order` and on schemars' insertion order, so a schemars upgrade can change `model_hash` with no model change. Canonicalize (sort keys recursively) before hashing.
- `preserve_order` (`Cargo.toml:14`) is unified across the **user's whole dependency graph** (IndexMap everywhere). It's only needed because `describe` goes through `Value`. Serialize the structs directly (field order is preserved anyway), skip schemas with `Option`, and drop the feature.
- FNV vs SHA-256: don't switch formats in M1. It churns every committed `triad.model.json` for no benefit, since change detection doesn't need cryptography. Pick one now; I'd keep FNV and move on.
- `slice_aggregate` (`catalog.rs:197`) keeps the whole app's `model_hash` on a slice. Document it, or add `slice_of`.
- Add a `#[serde(default)]` policy on catalog structs so M1 readers can load M0 files.

**D13. `CheckReport` / `Violation` — SHOULD-FIX.**
- `kind: &'static str` (`check.rs:307`) should be a `#[serde(rename_all="snake_case")]` enum, so the set of kinds is closed and can be published in AGENTS.md.
- `Violation` needs structured `command`, `scenario` and `source` fields, not just a free-text `message`.
- `finish` (`scenario.rs:275`) builds the full JSON context for **passing** scenarios too, so `check --json` grows with every scenario. Build context on failure only, and make `check --json` emit a summary plus failures by default (`--all` for everything).

**D14. Hand-rolled argument parsing — SHOULD-FIX.** Keeping `clap` out is fine. Silently ignoring typos isn't: `--strcit` is ignored, and a trailing `--aggregate` with no value returns the whole catalog (`triad-cli/src/lib.rs:44-49`). For an agent-facing CLI, unknown flags must be errors. Either a 30-line strict parser or `lexopt` (zero dependencies) works.

**D15. `#[track_caller]` — good.** Document that scenario helper functions (`fn rejected(name) -> Scenario`) need `#[track_caller]` too, or they'll report the helper's line.

## E. M0: what to cut, what to add

**Cut or defer:**
- Gherkin stretch (T15): it's both "stretch" and "explicitly cut"; just cut it.
- `JsonSchema` on state.
- The planned FNV→SHA-256 switch.
- `preserve_order`.
- The tautological state-unchanged check.

**Add (each is small, and together they make M0 genuinely trustworthy):**
1. **BLOCKER — variant completeness.** Read the variant names from the schemars `oneOf` of `Command` and `Event` (with external tagging, each data variant has `required: ["Name"]` and unit variants appear as `enum`/`const`), and fail `check` with `command_not_declared` / `event_not_declared`. Do the same for errors once `Error: JsonSchema`. Without this, adding a new `Close` command with a match arm in `decide` passes the gate. That is the most common agent edit, and the gate's headline promise.
2. Determinism and serde round-trip checks per scenario (D4).
3. Fix A1 (`Option<Schemas>` plus a CLI-output round-trip test) and the D12 strip bug.
4. T14 snapshot: compare a **location-free** catalog, or every line shift in `account.rs` fails the test and the agent burns a turn regenerating.
5. A richer failure context: inline the command's declaration (`emits`/`errors`) and `state_after`, add structured `expected_vs_actual` for events, and make `next` actionable: `cargo run -q -p <pkg> --bin triad -- query scenarios_for Bad.Reset`. Today's `next` (`scenario.rs:294`) lacks `-q`, lacks `-p` (with two app crates, each having a bin named `triad`, `--bin triad` is ambiguous and cargo warns about output-filename collisions) and prints a 17 KB slice with schemas.
6. Strict CLI argument parsing (D14).
7. Bound changes from D1: `Send + Sync + 'static`, `DeserializeOwned`, `Error: Serialize + JsonSchema`, `#[non_exhaustive] Ctx`, plus `type Id` if you accept B1. These are the last cheap moment for breaking changes.
8. Enforce the naming and uniqueness rules (B10) and fix the measured-coverage qualification bug (`check.rs:426`).

## F. Agent usefulness

- **What will actually change agent behaviour in M0** is `assert_passes` panicking with JSON inside `cargo test`, because that's the loop agents already run. `describe` and `query` barely matter at M0 scale: the whole bank domain is one 368-line file an agent will just read. The catalog only pays off on cross-cutting questions (`affected`, `path`, routes → commands → events → projections → resources), which arrive in M1/M2. The doc should say this plainly instead of implying the catalog is the M0 win.
- **The per-app MCP server will be stale.** `triad mcp` is a long-lived stdio process **linked to the code at launch**. Harnesses start it once per session; the agent edits `account.rs`, and `get_aggregate` keeps returning the old model. "Freshness equals the last compile" is false for a running process. The catalog becomes confidently wrong, which is worse than no catalog. Options:
  - (a) Make MCP a thin server in the `cargo triad` shim (not linked to the app) that re-runs `cargo run -q -p <pkg> --bin triad -- describe --json` per call, caching by source mtime or hash.
  - (b) Skip MCP until then: CLI `query` commands plus a 15-line AGENTS.md give Claude Code and Codex the same capability with guaranteed freshness.
- **`uncovered_commands` should return a stub**, not just a name: a ready-to-paste `Scenario::new("TODO").when(C::Close { /* fields from schema */ }).then_events([/* … */])`, the same trick §7.4 uses for counterexamples. That turns the to-do list into an action.
- **The single most valuable change:** **add** variant-completeness (plus round-trip and determinism) to the gate in M0, so that green really means every reachable command is declared and tested. A gate with a known hole teaches agents that green means done when it doesn't, which is exactly the "false confidence" risk §14 claims to mitigate. **Remove:** the per-app MCP server from M1a, for the staleness reason above.
- **The doc itself:** 1,100 lines, with about 80 on emulator star counts and dates, is a lot of context for the building agent. Split it into a ~250-line `BUILD-M0.md` (§9, §12, rules, AGENTS.md text) and a design-rationale doc, and move §8 and the verification stats to an appendix.

## G. Infra-from-code and bundling (§8)

| # | Sev | Finding |
|---|---|---|
| G1 | SHOULD-FIX | **Encore is cited for the opposite of what the doc does.** §8.2 step 6 cites Encore running pub/sub and cache **in-memory** locally (research-infra-from-code.md:128), then starts Ministack for queue and topic. With the broker undecided until M2 (D-13) and `stream` defaulting to Postgres (D-24), the consistent default is: queue/topic/stream locally backed by Postgres or in-memory, with an emulator only when the app's adapters use the AWS SDK directly (`--emulator`). That removes a container from the default loop. |
| G2 | SHOULD-FIX | **The primitives overlap and their mapping to the domain is undefined.** How do `stream`, `topic`, the outbox relay and `triad-bus` relate? Which events go to which topic? Nothing declares it; §5.1 reserves `per-event topics` but no API sets it. Define `event → topic` binding (default: one topic per aggregate) in §10.5. |
| G3 | SHOULD-FIX | `Resource::cron(..).invokes("Account.AccrueInterest")` (§10.5 line 950) is ill-defined: an aggregate command needs an **id**, and cron has none. Cron should invoke a process manager or handler that fans out to commands, which again needs B5. |
| G4 | SHOULD-FIX | `Resource` types must live in `triad-core` as plain data, not `triad-infra` (A5). Otherwise the domain crate depends on the infra crate. |
| G5 | NICE | §8.5 "`tofu apply` against Ministack is itself a test" overclaims. Generated IaC for RDS/Aurora against an emulator contradicts §8.2's own "never RDS inside an emulator", and Ministack is partial outside about 10 services. Limit the claim to S3/SQS/SNS/IAM-shaped resources. |
| G6 | SHOULD-FIX | **musl recommendation is missing the allocator caveat.** musl's allocator degrades badly under multi-threaded tokio load. Either recommend `mimalloc`/`jemalloc` as the global allocator for musl builds, or default to `gcr.io/distroless/cc` with glibc (also roughly 20 MB, no allocator issue) and keep `static` plus musl as the size-optimised option. |
| G7 | NICE | The youki decision is sound and well argued: it's Linux-only and removes no VM requirement. What's missing is the alternative that actually delivers "ships as one thing" for **dev**: an embedded/managed Postgres binary (e.g. `postgresql_embedded`-style download-and-run, no Docker) for the database-only case, which §8.2 says is the common one. Worth one row in the §8.6 table as "evaluate in M2". It isn't a reason to revisit youki. |
| G8 | NICE | `http_dependency` and the "external calls via process managers" line (§4.5) depend on B5, which doesn't exist yet. Mark it so. |

## H. Top 10 changes, ordered by impact

1. **Change:** Add variant-completeness checks (enum variants from the schemars `oneOf` vs `declaration()` for commands, events and errors), plus per-scenario determinism and serde round-trip, to the M0 gate.
   **Why:** Otherwise the gate passes when an agent adds an undeclared command, which is its most common edit. That's false confidence by construction.
   **Where:** §7.1, §7.2, §12.1 (new T16–T17), §14 "Declared vs actual drift".

2. **Change:** Make `schemas` optional and round-trip the real `--no-schemas` output. Hash a location-free struct with canonical key order instead of stripping keys (which deletes user fields named `source`). Drop `preserve_order`. Keep one hash algorithm. T14 compares a location-free catalog.
   **Why:** Criterion 4 and T14 fail as written, the hash is subtly wrong, and every line shift would break the snapshot.
   **Where:** §5.1 field rules, §9.3, §12.1 T14, §12.2 criterion 4, D-12.

3. **Change:** Write the runtime contract before any M1 code: `type Id`, stream key, event envelope, erased `execute_json` dispatch, dyn-compatible stores with one runtime holding both kinds, conflict retry, idempotency semantics, reserved `triad.*` errors, a tenancy decision, invariants and declaration checks fail-closed before commit in release.
   **Why:** An agent can't build M1b without inventing all of this, and the current sketch contradicts per-aggregate persistence and type erasure.
   **Where:** §4.3, §4.5, §10.2, new §4.8 "Runtime contract".

4. **Change:** Apply the D1 bound changes in M0: `Send + Sync + 'static`, `DeserializeOwned` on state, `Error: Serialize + JsonSchema`, `#[non_exhaustive] Ctx`, `fn initial()`; drop `JsonSchema` on state.
   **Why:** These are breaking changes later. Without them axum futures won't compile and StateStored can't load rows.
   **Where:** §4.2, §9.1, T2.

5. **Change:** Move the per-app `triad` bin out of the domain crate. Make MCP a thin process in the shim that re-runs `describe` per call, or defer MCP and ship CLI queries plus AGENTS.md. `next` includes `-q -p <pkg>` and points at a schema-free slice.
   **Why:** Otherwise the domain crate pulls tokio in M1, and a long-lived linked MCP server serves stale models.
   **Where:** §5.4, §5.5, §10.6, §11, D-11, D-18.

6. **Change:** Design projections and process managers (`Projection` + `Handles<A>`, `.from::<A>()`, `ProjectionScenario`/`ReactorScenario`) and give them a milestone, or remove every reference to them through M2, including `.returns::<AccountView>` and cron `.invokes`.
   **Why:** They're referenced in five sections, scheduled in none, and they're the hard typing problem.
   **Where:** §4.4, §5.3, §10.3, §10.5, §13.

7. **Change:** Re-sequence §13: M1a = derive plus property tests (on `proptest-state-machine`) plus `explain_error`/AGENTS.md; M1b = vertical slice (memory store plus axum, first agent trial); M1c = Postgres/outbox/idempotency plus shim plus `dev`; split M2 into three; cut `diff` to name and version level.
   **Why:** The current order delays any real agent trial by about 3 months, ships `dev` with nothing to run, and underestimates M1b and M2 by about 2×.
   **Where:** §13, §5.4 (`diff` placement), §8.2 header.

8. **Change:** Rework the Scenario API: `steps[]` (multiple `.when`), boxed closures for `then_state`, serializable `then_state_eq`/`then_state_json`, `.as_actor()`, reject contradictory expectations. Reserve `kind` and `steps` in `ScenarioModel` now. Build failure context on failure only, with structured violations (`kind` as an enum, plus command/scenario/source).
   **Why:** It removes a confusing compile error for agents, puts expected state in the catalog, and avoids a breaking change to the shared TriadJS shape.
   **Where:** §7.1, §7.3, §5.1, D-16, §9.3.

9. **Change:** Add a "Names and codes" section: serde wire names are canonical, and the derive honors or forbids `rename`; error codes are pattern-checked and unique per app; scenario names are unique per aggregate; event versions are per variant. The derive generates compile-checked `emits`/`errors` references via `matches!` and implements `DomainError::code`. Fix the unqualified measured-error set.
   **Why:** Names are the join keys of the whole catalog and graph, and right now nothing pins them down.
   **Where:** new §4.7, §10.1, D-7, `check.rs:426`.

10. **Change:** Doc hygiene for the building agent: fix paths (`spike/` vs `docs/spike/`), mark §9 excerpts as abridged, correct "33 packages" (the lockfile has 26), fix "model_hash differs per build", reword criterion 3, strict CLI arguments (unknown flag → exit 2), add the musl allocator note, have the runtime refuse a persistence-mode mismatch, and split the doc into a ~250-line M0 build brief plus a rationale doc with §8 stats in an appendix.
    **Why:** The audience is an agent that won't ask questions. Every wrong path or overclaim costs it a turn or produces wrong code.
    **Where:** Header line 14, §8.6, §9, §11, §12.2, §4.3.
