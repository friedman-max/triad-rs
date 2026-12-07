//! Read models: one row per stream, folded from events. A row's key is the stream id, so
//! aggregates that share an id fold into one row: `Order` and `Payment` (the order id) make one
//! order row, and every product event makes one catalog row.

use triad_core::blocks::{Projection, projection};
use triad_core::prelude::*;

use crate::cart::{CartEvent, CheckedOut, ItemAdded};
use crate::customer::Registered as CustomerRegistered;
use crate::customer::{AddressRemoved, AddressSaved, ProfileUpdated};
use crate::customer::{CustomerEvent, NoteAdded, PurchaseRecorded};
use crate::follow_up::{Completed, FollowUpEvent, Scheduled};
use crate::order::{
    Cancelled, Delivered, OrderEvent, OrderStatus, Paid, Placed, Shipped, placed_from, sample_place,
};
use crate::payment::{Approved, Declined, PaymentEvent, PaymentStatus, Requested, TimedOut};
use crate::product::{
    AdjustReason, Archived, Committed, Listed, ListingEdited, PriceChanged, ProductEvent, Released,
    ReorderPointChanged, Reserved, Restocked, StockAdjusted,
};
use crate::purchase_order::{
    Drafted, PoCancelled, PoStatus, PurchaseOrderEvent, Received, Submitted,
};
use crate::shared::{Category, Delivery, Line};
use crate::supplier::{Registered, SupplierEvent, TermsUpdated};

/// Movements kept on a catalog row, newest last.
pub const MOVEMENTS_KEPT: usize = 8;

// ------------------------------------------------------------------------------- catalog

/// One stock movement, for the product page and the back office.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Movement {
    /// `Restocked`, `Damage`, `Count`, `Return`, `Reserved`, `Released` or `Sold`.
    pub kind: String,
    /// Units (an adjustment's size, whichever way it went).
    pub qty: u32,
    /// Purchase order, cart, order or adjustment note.
    pub reference: String,
}

/// A product as the shop and the back office show it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CatalogRow {
    /// Name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// Price in cents.
    pub price_cents: u64,
    /// One paragraph.
    pub description: String,
    /// Reorder at or below this many available.
    pub reorder_point: u32,
    /// Usual supplier.
    pub supplier_id: String,
    /// Units in the warehouse.
    pub on_hand: u32,
    /// Units held for carts.
    pub reserved: u32,
    /// Units sold.
    pub sold: u32,
    /// Revenue, in cents.
    pub revenue_cents: u64,
    /// The latest movements, newest last.
    pub movements: Vec<Movement>,
    /// Taken off sale: hidden from the shop, the reorder queue and new carts.
    #[serde(default)]
    pub archived: bool,
    /// Static image paths, the first is the main one.
    #[serde(default)]
    pub images: Vec<String>,
    /// The SKU this one is a variant of.
    #[serde(default)]
    pub variant_of: Option<String>,
}

impl CatalogRow {
    /// Units a cart can still take.
    #[must_use]
    pub fn available(&self) -> u32 {
        self.on_hand.saturating_sub(self.reserved)
    }

    /// At or below the reorder point (never, once archived: it is not reordered).
    #[must_use]
    pub fn low(&self) -> bool {
        !self.archived && self.available() <= self.reorder_point
    }

    /// Listed and on sale: what the shop shows.
    #[must_use]
    pub fn on_sale(&self) -> bool {
        !self.name.is_empty() && !self.archived
    }

    /// The SKU this row's variants group under: its parent, or itself.
    #[must_use]
    pub fn group<'a>(&'a self, sku: &'a str) -> &'a str {
        self.variant_of.as_deref().unwrap_or(sku)
    }

    fn moved(&mut self, kind: &str, qty: u32, reference: &str) {
        self.movements.push(Movement {
            kind: kind.into(),
            qty,
            reference: reference.into(),
        });
        if self.movements.len() > MOVEMENTS_KEPT {
            self.movements.remove(0);
        }
    }
}

fn kibble_listed() -> ProductEvent {
    Listed {
        name: "Trailhead Salmon Kibble 12 kg".into(),
        category: Category::Dog,
        price_cents: 6_499,
        description: "Wild salmon first.".into(),
        reorder_point: 10,
        supplier_id: "sup-northwood".into(),
        ..Listed::default()
    }
    .into()
}

/// One row per product: listing, stock, sales and recent movements.
pub fn catalog_view() -> Projection<CatalogRow> {
    projection::<CatalogRow>("CatalogView")
        .version(2)
        .doc("One row per product: listing, price, stock on hand and held, units sold and revenue.")
        .lifecycle(Lifecycle::Background)
        .on::<Listed, _>(|row, e| {
            row.name.clone_from(&e.name);
            row.category = e.category;
            row.price_cents = e.price_cents;
            row.description.clone_from(&e.description);
            row.reorder_point = e.reorder_point;
            row.supplier_id.clone_from(&e.supplier_id);
            row.images.clone_from(&e.images);
            row.variant_of.clone_from(&e.variant_of);
        })
        .on::<ListingEdited, _>(|row, e| {
            row.name.clone_from(&e.name);
            row.category = e.category;
            row.description.clone_from(&e.description);
            row.supplier_id.clone_from(&e.supplier_id);
            row.images.clone_from(&e.images);
        })
        .on::<Archived, _>(|row, _| row.archived = true)
        .on::<PriceChanged, _>(|row, e| row.price_cents = e.price_cents)
        .on::<ReorderPointChanged, _>(|row, e| row.reorder_point = e.reorder_point)
        .on::<StockAdjusted, _>(|row, e| {
            row.on_hand = e.on_hand_after;
            row.moved(e.reason.as_str(), e.change.unsigned_abs(), &e.note);
        })
        // region: tour-catalog-fold
        .on::<Restocked, _>(|row, e| {
            row.on_hand = row.on_hand.saturating_add(e.qty);
            row.moved("Restocked", e.qty, &e.reference);
        })
        .on::<Reserved, _>(|row, e| {
            row.reserved = row.reserved.saturating_add(e.qty);
            row.moved("Reserved", e.qty, &e.cart_id);
        })
        .on::<Released, _>(|row, e| {
            row.reserved = row.reserved.saturating_sub(e.qty);
            row.moved("Released", e.qty, &e.cart_id);
        })
        .on::<Committed, _>(|row, e| {
            row.reserved = row.reserved.saturating_sub(e.qty);
            row.on_hand = row.on_hand.saturating_sub(e.qty);
            row.sold = row.sold.saturating_add(e.qty);
            row.revenue_cents = row
                .revenue_cents
                .saturating_add(e.unit_cents * u64::from(e.qty));
            row.moved("Sold", e.qty, &e.order_id);
        })
        // endregion
        .behaviors(|scenario| {
            let restocked: ProductEvent = Restocked {
                reference: "opening stock".into(),
                qty: 10,
                ..Restocked::default()
            }
            .into();
            let reserved: ProductEvent = Reserved {
                cart_id: "cart_1".into(),
                qty: 2,
                name: "Kibble".into(),
                unit_cents: 6_499,
            }
            .into();
            vec![
                scenario("a listed product with stock, held and sold")
                    .given::<crate::product::Product>("DOG-1", kibble_listed())
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(PriceChanged {
                            price_cents: 5_999,
                            previous_cents: 6_499,
                            ..PriceChanged::default()
                        }),
                    )
                    .given::<crate::product::Product>("DOG-1", restocked.clone())
                    .given::<crate::product::Product>("DOG-1", reserved.clone())
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(Released {
                            cart_id: "cart_1".into(),
                            qty: 1,
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(Committed {
                            cart_id: "cart_1".into(),
                            order_id: "ord_1".into(),
                            qty: 1,
                            unit_cents: 5_999,
                            ..Committed::default()
                        }),
                    )
                    .then_row(
                        "DOG-1",
                        CatalogRow {
                            name: "Trailhead Salmon Kibble 12 kg".into(),
                            category: Category::Dog,
                            price_cents: 5_999,
                            description: "Wild salmon first.".into(),
                            reorder_point: 10,
                            supplier_id: "sup-northwood".into(),
                            on_hand: 9,
                            reserved: 0,
                            sold: 1,
                            revenue_cents: 5_999,
                            movements: vec![
                                Movement {
                                    kind: "Restocked".into(),
                                    qty: 10,
                                    reference: "opening stock".into(),
                                },
                                Movement {
                                    kind: "Reserved".into(),
                                    qty: 2,
                                    reference: "cart_1".into(),
                                },
                                Movement {
                                    kind: "Released".into(),
                                    qty: 1,
                                    reference: "cart_1".into(),
                                },
                                Movement {
                                    kind: "Sold".into(),
                                    qty: 1,
                                    reference: "ord_1".into(),
                                },
                            ],
                            ..CatalogRow::default()
                        },
                    ),
                scenario("an edited, recounted, re-pointed and archived product")
                    .given::<crate::product::Product>("DOG-1", kibble_listed())
                    .given::<crate::product::Product>("DOG-1", restocked.clone())
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(ListingEdited {
                            name: "Salmon Kibble 12 kg".into(),
                            category: Category::Dog,
                            description: "Now with oats.".into(),
                            supplier_id: "sup-trailhead".into(),
                            images: vec!["/assets/products/DOG-1.webp".into()],
                            ..ListingEdited::default()
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(StockAdjusted {
                            reason: AdjustReason::Damage,
                            change: -2,
                            on_hand_after: 8,
                            note: "torn bags".into(),
                            ..StockAdjusted::default()
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(ReorderPointChanged {
                            reorder_point: 8,
                            previous: 10,
                            ..ReorderPointChanged::default()
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(Archived::default()),
                    )
                    .then_row(
                        "DOG-1",
                        CatalogRow {
                            name: "Salmon Kibble 12 kg".into(),
                            category: Category::Dog,
                            price_cents: 6_499,
                            description: "Now with oats.".into(),
                            reorder_point: 8,
                            supplier_id: "sup-trailhead".into(),
                            on_hand: 8,
                            movements: vec![
                                Movement {
                                    kind: "Restocked".into(),
                                    qty: 10,
                                    reference: "opening stock".into(),
                                },
                                Movement {
                                    kind: "Damage".into(),
                                    qty: 2,
                                    reference: "torn bags".into(),
                                },
                            ],
                            archived: true,
                            images: vec!["/assets/products/DOG-1.webp".into()],
                            ..CatalogRow::default()
                        },
                    ),
            ]
        })
}

triad_core::bind_projection!(CatalogRow, "CatalogView", 2);

// ------------------------------------------------------------------------ product history

/// One change to a product's on-hand stock.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StockEntry {
    /// `Received`, `Damage`, `Count`, `Return` or `Sold`.
    pub kind: String,
    /// Units added (positive) or taken away (negative).
    pub change: i64,
    /// On hand afterwards.
    pub on_hand_after: u32,
    /// Purchase order, delivery note, adjustment note or order.
    pub reference: String,
    /// Who (`ctx.actor`); `checkout` for a sale.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// One price a product has had.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PriceEntry {
    /// Price in cents from this point.
    pub price_cents: u64,
    /// The price before; none for the listing price.
    pub previous_cents: Option<u64>,
    /// Who.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// A product's full stock and price history, oldest first, folded from its events. Cart holds
/// do not change on hand, so they are not here; the catalog row keeps the latest of those.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProductHistory {
    /// On hand after the last entry.
    pub on_hand: u32,
    /// Every change to on hand.
    pub stock: Vec<StockEntry>,
    /// Every price, starting with the listing price.
    pub prices: Vec<PriceEntry>,
}

impl ProductHistory {
    fn stock(&mut self, kind: &str, change: i64, reference: &str, by: &str, at_ms: i64) {
        let after = (i64::from(self.on_hand) + change).clamp(0, i64::from(u32::MAX));
        self.on_hand = u32::try_from(after).unwrap_or(0);
        self.stock.push(StockEntry {
            kind: kind.into(),
            change,
            on_hand_after: self.on_hand,
            reference: reference.into(),
            by: by.into(),
            at_ms,
        });
    }
}

/// One row per product: every on-hand change and every price, with who and when.
pub fn product_history_view() -> Projection<ProductHistory> {
    projection::<ProductHistory>("ProductHistoryView")
        .doc("One row per product: every change to on hand (received, adjusted, sold) and every price, each with who and when.")
        .lifecycle(Lifecycle::Background)
        .on::<Listed, _>(|row, e| {
            row.prices.push(PriceEntry {
                price_cents: e.price_cents,
                previous_cents: None,
                by: e.by.clone(),
                at_ms: e.at_ms,
            });
        })
        .on::<PriceChanged, _>(|row, e| {
            row.prices.push(PriceEntry {
                price_cents: e.price_cents,
                previous_cents: Some(e.previous_cents),
                by: e.by.clone(),
                at_ms: e.at_ms,
            });
        })
        .on::<Restocked, _>(|row, e| {
            row.stock("Received", i64::from(e.qty), &e.reference, &e.by, e.at_ms);
        })
        .on::<StockAdjusted, _>(|row, e| {
            row.stock(e.reason.as_str(), i64::from(e.change), &e.note, &e.by, e.at_ms);
        })
        .on::<Committed, _>(|row, e| {
            row.stock("Sold", -i64::from(e.qty), &e.order_id, "checkout", e.at_ms);
        })
        .behaviors(|scenario| {
            vec![
                scenario("listed, priced twice, received, damaged and sold")
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(Listed {
                            name: "Kibble".into(),
                            price_cents: 6_499,
                            by: "Sam Rivera".into(),
                            at_ms: 1,
                            ..Listed::default()
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(Restocked {
                            reference: "PO-1".into(),
                            qty: 10,
                            by: "Riley Chen".into(),
                            at_ms: 2,
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(PriceChanged {
                            price_cents: 5_999,
                            previous_cents: 6_499,
                            by: "Sam Rivera".into(),
                            at_ms: 3,
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(StockAdjusted {
                            reason: AdjustReason::Damage,
                            change: -1,
                            on_hand_after: 9,
                            note: "torn".into(),
                            by: "Riley Chen".into(),
                            at_ms: 4,
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(Committed {
                            cart_id: "cart_1".into(),
                            order_id: "ord_1".into(),
                            qty: 2,
                            unit_cents: 5_999,
                            at_ms: 5,
                        }),
                    )
                    .then_row(
                        "DOG-1",
                        ProductHistory {
                            on_hand: 7,
                            stock: vec![
                                StockEntry {
                                    kind: "Received".into(),
                                    change: 10,
                                    on_hand_after: 10,
                                    reference: "PO-1".into(),
                                    by: "Riley Chen".into(),
                                    at_ms: 2,
                                },
                                StockEntry {
                                    kind: "Damage".into(),
                                    change: -1,
                                    on_hand_after: 9,
                                    reference: "torn".into(),
                                    by: "Riley Chen".into(),
                                    at_ms: 4,
                                },
                                StockEntry {
                                    kind: "Sold".into(),
                                    change: -2,
                                    on_hand_after: 7,
                                    reference: "ord_1".into(),
                                    by: "checkout".into(),
                                    at_ms: 5,
                                },
                            ],
                            prices: vec![
                                PriceEntry {
                                    price_cents: 6_499,
                                    previous_cents: None,
                                    by: "Sam Rivera".into(),
                                    at_ms: 1,
                                },
                                PriceEntry {
                                    price_cents: 5_999,
                                    previous_cents: Some(6_499),
                                    by: "Sam Rivera".into(),
                                    at_ms: 3,
                                },
                            ],
                        },
                    ),
            ]
        })
}

triad_core::bind_projection!(ProductHistory, "ProductHistoryView", 1);

// --------------------------------------------------------------------------------- order

/// One step of an order's life, for the timeline.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    /// What happened.
    pub label: String,
    /// The event behind it (`Order.Placed`).
    pub event: String,
    /// When.
    pub at_ms: i64,
}

/// An order with its payment, as the customer and the back office see it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OrderRow {
    /// Where it is.
    pub status: OrderStatus,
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
    /// Total, in cents.
    pub total_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
    /// Payment result.
    pub payment: PaymentStatus,
    /// Why it was declined or cancelled.
    pub problem: Option<String>,
    /// Carrier, once shipped.
    pub carrier: Option<String>,
    /// When it was placed.
    pub placed_at: i64,
    /// When it was paid.
    pub paid_at: Option<i64>,
    /// Every step so far.
    pub steps: Vec<Step>,
}

fn step(row: &mut OrderRow, label: &str, event: &str, at_ms: i64) {
    row.steps.push(Step {
        label: label.into(),
        event: event.into(),
        at_ms,
    });
}

/// One row per order: the order and its payment (same stream id).
pub fn order_view() -> Projection<OrderRow> {
    projection::<OrderRow>("OrderView")
        .doc("One row per order: lines, totals, address, payment and every step with its time.")
        .lifecycle(Lifecycle::Background)
        .on::<Placed, _>(|row, e| {
            row.status = OrderStatus::Placed;
            row.cart_id.clone_from(&e.cart_id);
            row.customer_id.clone_from(&e.customer_id);
            row.name.clone_from(&e.name);
            row.email.clone_from(&e.email);
            row.address.clone_from(&e.address);
            row.city.clone_from(&e.city);
            row.postal_code.clone_from(&e.postal_code);
            row.delivery = e.delivery;
            row.lines.clone_from(&e.lines);
            row.subtotal_cents = e.subtotal_cents;
            row.shipping_cents = e.shipping_cents;
            row.total_cents = e.subtotal_cents + e.shipping_cents;
            row.card_last4.clone_from(&e.card_last4);
            row.placed_at = e.at_ms;
            step(row, "Order placed", "Order.Placed", e.at_ms);
        })
        // region: tour-order-fold
        .on::<Requested, _>(|row, e| {
            row.payment = PaymentStatus::Requested;
            step(row, "Awaiting approval", "Payment.Requested", e.at_ms);
        })
        .on::<Approved, _>(|row, e| {
            row.payment = PaymentStatus::Approved;
            step(row, "Card approved", "Payment.Approved", e.at_ms);
        })
        .on::<Declined, _>(|row, e| {
            row.payment = PaymentStatus::Declined;
            row.problem = Some(e.reason.clone());
            step(row, "Card declined", "Payment.Declined", e.at_ms);
        })
        .on::<TimedOut, _>(|row, e| {
            row.payment = PaymentStatus::TimedOut;
            row.problem = Some("The card provider did not answer in time.".into());
            step(row, "Payment timed out", "Payment.TimedOut", e.at_ms);
        })
        .on::<Paid, _>(|row, e| {
            row.status = OrderStatus::Paid;
            row.paid_at = Some(e.at_ms);
            step(row, "Paid", "Order.Paid", e.at_ms);
        })
        .on::<Cancelled, _>(|row, e| {
            row.status = OrderStatus::Cancelled;
            // Keep a specific payment failure; cancellation fills in only a missing reason.
            row.problem.get_or_insert_with(|| e.reason.clone());
            step(
                row,
                if e.retry {
                    "Cancelled, cart reopened"
                } else {
                    "Cancelled, stock released"
                },
                "Order.Cancelled",
                e.at_ms,
            );
        })
        // endregion
        .on::<Shipped, _>(|row, e| {
            row.status = OrderStatus::Shipped;
            row.carrier = Some(e.carrier.clone());
            step(
                row,
                &format!("Shipped with {}", e.carrier),
                "Order.Shipped",
                e.at_ms,
            );
        })
        .on::<Delivered, _>(|row, e| {
            row.status = OrderStatus::Delivered;
            step(row, "Delivered", "Order.Delivered", e.at_ms);
        })
        .behaviors(|scenario| {
            let placed: OrderEvent = placed_from(&sample_place(), 10).into();
            let paid: OrderEvent =
                crate::order::sample_paid(sample_place().lines, 6_499, 12).into();
            let mut expected = order_row_placed();
            expected.status = OrderStatus::Delivered;
            expected.payment = PaymentStatus::Approved;
            expected.paid_at = Some(12);
            expected.carrier = Some("Canada Post".into());
            expected.steps = vec![
                Step {
                    label: "Order placed".into(),
                    event: "Order.Placed".into(),
                    at_ms: 10,
                },
                Step {
                    label: "Card approved".into(),
                    event: "Payment.Approved".into(),
                    at_ms: 11,
                },
                Step {
                    label: "Paid".into(),
                    event: "Order.Paid".into(),
                    at_ms: 12,
                },
                Step {
                    label: "Shipped with Canada Post".into(),
                    event: "Order.Shipped".into(),
                    at_ms: 13,
                },
                Step {
                    label: "Delivered".into(),
                    event: "Order.Delivered".into(),
                    at_ms: 14,
                },
            ];
            let mut declined = order_row_placed();
            declined.status = OrderStatus::Cancelled;
            declined.payment = PaymentStatus::Declined;
            declined.problem = Some("Card issuer declined the charge".into());
            declined.steps = vec![
                Step {
                    label: "Order placed".into(),
                    event: "Order.Placed".into(),
                    at_ms: 10,
                },
                Step {
                    label: "Card declined".into(),
                    event: "Payment.Declined".into(),
                    at_ms: 11,
                },
                Step {
                    label: "Cancelled, cart reopened".into(),
                    event: "Order.Cancelled".into(),
                    at_ms: 12,
                },
            ];
            vec![
                scenario("an order paid, shipped and delivered")
                    .given::<crate::order::Order>("ord_1", placed.clone())
                    .given::<crate::payment::Payment>(
                        "ord_1",
                        PaymentEvent::from(Approved {
                            amount_cents: 6_499,
                            card_last4: "4242".into(),
                            at_ms: 11,
                        }),
                    )
                    .given::<crate::order::Order>("ord_1", paid)
                    .given::<crate::order::Order>(
                        "ord_1",
                        OrderEvent::from(Shipped {
                            carrier: "Canada Post".into(),
                            at_ms: 13,
                        }),
                    )
                    .given::<crate::order::Order>(
                        "ord_1",
                        OrderEvent::from(Delivered { at_ms: 14 }),
                    )
                    .then_row("ord_1", expected),
                scenario("cancellation preserves the specific payment decline reason")
                    .given::<crate::order::Order>("ord_1", placed.clone())
                    .given::<crate::payment::Payment>(
                        "ord_1",
                        PaymentEvent::from(Declined {
                            amount_cents: 6_499,
                            card_last4: "0002".into(),
                            reason: "Card issuer declined the charge".into(),
                            at_ms: 11,
                        }),
                    )
                    .given::<crate::order::Order>(
                        "ord_1",
                        OrderEvent::from(Cancelled {
                            cart_id: "cart_1".into(),
                            reason: "Card declined".into(),
                            retry: true,
                            lines: Vec::new(),
                            at_ms: 12,
                        }),
                    )
                    .then_row("ord_1", declined),
                scenario("cancellation supplies a reason when there is no payment failure")
                    .given::<crate::order::Order>("ord_1", placed.clone())
                    .given::<crate::order::Order>(
                        "ord_1",
                        OrderEvent::from(Cancelled {
                            cart_id: "cart_1".into(),
                            reason: "Customer requested cancellation".into(),
                            retry: false,
                            lines: Vec::new(),
                            at_ms: 11,
                        }),
                    )
                    .then_row("ord_1", {
                        let mut row = order_row_placed();
                        row.status = OrderStatus::Cancelled;
                        row.problem = Some("Customer requested cancellation".into());
                        row.steps.push(Step {
                            label: "Cancelled, stock released".into(),
                            event: "Order.Cancelled".into(),
                            at_ms: 11,
                        });
                        row
                    }),
                scenario("a payment can be awaiting approval or timed out")
                    .given::<crate::order::Order>("ord_2", placed)
                    .given::<crate::payment::Payment>(
                        "ord_2",
                        PaymentEvent::from(Requested {
                            amount_cents: 6_499,
                            card_last4: "0003".into(),
                            at_ms: 11,
                        }),
                    )
                    .given::<crate::payment::Payment>(
                        "ord_2",
                        PaymentEvent::from(TimedOut {
                            amount_cents: 6_499,
                            card_last4: "0003".into(),
                            at_ms: 40,
                        }),
                    )
                    .then_row("ord_2", {
                        let mut row = order_row_placed();
                        row.payment = PaymentStatus::TimedOut;
                        row.problem = Some("The card provider did not answer in time.".into());
                        row.steps.push(Step {
                            label: "Awaiting approval".into(),
                            event: "Payment.Requested".into(),
                            at_ms: 11,
                        });
                        row.steps.push(Step {
                            label: "Payment timed out".into(),
                            event: "Payment.TimedOut".into(),
                            at_ms: 40,
                        });
                        row
                    }),
            ]
        })
}

/// The order row right after the sample order is placed at 10 ms.
#[must_use]
pub fn order_row_placed() -> OrderRow {
    let p = sample_place();
    OrderRow {
        status: OrderStatus::Placed,
        cart_id: p.cart_id,
        customer_id: p.customer_id,
        name: p.name,
        email: p.email,
        address: p.address,
        city: p.city,
        postal_code: p.postal_code,
        delivery: p.delivery,
        lines: p.lines,
        subtotal_cents: p.subtotal_cents,
        shipping_cents: p.shipping_cents,
        total_cents: p.subtotal_cents + p.shipping_cents,
        card_last4: p.card_last4,
        payment: PaymentStatus::New,
        problem: None,
        carrier: None,
        placed_at: 10,
        paid_at: None,
        steps: vec![Step {
            label: "Order placed".into(),
            event: "Order.Placed".into(),
            at_ms: 10,
        }],
    }
}

triad_core::bind_projection!(OrderRow, "OrderView", 1);

// ------------------------------------------------------------------------------ customer

/// A note on a customer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    /// The note.
    pub body: String,
    /// Who wrote it.
    pub author: String,
    /// When.
    pub at_ms: i64,
}

/// A customer as the CRM shows them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CustomerRow {
    /// Name from the latest order.
    pub name: String,
    /// Email from the latest order.
    pub email: String,
    /// City from the latest order.
    pub city: String,
    /// Paid orders.
    pub orders: u32,
    /// Lifetime spend, in cents.
    pub spent_cents: u64,
    /// First paid order.
    pub first_order_at: i64,
    /// Latest paid order.
    pub last_order_at: i64,
    /// Order ids, oldest first.
    pub order_ids: Vec<String>,
    /// Notes, oldest first.
    pub notes: Vec<Note>,
    /// Signed up, not only a guest checkout.
    pub registered: bool,
    /// Phone, possibly empty.
    pub phone: String,
    /// Address book.
    pub addresses: Vec<crate::customer::Address>,
}

/// One row per customer.
pub fn customer_view() -> Projection<CustomerRow> {
    projection::<CustomerRow>("CustomerView")
        .doc("One row per customer: contact details, orders, lifetime spend and notes.")
        .lifecycle(Lifecycle::Background)
        .on::<PurchaseRecorded, _>(|row, e| {
            row.name.clone_from(&e.name);
            row.email.clone_from(&e.email);
            row.city.clone_from(&e.city);
            row.orders += 1;
            row.spent_cents = row.spent_cents.saturating_add(e.total_cents);
            if row.first_order_at == 0 {
                row.first_order_at = e.at_ms;
            }
            row.last_order_at = e.at_ms;
            row.order_ids.push(e.order_id.clone());
        })
        .on::<CustomerRegistered, _>(|row, e| {
            row.registered = true;
            row.name.clone_from(&e.name);
            row.email.clone_from(&e.email);
        })
        .on::<ProfileUpdated, _>(|row, e| {
            row.name.clone_from(&e.name);
            row.email.clone_from(&e.email);
            row.phone.clone_from(&e.phone);
        })
        .on::<AddressSaved, _>(|row, e| {
            if e.address.default {
                for address in &mut row.addresses {
                    address.default = false;
                }
            }
            if let Some(existing) = row.addresses.iter_mut().find(|a| a.id == e.address.id) {
                *existing = e.address.clone();
            } else {
                row.addresses.push(e.address.clone());
            }
        })
        .on::<AddressRemoved, _>(|row, e| {
            row.addresses.retain(|a| a.id != e.address_id);
        })
        .on::<NoteAdded, _>(|row, e| {
            row.notes.push(Note {
                body: e.body.clone(),
                author: e.author.clone(),
                at_ms: e.at_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("two purchases and a note")
                    .given::<crate::customer::Customer>(
                        "cus_1",
                        CustomerEvent::from(PurchaseRecorded {
                            order_id: "ord_1".into(),
                            name: "Maya Chen".into(),
                            email: "maya@example.com".into(),
                            city: "Vancouver".into(),
                            total_cents: 6_499,
                            at_ms: 10,
                        }),
                    )
                    .given::<crate::customer::Customer>(
                        "cus_1",
                        CustomerEvent::from(PurchaseRecorded {
                            order_id: "ord_2".into(),
                            name: "Maya Chen".into(),
                            email: "maya@example.com".into(),
                            city: "Burnaby".into(),
                            total_cents: 1_000,
                            at_ms: 20,
                        }),
                    )
                    .given::<crate::customer::Customer>(
                        "cus_1",
                        CustomerEvent::from(NoteAdded {
                            body: "Prefers grain-free".into(),
                            author: "Sam".into(),
                            at_ms: 30,
                        }),
                    )
                    .then_row(
                        "cus_1",
                        CustomerRow {
                            name: "Maya Chen".into(),
                            email: "maya@example.com".into(),
                            city: "Burnaby".into(),
                            orders: 2,
                            spent_cents: 7_499,
                            first_order_at: 10,
                            last_order_at: 20,
                            order_ids: vec!["ord_1".into(), "ord_2".into()],
                            notes: vec![Note {
                                body: "Prefers grain-free".into(),
                                author: "Sam".into(),
                                at_ms: 30,
                            }],
                            registered: false,
                            phone: String::new(),
                            addresses: vec![],
                        },
                    ),
                scenario("a profile and an address")
                    .given::<crate::customer::Customer>(
                        "cus_9",
                        CustomerEvent::from(CustomerRegistered {
                            name: "Ada".into(),
                            email: "ada@example.com".into(),
                            at_ms: 1,
                        }),
                    )
                    .given::<crate::customer::Customer>(
                        "cus_9",
                        CustomerEvent::from(ProfileUpdated {
                            name: "Ada Lovelace".into(),
                            email: "ada@example.com".into(),
                            phone: "604".into(),
                        }),
                    )
                    .given::<crate::customer::Customer>(
                        "cus_9",
                        CustomerEvent::from(AddressSaved {
                            address: crate::customer::Address {
                                id: "addr_1".into(),
                                label: "Home".into(),
                                line: "1 Main".into(),
                                city: "Vancouver".into(),
                                postal_code: "V5K 0A1".into(),
                                default: true,
                            },
                        }),
                    )
                    .given::<crate::customer::Customer>(
                        "cus_9",
                        CustomerEvent::from(AddressRemoved {
                            address_id: "addr_1".into(),
                        }),
                    )
                    .then_row(
                        "cus_9",
                        CustomerRow {
                            name: "Ada Lovelace".into(),
                            email: "ada@example.com".into(),
                            registered: true,
                            phone: "604".into(),
                            ..CustomerRow::default()
                        },
                    ),
            ]
        })
}

triad_core::bind_projection!(CustomerRow, "CustomerView", 1);

// ----------------------------------------------------------------------------- follow-up

/// A follow-up as the CRM lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FollowUpRow {
    /// Customer.
    pub customer_id: String,
    /// Due date, `YYYY-MM-DD`.
    pub due_on: String,
    /// What to do.
    pub note: String,
    /// Who scheduled it.
    pub owner: String,
    /// Done.
    pub done: bool,
    /// What happened.
    pub outcome: String,
}

/// One row per follow-up.
pub fn follow_up_view() -> Projection<FollowUpRow> {
    projection::<FollowUpRow>("FollowUpView")
        .doc("One row per follow-up: customer, due date, note and outcome.")
        .lifecycle(Lifecycle::Background)
        .on::<Scheduled, _>(|row, e| {
            row.customer_id.clone_from(&e.customer_id);
            row.due_on.clone_from(&e.due_on);
            row.note.clone_from(&e.note);
            row.owner.clone_from(&e.owner);
        })
        .on::<Completed, _>(|row, e| {
            row.done = true;
            row.outcome.clone_from(&e.outcome);
        })
        .behaviors(|scenario| {
            vec![
                scenario("a follow-up scheduled and done")
                    .given::<crate::follow_up::FollowUp>(
                        "fu_1",
                        FollowUpEvent::from(Scheduled {
                            customer_id: "cus_1".into(),
                            due_on: "2026-12-12".into(),
                            note: "Call".into(),
                            owner: "Sam".into(),
                        }),
                    )
                    .given::<crate::follow_up::FollowUp>(
                        "fu_1",
                        FollowUpEvent::from(Completed {
                            outcome: "Happy".into(),
                            at_ms: 1,
                        }),
                    )
                    .then_row(
                        "fu_1",
                        FollowUpRow {
                            customer_id: "cus_1".into(),
                            due_on: "2026-12-12".into(),
                            note: "Call".into(),
                            owner: "Sam".into(),
                            done: true,
                            outcome: "Happy".into(),
                        },
                    ),
            ]
        })
}

triad_core::bind_projection!(FollowUpRow, "FollowUpView", 1);

// ------------------------------------------------------------------------------ supplier

/// A supplier as the ERP lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SupplierRow {
    /// Name.
    pub name: String,
    /// Email for purchase orders.
    pub email: String,
    /// Days from order to delivery.
    pub lead_time_days: u32,
}

/// One row per supplier.
pub fn supplier_view() -> Projection<SupplierRow> {
    projection::<SupplierRow>("SupplierView")
        .doc("One row per supplier: name, order email and lead time.")
        .lifecycle(Lifecycle::Background)
        .on::<Registered, _>(|row, e| {
            row.name.clone_from(&e.name);
            row.email.clone_from(&e.email);
            row.lead_time_days = e.lead_time_days;
        })
        .on::<TermsUpdated, _>(|row, e| {
            row.email.clone_from(&e.email);
            row.lead_time_days = e.lead_time_days;
        })
        .behaviors(|scenario| {
            vec![
                scenario("a supplier registered and updated")
                    .given::<crate::supplier::Supplier>(
                        "sup-northwood",
                        SupplierEvent::from(Registered {
                            name: "Northwood".into(),
                            email: "a@n.example".into(),
                            lead_time_days: 5,
                        }),
                    )
                    .given::<crate::supplier::Supplier>(
                        "sup-northwood",
                        SupplierEvent::from(TermsUpdated {
                            email: "po@n.example".into(),
                            lead_time_days: 7,
                        }),
                    )
                    .then_row(
                        "sup-northwood",
                        SupplierRow {
                            name: "Northwood".into(),
                            email: "po@n.example".into(),
                            lead_time_days: 7,
                        },
                    ),
            ]
        })
}

triad_core::bind_projection!(SupplierRow, "SupplierView", 1);

// ------------------------------------------------------------------------ purchase order

/// A purchase order as the ERP lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PurchaseOrderRow {
    /// Supplier.
    pub supplier_id: String,
    /// Product.
    pub sku: String,
    /// Units.
    pub qty: u32,
    /// Cost per unit, in cents.
    pub unit_cost_cents: u64,
    /// Where it is.
    pub status: PoStatus,
    /// When it was drafted.
    pub drafted_at: i64,
    /// When it was submitted.
    pub submitted_at: Option<i64>,
    /// When it arrived.
    pub received_at: Option<i64>,
    /// Why it was cancelled.
    pub cancel_reason: Option<String>,
}

impl PurchaseOrderRow {
    /// `qty * unit_cost_cents`.
    #[must_use]
    pub fn total_cents(&self) -> u64 {
        self.unit_cost_cents * u64::from(self.qty)
    }
}

/// One row per purchase order.
pub fn purchase_order_view() -> Projection<PurchaseOrderRow> {
    projection::<PurchaseOrderRow>("PurchaseOrderView")
        .doc("One row per purchase order: supplier, product, units, cost and status.")
        .lifecycle(Lifecycle::Background)
        .on::<Drafted, _>(|row, e| {
            row.supplier_id.clone_from(&e.supplier_id);
            row.sku.clone_from(&e.sku);
            row.qty = e.qty;
            row.unit_cost_cents = e.unit_cost_cents;
            row.status = PoStatus::Draft;
            row.drafted_at = e.at_ms;
        })
        .on::<Submitted, _>(|row, e| {
            row.status = PoStatus::Submitted;
            row.submitted_at = Some(e.at_ms);
        })
        .on::<Received, _>(|row, e| {
            row.status = PoStatus::Received;
            row.received_at = Some(e.at_ms);
        })
        .on::<PoCancelled, _>(|row, e| {
            row.status = PoStatus::Cancelled;
            row.cancel_reason = Some(e.reason.clone());
        })
        .behaviors(|scenario| {
            let drafted = PurchaseOrderEvent::from(Drafted {
                supplier_id: "sup-northwood".into(),
                sku: "DOG-1".into(),
                qty: 24,
                unit_cost_cents: 3_900,
                at_ms: 1,
            });
            let base = PurchaseOrderRow {
                supplier_id: "sup-northwood".into(),
                sku: "DOG-1".into(),
                qty: 24,
                unit_cost_cents: 3_900,
                status: PoStatus::Received,
                drafted_at: 1,
                submitted_at: Some(2),
                received_at: Some(3),
                cancel_reason: None,
            };
            vec![
                scenario("a purchase order drafted, submitted and received")
                    .given::<crate::purchase_order::PurchaseOrder>("PO-1", drafted.clone())
                    .given::<crate::purchase_order::PurchaseOrder>(
                        "PO-1",
                        PurchaseOrderEvent::from(Submitted { at_ms: 2 }),
                    )
                    .given::<crate::purchase_order::PurchaseOrder>(
                        "PO-1",
                        PurchaseOrderEvent::from(Received {
                            sku: "DOG-1".into(),
                            qty: 24,
                            at_ms: 3,
                        }),
                    )
                    .then_row("PO-1", base.clone()),
                scenario("a purchase order cancelled")
                    .given::<crate::purchase_order::PurchaseOrder>("PO-2", drafted)
                    .given::<crate::purchase_order::PurchaseOrder>(
                        "PO-2",
                        PurchaseOrderEvent::from(PoCancelled {
                            reason: "Too slow".into(),
                        }),
                    )
                    .then_row(
                        "PO-2",
                        PurchaseOrderRow {
                            status: PoStatus::Cancelled,
                            submitted_at: None,
                            received_at: None,
                            cancel_reason: Some("Too slow".into()),
                            ..base
                        },
                    ),
            ]
        })
}

triad_core::bind_projection!(PurchaseOrderRow, "PurchaseOrderView", 1);

// -------------------------------------------------------------------------------- funnel

/// How far one cart or one order got. Carts and orders have different ids, so a cart row
/// counts the first two steps and an order row the last three.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FunnelRow {
    /// The cart had something added (1 or 0).
    pub carts: u32,
    /// Times the cart checked out.
    pub checkouts: u32,
    /// The order was placed (1 or 0).
    pub placed: u32,
    /// The order was paid (1 or 0).
    pub paid: u32,
    /// The order shipped (1 or 0).
    pub shipped: u32,
}

/// One row per cart and per order, for the checkout funnel.
pub fn funnel_view() -> Projection<FunnelRow> {
    projection::<FunnelRow>("FunnelView")
        .doc("Checkout funnel counters: carts with items, checkouts, orders placed, paid and shipped.")
        .lifecycle(Lifecycle::Background)
        .on::<ItemAdded, _>(|row, _| row.carts = 1)
        .on::<CheckedOut, _>(|row, _| row.checkouts += 1)
        .on::<Placed, _>(|row, _| row.placed = 1)
        .on::<Paid, _>(|row, _| row.paid = 1)
        .on::<Shipped, _>(|row, _| row.shipped = 1)
        .behaviors(|scenario| {
            let checked_out = match crate::cart::sample_checked_out() {
                CartEvent::CheckedOut(e) => e,
                _ => unreachable!("sample_checked_out is a CheckedOut event"),
            };
            vec![
                scenario("a cart that checked out, and its order paid and shipped")
                    .given::<crate::cart::Cart>("cart_1", CartEvent::from(ItemAdded { sku: "DOG-1".into(), qty: 1 }))
                    .given::<crate::cart::Cart>("cart_1", CartEvent::from(ItemAdded { sku: "CAT-1".into(), qty: 1 }))
                    .given::<crate::cart::Cart>("cart_1", CartEvent::from(checked_out))
                    .given::<crate::order::Order>("ord_1", OrderEvent::from(placed_from(&sample_place(), 1)))
                    .given::<crate::order::Order>("ord_1", OrderEvent::from(crate::order::sample_paid(vec![], 1, 2)))
                    .given::<crate::order::Order>("ord_1", OrderEvent::from(Shipped { carrier: "Canada Post".into(), at_ms: 3 }))
                    .then_row("cart_1", FunnelRow { carts: 1, checkouts: 1, ..FunnelRow::default() })
                    .and_row("ord_1", FunnelRow { placed: 1, paid: 1, shipped: 1, ..FunnelRow::default() }),
            ]
        })
}

triad_core::bind_projection!(FunnelRow, "FunnelView", 1);
