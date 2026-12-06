//! One file per command: the body, the route, the rule and the behaviors.

use std::num::NonZeroU64;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_core::Variants;
use triad_core::blocks::{Command, command};

use crate::account::{Account, AccountError, MAX_AMOUNT_CENTS, MAX_BALANCE_CENTS};
use crate::events::{Deposited, Opened, Withdrawn};

/// Open the account with an overdraft limit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Open {
    /// Owner reference.
    pub owner: String,
    /// Allowed overdraft in cents.
    pub overdraft_limit_cents: u64,
}

/// Deposit funds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Deposit {
    /// Strictly positive amount in cents.
    pub amount_cents: NonZeroU64,
}

/// Withdraw funds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Withdraw {
    /// Strictly positive amount in cents.
    pub amount_cents: NonZeroU64,
}

/// Commands accepted by [`Account`].
///
/// `Variants` adds `AccountCommand::DEPOSIT` and friends, so web forms name commands without typos.
/// The variants stay struct-shaped: that is the JSON the compatibility route and the forms already send.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
pub enum AccountCommand {
    /// Open the account with an overdraft limit.
    Open {
        /// Owner reference.
        owner: String,
        /// Allowed overdraft in cents.
        overdraft_limit_cents: u64,
    },
    /// Deposit funds.
    Deposit {
        /// Strictly positive amount in cents.
        amount_cents: NonZeroU64,
    },
    /// Withdraw funds.
    Withdraw {
        /// Strictly positive amount in cents.
        amount_cents: NonZeroU64,
    },
}

pub(crate) fn open() -> Command<Account, Open> {
    command::<Account>("Open")
        .post("/accounts/{id}/open")
        .summary("Open an account")
        .description("Open the account with an overdraft limit.")
        .input::<Open>()
        .emits::<Opened>()
        .rejects(
            AccountError::AlreadyOpen,
            409,
            "The account exists; do not re-open it.",
        )
        .rejects(
            AccountError::AmountTooLarge,
            422,
            "Split the amount into smaller operations.",
        )
        .decide(|account, input| {
            if account.is_open() {
                return Err(AccountError::AlreadyOpen);
            }
            if input.overdraft_limit_cents > MAX_AMOUNT_CENTS {
                return Err(AccountError::AmountTooLarge);
            }
            Ok(Opened {
                owner: input.owner.clone(),
                overdraft_limit_cents: input.overdraft_limit_cents,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Open a new account")
                    .when(Open {
                        owner: "alice".into(),
                        overdraft_limit_cents: 100,
                    })
                    .then("command emits Opened")
                    .and(r#"event has owner "alice""#)
                    .and("event has overdraft_limit_cents 100")
                    .and(r#"state has status "Open""#)
                    .and("state has balance_cents 0")
                    .and("state has overdraft_limit_cents 100")
                    .and("response status is 200"),
                scenario("Opening an open account is rejected")
                    .given_events([Opened {
                        owner: "alice".into(),
                        overdraft_limit_cents: 0,
                    }
                    .into()])
                    .when(Open {
                        owner: "alice".into(),
                        overdraft_limit_cents: 0,
                    })
                    .then("command is rejected with already_open")
                    .and("response status is 409")
                    .and(r#"response body has code "account.already_open""#),
                scenario("Overdraft limit above the maximum is rejected")
                    .when(Open {
                        owner: "alice".into(),
                        overdraft_limit_cents: MAX_AMOUNT_CENTS + 1,
                    })
                    .then("command is rejected with amount_too_large")
                    .and("response status is 422"),
            ]
        })
}

pub(crate) fn deposit() -> Command<Account, Deposit> {
    command::<Account>("Deposit")
        .post("/accounts/{id}/deposit")
        .summary("Deposit funds")
        .description("Deposit funds into an open account.")
        .input::<Deposit>()
        .emits::<Deposited>()
        .rejects(AccountError::NotOpen, 409, "Send Open first.")
        .rejects(
            AccountError::AmountTooLarge,
            422,
            "Split the amount into smaller operations.",
        )
        .rejects(
            AccountError::BalanceLimitExceeded,
            422,
            "Deposit a smaller amount.",
        )
        .decide(|account, input| {
            if !account.is_open() {
                return Err(AccountError::NotOpen);
            }
            let amount = amount_i64(input.amount_cents)?;
            if account.balance_cents.saturating_add(amount) > MAX_BALANCE_CENTS {
                return Err(AccountError::BalanceLimitExceeded);
            }
            Ok(Deposited {
                amount_cents: input.amount_cents,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Deposit increases the balance")
                    .given_events([opened(0).into()])
                    .when(Deposit {
                        amount_cents: nz(50),
                    })
                    .then("command emits Deposited")
                    .and("event has amount_cents 50")
                    .and("state has balance_cents 50")
                    .and("response status is 200"),
                scenario("Deposit into an unopened account is rejected")
                    .when(Deposit {
                        amount_cents: nz(50),
                    })
                    .then("command is rejected with not_open")
                    .and("response status is 409"),
                scenario("Deposit above the per-operation maximum is rejected")
                    .given_events([opened(0).into()])
                    .when(Deposit {
                        amount_cents: nz(MAX_AMOUNT_CENTS + 1),
                    })
                    .then("command is rejected with amount_too_large")
                    .and("response status is 422"),
                scenario("Deposit that would exceed the balance cap is rejected")
                    .given_events([
                        opened(0).into(),
                        Deposited {
                            amount_cents: nz(MAX_AMOUNT_CENTS),
                        }
                        .into(),
                        Deposited {
                            amount_cents: nz(MAX_AMOUNT_CENTS),
                        }
                        .into(),
                    ])
                    .when(Deposit {
                        amount_cents: nz(1),
                    })
                    .then("command is rejected with balance_limit_exceeded")
                    .and("response status is 422"),
            ]
        })
}

pub(crate) fn withdraw() -> Command<Account, Withdraw> {
    command::<Account>("Withdraw")
        .post("/accounts/{id}/withdraw")
        .summary("Withdraw money")
        .description(
            "Withdraw funds; rejected if the balance would drop below minus the overdraft limit.",
        )
        .input::<Withdraw>()
        .emits::<Withdrawn>()
        .rejects(AccountError::NotOpen, 409, "Send Open first.")
        .rejects(
            AccountError::AmountTooLarge,
            422,
            "Split the amount into smaller operations.",
        )
        .rejects(
            AccountError::InsufficientFunds {
                requested_cents: 1,
                available_cents: 0,
            },
            422,
            "Retry with an amount <= available_cents in the error.",
        )
        .decide(|account, input| {
            if !account.is_open() {
                return Err(AccountError::NotOpen);
            }
            let amount = amount_i64(input.amount_cents)?;
            let available = account
                .balance_cents
                .saturating_add(account.overdraft_limit_i64());
            if amount > available {
                return Err(AccountError::InsufficientFunds {
                    requested_cents: input.amount_cents.get(),
                    available_cents: available,
                });
            }
            Ok(Withdrawn {
                amount_cents: input.amount_cents,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Withdrawal within the overdraft succeeds")
                    .given_events([
                        opened(100).into(),
                        Deposited {
                            amount_cents: nz(50),
                        }
                        .into(),
                    ])
                    .when(Withdraw {
                        amount_cents: nz(120),
                    })
                    .then_emits::<Withdrawn>()
                    .and_event_has("amount_cents", 120)
                    .and_state_has("balance_cents", -70_i64)
                    .and_status(200),
                scenario("Lifecycle: open, deposit, then overdraw is rejected")
                    .given_events([
                        opened(0).into(),
                        Deposited {
                            amount_cents: nz(50),
                        }
                        .into(),
                    ])
                    .when(Withdraw {
                        amount_cents: nz(51),
                    })
                    // `then_rejected` records `AccountError::code()` only. These cent
                    // fields construct the error; they are not part of the assertion.
                    .then_rejected(AccountError::InsufficientFunds {
                        requested_cents: 1,
                        available_cents: 0,
                    })
                    .and_status(422)
                    .and(r#"response body has code "account.insufficient_funds""#),
                scenario("A withdrawal beyond the overdraft is rejected")
                    .given_events([opened(100).into()])
                    .when(Withdraw {
                        amount_cents: nz(101),
                    })
                    .then("command is rejected with insufficient_funds")
                    .and("response status is 422"),
                scenario("Withdrawal from an unopened account is rejected")
                    .when(Withdraw {
                        amount_cents: nz(1),
                    })
                    .then("command is rejected with not_open")
                    .and("response status is 409"),
                scenario("Withdrawal above the per-operation maximum is rejected")
                    .given_events([opened(0).into()])
                    .when(Withdraw {
                        amount_cents: nz(MAX_AMOUNT_CENTS + 1),
                    })
                    .then("command is rejected with amount_too_large")
                    .and("response status is 422"),
            ]
        })
}

pub(crate) fn amount_i64(amount: NonZeroU64) -> Result<i64, AccountError> {
    if amount.get() > MAX_AMOUNT_CENTS {
        return Err(AccountError::AmountTooLarge);
    }
    i64::try_from(amount.get()).map_err(|_| AccountError::AmountTooLarge)
}

fn nz(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).expect("scenario amounts are non-zero")
}

fn opened(limit: u64) -> Opened {
    Opened {
        owner: "alice".into(),
        overdraft_limit_cents: limit,
    }
}
