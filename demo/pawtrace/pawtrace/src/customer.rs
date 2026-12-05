//! `Customer`: who bought what, and the notes the shop keeps about them. The stream id is the
//! customer id from the shopper's cookie; the record starts with the first purchase.

use std::collections::BTreeSet;

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

/// Longest note.
pub const MAX_NOTE: usize = 2_000;

/// A customer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Customer {
    /// Has bought at least once.
    pub known: bool,
    /// Orders already credited, so a retried credit is refused.
    pub orders: BTreeSet<String>,
    /// Lifetime spend, in cents.
    pub spent_cents: u64,
    /// Notes kept.
    pub notes: u32,
}

/// Errors from [`Customer`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum CustomerError {
    /// The order was already credited.
    #[error("this order was already recorded")]
    AlreadyRecorded,
    /// No purchase yet, so no record to note on.
    #[error("no customer with that id")]
    Unknown,
    /// Blank or too long.
    #[error("write a note of up to 2,000 characters")]
    InvalidNote,
}

impl DomainError for CustomerError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyRecorded => "customer.already_recorded",
            Self::Unknown => "customer.unknown",
            Self::InvalidNote => "customer.invalid_note",
        }
    }
}

/// A paid order was credited to the customer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PurchaseRecorded {
    /// Order.
    pub order_id: String,
    /// Name given at checkout.
    pub name: String,
    /// Email given at checkout.
    pub email: String,
    /// City given at checkout.
    pub city: String,
    /// Total, in cents.
    pub total_cents: u64,
    /// When.
    pub at_ms: i64,
}

/// Someone at the shop wrote a note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAdded {
    /// The note.
    pub body: String,
    /// Who wrote it.
    pub author: String,
    /// When.
    pub at_ms: i64,
}

triad_core::events! {
    /// Events of [`Customer`].
    pub enum CustomerEvent for Customer {
        /// A paid order was credited.
        PurchaseRecorded,
        /// Someone at the shop wrote a note.
        NoteAdded,
    }
}

/// Credit a paid order. Sent by the checkout process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordPurchase {
    /// Order.
    pub order_id: String,
    /// Name given at checkout.
    pub name: String,
    /// Email given at checkout.
    pub email: String,
    /// City given at checkout.
    pub city: String,
    /// Total, in cents.
    pub total_cents: u64,
}

/// Write a note on the customer's record (back office).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AddNote {
    /// The note.
    pub body: String,
}

triad_core::commands! {
    /// Commands of [`Customer`].
    pub enum CustomerCommand for Customer {
        /// Credit a paid order.
        RecordPurchase,
        /// Write a note.
        AddNote,
    }
}

impl Aggregate for Customer {
    const NAME: &'static str = "Customer";
    type Id = String;
    type Event = CustomerEvent;
    type Error = CustomerError;

    fn initial() -> Self {
        Self::default()
    }
}

fn purchase(order_id: &str) -> RecordPurchase {
    RecordPurchase {
        order_id: order_id.into(),
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        city: "Vancouver".into(),
        total_cents: 6_499,
    }
}

fn recorded(order_id: &str) -> CustomerEvent {
    let p = purchase(order_id);
    PurchaseRecorded {
        order_id: p.order_id,
        name: p.name,
        email: p.email,
        city: p.city,
        total_cents: p.total_cents,
        at_ms: 1,
    }
    .into()
}

fn record_purchase() -> Command<Customer, RecordPurchase> {
    command::<Customer>("RecordPurchase")
        .summary("Credit a purchase")
        .description("Adds a paid order to the customer's history and lifetime spend; the first one creates the record.")
        .input::<RecordPurchase>()
        .emits::<PurchaseRecorded>()
        .rejects(CustomerError::AlreadyRecorded, 409, "The order is already on the record.")
        .decide_with_ctx(|customer, input, ctx| {
            if customer.orders.contains(&input.order_id) {
                return Err(CustomerError::AlreadyRecorded);
            }
            Ok(PurchaseRecorded {
                order_id: input.order_id.clone(),
                name: input.name.clone(),
                email: input.email.clone(),
                city: input.city.clone(),
                total_cents: input.total_cents,
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("The first purchase creates the record")
                    .when(purchase("ord_1"))
                    .then("command emits PurchaseRecorded")
                    .and("state has known true")
                    .and("state has spent_cents 6499"),
                scenario("Crediting the same order twice is rejected")
                    .given_events([recorded("ord_1")])
                    .when(purchase("ord_1"))
                    .then("command is rejected with already_recorded"),
            ]
        })
}

fn add_note() -> Command<Customer, AddNote> {
    command::<Customer>("AddNote")
        .summary("Add a note")
        .description("Keeps a note on the record, signed by the actor.")
        .input::<AddNote>()
        .emits::<NoteAdded>()
        .rejects(
            CustomerError::Unknown,
            404,
            "Notes go on customers who have bought.",
        )
        .rejects(
            CustomerError::InvalidNote,
            422,
            "Send 1 to 2000 characters.",
        )
        .decide_with_ctx(|customer, input, ctx| {
            if !customer.known {
                return Err(CustomerError::Unknown);
            }
            let body = input.body.trim();
            if body.is_empty() || body.chars().count() > MAX_NOTE {
                return Err(CustomerError::InvalidNote);
            }
            Ok(NoteAdded {
                body: body.to_owned(),
                author: ctx.actor.clone().unwrap_or_else(|| "Store admin".into()),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Add a note, signed by the actor")
                    .given_events([recorded("ord_1")])
                    .as_actor("Sam")
                    .when(AddNote {
                        body: " Prefers grain-free. ".into(),
                    })
                    .then("command emits NoteAdded")
                    .and(r#"event has body "Prefers grain-free.""#)
                    .and(r#"event has author "Sam""#),
                scenario("A note on an unknown customer is rejected")
                    .when(AddNote {
                        body: "Hello".into(),
                    })
                    .then("command is rejected with unknown"),
                scenario("A blank note is rejected")
                    .given_events([recorded("ord_1")])
                    .when(AddNote { body: "   ".into() })
                    .then("command is rejected with invalid_note"),
            ]
        })
}

/// The customer block.
pub fn customer() -> AggregateBlock<Customer> {
    aggregate::<Customer>()
        .doc("A customer: purchases credited at payment, and the shop's notes.")
        .evolve(|customer, event| match event {
            CustomerEvent::PurchaseRecorded(e) => {
                customer.known = true;
                customer.orders.insert(e.order_id.clone());
                customer.spent_cents = customer.spent_cents.saturating_add(e.total_cents);
            }
            CustomerEvent::NoteAdded(_) => customer.notes += 1,
        })
        .command(record_purchase())
        .command(add_note())
}

triad_core::bind_aggregate!(Customer, CustomerCommand, customer);
