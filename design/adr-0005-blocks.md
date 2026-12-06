# ADR 0005: block samples and the phrase table

This page holds the long samples and the phrase table that used to sit in
[ADR 0005](../docs/adr/0005-self-contained-ddd-blocks.md). The ADR keeps the problem, the six
blocks, the withdraw example, the decisions and the consequences.

The samples below are the shape from the ADR. The code that runs is
[`examples/bank`](../examples/bank). Names there are the stored ones (`Opened`, `Deposited`,
`Withdrawn`), not the prototype names (`AccountOpened`, `MoneyWithdrawn`). A second `.emits`
and `.decide_with_ctx` exist; the ADR records those as decisions.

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
