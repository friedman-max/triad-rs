//! `Payment`: one card authorization for one order. The stream id is the order id.
//!
//! The card provider is faked in the rule itself: the test card ending in 0002 is declined,
//! every other valid card is approved. A real provider would be called by the process driver
//! and its answer sent in as the command.

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

/// The last four digits of the test card that is always declined (4000 0000 0000 0002).
pub const DECLINED_LAST4: &str = "0002";

/// Where a payment is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum PaymentStatus {
    /// Not tried.
    #[default]
    New,
    /// Approved.
    Authorized,
    /// Refused by the card provider.
    Declined,
}

/// A card payment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Payment {
    /// Where it is.
    pub status: PaymentStatus,
    /// Amount in cents.
    pub amount_cents: u64,
}

/// Errors from [`Payment`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum PaymentError {
    /// A second authorization for one order.
    #[error("this order's payment was already processed")]
    AlreadyProcessed,
    /// Amount of zero.
    #[error("nothing to charge")]
    NothingToCharge,
}

impl DomainError for PaymentError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyProcessed => "payment.already_processed",
            Self::NothingToCharge => "payment.nothing_to_charge",
        }
    }
}

/// The card was approved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Authorized {
    /// Amount in cents.
    pub amount_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
    /// When.
    pub at_ms: i64,
}

/// The card was refused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Declined {
    /// Amount in cents.
    pub amount_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
    /// The provider's reason.
    pub reason: String,
    /// When.
    pub at_ms: i64,
}

triad_core::events! {
    /// Events of [`Payment`].
    pub enum PaymentEvent for Payment {
        /// The card was approved.
        Authorized,
        /// The card was refused.
        Declined,
    }
}

/// Authorize the card for the order total. Sent when an order is placed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Authorize {
    /// Amount in cents.
    pub amount_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
}

triad_core::commands! {
    /// Commands of [`Payment`].
    pub enum PaymentCommand for Payment {
        /// Authorize the card.
        Authorize,
    }
}

impl Aggregate for Payment {
    const NAME: &'static str = "Payment";
    type Id = String;
    type Event = PaymentEvent;
    type Error = PaymentError;

    fn initial() -> Self {
        Self::default()
    }
}

fn authorize() -> Command<Payment, Authorize> {
    command::<Payment>("Authorize")
        .summary("Authorize the card")
        .description("Approves or declines the card for the order total. The test card ending in 0002 is declined.")
        .input::<Authorize>()
        .emits::<Authorized>()
        .emits::<Declined>()
        .rejects(PaymentError::AlreadyProcessed, 409, "One authorization per order.")
        .rejects(PaymentError::NothingToCharge, 422, "Send an amount above zero.")
        // region: tour-authorize
        .decide_with_ctx(|payment, input, ctx| {
            if payment.status != PaymentStatus::New {
                return Err(PaymentError::AlreadyProcessed);
            }
            if input.amount_cents == 0 {
                return Err(PaymentError::NothingToCharge);
            }
            Ok(vec![if input.card_last4 == DECLINED_LAST4 {
                Declined { amount_cents: input.amount_cents, card_last4: input.card_last4.clone(), reason: "The card was declined by the issuer.".into(), at_ms: ctx.now_ms }.into()
            } else {
                Authorized { amount_cents: input.amount_cents, card_last4: input.card_last4.clone(), at_ms: ctx.now_ms }.into()
            }])
        })
        // endregion
        .behaviors(|scenario| {
            vec![
                scenario("A good card is authorized")
                    .when(Authorize { amount_cents: 6_499, card_last4: "4242".into() })
                    .then("command emits Authorized")
                    .and(r#"state has status "Authorized""#),
                scenario("The test card ending in 0002 is declined")
                    .when(Authorize { amount_cents: 6_499, card_last4: DECLINED_LAST4.into() })
                    .then("command emits Declined")
                    .and(r#"state has status "Declined""#),
                scenario("A second authorization is rejected")
                    .given_events([Authorized { amount_cents: 6_499, card_last4: "4242".into(), at_ms: 1 }.into()])
                    .when(Authorize { amount_cents: 6_499, card_last4: "4242".into() })
                    .then("command is rejected with already_processed"),
                scenario("Charging nothing is rejected")
                    .when(Authorize { amount_cents: 0, card_last4: "4242".into() })
                    .then("command is rejected with nothing_to_charge"),
            ]
        })
}

/// The payment block.
pub fn payment() -> AggregateBlock<Payment> {
    aggregate::<Payment>()
        .doc("A card authorization for one order.")
        .evolve(|payment, event| match event {
            PaymentEvent::Authorized(e) => {
                payment.status = PaymentStatus::Authorized;
                payment.amount_cents = e.amount_cents;
            }
            PaymentEvent::Declined(e) => {
                payment.status = PaymentStatus::Declined;
                payment.amount_cents = e.amount_cents;
            }
        })
        .command(authorize())
}

triad_core::bind_aggregate!(Payment, PaymentCommand, payment);
