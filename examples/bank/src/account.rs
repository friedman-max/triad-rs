//! The `Account` aggregate: decide / evolve, declarations, invariants and scenarios.

use std::num::NonZeroU64;

use thiserror::Error;
use triad_core::prelude::*;

/// Largest single amount accepted, in cents.
pub const MAX_AMOUNT_CENTS: u64 = 1_000_000;
/// Largest balance an account may hold, in cents.
pub const MAX_BALANCE_CENTS: i64 = 2_000_000;

/// Lifecycle of an account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Status {
    /// Not opened yet (initial state).
    #[default]
    New,
    /// Open for deposits and withdrawals.
    Open,
}

/// A customer's bank account. The balance may go negative down to the overdraft limit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Account {
    /// Lifecycle status.
    pub status: Status,
    /// Balance in cents (negative while overdrawn).
    pub balance_cents: i64,
    /// How far below zero the balance may go, in cents.
    pub overdraft_limit_cents: u64,
}

/// Commands accepted by [`Account`].
// `Variants` adds `AccountCommand::DEPOSIT` and friends, so web forms name commands without typos.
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

/// Events emitted by [`Account`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum AccountEvent {
    /// The account was opened.
    Opened {
        /// Owner reference.
        owner: String,
        /// Allowed overdraft in cents.
        overdraft_limit_cents: u64,
    },
    /// Funds were deposited.
    Deposited {
        /// Amount in cents.
        amount_cents: NonZeroU64,
    },
    /// Funds were withdrawn.
    Withdrawn {
        /// Amount in cents.
        amount_cents: NonZeroU64,
    },
}

/// Domain errors for [`Account`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum AccountError {
    /// The account has not been opened.
    #[error("account is not open")]
    NotOpen,
    /// The account is already open.
    #[error("account is already open")]
    AlreadyOpen,
    /// Not enough funds, including overdraft.
    #[error("withdrawing {requested_cents} exceeds available {available_cents}")]
    InsufficientFunds {
        /// Requested amount in cents.
        requested_cents: u64,
        /// Currently available amount in cents (balance plus overdraft).
        available_cents: i64,
    },
    /// The deposit would exceed the maximum balance.
    #[error("balance limit exceeded")]
    BalanceLimitExceeded,
    /// An amount exceeds the per-operation maximum.
    #[error("amount exceeds {MAX_AMOUNT_CENTS} cents")]
    AmountTooLarge,
}

impl DomainError for AccountError {
    fn code(&self) -> &'static str {
        match self {
            Self::NotOpen => "account.not_open",
            Self::AlreadyOpen => "account.already_open",
            Self::InsufficientFunds { .. } => "account.insufficient_funds",
            Self::BalanceLimitExceeded => "account.balance_limit_exceeded",
            Self::AmountTooLarge => "account.amount_too_large",
        }
    }
}

fn amount_i64(amount: NonZeroU64) -> Result<i64, AccountError> {
    if amount.get() > MAX_AMOUNT_CENTS {
        return Err(AccountError::AmountTooLarge);
    }
    i64::try_from(amount.get()).map_err(|_| AccountError::AmountTooLarge)
}

impl Account {
    /// The balance as money (`$12.34`).
    #[must_use]
    pub fn balance(&self) -> crate::Money {
        crate::Money::from_cents(self.balance_cents)
    }

    /// How far below zero the balance may go, as money.
    #[must_use]
    pub fn overdraft_limit(&self) -> crate::Money {
        crate::Money::from(self.overdraft_limit_cents)
    }

    /// `true` once the account is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.status == Status::Open
    }
}

impl Aggregate for Account {
    const NAME: &'static str = "Account";
    /// Account ids are minted at the edge (UUIDv7 in M1); a plain string is enough here.
    type Id = String;
    type Command = AccountCommand;
    type Event = AccountEvent;
    type Error = AccountError;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(
        &self,
        command: &AccountCommand,
        _ctx: &Ctx,
    ) -> Result<Vec<AccountEvent>, AccountError> {
        use AccountCommand as C;
        use AccountEvent as E;
        match (self.status, command) {
            (
                Status::New,
                C::Open {
                    owner,
                    overdraft_limit_cents,
                },
            ) => {
                if *overdraft_limit_cents > MAX_AMOUNT_CENTS {
                    return Err(AccountError::AmountTooLarge);
                }
                Ok(vec![E::Opened {
                    owner: owner.clone(),
                    overdraft_limit_cents: *overdraft_limit_cents,
                }])
            }
            (Status::Open, C::Open { .. }) => Err(AccountError::AlreadyOpen),
            (Status::New, _) => Err(AccountError::NotOpen),
            (Status::Open, C::Deposit { amount_cents }) => {
                let amount = amount_i64(*amount_cents)?;
                if self.balance_cents.saturating_add(amount) > MAX_BALANCE_CENTS {
                    return Err(AccountError::BalanceLimitExceeded);
                }
                Ok(vec![E::Deposited {
                    amount_cents: *amount_cents,
                }])
            }
            (Status::Open, C::Withdraw { amount_cents }) => {
                let amount = amount_i64(*amount_cents)?;
                let available = self
                    .balance_cents
                    .saturating_add(self.overdraft_limit_i64());
                if amount > available {
                    return Err(AccountError::InsufficientFunds {
                        requested_cents: amount_cents.get(),
                        available_cents: available,
                    });
                }
                Ok(vec![E::Withdrawn {
                    amount_cents: *amount_cents,
                }])
            }
        }
    }

    fn evolve(&mut self, event: &AccountEvent) {
        match event {
            AccountEvent::Opened {
                overdraft_limit_cents,
                ..
            } => {
                self.status = Status::Open;
                self.overdraft_limit_cents = *overdraft_limit_cents;
            }
            AccountEvent::Deposited { amount_cents } => {
                self.balance_cents = self
                    .balance_cents
                    .saturating_add_unsigned(amount_cents.get());
            }
            AccountEvent::Withdrawn { amount_cents } => {
                self.balance_cents = self
                    .balance_cents
                    .saturating_sub_unsigned(amount_cents.get());
            }
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .doc("A customer's bank account. The balance may go negative down to the overdraft limit.")
            .command(
                CommandDecl::new("Open")
                    .doc("Open the account with an overdraft limit.")
                    .emits(["Opened"])
                    .errors(["account.already_open", "account.amount_too_large"]),
            )
            .command(
                CommandDecl::new("Deposit")
                    .doc("Deposit funds into an open account.")
                    .emits(["Deposited"])
                    .errors([
                        "account.not_open",
                        "account.amount_too_large",
                        "account.balance_limit_exceeded",
                    ]),
            )
            .command(
                CommandDecl::new("Withdraw")
                    .doc("Withdraw funds; rejected if the balance would drop below minus the overdraft limit.")
                    .emits(["Withdrawn"])
                    .errors([
                        "account.not_open",
                        "account.amount_too_large",
                        "account.insufficient_funds",
                    ]),
            )
            .event(EventDecl::new("Opened").doc("The account was opened."))
            .event(EventDecl::new("Deposited").doc("Funds were deposited."))
            .event(EventDecl::new("Withdrawn").doc("Funds were withdrawn."))
            .error(ErrorDecl::new("account.not_open").http(409).hint("Send Open first."))
            .error(ErrorDecl::new("account.already_open").http(409).hint("The account exists; do not re-open it."))
            .error(
                ErrorDecl::new("account.insufficient_funds")
                    .http(422)
                    .hint("Retry with an amount <= available_cents in the error."),
            )
            .error(ErrorDecl::new("account.balance_limit_exceeded").http(422).hint("Deposit a smaller amount."))
            .error(ErrorDecl::new("account.amount_too_large").http(422).hint("Split the amount into smaller operations."))
            .query(crate::balance_query())
    }

    fn state_schema() -> Option<serde_json::Value> {
        Some(triad_core::schema_for::<Self>())
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![
            Invariant::new(
                "balance_within_overdraft",
                "Balance never drops below minus the overdraft limit.",
                |s| s.balance_cents >= -s.overdraft_limit_i64(),
            ),
            Invariant::new(
                "balance_within_cap",
                "Balance never exceeds the maximum balance.",
                |s| s.balance_cents <= MAX_BALANCE_CENTS,
            ),
        ]
    }
}

impl Account {
    fn overdraft_limit_i64(&self) -> i64 {
        i64::try_from(self.overdraft_limit_cents).unwrap_or(i64::MAX)
    }
}

fn nz(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).expect("scenario amounts are non-zero")
}

fn opened(limit: u64) -> AccountEvent {
    AccountEvent::Opened {
        owner: "alice".into(),
        overdraft_limit_cents: limit,
    }
}

impl Spec for Account {
    fn scenarios() -> Vec<Scenario<Self>> {
        use AccountCommand as C;
        use AccountEvent as E;
        vec![
            Self::scenario("Open a new account")
                .when(C::Open {
                    owner: "alice".into(),
                    overdraft_limit_cents: 100,
                })
                .then_events([opened(100)])
                .then_state_eq(&Account {
                    status: Status::Open,
                    balance_cents: 0,
                    overdraft_limit_cents: 100,
                }),
            Self::scenario("Lifecycle: open, deposit, then overdraw is rejected")
                .when(C::Open {
                    owner: "alice".into(),
                    overdraft_limit_cents: 0,
                })
                .then_events([opened(0)])
                .as_actor("alice")
                .when(C::Deposit {
                    amount_cents: nz(50),
                })
                .then_events([E::Deposited {
                    amount_cents: nz(50),
                }])
                .when(C::Withdraw {
                    amount_cents: nz(51),
                })
                .then_error("account.insufficient_funds"),
            Self::scenario("Opening an open account is rejected")
                .given([opened(0)])
                .when(C::Open {
                    owner: "alice".into(),
                    overdraft_limit_cents: 0,
                })
                .then_error("account.already_open"),
            Self::scenario("Overdraft limit above the maximum is rejected")
                .when(C::Open {
                    owner: "alice".into(),
                    overdraft_limit_cents: MAX_AMOUNT_CENTS + 1,
                })
                .then_error("account.amount_too_large"),
            Self::scenario("Deposit increases the balance")
                .given([opened(0)])
                .when(C::Deposit {
                    amount_cents: nz(50),
                })
                .then_events([E::Deposited {
                    amount_cents: nz(50),
                }])
                .then_state("balance is 50", |s| s.balance_cents == 50),
            Self::scenario("Deposit into an unopened account is rejected")
                .when(C::Deposit {
                    amount_cents: nz(50),
                })
                .then_error("account.not_open"),
            Self::scenario("Deposit above the per-operation maximum is rejected")
                .given([opened(0)])
                .when(C::Deposit {
                    amount_cents: nz(MAX_AMOUNT_CENTS + 1),
                })
                .then_error("account.amount_too_large"),
            Self::scenario("Deposit that would exceed the balance cap is rejected")
                .given([
                    opened(0),
                    E::Deposited {
                        amount_cents: nz(MAX_AMOUNT_CENTS),
                    },
                    E::Deposited {
                        amount_cents: nz(MAX_AMOUNT_CENTS),
                    },
                ])
                .when(C::Deposit {
                    amount_cents: nz(1),
                })
                .then_error("account.balance_limit_exceeded"),
            Self::scenario("Withdrawal within the overdraft succeeds")
                .given([
                    opened(100),
                    E::Deposited {
                        amount_cents: nz(50),
                    },
                ])
                .when(C::Withdraw {
                    amount_cents: nz(120),
                })
                .then_events([E::Withdrawn {
                    amount_cents: nz(120),
                }])
                .then_state("balance is -70", |s| s.balance_cents == -70),
            Self::scenario("Withdrawal beyond the overdraft is rejected")
                .given([opened(100)])
                .when(C::Withdraw {
                    amount_cents: nz(101),
                })
                .then_error("account.insufficient_funds"),
            Self::scenario("Withdrawal from an unopened account is rejected")
                .when(C::Withdraw {
                    amount_cents: nz(1),
                })
                .then_error("account.not_open"),
            Self::scenario("Withdrawal above the per-operation maximum is rejected")
                .given([opened(0)])
                .when(C::Withdraw {
                    amount_cents: nz(MAX_AMOUNT_CENTS + 1),
                })
                .then_error("account.amount_too_large"),
        ]
    }
}
