//! Declared read model for an account: one row per stream, folded from its events.
//!
//! This replaces a hand-written `project()` loop. The fold is pure. The runner stores the rows.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use triad_core::prelude::*;
use triad_core::{
    Projection, ProjectionScenario, QueryDecl, QueryError, QueryScenario, RecordedEvent,
};

use crate::{Account, AccountEvent};

/// One account's balance, projected from `Account` events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountBalance {
    /// Owner recorded by `Opened`.
    pub owner: String,
    /// Balance in cents.
    pub balance_cents: i64,
    /// Overdraft limit in cents.
    pub overdraft_limit_cents: u64,
}

impl Projection for AccountBalance {
    const NAME: &'static str = "AccountBalance";

    fn doc() -> &'static str {
        "One row per account: owner, balance and overdraft limit."
    }

    fn reads() -> &'static [&'static str] {
        &["Account.Opened", "Account.Deposited", "Account.Withdrawn"]
    }

    fn key(record: &RecordedEvent) -> Option<String> {
        (record.aggregate == Account::NAME).then(|| record.stream_id.clone())
    }

    fn apply(row: Option<Self>, record: &RecordedEvent) -> Result<Option<Self>, String> {
        let event: AccountEvent =
            serde_json::from_value(record.payload.clone()).map_err(|err| err.to_string())?;
        let mut row = row.unwrap_or(Self {
            owner: String::new(),
            balance_cents: 0,
            overdraft_limit_cents: 0,
        });
        match event {
            AccountEvent::Opened {
                owner,
                overdraft_limit_cents,
            } => {
                row.owner = owner;
                row.overdraft_limit_cents = overdraft_limit_cents;
            }
            AccountEvent::Deposited { amount_cents } => {
                row.balance_cents = row.balance_cents.saturating_add(cents(amount_cents));
            }
            AccountEvent::Withdrawn { amount_cents } => {
                row.balance_cents = row.balance_cents.saturating_sub(cents(amount_cents));
            }
        }
        Ok(Some(row))
    }

    fn scenarios() -> Vec<ProjectionScenario<Self>> {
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
            ProjectionScenario::new("a deposit sets the balance")
                .given("Account", "acc-1", opened.clone())
                .given("Account", "acc-1", deposited)
                .then_row(
                    "acc-1",
                    Self {
                        owner: "ada".into(),
                        balance_cents: 500,
                        overdraft_limit_cents: 100,
                    },
                ),
            ProjectionScenario::new("a withdrawal lowers the balance")
                .given("Account", "acc-1", opened)
                .given("Account", "acc-1", withdrawn)
                .then_row(
                    "acc-1",
                    Self {
                        owner: "ada".into(),
                        balance_cents: -200,
                        overdraft_limit_cents: 100,
                    },
                ),
        ]
    }
}

fn cents(amount: NonZeroU64) -> i64 {
    i64::try_from(amount.get()).unwrap_or(i64::MAX)
}

/// `GET /accounts/{id}/balance` reads [`AccountBalance`].
pub fn balance_query() -> QueryDecl {
    QueryDecl::new("Balance")
        .doc("The projected balance of one account.")
        .reads::<AccountBalance>()
        .param("id")
        .by_key("id")
        .route("/accounts/{id}/balance")
        .live()
        .select(
            |rows: &BTreeMap<String, AccountBalance>,
             params: &serde_json::Map<String, serde_json::Value>| {
                let id = params
                    .get("id")
                    .and_then(|value| value.as_str())
                    .unwrap_or("");
                rows.get(id).cloned().ok_or(QueryError::NotFound)
            },
        )
        .scenario(
            QueryScenario::new("balance after a deposit")
                .given(
                    "Account",
                    "acc-1",
                    AccountEvent::Opened {
                        owner: "ada".into(),
                        overdraft_limit_cents: 0,
                    },
                )
                .given(
                    "Account",
                    "acc-1",
                    AccountEvent::Deposited {
                        amount_cents: NonZeroU64::new(500).expect("500"),
                    },
                )
                .params(serde_json::json!({ "id": "acc-1" }))
                .expect(AccountBalance {
                    owner: "ada".into(),
                    balance_cents: 500,
                    overdraft_limit_cents: 0,
                }),
        )
}
