//! `Order`: placed from a checked-out cart, then paid or cancelled, then shipped and delivered.
//! The stream id is the order id minted at checkout; `Payment` uses the same id.

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

use crate::access;
use crate::shared::{Delivery, Line};

/// Where an order is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum OrderStatus {
    /// Not placed yet.
    #[default]
    New,
    /// Placed; waiting for payment.
    Placed,
    /// Paid; being packed.
    Paid,
    /// Handed to the carrier.
    Shipped,
    /// Arrived.
    Delivered,
    /// Payment failed or the order was cancelled.
    Cancelled,
}

impl OrderStatus {
    /// Words for a badge.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            OrderStatus::New => "New",
            OrderStatus::Placed => "Awaiting payment",
            OrderStatus::Paid => "Paid",
            OrderStatus::Shipped => "Shipped",
            OrderStatus::Delivered => "Delivered",
            OrderStatus::Cancelled => "Cancelled",
        }
    }
}

/// An order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Order {
    /// Where it is.
    pub status: OrderStatus,
    /// The cart it came from.
    pub cart_id: String,
    /// Customer.
    pub customer_id: String,
    /// Customer name.
    pub name: String,
    /// Customer email.
    pub email: String,
    /// Customer city.
    pub city: String,
    /// Lines.
    pub lines: Vec<Line>,
    /// Total charged, in cents.
    pub total_cents: u64,
}

/// Errors from [`Order`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum OrderError {
    /// `Place` on an order that exists.
    #[error("this order was already placed")]
    AlreadyPlaced,
    /// The step does not fit where the order is.
    #[error("the order cannot do that now")]
    WrongStatus,
    /// A carrier name is required to ship.
    #[error("name the carrier")]
    MissingCarrier,
    /// The caller's role cannot ship or deliver.
    #[error("your role cannot do that")]
    Forbidden,
}

impl DomainError for OrderError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyPlaced => "order.already_placed",
            Self::WrongStatus => "order.wrong_status",
            Self::MissingCarrier => "order.missing_carrier",
            Self::Forbidden => "order.forbidden",
        }
    }
}

/// The order was placed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    /// The cart it came from.
    pub cart_id: String,
    /// Customer.
    pub customer_id: String,
    /// Full name.
    pub name: String,
    /// Email.
    pub email: String,
    /// Street address.
    pub address: String,
    /// City.
    pub city: String,
    /// Postal code.
    pub postal_code: String,
    /// Delivery choice.
    pub delivery: Delivery,
    /// Lines.
    pub lines: Vec<Line>,
    /// Sum of lines, in cents.
    pub subtotal_cents: u64,
    /// Shipping, in cents.
    pub shipping_cents: u64,
    /// Card's last four digits, for payment.
    pub card_last4: String,
    /// When.
    pub at_ms: i64,
}

/// Payment went through. Carries what the next steps need.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Paid {
    /// The cart to clear.
    pub cart_id: String,
    /// Customer to credit.
    pub customer_id: String,
    /// Customer name, for the CRM.
    pub name: String,
    /// Customer email, for the CRM.
    pub email: String,
    /// Customer city, for the CRM.
    pub city: String,
    /// Lines to commit.
    pub lines: Vec<Line>,
    /// Total, in cents.
    pub total_cents: u64,
    /// When.
    pub at_ms: i64,
}

/// The order was cancelled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cancelled {
    /// The cart to reopen, or to release.
    pub cart_id: String,
    /// Why.
    pub reason: String,
    /// Reopen the cart so the shopper can retry. A timeout sets this false and the stock is released.
    pub retry: bool,
    /// Lines to release when `retry` is false.
    pub lines: Vec<Line>,
    /// When.
    pub at_ms: i64,
}

/// Handed to the carrier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Shipped {
    /// Carrier.
    pub carrier: String,
    /// When.
    pub at_ms: i64,
}

/// Arrived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Delivered {
    /// When.
    pub at_ms: i64,
}

triad_core::events! {
    /// Events of [`Order`].
    pub enum OrderEvent for Order {
        /// The order was placed.
        Placed,
        /// Payment went through.
        Paid,
        /// The order was cancelled.
        Cancelled,
        /// Handed to the carrier.
        Shipped,
        /// Arrived.
        Delivered,
    }
}

/// Place the order. Sent by the checkout process when a cart checks out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Place {
    /// The cart it came from.
    pub cart_id: String,
    /// Customer.
    pub customer_id: String,
    /// Full name.
    pub name: String,
    /// Email.
    pub email: String,
    /// Street address.
    pub address: String,
    /// City.
    pub city: String,
    /// Postal code.
    pub postal_code: String,
    /// Delivery choice.
    pub delivery: Delivery,
    /// Lines.
    pub lines: Vec<Line>,
    /// Sum of lines, in cents.
    pub subtotal_cents: u64,
    /// Shipping, in cents.
    pub shipping_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
}

/// Mark the order paid. Sent when its payment is authorized.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MarkPaid {}

/// Cancel the order. Sent when its payment is declined.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cancel {
    /// Why.
    pub reason: String,
    /// Reopen the cart for another card. False releases the stock and drops the cart.
    pub retry: bool,
}

/// Hand the order to a carrier (back office).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Ship {
    /// Carrier.
    pub carrier: String,
}

/// Record that the order arrived (back office).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Deliver {}

triad_core::commands! {
    /// Commands of [`Order`].
    pub enum OrderCommand for Order {
        /// Place the order.
        Place,
        /// Mark the order paid.
        MarkPaid,
        /// Cancel the order.
        Cancel,
        /// Hand the order to a carrier.
        Ship,
        /// Record that the order arrived.
        Deliver,
    }
}

impl Aggregate for Order {
    const NAME: &'static str = "Order";
    type Id = String;
    type Event = OrderEvent;
    type Error = OrderError;

    fn initial() -> Self {
        Self::default()
    }
}

fn line() -> Line {
    Line {
        sku: "DOG-1".into(),
        name: "Salmon kibble".into(),
        unit_cents: 6_499,
        qty: 1,
    }
}

/// A place command for scenarios and tests.
#[must_use]
pub fn sample_place() -> Place {
    Place {
        cart_id: "cart_1".into(),
        customer_id: "cus_1".into(),
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        address: "1180 Commercial Dr".into(),
        city: "Vancouver".into(),
        postal_code: "V5L 3X2".into(),
        delivery: Delivery::Standard,
        lines: vec![line()],
        subtotal_cents: 6_499,
        shipping_cents: 0,
        card_last4: "4242".into(),
    }
}

/// The `Paid` event for the sample order, with `lines` and `total_cents`.
#[must_use]
pub fn sample_paid(lines: Vec<Line>, total_cents: u64, at_ms: i64) -> Paid {
    Paid {
        cart_id: "cart_1".into(),
        customer_id: "cus_1".into(),
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        city: "Vancouver".into(),
        lines,
        total_cents,
        at_ms,
    }
}

/// The `Placed` event for a place command.
#[must_use]
pub fn placed_from(p: &Place, at_ms: i64) -> Placed {
    Placed {
        cart_id: p.cart_id.clone(),
        customer_id: p.customer_id.clone(),
        name: p.name.clone(),
        email: p.email.clone(),
        address: p.address.clone(),
        city: p.city.clone(),
        postal_code: p.postal_code.clone(),
        delivery: p.delivery,
        lines: p.lines.clone(),
        subtotal_cents: p.subtotal_cents,
        shipping_cents: p.shipping_cents,
        card_last4: p.card_last4.clone(),
        at_ms,
    }
}

fn placed() -> OrderEvent {
    placed_from(&sample_place(), 1).into()
}

fn paid() -> OrderEvent {
    Paid {
        cart_id: "cart_1".into(),
        customer_id: "cus_1".into(),
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        city: "Vancouver".into(),
        lines: vec![line()],
        total_cents: 6_499,
        at_ms: 2,
    }
    .into()
}

fn place() -> Command<Order, Place> {
    command::<Order>("Place")
        .summary("Place the order")
        .description("Records the order from a checked-out cart; payment is next.")
        .input::<Place>()
        .emits::<Placed>()
        .rejects(OrderError::AlreadyPlaced, 409, "The order exists.")
        .decide_with_ctx(|order, input, ctx| {
            if order.status != OrderStatus::New {
                return Err(OrderError::AlreadyPlaced);
            }
            Ok(placed_from(input, ctx.now_ms))
        })
        .behaviors(|scenario| {
            vec![
                scenario("Place an order")
                    .at(1_000)
                    .when(sample_place())
                    .then("command emits Placed")
                    .and("event has at_ms 1000")
                    .and(r#"state has status "Placed""#)
                    .and("state has total_cents 6499"),
                scenario("Placing twice is rejected")
                    .given_events([placed()])
                    .when(sample_place())
                    .then("command is rejected with already_placed"),
            ]
        })
}

fn mark_paid() -> Command<Order, MarkPaid> {
    command::<Order>("MarkPaid")
        .summary("Mark paid")
        .description("Payment was authorized: stock is committed, the cart cleared and the customer credited.")
        .input::<MarkPaid>()
        .emits::<Paid>()
        .rejects(OrderError::WrongStatus, 409, "Only a placed order is paid.")
        .decide_with_ctx(|order, _input, ctx| {
            if order.status != OrderStatus::Placed {
                return Err(OrderError::WrongStatus);
            }
            Ok(Paid { cart_id: order.cart_id.clone(), customer_id: order.customer_id.clone(), name: order.name.clone(), email: order.email.clone(), city: order.city.clone(), lines: order.lines.clone(), total_cents: order.total_cents, at_ms: ctx.now_ms })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Mark a placed order paid")
                    .given_events([placed()])
                    .when(MarkPaid {})
                    .then("command emits Paid")
                    .and(r#"event has cart_id "cart_1""#)
                    .and(r#"state has status "Paid""#),
                scenario("Paying twice is rejected")
                    .given_events([placed(), paid()])
                    .when(MarkPaid {})
                    .then("command is rejected with wrong_status"),
            ]
        })
}

fn cancel() -> Command<Order, Cancel> {
    command::<Order>("Cancel")
        .summary("Cancel")
        .description("Cancels an order that has not shipped. A decline reopens the cart; a timeout releases the stock.")
        .input::<Cancel>()
        .emits::<Cancelled>()
        .rejects(
            OrderError::WrongStatus,
            409,
            "A shipped or cancelled order cannot be cancelled.",
        )
        .decide_with_ctx(|order, input, ctx| {
            if !matches!(order.status, OrderStatus::Placed | OrderStatus::Paid) {
                return Err(OrderError::WrongStatus);
            }
            Ok(Cancelled {
                cart_id: order.cart_id.clone(),
                reason: input.reason.clone(),
                retry: input.retry,
                lines: order.lines.clone(),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Cancel after a declined card reopens the cart")
                    .given_events([placed()])
                    .when(Cancel { reason: "Card declined".into(), retry: true })
                    .then("command emits Cancelled")
                    .and("event has retry true")
                    .and(r#"state has status "Cancelled""#),
                scenario("Cancel after a timeout does not retry")
                    .given_events([placed()])
                    .when(Cancel { reason: "Timed out".into(), retry: false })
                    .then("command emits Cancelled")
                    .and("event has retry false"),
                scenario("Cancelling an order that was never placed is rejected")
                    .when(Cancel { reason: "Card declined".into(), retry: true })
                    .then("command is rejected with wrong_status"),
            ]
        })
}

fn ship() -> Command<Order, Ship> {
    command::<Order>("Ship")
        .summary("Ship")
        .description("Hands a paid order to a carrier.")
        .input::<Ship>()
        .emits::<Shipped>()
        .rejects(OrderError::WrongStatus, 409, "Only a paid order ships.")
        .rejects(OrderError::MissingCarrier, 422, "Name the carrier.")
        .rejects(OrderError::Forbidden, 403, "Only admin or ops can ship.")
        .decide_with_ctx(|order, input, ctx| {
            if !access::permits(ctx, &["admin", "ops"]) {
                return Err(OrderError::Forbidden);
            }
            if order.status != OrderStatus::Paid {
                return Err(OrderError::WrongStatus);
            }
            if input.carrier.trim().is_empty() {
                return Err(OrderError::MissingCarrier);
            }
            Ok(Shipped {
                carrier: input.carrier.trim().to_owned(),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("An admin ships a paid order")
                    .given_events([placed(), paid()])
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .when(Ship {
                        carrier: "Canada Post".into(),
                    })
                    .then("command emits Shipped")
                    .and(r#"state has status "Shipped""#),
                scenario("Support cannot ship")
                    .given_events([placed(), paid()])
                    .as_tenant("support")
                    .as_actor("Jules Park")
                    .when(Ship {
                        carrier: "Canada Post".into(),
                    })
                    .then("command is rejected with forbidden"),
                scenario("Shipping an unpaid order is rejected")
                    .given_events([placed()])
                    .as_tenant("ops")
                    .when(Ship {
                        carrier: "Canada Post".into(),
                    })
                    .then("command is rejected with wrong_status"),
                scenario("Shipping without a carrier is rejected")
                    .given_events([placed(), paid()])
                    .as_tenant("ops")
                    .when(Ship {
                        carrier: " ".into(),
                    })
                    .then("command is rejected with missing_carrier"),
            ]
        })
}

fn deliver() -> Command<Order, Deliver> {
    command::<Order>("Deliver")
        .summary("Deliver")
        .description("Records that a shipped order arrived.")
        .input::<Deliver>()
        .emits::<Delivered>()
        .rejects(
            OrderError::WrongStatus,
            409,
            "Only a shipped order is delivered.",
        )
        .rejects(
            OrderError::Forbidden,
            403,
            "Only admin or ops can record delivery.",
        )
        .decide_with_ctx(|order, _input, ctx| {
            if !access::permits(ctx, &["admin", "ops"]) {
                return Err(OrderError::Forbidden);
            }
            if order.status != OrderStatus::Shipped {
                return Err(OrderError::WrongStatus);
            }
            Ok(Delivered { at_ms: ctx.now_ms })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Ops delivers a shipped order")
                    .given_events([
                        placed(),
                        paid(),
                        Shipped {
                            carrier: "Canada Post".into(),
                            at_ms: 3,
                        }
                        .into(),
                    ])
                    .as_tenant("ops")
                    .as_actor("Riley Chen")
                    .when(Deliver {})
                    .then("command emits Delivered")
                    .and(r#"state has status "Delivered""#),
                scenario("Support cannot record delivery")
                    .given_events([
                        placed(),
                        paid(),
                        Shipped {
                            carrier: "Canada Post".into(),
                            at_ms: 3,
                        }
                        .into(),
                    ])
                    .as_tenant("support")
                    .when(Deliver {})
                    .then("command is rejected with forbidden"),
                scenario("Delivering an order that has not shipped is rejected")
                    .given_events([placed(), paid()])
                    .as_tenant("admin")
                    .when(Deliver {})
                    .then("command is rejected with wrong_status"),
            ]
        })
}

/// The order block.
pub fn order() -> AggregateBlock<Order> {
    aggregate::<Order>()
        .doc("An order: placed from a cart, paid or cancelled, shipped, delivered.")
        .evolve(|order, event| match event {
            OrderEvent::Placed(e) => {
                order.status = OrderStatus::Placed;
                order.cart_id.clone_from(&e.cart_id);
                order.customer_id.clone_from(&e.customer_id);
                order.name.clone_from(&e.name);
                order.email.clone_from(&e.email);
                order.city.clone_from(&e.city);
                order.lines.clone_from(&e.lines);
                order.total_cents = e.subtotal_cents + e.shipping_cents;
            }
            OrderEvent::Paid(_) => order.status = OrderStatus::Paid,
            OrderEvent::Cancelled(_) => order.status = OrderStatus::Cancelled,
            OrderEvent::Shipped(_) => order.status = OrderStatus::Shipped,
            OrderEvent::Delivered(_) => order.status = OrderStatus::Delivered,
        })
        .invariant(
            "placed_orders_have_lines",
            "Every placed order has at least one line.",
            |o| o.status == OrderStatus::New || !o.lines.is_empty(),
        )
        .command(place())
        .command(mark_paid())
        .command(cancel())
        .command(ship())
        .command(deliver())
}

triad_core::bind_aggregate!(Order, OrderCommand, order);
