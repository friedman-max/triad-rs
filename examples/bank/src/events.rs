//! Account events. The enum stays externally tagged struct variants, so stored JSON and the
//! existing `AccountEvent::Opened { owner, .. }` patterns do not change. Each payload struct is
//! what a command `.emits` and a projection `.on` names.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_core::Variants;
use triad_core::blocks::Event;

/// The account was opened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Opened {
    /// Owner reference.
    pub owner: String,
    /// Allowed overdraft in cents.
    pub overdraft_limit_cents: u64,
}

/// Funds were deposited.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Deposited {
    /// Amount in cents.
    pub amount_cents: std::num::NonZeroU64,
}

/// Funds were withdrawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Withdrawn {
    /// Amount in cents.
    pub amount_cents: std::num::NonZeroU64,
}

/// Events emitted by [`crate::Account`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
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
        amount_cents: std::num::NonZeroU64,
    },
    /// Funds were withdrawn.
    Withdrawn {
        /// Amount in cents.
        amount_cents: std::num::NonZeroU64,
    },
}

impl Event for Opened {
    const NAME: &'static str = "Opened";
    const AGGREGATE: &'static str = "Account";
    fn doc() -> &'static str {
        "The account was opened."
    }
}

impl Event for Deposited {
    const NAME: &'static str = "Deposited";
    const AGGREGATE: &'static str = "Account";
    fn doc() -> &'static str {
        "Funds were deposited."
    }
}

impl Event for Withdrawn {
    const NAME: &'static str = "Withdrawn";
    const AGGREGATE: &'static str = "Account";
    fn doc() -> &'static str {
        "Funds were withdrawn."
    }
}

impl From<Opened> for AccountEvent {
    fn from(value: Opened) -> Self {
        Self::Opened {
            owner: value.owner,
            overdraft_limit_cents: value.overdraft_limit_cents,
        }
    }
}

impl From<Deposited> for AccountEvent {
    fn from(value: Deposited) -> Self {
        Self::Deposited {
            amount_cents: value.amount_cents,
        }
    }
}

impl From<Withdrawn> for AccountEvent {
    fn from(value: Withdrawn) -> Self {
        Self::Withdrawn {
            amount_cents: value.amount_cents,
        }
    }
}
