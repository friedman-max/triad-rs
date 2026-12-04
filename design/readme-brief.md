# README style and structure brief

Written for issue #2 (2026-12-04) before the README rewrite. Sources: the TriadJS README (read in full), and the READMEs of axum, sqlx, tokio, Marten, Wolverine, Axon Framework, FastAPI, Encore and Emmett (read from their default branches on 2026-12-04).

## What the TriadJS README does well

- **The hook is the thesis.** One bold line, "One TypeScript definition. Validation, OpenAPI, AsyncAPI, BDD tests, Gherkin, and database schemas, all generated from the same source of truth", followed by a bullet list of the outputs.
- **It names the pain.** "No codegen round-trips. No hand-maintained OpenAPI YAML."
- **"Built for humans and AI"** is a short paragraph that explains *why* one source of truth matters for an agent.
- **"Taste of it":** one file, about 35 lines, and then "From this single file:" with the commands that use it.
- **A "Why Triad?" table:** need → typical stack → Triad. A reader maps it to their own stack in seconds.
- **Claude Code path first:** the marketplace and plugin commands, then "Don't use Claude Code? Skip to…".
- Weaker: the status list is long, and "Feature-complete through Phase 26" means nothing to a newcomer.

## What the others teach

| README | Take | Avoid |
|---|---|---|
| axum | A complete runnable example right away; an upfront warning about breaking changes on main | Unsupported feature claims |
| sqlx | A short "what it is not" section ("SQLx is not an ORM!"); candid footnotes | A long feature matrix before any code |
| tokio | Explicit MSRV and stability policy; help routed to guides, then docs, then chat | Policy text crowding out the pitch |
| FastAPI | The best first success: install, a short file, run, open a URL, see the JSON; then a small change shows the generated docs updating | Sponsors and testimonials before install; unbacked productivity numbers |
| Encore | A candid limitations section; a three-command quick start | A quick start buried at the bottom, with no expected output |
| Emmett | Starts from event-sourcing pain points (storage, structure, testing) and answers each; an FAQ that says how production-ready it is | No code and no quick start |
| Axon | Speaks the audience's vocabulary (DDD, CQRS, event sourcing) in the first paragraph | No code; notices take the top half |
| Marten, Wolverine | Requirements stated up front (PostgreSQL version); which branch is supported | READMEs that are contributor guides, with no user path at all |

## The brief

1. **Pitch in one bold line, in domain words, with the differentiator.** Model once (aggregates, commands, events, errors, scenarios), and the spec, the tests, the HTTP contract and the AI's context all come from it, *checked*.
2. **Status in one honest sentence under the pitch**: pre-1.0, which version is on crates.io, MSRV, and a link to `status.md`. No phase numbers.
3. **The first screen has a complete example.** It is one file that compiles and passes the gate: one aggregate with `decide`, `evolve`, a declaration, scenarios and `app()`. It is compiled in CI, so it cannot rot.
4. **Then "from this one file":** each output with the command that produces it, with real output where it is short.
5. **A quick start with expected output**: `cargo install`, `cargo triad new`, `cargo triad check` → `6 scenarios, 0 failed, PASS`. Then one line each for the next steps: `--with http`, the dashboard, `add aggregate`.
6. **A "Why" table** (need → usual Rust stack → triad-rs) and a short **"what it is not"** (not an ORM, no auth system, no IaC generation, not a message broker).
7. **Built for agents:** one paragraph and the plugin install, like TriadJS, but after the human quick start, because the Rust reader needs to see the code first.
8. **Limits and status as a short list**, linked to `status.md`, `upgrading.md` and `cqrs-comparison.md`. Say what is written but has not been run.
9. **No claim without a source:** no performance numbers without the benchmark linked, no "production-ready".
10. **Keep the bottom short:** a docs map, crates, examples, contributing, TriadJS, license. Contributor material stays in CONTRIBUTING.md.
