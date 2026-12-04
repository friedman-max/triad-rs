---
name: triad-discovery
description: Use when the user has a vague product or domain idea and no triad-rs model yet, asks to "model this", "event storm", "figure out the aggregates", write a glossary or ubiquitous language, decide event-sourced vs state-stored, split bounded contexts, or plan first scenarios before running `cargo triad new`. Interview workflow that ends in a passing gate.
---

# Discovery: a vague idea to a first triad-rs model

Full guide with a worked, replayed example: `docs/discovery.md` in the triad-rs repository. This skill is the agent's procedure. Event storming, the glossary and the interview are **methods you run in conversation and Markdown**; triad-rs has no discovery command. The tooling starts at `cargo triad new`.

## Rules

- Ask **one topic at a time** (3 to 5 short questions), summarise what you heard, and get a yes before moving on. Never invent domain facts; write unknowns down as **hot spots**.
- Events are past tense (`ToolCheckedOut`), commands are imperative (`CheckOut`), error codes are `area.snake_case`.
- Policies and read models have a supported pattern (`docs/patterns.md`): a process with state is an aggregate, a stateless reaction is `Policy`, a projection folds `Store::read_all`. There is no hosted runner and no timer service. Say which of those you are using.
- Stay inside what exists: see `docs/status.md`.

## Workflow

1. **Frame and set up.** Ask for the idea in the user's words, who uses it, and what hurts today. Write 3 sentences back. Agree a project name and a working directory the user chose (outside any Cargo workspace). Check `cargo triad --version` (install: `cargo install cargo-triad`). Run `cargo triad new <name>` now, so every note below lands **inside the project** (`<name>/docs/domain/`) and nothing is written anywhere else.
2. **Events (lite event storming).** Elicit domain events in the past tense, unsorted. Order them on a timeline, note parallel tracks, mark pivotal events and hot spots. Then, for each event, the command that causes it and who sends it.
3. **Glossary.** One line per term in the experts' words, plus "not to be confused with". Any word with two meanings is a bounded-context signal.
4. **Aggregates and invariants.** Group commands and events by what must stay consistent together. Apply Vernon's rules: protect true invariants inside the boundary; keep aggregates small; reference others by id only; use eventual consistency outside the boundary. Separate input validation (a coded error on one command) from invariants (an `Invariant` over state).
5. **Policies and read models.** List them. For each, say which supported pattern it will use (process-as-aggregate, `Policy`, or `read_all`). Do not invent a runner.
6. **Persistence per aggregate.** Event-sourced when the history is valuable (audit, disputes, undo, many consumers); state-stored for mostly CRUD aggregates. Default to state-stored when unsure. Existing data is not converted if it is switched later.
7. **Contexts.** Start with one. Split only for two meanings of one word, different owners or pace, or different consistency needs. One context is one `App`. Several contexts in one service are several `App`s, each with its own `Runtime`, sharing one `Store` (`Arc`). `cargo triad check --workspace` runs every model binary. Share event contracts between contexts, not object references.
8. **Examples.** For each rule write Given (events) / When (command) / Then (events or error code). Every command: one happy path. Every rule: one scenario that breaks it.
9. **Write the notes** into `<name>/docs/domain/` using the templates below. Show the user and get approval.
10. **Model.** `cd <name>`, then write the aggregate (load `triad-aggregate`) and its declaration, replacing the sample `Task`.
11. **Stub scenarios, then fill.** Run `cargo triad check`; it lists a stub per missing scenario. Paste them, name them from the examples, fill them in (load `triad-scenarios`).
12. **Run the gate** until it passes: `cargo triad check --json --strict` (exit 0), then `cargo test`. Report the scenario count and `cargo triad describe`.

## Templates

`docs/domain/glossary.md` (inside the project):

```markdown
| Term | Meaning | Not to be confused with |
|---|---|---|
```

`docs/domain/events.md`:

```markdown
| Event | Caused by (command, actor) | Aggregate | Notes / hot spots |
|---|---|---|---|
```

`docs/domain/aggregates.md`:

```markdown
## <Aggregate> (id: <what identifies it>)
- Persistence: event-sourced | state-stored, because ...
- Commands: <Command { fields }> -> <events> | errors: <area.code>, ...
- Invariants: ...
- Scenarios (Given / When / Then): ...
- Policies and read models: `drive_policy` / `project` in `triad-runtime` (see `docs/patterns.md` and `examples/dunning`)
- Context: <name>; talks to others only through events
```

## Done means

`docs/domain/` is written and approved; the project exists; `cargo triad check --json --strict` exits 0; `cargo test` passes.
