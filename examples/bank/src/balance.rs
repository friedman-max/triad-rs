//! Declared read model for an account, and the query that reads one row.

use std::num::NonZeroU64;

use triad_core::blocks::{Projection, Query, projection, query};
use triad_core::prelude::*;

use crate::account::Account;
use crate::events::{AccountEvent, Deposited, Opened, Withdrawn};

/// One account's balance, projected from `Account` events.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountBalance {
    /// Owner recorded by `Opened`.
    pub owner: String,
    /// Balance in cents.
    pub balance_cents: i64,
    /// Overdraft limit in cents.
    pub overdraft_limit_cents: u64,
}

/// One row per account: owner, balance and overdraft limit.
pub fn account_balance() -> Projection<AccountBalance> {
    projection::<AccountBalance>("AccountBalance")
        .doc("One row per account: owner, balance and overdraft limit.")
        .lifecycle(Lifecycle::Background)
        .on::<Opened, _>(|row, event| {
            row.owner.clone_from(&event.owner);
            row.overdraft_limit_cents = event.overdraft_limit_cents;
        })
        .on::<Deposited, _>(|row, event| {
            row.balance_cents = row.balance_cents.saturating_add(cents(event.amount_cents));
        })
        .on::<Withdrawn, _>(|row, event| {
            row.balance_cents = row.balance_cents.saturating_sub(cents(event.amount_cents));
        })
        .behaviors(|scenario| {
            let opened = AccountEvent::Opened {
                owner: "ada".into(),
                overdraft_limit_cents: 100,
            };
            let deposited = AccountEvent::Deposited {
                amount_cents: NonZeroU64::new(500).expect("500"),
            };
            let withdrawn = AccountEvent::Withdrawn {
                amount_cents: NonZeroU64::new(200).expect("200"),
            };
            vec![
                scenario("a deposit sets the balance")
                    .given::<Account>("acc-1", opened.clone())
                    .given::<Account>("acc-1", deposited)
                    .then_row(
                        "acc-1",
                        AccountBalance {
                            owner: "ada".into(),
                            balance_cents: 500,
                            overdraft_limit_cents: 100,
                        },
                    ),
                scenario("a withdrawal lowers the balance")
                    .given::<Account>("acc-1", opened)
                    .given::<Account>("acc-1", withdrawn)
                    .then_row(
                        "acc-1",
                        AccountBalance {
                            owner: "ada".into(),
                            balance_cents: -200,
                            overdraft_limit_cents: 100,
                        },
                    ),
            ]
        })
}

triad_core::bind_projection!(AccountBalance, "AccountBalance", 1);

fn cents(amount: NonZeroU64) -> i64 {
    i64::try_from(amount.get()).unwrap_or(i64::MAX)
}

/// `GET /accounts/{id}/balance` reads [`AccountBalance`].
pub fn balance() -> Query<AccountBalance> {
    query::<AccountBalance>("Balance")
        .get("/accounts/{id}/balance")
        .summary("The projected balance of one account.")
        .by_key("id")
        .param_id_of("id", "Account")
        .param_doc("id", "The account id.")
        .live()
        .behaviors(|scenario| {
            vec![
                scenario("balance after a deposit")
                    .given::<Account>(
                        "acc-1",
                        AccountEvent::Opened {
                            owner: "ada".into(),
                            overdraft_limit_cents: 0,
                        },
                    )
                    .given::<Account>(
                        "acc-1",
                        AccountEvent::Deposited {
                            amount_cents: NonZeroU64::new(500).expect("500"),
                        },
                    )
                    .param("id", "acc-1")
                    .then_row(
                        AccountBalance {
                            owner: "ada".into(),
                            balance_cents: 500,
                            overdraft_limit_cents: 0,
                        },
                        "response status is 200",
                    )
                    .and("response body has balance_cents 500")
                    .and("response body has overdraft_limit_cents 0"),
                scenario("an unknown account has no balance")
                    .param("id", "missing")
                    .then("response status is 404"),
            ]
        })
}

/// The same query as a [`QueryDecl`](triad_core::QueryDecl), for callers that predate the block.
#[must_use]
pub fn balance_query() -> triad_core::QueryDecl {
    balance().into()
}
