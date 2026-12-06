# ADR 0005: Self-contained blocks for aggregates, commands, events, projections, queries and processes

- **Status:** Accepted. Implemented in this repository (not published). The builders live in
  `triad_core::blocks` (`aggregate`, `command`, `event`, `projection`, `query`, `process`) and
  `triad_http::endpoint`. `examples/bank` and `examples/bank-web` are written with them.
  Ledger, tasks and dunning stay on the legacy `Aggregate` trait through 0.3. Deprecate that
  trait once those examples have moved; do not remove it in 0.2. The long samples and the phrase
  table are in [design/adr-0005-blocks.md](../../design/adr-0005-blocks.md). Notes on where the
  code differs from those samples are in [ai-agent-guide.md](../ai-agent-guide.md#self-contained-blocks).
- **Date:** 2026-12-04
- **Replaces:** the first draft of this ADR, a generic `endpoint(..)` for every route.

Today one business rule in triad-rs is spread over ten places in one file, plus three more
files, and its HTTP route is never written down. Each DDD concept has its own
self-contained block: aggregate, command, event, projection, query and process. Each block
holds its docs, types, optional route, rules and given/when/then scenarios in one place, the
way a TriadJS endpoint does, and the gate checks that every rule, rejection and status has a
scenario.

## Why

**The problem.** A TriadJS `endpoint({...})` is one block: path, docs, request and responses,
handler, scenarios. Its `createPet` is 56 lines in one file. In triad-rs, the closest thing,
"withdraw from an account over HTTP", looked like this before the blocks:

| Where | What a reader learns there |
|---|---|
| `examples/bank/src/account.rs` (423 lines), **10 separate places** | The command, event and error variants; the error codes; the `decide` and `evolve` arms; the `CommandDecl` (events and errors named by strings); the HTTP status on `ErrorDecl`; test helpers; the scenarios, 260 lines below the rule |
| `examples/bank/src/lib.rs` | The aggregate is registered |
| `examples/bank-server/src/lib.rs` | `.aggregate::<Account>()` mounts a generated route |
| `examples/bank/tests/spec.rs` | `assert_passes` runs the scenarios |
| `triad-core` and `triad-http` sources | Where the URL, the body and the status codes come from |

Bank has since moved onto the blocks. The split below is what this ADR set out to remove.
That was about 100 lines over four example files and two framework files, and the route
(`POST /accounts/{id}/commands`) was not written anywhere. The code is split by layer, not
by behaviour: one `decide` match holds every rule, one `evolve` match every event, and strings
such as `"account.insufficient_funds"` tie them together. Hand-written routes such as
`/accounts/{id}/export` get no OpenAPI and no scenarios.

The first draft of this ADR proposed a generic `endpoint(..)`. It made routes readable, but it
moved the rule into a handler, outside `decide` and the event log. So the blocks are shaped
around `decide` and `evolve` instead.

## What

Six blocks, named after the concept each one is. Here is the withdraw command, next to the
TriadJS original. The TriadJS block is shortened from a file that runs. The Rust is the
prototype's shape, not a sample that compiles: the command name has to be the PascalCase wire
name (`Withdraw`, not `"withdraw"`), and bank stores `Withdrawn`, not `MoneyWithdrawn`. The
code that runs is [`examples/bank`](../../examples/bank).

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

One paragraph each. The withdraw command above is the worked example. The other five, in full,
are in [design/adr-0005-blocks.md](../../design/adr-0005-blocks.md). The code that runs is
[`examples/bank`](../../examples/bank); it keeps the stored event names (`Opened`, `Deposited`,
`Withdrawn`).

1. **Aggregate.** The consistency boundary. It owns the state, `evolve`, the invariants and the
   list of commands. It has no route.
2. **Command.** One business rule: the input, what it emits and rejects, `decide`, an optional
   route, and the scenarios. A command without `.post(..)` has no route.
3. **Event.** What happened. A payload struct, a version and upcasters. `events!` can build the
   enum; bank writes the enum by hand so existing patterns still match.
4. **Projection.** A read model folded from events. `reads` comes from typed `.on::<Event>()`
   calls. The lifecycle is the one from ADR 0003.
5. **Query.** A GET over a projection, with authorize, scope and an optional live update.
6. **Process.** A reaction that sends commands. Anything else (health, export) stays an
   `endpoint`.


### Where things live

| Block | File in the example | Holds | Route | Scenario phrases about | Registered with |
|---|---|---|---|---|---|
| aggregate | `account.rs` | state, `evolve`, invariants, events, commands | none | (through its commands) | `App::aggregate` |
| command | `commands.rs` | input, emits, rejects, `decide` | optional `POST` | decide, state, HTTP | `.command(..)` on the aggregate |
| event | `events.rs` | payload, version, upcasters | none | (through commands and projections) | `.event(..)` on the aggregate |
| projection | `balance.rs` | row type, `.on::<Event>` folds, `Lifecycle` | none | rows | `App::projection_block` |
| query | `balance.rs` | route, key, authorize, `live` | `GET` | HTTP | `App::query` |
| process | none in bank | `.on::<Event>` reactions | none | commands sent | `App::process` (`triad-core` tests) |
| endpoint | `bank-server` health | anything else | any | HTTP | `triad_http::endpoint` |


## How it works

Each command keeps its own `decide`. The aggregate block holds the list (`.command(withdraw())`).
A request picks the command by its route, and a process picks it by its input type. The runtime
replays the stream through `evolve`, then calls only that block's `decide`.

**The compiler** rejects a forgotten `evolve` arm, an `.emits::<E>()` that is not one of this
aggregate's events, a `decide` that returns a different event, and a scenario `.when(..)` that
passes another command's input.

**The gate** needs a scenario for every command, every event it emits, every declared rejection,
every projection, and every process. A command with a route also needs every status it can
return: 200 plus each rejection's status. A query needs 200, plus 404 when it reads by key,
plus 401 when it has `authorize`. Phrases are the table in
[design/adr-0005-blocks.md](../../design/adr-0005-blocks.md). A gap reads, for example:
``Account.Withdraw: no scenario checks `response status is 409` ``.

A block is not a `Command` until `.decide` or `.decide_with_ctx`. Registration rejects a
duplicate command, a route without `{id}`, and a query whose projection is not registered.
Scenarios fold each event through `evolve` and check the invariants after it.

**At run time**, a rejection that `.rejects(..)` does not list is a 500 and nothing is saved.
A block that is written but never registered with `.command(..)` is not caught; keeping the
function private makes that a dead-code warning.

Scenarios run through the domain (`evolve`, then `decide`) and, for a routed command, over the
route with the same events seeded into an in-memory store. Command, event and state phrases
check the first run. `response …` phrases check the second.

## How it fits what exists

| Today | With blocks | Breaking? |
|---|---|---|
| `Aggregate` trait: `Command`, `decide`, `evolve`, `declaration`, `invariants` | Trait keeps `NAME`, `Id`, `Event`, `Error`. The rest moves into blocks | **Yes**, for new code. The old trait stays supported through 0.3 (one big `decide` = one legacy block). Ledger, tasks and dunning still use it |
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
  - A second `.emits` changes `decide` from one event to a `Vec`. Callers have to match that shape.
  - A process picks a command by input type, so two commands can't share one input type.
  - There are two ways to write an aggregate until ledger, tasks and dunning move. That is
    deliberate through 0.3.
  - Odd routes keep `endpoint`'s `ctx.respond::<200>().json(..)` instead of TriadJS's
    `respond[200]`.

## Decisions

These were open while the blocks were a proposal. The implementation answered them.

1. **Several events per command.** `.emits` can be called more than once. The first call makes
   `decide` return that event. A second call makes `decide` return `Vec<Event>`, and each event
   is checked against the list at run time, the same way undeclared behaviour is.
2. **Names.** Command names and event names are the serde wire names, PascalCase (`Withdraw`,
   `Withdrawn`). `"withdraw"` fails the name gate. Keep stored event names. Renaming one needs
   `upcast_renamed_from`. The withdraw sample above uses `"withdraw"` and `MoneyWithdrawn` to
   show the shape; bank does not.
3. **The legacy `Aggregate` trait.** Keep it through 0.3. Ledger, tasks and dunning still use it.
   Deprecate it once those examples are blocks. Do not remove it in 0.2.
4. **The generic `POST /{plural}/{id}/commands` route.** Keep it for 0.x. Leave it out of the
   quickstart. Each command can still declare its own route.
5. **`events!` and derives.** `events!` builds an externally tagged enum and implements `Event`
   for each payload. `#[derive(Variants)]` names variants without serializing them.
   `#[derive(Events)]` was not added. Bank writes the enum by hand so `AccountEvent::Opened { .. }`
   still matches. Both styles store the same JSON.
6. **Clock and actor.** `.decide_with_ctx(|state, input, ctx| ..)` exists. Most rules stay on
   `.decide`, which does not take `Ctx`.

## What landed

[#31](https://github.com/justhamade/triad-rs/pull/31), [#32](https://github.com/justhamade/triad-rs/pull/32)
and [#33](https://github.com/justhamade/triad-rs/pull/33) have merged. The blocks, the routes and
the HTTP half of command scenarios are in this repository. `examples/bank` and `examples/bank-web`
use them. `cargo triad check` runs the scenarios.

Still open, and not part of this ADR's rollout: moving ledger, tasks and dunning off the legacy
trait (decision 3).
