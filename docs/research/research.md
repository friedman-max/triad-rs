# Prior art for an AI-first Rust DDD / event-sourcing framework

**Research date:** 2 Dec 2026, America/Los_Angeles (PT, UTC-8).  
**Question:** What already exists that is close to an AI-first backend framework in Rust (or a similarly low-level language) with domain-driven design, pluggable event sourcing / CQRS, a built-in domain-model dump so agents get context without separate docs, and tests / docs / context generated from one source of truth?

**Method:** Web search plus direct verification of repositories with the GitHub API (`gh repo view`, default-branch `HEAD` commit). Star counts and last-commit dates below are as of this check. Commit timestamps were converted from UTC to PT. I did not invent repos, stats, or quotes. If a license is custom or GitHub reports `Other`/`NOASSERTION`, that is stated. Abandoned or unverified items are omitted or marked as such.

**Short answer:** The pieces exist. The product does not. I did not find a maintained open-source project that combines AI-first introspection, Rust, DDD with pluggable event sourcing / CQRS, and docs / tests / context generated from one model. The closest analogues are Encore (application model + MCP, Go/TypeScript, not ES/DDD), the Decider / fmodel line (pure domain functions, not an AI-native framework), and cqrs-es (the most used Rust ES library, with given / when / then aggregate tests, but no domain-wide JSON introspection for agents).

---

## What's already solved vs. the real gap

**Already solved, well enough to borrow:**

- The functional domain core: `decide(state, command) -> events` and `evolve(state, event) -> state` (Jérémie Chassaing's Decider; Fraktalio's fmodel, including Rust). This is the right shape for pluggable persistence and for fast in-memory tests.
- Rust event-sourcing libraries, including a given / when / then test helper in cqrs-es.
- Event stores, both open-source (Postgres-backed libraries, SierraDB, KurrentDB / EventStoreDB under a custom license) and commercial (EventSourcingDB).
- Code-first API contracts in Rust: OpenAPI and JSON Schema derived from types (utoipa, poem-openapi, aide, schemars).
- Property testing, native Cucumber, and deterministic simulation (proptest, cucumber-rs, madsim, turmoil; plus FoundationDB / TigerBeetle / Antithesis as the industry pattern).
- Conventions for giving agents context: `AGENTS.md`, `/llms.txt`, and MCP servers that expose a live application model (Encore is the strongest backend example).
- Evidence that Rust's compiler is a useful agent feedback loop — and a counter-argument that Go is often easier for agents to iterate in.

**The real gap:**

Nothing verified here is an *AI-first Rust application framework* whose single domain model yields:

1. a built-in introspection command (or MCP tool) that dumps aggregates, commands, events, invariants, routes, and which scenarios cover which command as JSON;
2. pluggable event-sourced vs. state-based persistence per aggregate, behind the same handler signature;
3. BDD / property / simulation tests, docs, and OpenAPI / AsyncAPI generated from that same model;
4. a coverage gate that fails the build if a command has no scenario.

Closest fragments: Encore's application model (wrong language and not ES); cqrs-es `TestFramework` and architecturekit-rust's decider tests (no agent-facing domain dump); fmodel (domain algebra only); utoipa / schemars (HTTP/schema only). A new design can assemble these rather than invent them, but the assembly itself is the unused design space.

**Language design tension to take seriously:** Armin Ronacher (June 2025) recommends Go for new backend work with agents, citing explicit context, incremental test caching, structural interfaces, low ecosystem churn, and agents sometimes mishandling `cargo test` syntax. Niko Matsakis (October 2026) argues the other side: Rust is a strong fit *because* the type system keeps agents on track, while still warning that tests alone will not catch an agent that has misunderstood the intended logic. An AI-first Rust framework should treat that tension as a product requirement: make `cargo check` / `cargo test` obvious, keep macros thin, and give the agent a structured model dump so it does not have to infer the domain from scattered code.

---

## 1. Rust event sourcing, CQRS, and DDD

### cqrs-es (`serverlesstechnology/cqrs`)

- **Link:** https://github.com/serverlesstechnology/cqrs (docs: https://docs.rs/cqrs-es/latest/cqrs_es/, test module: https://docs.rs/cqrs-es/latest/cqrs_es/test/)
- **What it does:** Lightweight, opinionated CQRS + event sourcing. Aggregates, domain events, queries/views, and stores for PostgreSQL, MySQL, DynamoDB (SQLite lives in a sibling crate). Importantly, it ships `TestFramework`: `given(events) / given_no_previous_events() → when(command) → then_expect_events(...) / then_expect_error(...)`.
- **Maturity:** 506 stars; last default-branch commit 13 Nov 2026, 1:24 PM PT; Apache-2.0 (LICENSE file; GitHub SPDX is `NOASSERTION`). Actively maintained. Crate name `cqrs-es`.
- **Borrow / gap:** This is the first Rust library to study for the testing story. It does not dump a whole-domain JSON model, does not generate docs/OpenAPI, and persistence is event-sourced rather than pluggable per aggregate.

### fmodel-rust (Fraktalio)

- **Link:** https://github.com/fraktalio/fmodel-rust (Kotlin original: https://github.com/fraktalio/fmodel)
- **What it does:** A small algebraic port of Decider / View / Saga: pure `decide` + `evolve` (and query/process-manager equivalents). Persistence is intentionally out of scope, so the same domain code can sit on event sourcing or on state storage.
- **Maturity:** 65 stars; last default-branch commit 5 Dec 2025, 12:38 PM PT (main has been quiet for about a year; GitHub `pushedAt` is later and should not be treated as recent main activity). Apache-2.0 via `LICENSE.md`. The Kotlin fmodel repo is larger (293 stars) and is the canonical write-up of the algebra.
- **Borrow / gap:** This is the cleanest Rust expression of “pluggable per aggregate.” It is a domain-modeling library, not a framework: no HTTP, no introspection CLI, no test runner, no event store.

### Disintegrate

- **Link:** https://github.com/disintegrate-es/disintegrate (https://disintegrate-es.github.io/disintegrate/)
- **What it does:** Event-sourced apps where you query the relevant events first and then build whatever decision state you need, instead of always loading a fixed aggregate. Traditional aggregates are still supported. Postgres backend; derive macros for events and streams.
- **Maturity:** 124 stars; last default-branch commit 20 Nov 2026, 1:28 AM PT; MIT. Actively maintained.
- **Borrow / gap:** Worth studying as an alternative to rigid aggregate boundaries (useful when business rules cut across entities). Not AI-first; no whole-model dump.

### eventually-rs

- **Link:** https://github.com/get-eventually/eventually-rs
- **What it does:** An older, well-known “Event Sourcing for Rust” toolkit (aggregates, stores, applications). Historically one of the flagship crates in this space.
- **Maturity:** 602 stars; MIT; last default-branch commit 20 Nov 2025, 11:33 PM PT. Main has been dependabot-only and then quiet for about a year. Do not treat it as the current default choice without checking whether the maintainers still consider it active.
- **Borrow / gap:** Useful historical API design. Not a safe “start here” dependency until activity resumes.

### Thalo and Umari

- **Thalo:** https://github.com/thalo-rs/thalo — event-sourcing runtime with WebAssembly and an embedded event store. 678 stars; Apache-2.0 OR MIT; last default-branch commit 16 Jun 2026, 5:53 AM PT. A June 2026 commit notes Umari as an advised alternative.
- **Umari:** https://github.com/tqwewe/umari (book: https://umari.tqwewe.com/) — wasm-native event sourcing from the Kameo / SierraDB author. 8 stars; Apache-2.0; last default-branch commit 14 Aug 2026, 11:20 PM PT. Early.
- **Borrow / gap:** Interesting isolation model (WASM command handlers). Too small / transitional to be the foundation. Thalo's star count overstates current momentum.

### evento, eventastic, nanlong/eventide, esrs, architecturekit-rust, ddd-cqrs-es

These are real and current enough to mention, but none is a large ecosystem yet:

| Project | Link | Stars | Last default-branch commit (PT) | License | Notes |
|---|---|---:|---|---|---|
| evento | https://github.com/timayz/evento | 11 | 1 Dec 2026, 12:02 PM | Apache-2.0 | Macros for aggregates, commands, projections, snapshots, SQL + embedded backends. Actively bot-updated; small community. |
| eventastic | https://github.com/jdon/eventastic | 7 | 24 Nov 2026, 3:03 PM | MIT | Transaction-first Postgres ES: idempotency, optimistic concurrency, snapshots, transactional outbox, in-memory repo for tests. |
| nanlong/eventide | https://github.com/nanlong/eventide | 5 | 28 Sep 2026, 6:38 AM | Apache-2.0 | Hexagonal DDD + ES/CQRS toolkit. **Not** the Ruby Eventide project. Last release notes are in Chinese. Very new / small. |
| esrs (`event_sourcing.rs`) | https://github.com/primait/event_sourcing.rs | 88 | 2 Dec 2026, 2:08 AM | MIT OR Apache-2.0 | Prima.it-opinionated CQRS/ES library (`esrs`). Postgres, upcasting, Kafka/Rabbit features. One of the more “used in production” Rust options. |
| architecturekit-rust | https://github.com/thenativeweb/architecturekit-rust | 8 | 28 Nov 2026, 2:59 AM | MIT | DDD/CQRS/ES building blocks on **EventSourcingDB**. Derives event schemas from types; HTTP/axum; `testing` helpers for deciders and projections. Young, and tied to a commercial database (see below). |
| ddd-cqrs-es | https://github.com/codeitlikemiley/ddd-cqrs-es | 13 | 5 Sep 2026, 11:14 PM | MIT | Toolkit plus a `ddd` CLI for scaffolding. Created mid-2026; still small. |

**Skip as abandoned:** `brendanzab/chronicle` (last commit 2017) and `pholactery/eventsourcing` (last commit 2020).

### Event stores and “Temporal-style” runtimes (Rust-relevant)

- **KurrentDB** (formerly EventStoreDB): https://github.com/kurrent-io/KurrentDB — 5,892 stars; last default-branch commit 26 Nov 2026, 8:28 AM PT. License is **Kurrent License v1** (custom; GitHub `Other`): free use with a restriction on offering it as a hosted/managed service. Rust client: https://github.com/kurrent-io/KurrentDB-Client-Rust (63 stars; MIT; last commit 15 Jun 2026, 12:08 AM PT). This is the established purpose-built event store, not a DDD framework.
- **SierraDB + kameo_es:** https://github.com/sierra-db/sierradb (334 stars, Apache-2.0, last commit 7 Mar 2026, 4:28 AM PT) and https://github.com/sierra-db/kameo_es (36 stars, Apache-2.0, last commit 24 Feb 2026, 9:51 PM PT). Immutable event database plus an event-sourcing library on the [Kameo](https://github.com/tqwewe/kameo) actor framework (1,406 stars, Apache-2.0, last commit 12 Sep 2026, 11:37 PM PT). Interesting actor + ES combination; the store and kameo_es have been quieter since early 2026.
- **EventSourcingDB:** commercial event store by the native web / Event Foundation. Free up to 25,000 stored events; paid beyond that ([licensing docs](https://docs.eventsourcingdb.io/about-eventsourcingdb/licensing/)). Official Rust client: https://github.com/thenativeweb/eventsourcingdb-client-rust (19 stars, MIT, last commit 1 Dec 2026, 9:37 AM PT). The database itself is not open source. architecturekit-rust (above) and Java [OpenCQRS](https://github.com/open-cqrs/opencqrs) (119 stars, Apache-2.0) sit on top of it.
- **Restate:** https://github.com/restatedev/restate — 4,772 stars; last commit 2 Dec 2026, 10:02 PM PT. Durable execution / virtual objects / reliable handlers. **Business Source License 1.1** (not OSI; additional use grant forbids offering a public Restate platform service; typical self-hosted production use is permitted by the license text). This is a workflow/object runtime, not DDD/ES, but virtual objects are a useful analogue to aggregates with reliable side effects.
- **Temporal Rust SDK:** https://github.com/temporalio/sdk-rust — 557 stars; MIT; last commit 2 Dec 2026, 4:40 PM PT. The Temporal service itself is https://github.com/temporalio/temporal (24,852 stars, MIT). Durable workflows, not event-sourced aggregates. Relevant if “easy retries, timers, and sagas” matters more than a classic event store.

---

## 2. Rust schema-first / code-first API frameworks

These solve “types are the contract” for HTTP, not for domain events — but they are the existing Rust way to generate machine-readable API context from code.

- **utoipa** — https://github.com/juhaku/utoipa — 4,171 stars; Apache-2.0; last commit 25 Nov 2026, 5:19 AM PT. Dominant code-first OpenAPI generator (Axum, Actix, Rocket). Closest to “dump the contract as JSON” for HTTP.
- **poem + poem-openapi** — https://github.com/poem-web/poem — 4,469 stars; Apache-2.0; last commit 28 Oct 2026, 3:41 AM PT. OpenAPI derived from Rust types and handler macros; “if it compiles, the spec matches.”
- **aide** — https://github.com/tamasfe/aide — 686 stars; Apache-2.0; last commit 15 Nov 2026, 2:16 PM PT. OpenAPI documentation library with first-class Axum support (`ApiRouter`, `finish_api`).
- **schemars** — https://github.com/GREsau/schemars — 1,435 stars; MIT; last commit 12 Oct 2026, 1:29 PM PT. JSON Schema from Rust types. A likely building block for a domain-model JSON dump.
- **typify / progenitor** (Oxide) — https://github.com/oxidecomputer/typify (928 stars, Apache-2.0, last commit 30 Nov 2026, 10:53 AM PT) and https://github.com/oxidecomputer/progenitor (1,051 stars, MPL-2.0, last commit 29 Nov 2026, 3:42 PM PT). Schema-first the other way: JSON Schema / OpenAPI → Rust types and clients.
- **Loco** — https://github.com/loco-rs/loco — 9,729 stars; Apache-2.0; last commit 1 Dec 2026, 9:58 PM PT. Rails-like app framework on Axum (generators, SeaORM, jobs). Closest Rust “batteries-included app framework,” but it is not DDD/ES and does not expose a domain-model catalog for agents.

**Borrow / gap:** Use code-first derives (utoipa, schemars) rather than a second IDL unless you explicitly want TypeSpec/Smithy. None of these know about aggregates, commands, events, or scenario coverage. Loco is a product-shape lesson (CLI, conventions, generators), not a domain-model lesson.

**Related Rust plumbing (not frameworks):** [dtolnay/inventory](https://github.com/dtolnay/inventory) (1,382 stars, Apache-2.0, last commit 15 Nov 2026, 9:14 PM PT) is a typed, link-time plugin registry — a practical way to collect aggregates/commands at compile time for a `describe` command. rustdoc also has a JSON output mode, but it is historically a rustdoc/nightly feature; I did not re-verify current stability, so it should not be assumed as a stable public API.

---

## 3. Rust testing: BDD, property tests, deterministic simulation

- **cucumber-rs** — https://github.com/cucumber-rs/cucumber — 759 stars; Apache-2.0; last commit 19 Jun 2026, 5:14 AM PT. Native Cucumber for Rust (Gherkin `.feature` files). Good if scenarios must be readable as prose. For *event-sourced* given / when / then, a typed helper like cqrs-es `TestFramework` is usually a better fit than Gherkin, unless non-Rust readers must own the specs.
- **proptest** — https://github.com/proptest-rs/proptest — 2,308 stars; Apache-2.0; last commit 10 Oct 2026, 11:12 AM PT. The standard Hypothesis-style property tester. Natural match for “random command sequences must preserve invariants.”
- **madsim** — https://github.com/madsim-rs/madsim — 1,194 stars; Apache-2.0; last commit 16 Feb 2026, 12:50 AM PT. Deterministic simulator for distributed Rust (deterministic time, RNG, scheduling, failure injection). Used in the RisingWave / MadSim lineage. A bit quieter in 2026 than turmoil.
- **turmoil** — https://github.com/tokio-rs/turmoil — 1,328 stars; MIT; last commit 1 Dec 2026, 1:15 PM PT. Tokio's deterministic network simulator (“add hardship to your tests”): hosts, latency, partitions, drops, crashes, seed replay. The current first-party Tokio DST tool.
- **loom** — https://github.com/tokio-rs/loom — 2,894 stars; MIT; last commit 30 Nov 2026, 4:11 AM PT. Concurrency *permutation* testing (explores interleavings), not cluster/network simulation. Complementary, not a substitute for turmoil/madsim.
- **Antithesis Rust SDK** — https://github.com/antithesishq/antithesis-sdk-rust — 38 stars; MIT; last commit 10 Nov 2026, 1:22 PM PT. Hooks for Antithesis, a commercial deterministic autonomous testing platform. The SDK is open; the platform is not.
- **FoundationDB** — https://github.com/apple/foundationdb — 16,893 stars; Apache-2.0; last commit 2 Dec 2026, 11:50 AM PT. The classic “simulation-first” distributed database: a deterministic discrete-event simulator runs the real code with injected faults. The pattern to learn, not a crate to depend on.
- **TigerBeetle** — https://github.com/tigerbeetle/tigerbeetle — 17,570 stars; Apache-2.0. Written in Zig, not Rust, but one of the clearest modern DST practitioners (the real system runs in a deterministic simulator). Worth reading as a testing philosophy, not as a Rust dependency.

**Borrow / gap:** The testing stack Justin described already exists as separate crates. The missing piece is making given / when / then scenarios, property tests, and a seed-reproducible simulator *first-class outputs of the domain model*, including a coverage rule that a command without a scenario fails the build. I did not find a Rust ES framework that already does that end-to-end (cqrs-es covers only the first style of test).

Useful background reading (verified pages): [Deterministic simulation testing for async Rust](https://s2.dev/blog/dst.md) (S2) and [Deterministic Simulation Testing in Rust](https://www.polarsignals.com/blog/posts/2025/07/08/dst-rust) (Polar Signals).

---

## 4. Non-Rust analogues worth learning from

### The Decider pattern (Jérémie Chassaing)

- **Link:** https://thinkbeforecoding.com/post/2021/12/17/functional-event-sourcing-decider  
  Talk code (GitHub copy archived; canonical move is to Codeberg): https://github.com/thinkbeforecoding/dddeu-2023-deciders
- **What it does:** The functional aggregate: `decide: Command → State → Event list`, `evolve: State → Event → State`, plus `initialState`. The same decider can run against an in-memory list, a state store, or an event store. This is the standard modern answer to “pluggable event sourcing vs. state-based persistence.”
- **Borrow / gap:** This should be the domain kernel. It is a pattern, not a product, and it does not address AI context, HTTP, or generated docs.

### Encore (Go / TypeScript) — closest AI-context analogue

- **Link:** https://github.com/encoredev/encore — 12,766 stars; MPL-2.0; last commit 2 Dec 2026, 1:46 AM PT. Product: https://encore.dev — [service catalog](https://encore.dev/product/service-catalog), [AI integration docs](https://github.com/encoredev/encore/blob/main/docs/go/ai-integration.md)
- **What it does:** APIs and infrastructure declared in code; Encore parses an **application model** (services, endpoints, request/response types, databases, pub/sub, auth). That model feeds a service catalog, architecture diagrams, tracing, OpenAPI/clients, local infra, and — importantly — a **local MCP server** plus skills/rules so coding agents can inspect the running app instead of guessing. The project's own positioning is now explicitly AI-assisted development.
- **Borrow / gap:** This is the best existing answer to “the framework gives the AI context without a separate doc site.” It is not event sourcing / DDD, and it is not Rust. The thing to copy is the *application model + inspectable catalog + MCP*, not the language or the persistence model.

### Marten + Wolverine (.NET / “CritterStack”)

- **Marten:** https://github.com/JasperFx/marten — 3,474 stars; MIT; last commit 2 Dec 2026, 9:39 AM PT. PostgreSQL document DB + event store. Docs: https://martendb.io
- **Wolverine:** https://github.com/JasperFx/wolverine — 2,441 stars; MIT; last commit 2 Dec 2026, 10:26 PM PT. Mediator / message bus that pairs with Marten. Bobcat testing uses a given / when / then style (`GivenEvents`, `WhenActing`, `ThenEvents`) — see https://wolverinefx.net/guide/testing-with-bobcat
- **Borrow / gap:** Mature “event store + document projections + excellent tests” on one Postgres database. The testing tone is closer to what Justin wants than most Rust ES libraries. Still a .NET stack, and not AI-first.

### Eventide (Ruby) + Message DB

- **Eventide Postgres meta-package:** https://github.com/eventide-project/eventide-postgres — 102 stars; MIT. Last default-branch commit is **12 Oct 2022** — the stack looks mature/stable rather than actively evolved.
- **Message DB:** https://github.com/message-db/message-db — 1,653 stars; MIT; last default-branch commit **1 Jan 2023**. “Microservice native message and event store for Postgres.”
- **Docs:** https://eventide-project.org (test fixtures: https://eventide-project.org/user-guide/test-fixtures/)
- **What it does:** A very explicit, boring, message-centric Ruby ES/microservices stack: message store, handlers, entity store, projections, substitution-based test fixtures (handler fixtures inject entity/version so tests do not need a real store).
- **Borrow / gap:** Study the clarity and the test-fixture culture, not the implementation language. Do not assume Gherkin-style given / when / then; the documented style is fixture/assertion helpers. Also do not confuse this with the small Rust crate `nanlong/eventide`.

### Axon (JVM) and Apache Pekko

- **Axon Framework:** https://github.com/AxonIQ/AxonFramework — 3,630 stars; Apache-2.0; last commit 2 Dec 2026, 6:25 AM PT. The most complete mainstream ES/CQRS framework (aggregates, sagas/process managers, projections, Axon Server). Evolutionary message-driven microservices on the JVM.
- **Apache Pekko:** https://github.com/apache/pekko — 1,676 stars; Apache-2.0; last commit 1 Dec 2026, 11:45 AM PT. Apache fork of Akka (the open-source path after Akka's license change). Actor model, persistence, clustering — not a DDD product by itself, but the runtime many JVM ES systems sat on.
- **Borrow / gap:** Feature completeness and vocabulary (aggregates, sagas, projections, upcasters). Heavy frameworks; not AI-native.

### Commanded (Elixir)

- **Link:** https://github.com/commanded/commanded — 2,034 stars; MIT; last commit 23 Nov 2026, 7:27 PM PT.
- **What it does:** CQRS/ES for Elixir, on OTP. Aggregates, command dispatch, event stores, process managers, projections. A long-running, still-maintained standard in that community.
- **Borrow / gap:** How a small, explicit command/event API feels on a highly concurrent runtime. The BEAM story (supervision, isolation) is a useful contrast to “everything is a Rust future.”

### TypeSpec and Smithy (schema languages)

- **TypeSpec:** https://github.com/microsoft/typespec — 5,972 stars; MIT; last commit 2 Dec 2026, 1:28 PM PT. https://typespec.io
- **Smithy:** https://github.com/smithy-lang/smithy — 2,413 stars; Apache-2.0; last commit 2 Dec 2026, 2:15 PM PT. https://smithy.io
- **What they do:** A single IDL generates clients, servers, docs, and OpenAPI / other artifacts. This is the “second language” approach to one source of truth.
- **Borrow / gap:** Proof that many outputs can come from one model. The cost is a second toolchain — which is exactly why a Rust-macro approach may be preferable for AI authors, who already write Rust more reliably than a custom IDL.

### Convex, Hasura, Effect-TS, Gleam, Temporal

- **Convex:** https://github.com/convex/convex-backend — 12,826 stars; **Functional Source License 1.1, Apache 2.0 future license** (FSL-1.1-Apache-2.0); last commit 2 Dec 2026, 6:52 PM PT. TypeScript-shaped reactive backend (schema, queries, mutations, scheduling as one type-safe system). Convex publishes [agent skills](https://docs.convex.dev/ai/agent-skills) positioned as “the backend agents get right on the first try.” Not ES/DDD; license is source-available, not OSI-open in the usual Apache-now sense.
- **Hasura:** https://github.com/hasura/graphql-engine — 32,125 stars; Apache-2.0; last commit 1 Dec 2026, 11:52 PM PT. Instant GraphQL (and more) over existing data, with **introspection built into the API**. The “system describes itself” lesson, at the data/GraphQL layer rather than the domain-event layer.
- **Effect-TS:** https://github.com/Effect-TS/effect — 17,828 stars; MIT; last commit 2 Dec 2026, 8:34 PM PT. Typed effects, Schema, services/layers in TypeScript — a “types are the program” culture that is easier for agents than untyped TS. I did not verify a first-party “AI-native Effect framework” beyond the general typed-TS benefit; do not over-claim that.
- **Gleam:** https://github.com/gleam-lang/gleam — 22,175 stars; Apache-2.0; last commit 1 Dec 2026, 9:35 AM PT. Small, typed language on the BEAM. Relevant only as a contrast: if “easy for AI to write” outranks “as performant as Rust,” a simpler typed language on OTP is an alternative design fork. I did not find Gleam-specific ES/AI-first frameworks worth listing as direct prior art.
- **Temporal:** already covered under Rust SDKs. The product lesson is durable execution as an alternative architecture to rolling your own event-sourced process managers.

---

## 5. Published ideas on AI-agent-friendly frameworks and codebases

### Conventions for agent context

- **AGENTS.md** — https://github.com/agentsmd/agents.md — 25,827 stars; MIT; last commit 10 Sep 2026, 11:46 AM PT. Site: https://agents.md. A simple, open, in-repo markdown file for guiding coding agents (tools, commands, conventions). Widely adopted by agent products. This is project-level *prose instructions*, not a live domain-model dump.
- **llms.txt** — proposal: https://llmstxt.org/ (Jeremy Howard / Answer.AI, v2.1). Repo: https://github.com/AnswerDotAI/llms-txt — 2,709 stars; Apache-2.0; last commit 2 Dec 2026, 12:11 PM PT. A curated Markdown index at `/llms.txt` (plus optional `llms-full.txt` and `.md` versions of pages) so agents can fetch docs without scraping HTML. Good for *framework* documentation; weaker than a structured JSON domain model for *this application's* aggregates and commands.

Encore (section 4) is the strongest “MCP + application model” example. Other “AI-first framework” pages appear in search results (various young web frameworks shipping `AGENTS.md` + MCP route/model listers). I did not independently verify those smaller projects' maturity, so they are omitted rather than listed as established prior art.

### Essays and discussions (verified)

- **Armin Ronacher, “Agentic Coding Recommendations,” 12 June 2025:** https://lucumr.pocoo.org/2025/6/12/agentic-coding/  
  Recommends Go for new backend projects with agents. Concrete reasons: explicit context propagation, test caching / simple test invocation (he notes agents sometimes fail at `cargo test` syntax), “sloppy”/simple language, structural interfaces, low ecosystem churn. Broader tooling rules that transfer to any language: tools must be fast, fail clearly, be safe when used wrong, and be observable (e.g. log files the agent can read). He treats MCP as optional, and prefers ordinary CLI tools unless the alternative is unreliable.
- **Niko Matsakis, “What agents mean for Rust (and vice versa),” 14 October 2026:** https://smallcultfollowing.com/babysteps/blog/2026/10/14/agentic-dev-and-rust/  
  (HN discussion: https://news.ycombinator.com/item?id=50084416)  
  Argues Rust is popular with agents partly because it fits agentic coding: performance knobs plus type-system guardrails. He quotes a widely circulated claim that “if it compiles it's ~correct,” then immediately limits it: type systems prevent certain classes of bugs but do not prove the agent implemented the intended logic; tests written by agents are also not enough. He suggests doubling down on types and proof tools (Verus, Creusot, Kani, etc.). In a footnote he grants that Go hits a different sweet spot for iteration speed, while suspecting agents will let data races through that Rust would have blocked.
- **Hamel Husain on evals:** https://hamel.dev/blog/posts/evals/index.html (and later writing on evaluating coding agents). The transferable idea is not a framework: *executable, deterministic checks beat prose*. That supports treating scenarios and coverage as part of the product, not as documentation.
- **Addy Osmani** has been writing about agent skills, verification gates, and multi-agent workflows (e.g. https://addyosmani.com/blog/code-agent-orchestra/). Useful for *how agents should work*, not for DDD/ES framework design. I did not treat this as direct prior art for the Rust framework itself.
- **Simon Willison, “Designing agentic loops,” 30 Sep 2025:** https://simonwillison.net/2025/Sep/30/designing-agentic-loops/ — on designing tight tool/feedback loops for agents. Complements Ronacher's “tools must be fast and clear.”

Much of the “Rust + agents” traffic on HN/Reddit is about *coding agents implemented in Rust*, or about vibe-coded Rust crates, not about application frameworks designed for agents to author. The Matsakis and Ronacher pieces are the ones that actually inform language and framework choice.

### Academic / research (verified)

- **RustAssistant / “Fixing Rust Compilation Errors using LLMs”:** earlier arXiv preprint https://arxiv.org/abs/2308.05177; ICSE 2025 paper “RustAssistant: Using LLMs to Fix Compilation Errors in Rust Code” (https://www.microsoft.com/en-us/research/publication/rustassistant-using-llms-to-fix-compilation-errors-in-rust-code/). Uses compiler diagnostics in a loop to propose patches. Empirically supports “Rust's error messages are a viable agent feedback channel,” including the well-known risk that borrow/lifetime errors can send models in circles.
- **“Generative Compilation: On-the-Fly Compiler Feedback as AI Generates Code”** — https://arxiv.org/abs/2607.13921 (ETH / INSAIT / Berkeley, 2026; code: https://github.com/eth-sri/generative-compilation). Feeds rustc-style feedback into generation *before* the program is finished, via a “sealor” that completes partial programs enough for the compiler to diagnose them. Claims fewer non-compiling outputs and better functional correctness than post-generation compile loops, on repository-level Rust tasks. This is research, not a framework, but it reinforces the bet on a typed language with a strict compiler.

---

## 6. Direct combinations (AI-first + Rust + DDD/ES + built-in tests/context)

**I did not find a project that honestly claims this combination and holds up under verification.**

Searches covering Rust event sourcing / CQRS / DDD frameworks, “AI-first” / “AI-native” / “agent-first” application frameworks, MCP servers that expose a domain model, and Encore-style catalogs did not surface a maintained Rust framework that:

- models aggregates, commands, and events as the source of truth,
- dumps that model as JSON (or MCP tools) for agents,
- and also generates tests, docs, and HTTP/async contracts from it.

There are adjacent near-misses:

- Encore: AI catalog + MCP, not Rust, not ES/DDD.
- cqrs-es / architecturekit-rust / fmodel-rust: Rust ES or Decider cores, not agent-facing introspection.
- utoipa / schemars: typed introspection, but only of HTTP/JSON Schema, not of the domain.
- Convex / Web-framework MCP servers: agent skills or route/model listing, not Rust ES.
- Restate / Temporal: reliable execution in or with Rust, not a DDD source-of-truth framework.

If something exists as a private or very new repo with no discoverable stars/docs, it is not visible enough to count as prior art you should depend on.

---

## 7. Top picks to study first

1. **Encore** — the pattern to copy for “the framework *is* the context”: application model, service catalog, MCP, skills/rules. https://github.com/encoredev/encore
2. **Decider (Chassaing) + fmodel-rust** — the domain kernel and the clean approach to pluggable persistence. https://thinkbeforecoding.com/post/2021/12/17/functional-event-sourcing-decider and https://github.com/fraktalio/fmodel-rust
3. **cqrs-es** — the most established Rust ES library, and the given / when / then `TestFramework` to beat or extend. https://github.com/serverlesstechnology/cqrs
4. **architecturekit-rust** — young, but already derives event schemas from types and ships decider/projection test helpers (accept the EventSourcingDB coupling as a tradeoff). https://github.com/thenativeweb/architecturekit-rust
5. **Marten + Wolverine (Bobcat)** — the most polished “event-sourced app + scenario tests” developer experience I found, even though it is .NET. https://martendb.io and https://wolverinefx.net/guide/testing-with-bobcat
6. **utoipa + schemars** (and inventory for registration) — how Rust already turns types into machine-readable contracts, and how a `cargo triad describe --json` could be assembled. https://github.com/juhaku/utoipa, https://github.com/GREsau/schemars, https://github.com/dtolnay/inventory
7. **turmoil + proptest** (and madsim / FoundationDB / TigerBeetle as philosophy) — property tests and seed-reproducible simulation. https://github.com/tokio-rs/turmoil, https://github.com/proptest-rs/proptest
8. **AGENTS.md + llms.txt + MCP** — the current standard layers for prose and docs context; use them *in addition to* a structured domain dump, not instead of one. https://agents.md, https://llmstxt.org/
9. **Commanded and Eventide** — two mature, explicit ES stacks (Elixir and Ruby) with strong testing cultures; good taste, not implementation. https://github.com/commanded/commanded, https://eventide-project.org
10. **Matsakis + Ronacher**, plus the compiler-feedback papers — design constraints: Rust wins on guardrails, Go currently wins on agent iteration ergonomics; a Rust framework that is “easy for AI” has to close that ergonomics gap on purpose. https://smallcultfollowing.com/babysteps/blog/2026/10/14/agentic-dev-and-rust/ and https://lucumr.pocoo.org/2025/6/12/agentic-coding/

**Honorable mentions:** Disintegrate (flexible event-stream decisions), esrs (production-used Rust ES), Restate (virtual objects / durable side effects; BSL), TypeSpec/Smithy (if a second language is ever back on the table), Convex and Hasura (self-describing backends in other ecosystems), KurrentDB (if you want a real event store rather than “Postgres as a log”).

---

## Implications for a design (not a recommendation to start coding)

A credible design can be mostly assembly:

- **Domain layer:** Decider/fmodel-style pure functions, so each aggregate can choose event sourcing or state-based persistence without changing `decide`.
- **Registration:** thin macros or `inventory`-style collection into one compile-time model (aggregates, commands, events, invariants, routes, scenarios).
- **Agent context:** `cargo <name> describe --json` (and optionally an MCP wrapper), in the spirit of Encore's application model — richer than `AGENTS.md` / `llms.txt`, which should still exist for conventions.
- **Contracts:** schemars / utoipa / AsyncAPI generated from the same types, not hand-written specs.
- **Tests:** cqrs-es-style given / when / then as the default; proptest over command sequences; turmoil (or madsim) behind clock/bus traits; fail CI if a command has no scenario.
- **Ergonomics for agents:** obvious `cargo test` / `cargo check` entry points, thin macros with normal Rust diagnostics, fast in-memory tests, and failing tests that reprint the relevant slice of the JSON model.

That last point is the part almost nobody in the Rust ES ecosystem has productized, and it is the part that would actually be new.
