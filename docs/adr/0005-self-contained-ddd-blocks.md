# ADR 0005: Self-contained blocks for aggregates, commands, events, projections, queries and processes

- **Status:** Accepted. Implemented in this repository (not published). The builders live in
  `triad_core::blocks` (`aggregate`, `command`, `event`, `projection`, `query`, `process`) and
  `triad_http::endpoint`. `examples/bank` and `examples/bank-web` are written with them.
  `triad test` runs the same gate as `check`. The legacy `Aggregate` trait stays for ledger,
  tasks and dunning. Notes on where the code differs from the prototype are in
  [ai-agent-guide.md](../ai-agent-guide.md#self-contained-blocks).
- **Date:** 2026-12-04
- **Replaces:** the first draft of this ADR, a generic `endpoint(..)` for every route.

Today one business rule in triad-rs is spread over ten places in one file, plus three more
files, and its HTTP route is never written down. We will give each DDD concept its own
self-contained block: aggregate, command, event, projection, query and process. Each block
holds its docs, types, optional route, rules and given/when/then scenarios in one place, the
way a TriadJS endpoint does, and the gate checks that every rule, rejection and status has a
scenario.

## Why

**The problem.** A TriadJS `endpoint({...})` is one block: path, docs, request and responses,
handler, scenarios. Its `createPet` is 56 lines in one file. In triad-rs, the closest thing,
"withdraw from an account over HTTP", looks like this today:

| Where | What a reader learns there |
|---|---|
| `examples/bank/src/account.rs` (423 lines), **10 separate places** | The command, event and error variants; the error codes; the `decide` and `evolve` arms; the `CommandDecl` (events and errors named by strings); the HTTP status on `ErrorDecl`; test helpers; the scenarios, 260 lines below the rule |
| `examples/bank/src/lib.rs` | The aggregate is registered |
| `examples/bank-server/src/lib.rs` | `.aggregate::<Account>()` mounts a generated route |
| `examples/bank/tests/spec.rs` | `assert_passes` runs the scenarios |
| `triad-core` and `triad-http` sources | Where the URL, the body and the status codes come from |

That is about 100 lines over four example files and two framework files, and the route
(`POST /accounts/{id}/commands`) still isn't written anywhere. The code is split by layer, not
by behaviour: one `decide` match holds every rule, one `evolve` match every event, and strings
such as `"account.insufficient_funds"` tie them together. Hand-written routes such as
`/accounts/{id}/export` get no OpenAPI and no scenarios.

The first draft of this ADR proposed a generic `endpoint(..)`. It made routes readable, but it
moved the rule into a handler, outside `decide` and the event log. So the blocks are shaped
around `decide` and `evolve` instead.

## What

Six blocks, named after the concept each one is. Here is the withdraw command, next to the
TriadJS original. Both are complete and run as written; the Rust is copied from the prototype.

**TriadJS** (`examples/petstore/src/endpoints/pets.ts`, shortened):

```ts
export const createPet = endpoint({
  name: 'createPet', method: 'POST', path: '/pets',
  summary: 'Create a new pet',
  request: { body: CreatePet },
  responses: {
    201: { schema: Pet, description: 'Pet created successfully' },
    409: { schema: ApiError, description: 'A pet with the same name already exists' },
  },
  handler: async (ctx) => { /* ctx.respond[409](..) or ctx.respond[201](pet) */ },
  behaviors: [
    scenario('Pets can be created with valid data')
      .given('a valid pet payload')
      .body({ name: 'Buddy', species: 'dog', age: 3 })
      .when('I create a pet')
      .then('response status is 201')
      .and('response body has name "Buddy"'),
  ],
});
```

**triad-rs, the withdraw command** (`bank/src/commands.rs`, 64 lines):

```rust
pub struct Withdraw {
    /// Cents to take out; must be at least 1.
    pub amount_cents: NonZeroU64,
}

pub fn withdraw() -> Command<Account, Withdraw> {
    command::<Account>("withdraw")
        .post("/accounts/{id}/withdraw")
        .summary("Withdraw money")
        .description("Takes money out of an open account. The balance may go below zero, down to the overdraft limit.")
        .input::<Withdraw>()
        .emits::<MoneyWithdrawn>()
        .rejects(AccountError::NotOpen, 409, "The account has not been opened")
        .rejects(AccountError::InsufficientFunds, 422, "Not enough money, including the overdraft")
        .decide(|account, input| {
            if !account.open {
                return Err(AccountError::NotOpen);
            }
            let balance_after_cents = account.balance_cents - input.amount_cents.get() as i64;
            if balance_after_cents < -account.overdraft_limit_cents {
                return Err(AccountError::InsufficientFunds);
            }
            Ok(MoneyWithdrawn {
                amount_cents: input.amount_cents,
                balance_after_cents,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("A withdrawal within the overdraft succeeds")
                    .given_events([
                        AccountOpened {
                            owner: "ada".into(),
                            overdraft_limit_cents: 100,
                        }
                        .into(),
                        MoneyDeposited {
                            amount_cents: cents(50),
                        }
                        .into(),
                    ])
                    .when(Withdraw {
                        amount_cents: cents(120),
                    })
                    .then("command emits MoneyWithdrawn")
                    .and("event has balance_after_cents -70")
                    .and("state has balance_cents -70")
                    .and("response status is 200"),
                scenario("A withdrawal beyond the overdraft is rejected")
                    .given_events([AccountOpened {
                        owner: "ada".into(),
                        overdraft_limit_cents: 100,
                    }
                    .into()])
                    .when(Withdraw {
                        amount_cents: cents(101),
                    })
                    .then("command is rejected with insufficient_funds")
                    .and("response status is 422")
                    .and(r#"response body has code "account.insufficient_funds""#),
                scenario("An account that was never opened cannot withdraw")
                    .when(Withdraw {
                        amount_cents: cents(1),
                    })
                    .then("command is rejected with not_open")
                    .and("response status is 409"),
            ]
        })
}
```

The route, input, event, rejections and their statuses, the rule, and three scenarios are all
in this one block. The scenarios are checked against `decide` and over HTTP.

### The six blocks

**1. Aggregate: the consistency boundary.** It owns the state, `evolve`, the invariants and
the list of its commands. It has no route. A small trait links the state to its event and
error types.

```rust
impl Aggregate for Account {
    const NAME: &'static str = "Account";
    type Event = AccountEvent;
    type Error = AccountError;
}

pub fn account() -> AggregateBlock<Account> {
    account_without_commands()
        .command(open())
        .command(deposit())
        .command(withdraw())
        .command(flag_for_review())
}

/// The state rules alone; tests add their own commands.
pub fn account_without_commands() -> AggregateBlock<Account> {
    aggregate::<Account>()
        .doc("A customer's bank account. The balance may go below zero, down to the overdraft limit.")
        .evolve(|account, event| match event {
            AccountEvent::AccountOpened(e) => {
                account.open = true;
                account.overdraft_limit_cents = e.overdraft_limit_cents as i64;
            }
            AccountEvent::MoneyDeposited(e) => account.balance_cents += e.amount_cents.get() as i64,
            AccountEvent::MoneyWithdrawn(e) => account.balance_cents = e.balance_after_cents,
            AccountEvent::FlaggedForReview(_) => account.flagged = true,
        })
        .invariant(
            "balance_within_overdraft",
            "The balance never goes below minus the overdraft limit.",
            |account| account.balance_cents >= -account.overdraft_limit_cents,
        )
        .event(money_deposited())
}
```

(`account_without_commands` exists so tests can register their own commands.)

**2. Command: one business rule.** This is the withdraw block above. A command without
`.post(..)` has no route, like `flagForReview`, which only the process below sends.

**3. Event: what happened.** An event is a plain struct, and `events!` builds the aggregate's
event enum. An event block adds a version and *upcasters*, which turn a payload stored in an
old shape into the current one:

```rust
events! {
    /// Everything that can happen to an account.
    pub enum AccountEvent for Account {
        AccountOpened,
        MoneyDeposited,
        MoneyWithdrawn,
        FlaggedForReview,
    }
}

/// Version 1 stored the amount as `cents`; version 2 renamed it to `amount_cents`.
pub fn money_deposited() -> EventBlock<MoneyDeposited> {
    event::<MoneyDeposited>()
        .doc("Money was paid in.")
        .version(2)
        .upcast_from(1, |old| Ok(json!({ "amount_cents": old["cents"] })))
}
```

**4. Projection: a read model folded from events.** This is the same model as ADR 0003's
`Projection` trait and `Lifecycle`, but `reads` comes from typed `.on::<Event>()` calls rather
than strings. (`// …` marks lines left out.)

```rust
pub fn account_balance() -> Projection<AccountBalance> {
    projection::<AccountBalance>("AccountBalance")
        .doc("One row per account: owner, balance, and whether it is flagged for review.")
        .lifecycle(Lifecycle::Background)
        .on::<AccountOpened>(|row, e| row.owner = e.owner.clone())
        .on::<MoneyDeposited>(|row, e| row.balance_cents += e.amount_cents.get() as i64)
        .on::<MoneyWithdrawn>(|row, e| row.balance_cents = e.balance_after_cents)
        .on::<FlaggedForReview>(|row, _| row.flagged = true)
        // … scenarios: given events, then_row("acc-1", AccountBalance { .. })
```

**5. Query: reads a projection.** This is `QueryDecl` plus `QueryRoute` (with `live()` from
#33) in one block.

```rust
pub fn balance() -> Query<AccountBalance> {
    query::<AccountBalance>("balance")
        .get("/accounts/{id}/balance")
        .summary("The balance of one account")
        .by_key("id")
        .authorize(|headers| match headers.get("x-user") {
            Some(_) => Ok(()),
            None => Err(Problem::unauthorized("send an x-user header")),
        })
        .live()
        // … scenarios for 200, 404 and 401
```

**6. Process: reacts to events by sending commands**, like the dunning policies.

```rust
pub fn overdraft_review() -> Process {
    process("overdraftReview")
        .doc("Flags an account for review when a withdrawal takes it below zero.")
        .on::<MoneyWithdrawn>(|event, ctx| {
            if event.balance_after_cents < 0 {
                vec![ctx.send::<Account>(
                    ctx.stream_id(),
                    FlagForReview {
                        reason: "overdrawn".into(),
                    },
                )]
            } else {
                vec![]
            }
        })
        .behaviors(|scenario| {
            vec![
                scenario("An overdraft is flagged")
                    .when_event(
                        "acc-1",
                        MoneyWithdrawn {
                            amount_cents: cents(120),
                            balance_after_cents: -70,
                        },
                    )
                    .then("sends FlagForReview to Account acc-1"),
                scenario("A withdrawal that stays above zero is ignored")
                    .when_event(
                        "acc-1",
                        MoneyWithdrawn {
                            amount_cents: cents(20),
                            balance_after_cents: 30,
                        },
                    )
                    .then("sends no commands"),
            ]
        })
}
```

**Plain `endpoint` stays only for odd routes** such as health, export and webhooks, which
are neither commands nor queries:

```rust
pub fn healthz() -> Endpoint<()> {
    endpoint::<()>("healthz")
        .get("/healthz")
        .summary("Liveness check")
        .responds::<200, Health>("The process is up")
        .handler(|ctx| async move {
            ctx.respond::<200>().json(Health {
                status: "ok".into(),
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("The service answers")
                    .then("response status is 200")
                    .and(r#"response body has status "ok""#),
            ]
        })
}
```

**Other DDD ideas fit inside these blocks rather than becoming new ones:**

- **Value objects** are field types. `NonZeroU64` makes a zero amount a 400 before `decide` runs.
- **Domain services** are pure functions that `decide` calls. Anything doing I/O goes in a
  process or an endpoint.
- **Integration events** go out through the existing outbox. Marking an event public comes later.
- **Snapshots** would be a later option on the aggregate block.
- **A bounded context** is one `App`, in its own module or crate:

```rust
pub fn app() -> App {
    App::new("bank")
        .aggregate(account::account())
        .projection(balance::account_balance())
        .query(balance::balance())
        .process(review::overdraft_review())
}
```

### Where things live

| Block | File in the example | Holds | Route | Scenario phrases about | Registered with |
|---|---|---|---|---|---|
| aggregate | `account.rs` | state, `evolve`, invariants, events, commands | none | (through its commands) | `App::aggregate` |
| command | `commands.rs` | input, emits, rejects, `decide` | optional `POST` | decide, state, HTTP | `.command(..)` on the aggregate |
| event | `events.rs` | payload, version, upcasters | none | (through commands and projections) | `.event(..)` on the aggregate |
| projection | `balance.rs` | row type, `.on::<Event>` folds, `Lifecycle` | none | rows | `App::projection` |
| query | `balance.rs` | route, key, authorize, `live` | `GET` | HTTP | `App::query` |
| process | `review.rs` | `.on::<Event>` reactions | none | commands sent | `App::process` |
| endpoint | `health.rs` | anything else | any | HTTP | merged into the router |

## How it works

### Registering commands without one big `decide`

Each command keeps its own `decide`, and the aggregate block holds the list
(`.command(withdraw())`). A request picks the command by its route, and a process picks it by
its input type. The runtime replays the stream through `evolve`, then calls only that block's
`decide`. There is no central match.

### What checks what

**The compiler** (all four errors below are real output from the prototype):

| Mistake | Error |
|---|---|
| `evolve` forgets an event | `non-exhaustive patterns: &AccountEvent::FlaggedForReview(_) not covered` |
| `.emits::<E>()` names something that is not one of this aggregate's events | ``the trait bound `Health: Event` is not satisfied`` |
| `decide` returns a different event than `.emits` declared | `mismatched types` |
| a scenario's `.when(..)` gets another command's input | ``expected `Withdraw`, found `Deposit` `` |

**Checking emitted events against `evolve`.** `.emits::<E>()` only accepts one of the
aggregate's events, and `evolve` is an exhaustive match on them, so every event a command can
emit has an `evolve` arm. Scenarios then replay the given and emitted events through `evolve`
and check the invariants after each one.

**Every command is handled by construction.** A block only becomes a `Command` at
`.decide(..)`, so a command with no rule can't be registered. Registration also rejects a
duplicate command, a route without `{id}`, a missing `evolve`, and a query with no projection.

**The coverage gate** (`check`) needs a scenario for each of these:

- every command, every event it emits (`command emits MoneyWithdrawn`) and every declared
  rejection (`command is rejected with insufficient_funds`);
- for a command with a route, every status it can return: 200 plus each rejection's status;
- for a query, 200, plus 404 when it reads by key, plus 401 when it has `authorize`;
- every projection and every process.

A gap reads, for example: ``Account.withdraw: no scenario checks `response status is 409` ``.

**At run time**, a rejection that `.rejects(..)` doesn't list is a 500 and nothing is saved, as
with today's `UndeclaredBehaviour`. **Not caught:** a block that is written but never added with
`.command(..)`. Keeping blocks module-private makes that a dead-code warning.

### How scenarios run

`app().assert_passes().await` in one `#[tokio::test]` runs every block's scenarios. A command
scenario runs twice: once on the domain (`evolve`, then `decide`), and once over its real
route with the same events seeded into an in-memory store. Phrases about the command, event and
state check the first run, and `response …` phrases check the second, which tests the HTTP
mapping. Projections compare rows, queries send the GET, and processes compare the commands
they send.

| Phrase | Checks |
|---|---|
| `command emits <Event>` | `decide` returned that event |
| `command is rejected with <code>` | the rejection's code (full, or the part after the dot) |
| `event has <path> <value>` | a field of the emitted event |
| `state has <path> <value>` | a field of the state afterwards |
| `response status is <N>` | the status over the route (TriadJS's phrase) |
| `response body has <path> <value>` | a body field, including `code "<CODE>"` (TriadJS's phrase) |
| `response body is empty` | no body |
| `sends <Input> to <Aggregate> <id>` | a process sent that command |
| `sends no commands` | a process sent nothing |

`<value>` is `"text"`, a number, `true` or `false`. Anything else fails as `Unrecognized
assertion` and lists the table.

### How it fits what exists

| Today | With blocks | Breaking? |
|---|---|---|
| `Aggregate` trait: `Command`, `decide`, `evolve`, `declaration`, `invariants` | Trait keeps `NAME`, `Id`, `Event`, `Error`. The rest moves into blocks | **Yes**, for new code. The old trait stays supported (one big `decide` = one legacy block) until the examples move |
| `Declaration`, `CommandDecl`, `EventDecl`, `ErrorDecl` | Generated from the blocks: `emits`, `rejects` (with status), versions, upcasters. The catalog keeps its shape, so `describe`, `/model`, `mcp` and the snapshot keep working | No |
| `Spec` scenarios (`then_events`, `then_error`) | Command scenarios with phrases, plus HTTP | Old scenarios keep running |
| `EventDecl::version`, `upcast_from` | The event block, with the same `fn(Value) -> Result<Value, String>` | No |
| `Projection` trait, `Lifecycle` (ADR 0003) | The projection block builds the same registration. `reads` comes from types. Trait impls keep working | No |
| `QueryDecl` + `Api::query_route` (+ `live()` in #33) | The query block adds builder methods to `QueryDecl`. It does not fork it. Authorize and scope move into the block | No |
| `Policy` + `drive_policy` | The process block: typed reactions and typed sends | No (`Policy` stays) |
| `POST /{plural}/{id}/commands` | Each command's own route. The generic route stays as a compatibility route | No |
| Stored event payload: externally tagged enum JSON | Unchanged. The real `events!` (or a derive) must write the same JSON, so stored events still load. Renaming an event (for example `Withdrawn` to `MoneyWithdrawn`) needs `upcast_renamed_from` | Only if names change |

## Options considered

| Option | Why not |
|---|---|
| A generic `endpoint` for everything (the first draft) | The rule lives in a handler, outside `decide`, `evolve`, invariants and the log. Kept for odd routes only |
| Attribute macros (`#[command(post = "..")] fn withdraw(..)`) | rustfmt doesn't format them, rust-analyzer can't complete inside them, and scenarios can't live in an attribute, so the block splits again |
| Struct literals (`Command { name, path, decide, .. }`) | Each field needs one fixed type, so the input, event and error types are erased and mistakes surface only in tests. Closures need annotations |
| Keep the traits and reorder files | The strings, the one big `match` and the implicit routes all stay |

## Consequences

- **Better:** one block explains one behaviour, for people and AI. The compiler catches a
  missed `evolve` arm, a wrong event and a wrong scenario input. The gate catches any rejection or
  status without a scenario. OpenAPI and `describe` come from the same blocks.
- **Same:** pure `decide` and `evolve`, the log, upcasters, the projection runner, queries, the
  outbox and Postgres. Domain logic stays synchronous and free of tokio.
- **Worse, and accepted:**
  - Mixed events in `given_events([..])` each need `.into()`.
  - `decide` returns one event type for now (see the open questions).
  - A process picks a command by input type, so two commands can't share one input type.
  - There are two ways to write an aggregate until the old trait is retired, and every example
    has to move.
  - Odd routes keep `endpoint`'s `ctx.respond::<200>().json(..)` instead of TriadJS's
    `respond[200]`.

## Rollout

The work starts after [#31](https://github.com/justhamade/triad-rs/pull/31) (docs),
[#32](https://github.com/justhamade/triad-rs/pull/32) (web shutdown) and
[#33](https://github.com/justhamade/triad-rs/pull/33) (the rest of the read side) are merged,
because PR 2 builds on #33's `QueryDecl::live`. Nothing is opened until Justin says yes.

1. **Aggregate, command and event blocks in `triad-core`** (about 2,500–3,000 lines with tests):
   the builders, `events!` or a derive, catalog generation, the coverage rules in
   `check --strict`, and the old `Aggregate` trait kept working. The runtime calls a block's
   `decide` by name.
2. **Projection, query and process blocks, and the routes** (about 1,500–2,000 lines):
   builders over the existing `Projection`, `QueryDecl` and `Policy`, per-command routes and
   OpenAPI in `triad-http`, and the HTTP half of command scenarios.
3. **`endpoint` for odd routes** (about 1,000 lines): `bank-server`'s export and health routes.
4. **Examples, docs and scaffold** (about 2,000 lines): `bank`, `tasks`, `ledger`, `dunning` (its
   two policies become process blocks), the quickstart, the AI agent guide, the plugin skills,
   and `cargo triad add command`.

PRs 1 and 2 can be one PR, and 3 and 4 another, if we want two big ones.

**Done when:** every example is written in blocks, `cargo triad check --strict` reports no
coverage gaps, and `/openapi.json` and `describe` list every route and block.

## Open questions for the owner

1. **Several events per command:** let `decide` return a list, each listed in `.emits`?
   **Recommendation:** yes, checked at run time like `UndeclaredBehaviour`.
2. **Event names:** keep stored names (`Withdrawn`), or rename them (`MoneyWithdrawn`) with an
   upcaster? **Recommendation:** keep stored names, and use full names in new code.
3. **The old `Aggregate` trait:** deprecate it in 0.3, or keep it for good?
   **Recommendation:** keep it through 0.3, and deprecate it once the examples have moved.
4. **The generic `POST /{plural}/{id}/commands` route:** keep it?
   **Recommendation:** yes for 0.x, but leave it out of the quickstart.
5. **`events!` or `#[derive(Events)]`:** **Recommendation:** a derive in `triad-macros`,
   because rustfmt formats its input.
6. **Clock and actor:** add `.decide_with_ctx(|account, input, ctx| ..)` as a second form?
   **Recommendation:** yes, so most rules keep two arguments.
