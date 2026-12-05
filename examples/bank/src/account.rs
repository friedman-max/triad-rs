//! The `Account` aggregate: state, errors, `evolve`, invariants and the command list.
//!
//! Each command's rule and behaviors live in [`crate::commands`].

pub use crate::commands::{AccountCommand, Deposit, Open, Withdraw};
pub use crate::events::{AccountEvent, Deposited, Opened, Withdrawn};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use triad_core::blocks::{Aggregate as BlockAggregate, AggregateBlock, aggregate};
use triad_core::prelude::*;

use crate::commands::{deposit, open, withdraw};
use crate::events::AccountEvent as Event;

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

    pub(crate) fn overdraft_limit_i64(&self) -> i64 {
        i64::try_from(self.overdraft_limit_cents).unwrap_or(i64::MAX)
    }
}

impl BlockAggregate for Account {
    const NAME: &'static str = "Account";
    type Id = String;
    type Event = AccountEvent;
    type Error = AccountError;

    fn initial() -> Self {
        Self::default()
    }
}

/// The state rules and the commands. Tests and `app` share this block.
pub fn account() -> AggregateBlock<Account> {
    aggregate::<Account>()
        .doc("A customer's bank account. The balance may go negative down to the overdraft limit.")
        .evolve(|account, event| match event {
            Event::Opened {
                overdraft_limit_cents,
                ..
            } => {
                account.status = Status::Open;
                account.overdraft_limit_cents = *overdraft_limit_cents;
            }
            Event::Deposited { amount_cents } => {
                account.balance_cents = account
                    .balance_cents
                    .saturating_add_unsigned(amount_cents.get());
            }
            Event::Withdrawn { amount_cents } => {
                account.balance_cents = account
                    .balance_cents
                    .saturating_sub_unsigned(amount_cents.get());
            }
        })
        .invariant(
            "balance_within_overdraft",
            "Balance never drops below minus the overdraft limit.",
            |account| account.balance_cents >= -account.overdraft_limit_i64(),
        )
        .invariant(
            "balance_within_cap",
            "Balance never exceeds the maximum balance.",
            |account| account.balance_cents <= MAX_BALANCE_CENTS,
        )
        .command(open())
        .command(deposit())
        .command(withdraw())
}

triad_core::bind_aggregate!(Account, AccountCommand, account);
