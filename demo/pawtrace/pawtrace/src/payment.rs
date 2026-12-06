//! `Payment`: one card charge for one order. The stream id is the order id.
//!
//! `Request` only records that the shop asked. It does not approve or decline. The process
//! driver waits (a configured delay, a fake clock in tests) and then sends `Settle`. The test
//! card ending in 4242 is approved after the delay, 0002 is declined after the delay, and 0003
//! waits until the timeout. Any card that is still open at the timeout becomes `TimedOut`.

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

/// Last four of the card that is always approved after the delay (`4242 4242 4242 4242`).
pub const APPROVED_LAST4: &str = "4242";
/// Last four of the card that is always declined after the delay (`4000 0000 0000 0002`).
pub const DECLINED_LAST4: &str = "0002";
/// Last four of the card that never answers until the timeout (`4000 0000 0000 0003`).
pub const TIMEOUT_LAST4: &str = "0003";

/// Where a payment is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum PaymentStatus {
    /// Not asked.
    #[default]
    New,
    /// Asked; waiting for the delay, a decision or the timeout.
    Requested,
    /// Approved.
    Approved,
    /// Refused by the card provider.
    Declined,
    /// The provider did not answer in time.
    TimedOut,
}

/// A card payment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Payment {
    /// Where it is.
    pub status: PaymentStatus,
    /// Amount in cents.
    pub amount_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
    /// When the shop asked, in ms since the Unix epoch.
    pub requested_at: i64,
}

/// Errors from [`Payment`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum PaymentError {
    /// A second request, or settling before a request.
    #[error("this order's payment was already processed")]
    AlreadyProcessed,
    /// Amount of zero.
    #[error("nothing to charge")]
    NothingToCharge,
    /// `Settle` arrived before the delay, or before the timeout for the timeout card.
    #[error("the card provider has not answered yet")]
    NotReady,
}

impl DomainError for PaymentError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyProcessed => "payment.already_processed",
            Self::NothingToCharge => "payment.nothing_to_charge",
            Self::NotReady => "payment.not_ready",
        }
    }
}

/// The shop asked the provider. No decision yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Requested {
    /// Amount in cents.
    pub amount_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
    /// When.
    pub at_ms: i64,
}

/// The card was approved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Approved {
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

/// The provider did not answer before the timeout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimedOut {
    /// Amount in cents.
    pub amount_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
    /// When.
    pub at_ms: i64,
}

triad_core::events! {
    /// Events of [`Payment`].
    pub enum PaymentEvent for Payment {
        /// The shop asked the provider.
        Requested,
        /// The card was approved.
        Approved,
        /// The card was refused.
        Declined,
        /// The provider did not answer in time.
        TimedOut,
    }
}

/// Ask the provider to charge the card. Sent when an order is placed. Does not decide.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    /// Amount in cents.
    pub amount_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
}

/// Apply the provider's answer once the delay has passed. The driver sends this; `decide`
/// does not sleep and does not draw a random number. `decline_rate_bps` is the chance, in
/// basis points, that a card other than the three test cards is declined. The roll is a
/// deterministic hash of the last four digits, so a scenario pins it by choosing the card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Settle {
    /// How long after the request a normal card may be decided, in ms.
    pub delay_ms: u64,
    /// How long after the request an unanswered charge times out, in ms.
    pub timeout_ms: u64,
    /// Decline rate for other cards, in basis points (0 keeps them, 10_000 declines them).
    pub decline_rate_bps: u32,
}

triad_core::commands! {
    /// Commands of [`Payment`].
    pub enum PaymentCommand for Payment {
        /// Ask the provider.
        Request,
        /// Record the provider's answer.
        Settle,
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

/// What `Settle` would emit, without the clock copied onto the event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settlement {
    /// The delay (or, for the timeout card, the timeout) has not elapsed.
    NotReady,
    /// Approve.
    Approved,
    /// Decline.
    Declined,
    /// The timeout elapsed.
    TimedOut,
}

/// The provider's answer at `now_ms`. Pure: the same inputs always return the same answer.
#[must_use]
pub fn settlement(
    card_last4: &str,
    requested_at: i64,
    now_ms: i64,
    delay_ms: u64,
    timeout_ms: u64,
    decline_rate_bps: u32,
) -> Settlement {
    let elapsed = now_ms.saturating_sub(requested_at);
    let elapsed = u64::try_from(elapsed).unwrap_or(0);
    if elapsed >= timeout_ms {
        return Settlement::TimedOut;
    }
    if card_last4 == TIMEOUT_LAST4 || elapsed < delay_ms {
        return Settlement::NotReady;
    }
    if card_last4 == DECLINED_LAST4
        || (card_last4 != APPROVED_LAST4 && roll(card_last4) < decline_rate_bps.min(10_000))
    {
        Settlement::Declined
    } else {
        Settlement::Approved
    }
}

/// FNV-1a of the last four digits, in `0..10_000`. Other cards use this as their roll.
#[must_use]
pub fn roll(card_last4: &str) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in card_last4.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash % 10_000
}

fn requested(at_ms: i64) -> PaymentEvent {
    Requested {
        amount_cents: 6_499,
        card_last4: APPROVED_LAST4.into(),
        at_ms,
    }
    .into()
}

fn request() -> Command<Payment, Request> {
    command::<Payment>("Request")
        .summary("Request payment")
        .description(
            "Records that the shop asked the card provider. The answer comes later, from Settle.",
        )
        .input::<Request>()
        .emits::<Requested>()
        .rejects(
            PaymentError::AlreadyProcessed,
            409,
            "One request per order.",
        )
        .rejects(
            PaymentError::NothingToCharge,
            422,
            "Send an amount above zero.",
        )
        .decide_with_ctx(|payment, input, ctx| {
            if payment.status != PaymentStatus::New {
                return Err(PaymentError::AlreadyProcessed);
            }
            if input.amount_cents == 0 {
                return Err(PaymentError::NothingToCharge);
            }
            Ok(Requested {
                amount_cents: input.amount_cents,
                card_last4: input.card_last4.clone(),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Asking for payment does not approve or decline")
                    .at(1_000)
                    .when(Request {
                        amount_cents: 6_499,
                        card_last4: APPROVED_LAST4.into(),
                    })
                    .then("command emits Requested")
                    .and(r#"state has status "Requested""#)
                    .and("event has at_ms 1000"),
                scenario("A second request is rejected")
                    .given_events([requested(1_000)])
                    .when(Request {
                        amount_cents: 6_499,
                        card_last4: APPROVED_LAST4.into(),
                    })
                    .then("command is rejected with already_processed"),
                scenario("Charging nothing is rejected")
                    .when(Request {
                        amount_cents: 0,
                        card_last4: APPROVED_LAST4.into(),
                    })
                    .then("command is rejected with nothing_to_charge"),
            ]
        })
}

fn settle_input() -> Settle {
    Settle {
        delay_ms: 1_500,
        timeout_ms: 30_000,
        decline_rate_bps: 0,
    }
}

fn settle() -> Command<Payment, Settle> {
    command::<Payment>("Settle")
        .summary("Settle a payment")
        .description("After the delay, approves 4242, declines 0002, and applies the decline rate to other cards. After the timeout, or for 0003 once the timeout has passed, the charge times out.")
        .input::<Settle>()
        .emits::<Approved>()
        .emits::<Declined>()
        .emits::<TimedOut>()
        .rejects(PaymentError::AlreadyProcessed, 409, "This payment is already settled.")
        .rejects(PaymentError::NotReady, 409, "Wait for the delay, or the timeout.")
        // region: tour-authorize
        .decide_with_ctx(|payment, input, ctx| {
            if payment.status != PaymentStatus::Requested {
                return Err(PaymentError::AlreadyProcessed);
            }
            let answer = settlement(&payment.card_last4, payment.requested_at, ctx.now_ms, input.delay_ms, input.timeout_ms, input.decline_rate_bps);
            Ok(vec![match answer {
                Settlement::NotReady => return Err(PaymentError::NotReady),
                Settlement::Approved => Approved { amount_cents: payment.amount_cents, card_last4: payment.card_last4.clone(), at_ms: ctx.now_ms }.into(),
                Settlement::Declined => Declined { amount_cents: payment.amount_cents, card_last4: payment.card_last4.clone(), reason: "The card was declined by the issuer.".into(), at_ms: ctx.now_ms }.into(),
                Settlement::TimedOut => TimedOut { amount_cents: payment.amount_cents, card_last4: payment.card_last4.clone(), at_ms: ctx.now_ms }.into(),
            }])
        })
        // endregion
        .behaviors(|scenario| {
            vec![
                scenario("A good card is approved after the delay")
                    .given_events([requested(1_000)])
                    .at(2_500)
                    .when(settle_input())
                    .then("command emits Approved")
                    .and(r#"state has status "Approved""#),
                scenario("The test card ending in 0002 is declined after the delay")
                    .given_events([Requested { amount_cents: 6_499, card_last4: DECLINED_LAST4.into(), at_ms: 1_000 }.into()])
                    .at(2_500)
                    .when(settle_input())
                    .then("command emits Declined")
                    .and(r#"state has status "Declined""#),
                scenario("Settling before the delay is rejected")
                    .given_events([requested(1_000)])
                    .at(1_100)
                    .when(settle_input())
                    .then("command is rejected with not_ready"),
                scenario("A payment that exceeds the timeout times out")
                    .given_events([requested(1_000)])
                    .at(31_000)
                    .when(settle_input())
                    .then("command emits TimedOut")
                    .and(r#"state has status "TimedOut""#),
                scenario("The timeout card waits until the timeout")
                    .given_events([Requested { amount_cents: 6_499, card_last4: TIMEOUT_LAST4.into(), at_ms: 1_000 }.into()])
                    .at(2_500)
                    .when(settle_input())
                    .then("command is rejected with not_ready"),
                scenario("The timeout card times out")
                    .given_events([Requested { amount_cents: 6_499, card_last4: TIMEOUT_LAST4.into(), at_ms: 1_000 }.into()])
                    .at(31_000)
                    .when(settle_input())
                    .then("command emits TimedOut"),
                scenario("Settling a payment that was never requested is rejected")
                    .when(settle_input())
                    .then("command is rejected with already_processed"),
                scenario("Settling twice is rejected")
                    .given_events([requested(1_000), Approved { amount_cents: 6_499, card_last4: APPROVED_LAST4.into(), at_ms: 2_500 }.into()])
                    .at(3_000)
                    .when(settle_input())
                    .then("command is rejected with already_processed"),
            ]
        })
}

/// The payment block.
pub fn payment() -> AggregateBlock<Payment> {
    aggregate::<Payment>()
        .doc("A card charge for one order. Requested first, then approved, declined or timed out.")
        .evolve(|payment, event| match event {
            PaymentEvent::Requested(e) => {
                payment.status = PaymentStatus::Requested;
                payment.amount_cents = e.amount_cents;
                payment.card_last4.clone_from(&e.card_last4);
                payment.requested_at = e.at_ms;
            }
            PaymentEvent::Approved(e) => {
                payment.status = PaymentStatus::Approved;
                payment.amount_cents = e.amount_cents;
            }
            PaymentEvent::Declined(e) => {
                payment.status = PaymentStatus::Declined;
                payment.amount_cents = e.amount_cents;
            }
            PaymentEvent::TimedOut(e) => {
                payment.status = PaymentStatus::TimedOut;
                payment.amount_cents = e.amount_cents;
            }
        })
        .command(request())
        .command(settle())
}

triad_core::bind_aggregate!(Payment, PaymentCommand, payment);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_cards_are_deterministic() {
        assert_eq!(
            settlement(APPROVED_LAST4, 0, 1_500, 1_500, 30_000, 10_000),
            Settlement::Approved
        );
        assert_eq!(
            settlement(DECLINED_LAST4, 0, 1_500, 1_500, 30_000, 0),
            Settlement::Declined
        );
        assert_eq!(
            settlement(TIMEOUT_LAST4, 0, 1_500, 1_500, 30_000, 0),
            Settlement::NotReady
        );
        assert_eq!(
            settlement(APPROVED_LAST4, 0, 30_000, 1_500, 30_000, 0),
            Settlement::TimedOut
        );
        assert_eq!(
            settlement("1111", 0, 1_500, 1_500, 30_000, 0),
            Settlement::Approved
        );
        assert_eq!(
            settlement("1111", 0, 1_500, 1_500, 30_000, 10_000),
            Settlement::Declined
        );
    }
}
