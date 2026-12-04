//! A tiny **state-stored** example: the same gate and the same scenarios work whether an
//! aggregate is event-sourced (`bank`) or state-stored (this crate).
//!
//! It also shows the derives: `#[derive(Variants)]` gives every command and event variant a
//! wire-name constant (`LedgerEvent::RECORDED`), and `#[derive(DomainError)]` puts each error's
//! code, HTTP status and hint on the variant. The declaration then uses constants instead of
//! strings, and docs come from the `///` comments. Compare with `bank`, which writes the same
//! things by hand.

use thiserror::Error;
use triad_core::prelude::*;

/// Largest number of entries a ledger accepts.
pub const MAX_ENTRIES: u32 = 3;

/// A running ledger: an entry count and a total.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Ledger {
    /// Number of entries recorded.
    pub entries: u32,
    /// Sum of all entry amounts, in cents.
    pub total_cents: i64,
}

/// Commands accepted by [`Ledger`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
pub enum LedgerCommand {
    /// Record one entry.
    Record {
        /// Free-text memo.
        memo: String,
        /// Signed, non-zero amount in cents.
        amount_cents: i64,
    },
}

/// Events emitted by [`Ledger`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
pub enum LedgerEvent {
    /// An entry was recorded.
    Recorded {
        /// Free-text memo.
        memo: String,
        /// Signed amount in cents.
        amount_cents: i64,
    },
}

/// Domain errors for [`Ledger`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema, DomainError)]
pub enum LedgerError {
    /// Zero-amount entries are meaningless.
    #[error("amount must not be zero")]
    #[triad(
        code = "ledger.zero_amount",
        http = 422,
        hint = "Send a non-zero amount."
    )]
    ZeroAmount,
    /// The ledger is full.
    #[error("ledger already has {MAX_ENTRIES} entries")]
    #[triad(code = "ledger.full", http = 409, hint = "Start a new ledger.")]
    Full,
}

impl Aggregate for Ledger {
    const NAME: &'static str = "Ledger";
    type Id = String;
    type Command = LedgerCommand;
    type Event = LedgerEvent;
    type Error = LedgerError;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &LedgerCommand, _ctx: &Ctx) -> Result<Vec<LedgerEvent>, LedgerError> {
        match command {
            LedgerCommand::Record { memo, amount_cents } => {
                if *amount_cents == 0 {
                    return Err(LedgerError::ZeroAmount);
                }
                if self.entries >= MAX_ENTRIES {
                    return Err(LedgerError::Full);
                }
                Ok(vec![LedgerEvent::Recorded {
                    memo: memo.clone(),
                    amount_cents: *amount_cents,
                }])
            }
        }
    }

    fn evolve(&mut self, event: &LedgerEvent) {
        match event {
            LedgerEvent::Recorded { amount_cents, .. } => {
                self.entries = self.entries.saturating_add(1);
                // Saturating: `evolve` must be total (a panic here would abort replay).
                self.total_cents = self.total_cents.saturating_add(*amount_cents);
            }
        }
    }

    fn declaration() -> Declaration {
        use LedgerCommand as C;
        use LedgerError as Err;
        use LedgerEvent as E;
        Declaration::new()
            .doc("A tiny running ledger, persisted as a state row.")
            .command(
                CommandDecl::new(C::RECORD)
                    .emits([E::RECORDED])
                    .errors([Err::ZERO_AMOUNT, Err::FULL]),
            )
            .command_docs_of::<C>()
            .events_of::<E>()
            .errors_of::<Err>()
    }

    fn invariants() -> Vec<Invariant<Self>> {
        vec![Invariant::new(
            "entries_within_max",
            "A ledger never holds more than the maximum number of entries.",
            |s| s.entries <= MAX_ENTRIES,
        )]
    }
}

fn recorded(amount_cents: i64) -> LedgerEvent {
    LedgerEvent::Recorded {
        memo: "m".into(),
        amount_cents,
    }
}

impl Spec for Ledger {
    fn scenarios() -> Vec<Scenario<Self>> {
        let record = |amount_cents: i64| LedgerCommand::Record {
            memo: "m".into(),
            amount_cents,
        };
        vec![
            Self::scenario("Recording an entry updates the total")
                .given([recorded(5)])
                .when(record(-2))
                .then_events([recorded(-2)])
                .then_state_eq(&Ledger {
                    entries: 2,
                    total_cents: 3,
                }),
            Self::scenario("A zero amount is rejected")
                .when(record(0))
                .then_error(LedgerError::ZERO_AMOUNT),
            Self::scenario("A full ledger rejects further entries")
                .given([recorded(1), recorded(1), recorded(1)])
                .when(record(1))
                .then_error(LedgerError::FULL),
        ]
    }
}

/// Everything registered in this application. The ledger is **state-stored**.
pub fn app() -> App {
    App::new("ledger")
        .runner("cargo run -q -p ledger-triad --")
        .aggregate::<Ledger>(Persistence::StateStored)
}
