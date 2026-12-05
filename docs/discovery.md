# Discovery: from a vague idea to a first model

You have an idea ("a tool library for the neighbourhood") and no model yet. This guide takes you from that to a model that compiles and passes the gate: **events first, then commands, aggregates, rules, and only then code**. It is a workshop, not an API reference. The code for projections, policies and timers is [patterns.md](patterns.md). Read this once, then let an agent run it with the [`triad-discovery`](../plugin/skills/triad-discovery/SKILL.md) skill or `/triad-rs:discover`.

- **What works today:** everything that touches `cargo triad` or the model code. The three gate runs in the worked example below were run on 2026-12-03 and are replayed by `crates/cargo-triad/tests/e2e.rs`, using the files in `crates/cargo-triad/tests/fixtures/`.
- **What is a method, not a tool:** event storming, the glossary and the interview are techniques that you or your agent do on paper or in Markdown. Triad has no discovery command and nothing here generates the model for you. The tooling starts at `cargo triad new`.
- **Runners exist.** A policy is `drive_policy` and a read model is `project` ([patterns.md](patterns.md), [examples/dunning](../examples/dunning)). This guide still treats the workshop notes as a method: nothing here generates the model for you.
- **Time:** about 30 minutes. **Prerequisites:** [quickstart](quickstart.md) (the tool installed).

| Step | You produce |
|---|---|
| 1 | A timeline of domain events (event storming lite) |
| 2 | A glossary in the domain's own words |
| 3 | Commands, aggregates, invariants, policies and read models |
| 4 | A persistence choice per aggregate |
| 5 | Context boundaries (do you need more than one project?) |
| 6 | First scenarios, from examples |
| 7 | The worked example: a vague idea to a passing gate |

## Step 1 — event storming lite

[EventStorming](https://www.eventstorming.com/) is a workshop format created by Alberto Brandolini ([the book](https://leanpub.com/introducing_eventstorming)). People who know the business put **domain events** (orange notes, past tense: *Order Placed*) on a long timeline, then add what causes them and what they cause. The real thing needs a room and domain experts, and you should do it when the domain is unfamiliar or contested. This is the **lite** version that fits in a Markdown file and one conversation, for you or an agent interviewing you:

1. **Chaotic exploration (10 minutes).** List every event you can think of, in the past tense: `ToolRegistered`, `ToolCheckedOut`, `ToolReturned`. Do not sort yet, and do not worry about the technology.
2. **Timeline.** Put them in order, left to right. Add parallel tracks (a member's life, a tool's life). Duplicates and disagreements are the point; mark each one as a **hot spot** (a question with no answer yet).
3. **Pivotal events.** Mark the events after which something important changes (money moves, access is granted, work is handed over). They are good candidate boundaries for aggregates and contexts.
4. **Commands and actors.** For each event, write the **command** that causes it (imperative: *Check Out Tool*) and who or what sends it (a member, a librarian, a clock).
5. **Aggregates.** Group commands and events by the thing that must stay consistent when they happen (Step 3).
6. **Policies and read models.** "Whenever X happens, do Y" is a **policy**. "The librarian needs to see who has what" is a **read model**.

The standard note colours, if you want them: orange = event, blue = command, yellow = aggregate, lilac = policy, green = read model, pink = external system, red = hot spot. In Markdown a table does the job.

## Step 2 — the glossary (ubiquitous language)

Eric Evans' name for the shared vocabulary is the **ubiquitous language** ([Domain-Driven Design](https://www.domainlanguage.com/ddd/reference/), [short explanation](https://martinfowler.com/bliki/UbiquitousLanguage.html)): the same words in conversation, in the docs and in the code. Triad makes that literal: the glossary words become your enum variants, event names and error codes, and `cargo triad describe` prints them back.

Write one line per term, in the experts' words. Record what a term does **not** mean, and every place where two people use one word differently (that is a boundary signal, Step 5).

```markdown
| Term | Meaning | Not to be confused with |
|---|---|---|
| Tool | A physical item the library owns and lends | Item (the donor's word for anything given) |
| Member | A person who may borrow | Donor |
| Loan | One tool, one member, from check-out to return; at most 14 days | Reservation (not offered yet) |
```

## Step 3 — events, commands, aggregates, invariants, policies, read models

| Event storming | In Triad | Status |
|---|---|---|
| Event (orange) | A variant of the aggregate's `Event` enum, declared with `EventDecl` | works today |
| Command (blue) | A variant of the `Command` enum, declared with `CommandDecl` (`emits`, `errors`) | works today |
| Aggregate (yellow) | `impl Aggregate`: pure `decide(&self, command, ctx)` and `evolve(&mut self, event)`. This is Jérémie Chassaing's [decider pattern](https://thinkbeforecoding.com/post/2021/12/17/functional-event-sourcing-decider) (`decide: Command -> State -> Event list`, `evolve: State -> Event -> State`) | works today |
| Rule that must always hold | Either a check in `decide` that returns a coded error, or an `Invariant` checked after every event in every scenario | works today |
| Hot spot | A question in `docs/domain/`; does not enter the model until answered | method |
| Policy (lilac): "when X, do Y" | `Policy::react` plus `drive_policy`, or a process aggregate such as `examples/dunning` | works today |
| Read model (green) | `project` over `read_all`, checkpointed by name | works today |
| External system (pink) | An adapter crate | works today for Postgres, SQS, S3 (examples) |

**Finding aggregates.** An aggregate is a *consistency boundary*: the set of things that must be correct together, in one transaction. Vaughn Vernon's [Effective Aggregate Design](https://www.dddcommunity.org/library/vernon_2011/) gives four rules that carry straight over:

1. **Protect true invariants inside the boundary.** Ask "what must never be false, even for a moment?". A tool is on loan to at most one member: that is an invariant, so check-out and return belong to the same aggregate.
2. **Design small aggregates.** One tool, not "the whole library". Big aggregates mean contention (Triad's runtime uses optimistic concurrency per aggregate id) and slow, tangled `decide` functions.
3. **Refer to other aggregates by id only.** A `Loan` event holds a member id, not a `Member`.
4. **Use eventual consistency outside the boundary.** If "a member may hold at most 3 tools" spans many tools, do not make one giant aggregate: either a `Member` aggregate owns that count, or a policy enforces it after the fact (`drive_policy`), and the business must accept the delay.

**Invariants versus validation.** Input shape ("the name is 1 to 80 characters") is a rule of one command; give it a coded error such as `tool.invalid_name`. A relationship between parts of state ("on loan means there is a borrower") is an invariant; write it as an `Invariant`. Both are exercised by scenarios.

## Step 4 — event-sourced or state-stored, per aggregate

Triad chooses persistence **per aggregate**, in `app()`: `.aggregate::<Tool>(Persistence::EventSourced)` or `Persistence::StateStored`. The domain types do not change. Both work today with the memory and Postgres stores, and both write events to the outbox.

| Ask | Leans event-sourced | Leans state-stored |
|---|---|---|
| Is the history itself valuable (audit trail, "who had it last month", undo, disputes)? | yes | no, only the current state matters |
| Do other parts of the system react to each change? | many consumers | few or none |
| Is it mostly create, read, update, delete with little behaviour? | no | yes |
| Will you need to answer questions you cannot predict yet from the past? | yes | no |
| Is the team new to event sourcing and the aggregate is simple? | | yes |

When in doubt, start **state-stored** and switch the one aggregate that earns it. Switching changes `app()`, not the domain code, but **existing data is not converted for you**; plan a backfill ([migration.md](migration.md) covers it).

## Step 5 — bounded contexts: when to split

A **bounded context** ([Evans](https://www.domainlanguage.com/ddd/reference/), [Fowler](https://martinfowler.com/bliki/BoundedContext.html)) is the area in which one glossary holds. "Account" means a login in identity, a ledger in billing. **Start with one context and one project.** Split when you see at least one of:

- one word with two meanings that both survive discussion ("Item" for the donor, "Tool" for the librarian);
- two groups that change at different speeds or answer to different people;
- different consistency needs (a ledger must never be wrong; a recommendations list may lag);
- one aggregate pulling in a second set of rules that never touch the first.

In Triad today, **one context is one `App`, which is one project** from `cargo triad new`. Contexts talk through events: the outbox is the producer side today (`triad-store-postgres`, with a reference SQS relay in `examples/bank-server`). A broker abstraction and generated contracts between contexts are **planned** (M2b). Do not share aggregates or state types across projects; share only the event contract.

## Step 6 — first scenarios, from examples

Before any code, turn each rule into concrete examples (this is what Matt Wynne's [example mapping](https://cucumber.io/blog/bdd/example-mapping-introduction/) does: a story, its **rules**, **examples** of each rule, and open **questions**). A scenario is exactly one such example:

| Rule | Given (events so far) | When (command) | Then |
|---|---|---|---|
| A loan is 1 to 14 days | tool registered | `CheckOut { ada, 15 }` | error `tool.invalid_loan_length` |
| A tool is on loan to one member | registered, checked out by ada | `CheckOut { grace, 3 }` | error `tool.already_on_loan` |
| Returning ends the loan | registered, checked out | `Return` | event `Returned`, tool is available |

Rules of thumb: every command gets one happy-path scenario; every rule gets at least one scenario that breaks it; `given` is a list of **events**, never state. The gate (`cargo triad check --strict`) then refuses to pass until every declared command, event and error has a scenario, and it prints a stub to paste for each missing one.

## Step 7 — worked example: a vague idea to a passing gate

**The idea, as said:** "We want a tool library for our neighbourhood. People borrow stuff and bring it back. We lose track of what's out."

**Ask (the interview).** Who borrows, and who runs it? *Members borrow; two volunteer librarians run it.* How long can they keep a tool? *Up to two weeks.* What happens if it is late? *A reminder. Nothing automatic after that.* Can two people borrow the same drill? *No.* Do you need to know who had a tool last month? *Yes, when something gets broken.* Do tools ever leave the library for good? *Yes, but not yet.* (Hot spot, parked.)

**Events (timeline).** `ToolRegistered` → `ToolCheckedOut` → (`ReminderSent`) → `ToolReturned`. Pivotal: `ToolCheckedOut` (custody changes).

**Commands, aggregates, rules.**

| Piece | Decision |
|---|---|
| Aggregate | `Tool` (id: tool id). One tool is on the shelf or on loan to exactly one member |
| Commands | `Register { name }`, `CheckOut { member, days }`, `Return` |
| Events | `Registered`, `CheckedOut { member, due_at_ms }`, `Returned { at_ms }` |
| Invariant | on loan if and only if there is a borrower and a due date |
| Errors | `tool.already_registered`, `tool.invalid_name`, `tool.not_registered`, `tool.already_on_loan`, `tool.invalid_loan_length`, `tool.not_on_loan` |
| Policy | "When a loan is overdue, remind the member": `drive_policy` or a timer (`docs/patterns.md`). Park it until the first model passes the gate |
| Read model | "Who has what": `project`, or `GET` the tool's state for the first model |
| Persistence | `EventSourced`: the librarians want the history ("who had it last month") |
| Contexts | One. `Member` registration is someone else's concern for now; `member` is just an id |

**Create the project and write the notes down.** The artifacts live with the code, in `docs/domain/` (the skill's templates are `glossary.md`, `events.md`, `aggregates.md`):

```sh
cargo triad new toolshed
cd toolshed
mkdir -p docs/domain
```

`docs/domain/events.md` (a table of what you just decided; the same for the glossary above and `aggregates.md`):

```markdown
| Event | Caused by (command, actor) | Aggregate | Notes |
|---|---|---|---|
| Registered | Register, librarian | Tool | |
| CheckedOut | CheckOut, librarian for a member | Tool | due date = now + days |
| Returned | Return, librarian | Tool | |
| ReminderSent | (policy or timer; see patterns.md) | | hot spot: wording of the reminder |
```

**Write the aggregate.** Replace `src/lib.rs` (the scaffold's `Task`) with `Tool`. Every part follows the decisions above; for example the heart of it is `decide`:

```rust
fn decide(&self, command: &ToolCommand, ctx: &Ctx) -> Result<Vec<ToolEvent>, ToolError> {
    match (self.status, command) {
        (Status::New, ToolCommand::Register { name }) => { /* 1 to 80 chars, else InvalidName */ }
        (_, ToolCommand::Register { .. }) => Err(ToolError::AlreadyRegistered),
        (Status::New, _) => Err(ToolError::NotRegistered),
        (Status::Available, ToolCommand::CheckOut { member, days }) => {
            if *days == 0 || *days > MAX_LOAN_DAYS {
                return Err(ToolError::InvalidLoanLength);
            }
            Ok(vec![ToolEvent::CheckedOut {
                member: member.clone(),
                due_at_ms: ctx.now_ms + i64::from(*days) * DAY_MS,
            }])
        }
        (Status::OnLoan, ToolCommand::CheckOut { .. }) => Err(ToolError::AlreadyOnLoan),
        (Status::OnLoan, ToolCommand::Return) => Ok(vec![ToolEvent::Returned { at_ms: ctx.now_ms }]),
        (Status::Available, ToolCommand::Return) => Err(ToolError::NotOnLoan),
    }
}
```

The complete file (types, `evolve`, declaration, invariant, 11 scenarios, `app()`) is [`toolshed_2_all.rs`](../crates/cargo-triad/tests/fixtures/toolshed_2_all.rs). With the aggregate and declaration written but **no scenarios yet**, the gate says what is missing (real output, first lines; the full run lists a stub for each of the three commands):

```text
$ cargo triad check
error aggregate_without_scenarios: aggregate `Tool` has no scenarios; add some to `Spec::scenarios()`
error command_without_scenario: command `Tool.Register` has no scenario; add one to `Spec::scenarios()` for `Tool` (stub attached)
  stub:
    Self::scenario("TODO Register: describe the behaviour")
        .given([/* events */])
        .when(ToolCommand::Register { name: /* String */ })
        .then_events([/* events */])
...
0 scenarios, 0 failed, FAIL
```

**Add the happy paths** (one scenario per command, from Step 6). Lenient `check` now passes with warnings; `--strict`, which `cargo test` also enforces, does not, because six declared errors are never triggered:

```text
$ cargo triad check --strict
warning error_never_exercised: error `tool.already_registered` is declared but no scenario triggers it
warning error_never_exercised: error `tool.invalid_name` is declared but no scenario triggers it
warning error_never_exercised: error `tool.not_registered` is declared but no scenario triggers it
warning error_never_exercised: error `tool.already_on_loan` is declared but no scenario triggers it
warning error_never_exercised: error `tool.invalid_loan_length` is declared but no scenario triggers it
warning error_never_exercised: error `tool.not_on_loan` is declared but no scenario triggers it
3 scenarios, 0 failed, FAIL
```

**Add one scenario per broken rule** (the table in Step 6, completed), then:

```text
$ cargo triad check --strict
11 scenarios, 0 failed, PASS
$ cargo triad describe
toolshed (fnv1a64:8ccff5edb00cc9b4)
- Tool [event_sourced]: A tool the library owns: on the shelf or on loan to exactly one member.
    commands: Register, CheckOut, Return
    events:   Registered, CheckedOut, Returned
scenario coverage: 3/3
```

You now have a first model whose rules are examples that run. From here: add `Retire` (the parked hot spot), a `Member` aggregate if the three-tools-per-member rule appears, then HTTP and Postgres ([tutorial](tutorial.md) steps 9 and 10). When the idea involves a system that already exists, read [migration.md](migration.md).

## Let the agent run it

The `triad-discovery` skill (also copied into every project made by `cargo triad new`) turns this guide into an interview workflow: it asks the questions above one topic at a time, runs `cargo triad new` first (in a directory you choose, outside any Cargo workspace) so that every note lands inside the project, writes `docs/domain/glossary.md`, `events.md` and `aggregates.md` from templates, then writes stub scenarios from the examples and loops on `cargo triad check --json --strict` until it passes. In Claude Code the entry point is `/triad-rs:discover <your idea>`. The agent never invents features. Policies and read models use `drive_policy` and `project` ([patterns.md](patterns.md)); anything else that is not in [status.md](status.md) stays planned. See [skills.md](skills.md).

## Further reading

- Alberto Brandolini, [*Introducing EventStorming*](https://leanpub.com/introducing_eventstorming) and [eventstorming.com](https://www.eventstorming.com/).
- Eric Evans, *Domain-Driven Design* (2003), and the free [DDD Reference](https://www.domainlanguage.com/ddd/reference/).
- Vaughn Vernon, [Effective Aggregate Design](https://www.dddcommunity.org/library/vernon_2011/) (three parts) and *Implementing Domain-Driven Design*.
- Jérémie Chassaing, [Functional Event Sourcing Decider](https://thinkbeforecoding.com/post/2021/12/17/functional-event-sourcing-decider).
- Matt Wynne, [Introducing Example Mapping](https://cucumber.io/blog/bdd/example-mapping-introduction/).
