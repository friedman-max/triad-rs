//! Processes: one event in, commands out. They are pure; `pawtrace-web` runs them against the
//! event log and executes what they send (see its `driver` module).

use triad_core::blocks::{Process, process};

use crate::cart::{
    Abandon, ApplyMerge, Cart, CheckedOut, Clear, ConfirmLine, DetachLine, ItemAdded, ItemRemoved,
    Merged, RejectLine, Reopen,
};
use crate::customer::{Customer, RecordPurchase};
use crate::order::{Cancelled, MarkPaid, Order, Paid, Place, Placed, placed_from, sample_place};
use crate::payment::{Approved, Declined, Payment, Request, Requested, TimedOut};
use crate::product::{
    Commit, Product, Release, ReservationFailed, Reserve, Reserved, Restock, TransferHold,
    Transferred,
};
use crate::purchase_order::Received;

/// Checkout: cart → order → payment → paid or cancelled, then stock, cart and CRM follow.
pub fn checkout() -> Process {
    process("checkout")
        .doc("A checked-out cart places its order; the order requests payment and waits. Approval marks it paid. A decline cancels it and reopens the cart. A timeout cancels it, releases the stock and drops the cart. A paid order commits its stock, clears the cart and records the purchase.")
        // region: tour-checkout-place
        .on::<CheckedOut, _>(|e, ctx| {
            vec![ctx.send::<Order, Place>(
                e.order_id.clone(),
                Place {
                    cart_id: ctx.stream_id().to_owned(),
                    customer_id: e.customer_id.clone(),
                    name: e.name.clone(),
                    email: e.email.clone(),
                    address: e.address.clone(),
                    city: e.city.clone(),
                    postal_code: e.postal_code.clone(),
                    delivery: e.delivery,
                    lines: e.lines.clone(),
                    subtotal_cents: e.subtotal_cents,
                    shipping_cents: e.shipping_cents,
                    card_last4: e.card_last4.clone(),
                },
            )]
        })
        // endregion
        // region: tour-checkout-pay
        .on::<Placed, _>(|e, ctx| {
            vec![ctx.send::<Payment, Request>(
                ctx.stream_id(),
                Request { amount_cents: e.subtotal_cents + e.shipping_cents, card_last4: e.card_last4.clone() },
            )]
        })
        .on::<Requested, _>(|_, _| Vec::new())
        .on::<Approved, _>(|_, ctx| vec![ctx.send::<Order, MarkPaid>(ctx.stream_id(), MarkPaid {})])
        .on::<Declined, _>(|e, ctx| {
            vec![ctx.send::<Order, crate::order::Cancel>(ctx.stream_id(), crate::order::Cancel { reason: e.reason.clone(), retry: true })]
        })
        .on::<TimedOut, _>(|_, ctx| {
            vec![ctx.send::<Order, crate::order::Cancel>(
                ctx.stream_id(),
                crate::order::Cancel { reason: "The card provider did not answer in time.".into(), retry: false },
            )]
        })
        // endregion
        // region: tour-checkout-paid
        .on::<Paid, _>(|e, ctx| {
            let order_id = ctx.stream_id().to_owned();
            let mut out: Vec<_> = e
                .lines
                .iter()
                .map(|line| ctx.send::<Product, Commit>(line.sku.clone(), Commit { cart_id: e.cart_id.clone(), order_id: order_id.clone() }))
                .collect();
            out.push(ctx.send::<Cart, Clear>(e.cart_id.clone(), Clear { order_id: order_id.clone() }));
            out.push(ctx.send::<Customer, RecordPurchase>(
                e.customer_id.clone(),
                RecordPurchase { order_id, name: e.name.clone(), email: e.email.clone(), city: e.city.clone(), total_cents: e.total_cents },
            ));
            out
        })
        // endregion
        // region: tour-checkout-cancelled
        .on::<Cancelled, _>(|e, ctx| {
            if e.retry {
                vec![ctx.send::<Cart, Reopen>(e.cart_id.clone(), Reopen { reason: e.reason.clone() })]
            } else {
                let mut out: Vec<_> = e
                    .lines
                    .iter()
                    .map(|line| ctx.send::<Product, Release>(line.sku.clone(), Release { cart_id: e.cart_id.clone(), qty: line.qty }))
                    .collect();
                out.push(ctx.send::<Cart, Abandon>(e.cart_id.clone(), Abandon { reason: e.reason.clone() }));
                out
            }
        })
        // endregion
        .behaviors(|scenario| {
            let checked_out = match crate::cart::sample_checked_out() {
                crate::cart::CartEvent::CheckedOut(e) => e,
                _ => unreachable!("sample_checked_out is a CheckedOut event"),
            };
            let lines = sample_place().lines;
            vec![
                scenario("a checked-out cart places its order")
                    .when_event("cart_1", checked_out.clone())
                    .then(format!("sends Place to Order {}", checked_out.order_id)),
                scenario("a placed order requests payment and does not approve it")
                    .when_event("ord_1", placed_from(&sample_place(), 1))
                    .then("sends Request to Payment ord_1"),
                scenario("a payment request waits for the provider")
                    .when_event("ord_1", Requested { amount_cents: 6_499, card_last4: "4242".into(), at_ms: 2 })
                    .then("sends no commands"),
                scenario("an approved payment marks the order paid")
                    .when_event("ord_1", Approved { amount_cents: 6_499, card_last4: "4242".into(), at_ms: 2 })
                    .then("sends MarkPaid to Order ord_1"),
                scenario("a declined payment cancels the order")
                    .when_event("ord_1", Declined { amount_cents: 6_499, card_last4: "0002".into(), reason: "Declined".into(), at_ms: 2 })
                    .then("sends Cancel to Order ord_1"),
                scenario("a timed-out payment cancels the order")
                    .when_event("ord_1", TimedOut { amount_cents: 6_499, card_last4: "0003".into(), at_ms: 2 })
                    .then("sends Cancel to Order ord_1"),
                scenario("a paid order commits stock, clears the cart and records the purchase")
                    .when_event("ord_1", crate::order::sample_paid(lines.clone(), 6_499, 3))
                    .then(format!("sends Commit to Product {}", lines[0].sku))
                    .and("sends Clear to Cart cart_1")
                    .and("sends RecordPurchase to Customer cus_1"),
                scenario("a declined order reopens the cart")
                    .when_event("ord_1", Cancelled { cart_id: "cart_1".into(), reason: "Card declined".into(), retry: true, lines: lines.clone(), at_ms: 3 })
                    .then("sends Reopen to Cart cart_1"),
                scenario("a timed-out order releases stock and drops the cart")
                    .when_event("ord_1", Cancelled { cart_id: "cart_1".into(), reason: "Timed out".into(), retry: false, lines: lines.clone(), at_ms: 3 })
                    .then(format!("sends Release to Product {}", lines[0].sku))
                    .and("sends Abandon to Cart cart_1"),
            ]
        })
}

/// Stock: a cart line holds stock while it is in the cart, at the product's price.
pub fn stock() -> Process {
    process("stock")
        .doc("Adding to a cart reserves stock; the product answers with the price (the line is confirmed) or a shortage (the line is dropped and anything it held goes back). Taking units out releases them.")
        // region: tour-stock-reserve
        .on::<ItemAdded, _>(|e, ctx| {
            vec![ctx.send::<Product, Reserve>(e.sku.clone(), Reserve { cart_id: ctx.stream_id().to_owned(), qty: e.qty })]
        })
        .on::<ItemRemoved, _>(|e, ctx| {
            vec![ctx.send::<Product, Release>(e.sku.clone(), Release { cart_id: ctx.stream_id().to_owned(), qty: e.qty })]
        })
        .on::<Reserved, _>(|e, ctx| {
            vec![ctx.send::<Cart, ConfirmLine>(
                e.cart_id.clone(),
                ConfirmLine { sku: ctx.stream_id().to_owned(), name: e.name.clone(), unit_cents: e.unit_cents },
            )]
        })
        // endregion
        .on::<ReservationFailed, _>(|e, ctx| {
            let sku = ctx.stream_id().to_owned();
            let mut out = vec![ctx.send::<Cart, RejectLine>(e.cart_id.clone(), RejectLine { sku: sku.clone(), available: e.available + e.held })];
            if e.held > 0 {
                out.push(ctx.send::<Product, Release>(sku, Release { cart_id: e.cart_id.clone(), qty: e.held }));
            }
            out
        })
        .behaviors(|scenario| {
            vec![
                scenario("adding to a cart reserves stock")
                    .when_event("cart_1", ItemAdded { sku: "DOG-1".into(), qty: 2 })
                    .then("sends Reserve to Product DOG-1"),
                scenario("taking units out releases them")
                    .when_event("cart_1", ItemRemoved { sku: "DOG-1".into(), qty: 1 })
                    .then("sends Release to Product DOG-1"),
                scenario("a reservation confirms the line at the product's price")
                    .when_event("DOG-1", Reserved { cart_id: "cart_1".into(), qty: 2, name: "Kibble".into(), unit_cents: 6_499 })
                    .then("sends ConfirmLine to Cart cart_1"),
                scenario("a shortage on a new line drops it")
                    .when_event("DOG-1", ReservationFailed { cart_id: "cart_1".into(), qty: 9, available: 3, held: 0 })
                    .then("sends RejectLine to Cart cart_1"),
                scenario("a shortage on a line that held units drops it and releases them")
                    .when_event("DOG-1", ReservationFailed { cart_id: "cart_1".into(), qty: 9, available: 1, held: 2 })
                    .then("sends RejectLine to Cart cart_1")
                    .and("sends Release to Product DOG-1"),
            ]
        })
}

/// Restock: a received purchase order puts its units on the shelf.
pub fn restock() -> Process {
    process("restock")
        .doc("A received purchase order restocks its product, with the purchase order as the reference.")
        // region: tour-restock
        .on::<Received, _>(|e, ctx| {
            vec![ctx.send::<Product, Restock>(e.sku.clone(), Restock { reference: ctx.stream_id().to_owned(), qty: e.qty })]
        })
        // endregion
        .behaviors(|scenario| {
            vec![
                scenario("a received purchase order restocks its product")
                    .when_event("PO-1", Received { sku: "DOG-1".into(), qty: 24, at_ms: 1 })
                    .then("sends Restock to Product DOG-1"),
            ]
        })
}

/// Login: fold a guest cart into the account cart, moving only the units stock can spare.
pub fn merge() -> Process {
    process("merge")
        .doc("A merged cart asks each product to move the guest's hold onto the account cart. Whatever moved is kept; the guest line is taken off, and anything still held for the guest is released.")
        .on::<Merged, _>(|e, ctx| {
            let to_cart = ctx.stream_id().to_owned();
            e.lines
                .iter()
                .map(|line| {
                    ctx.send::<Product, TransferHold>(
                        line.sku.clone(),
                        TransferHold { from_cart_id: e.from_cart_id.clone(), to_cart_id: to_cart.clone(), qty: line.qty },
                    )
                })
                .collect()
        })
        .on::<Transferred, _>(|e, ctx| {
            let sku = ctx.stream_id().to_owned();
            let mut out = Vec::new();
            if e.qty > 0 {
                out.push(ctx.send::<Cart, ApplyMerge>(
                    e.to_cart_id.clone(),
                    ApplyMerge { sku: sku.clone(), qty: e.qty, name: e.name.clone(), unit_cents: e.unit_cents },
                ));
            }
            out.push(ctx.send::<Cart, DetachLine>(e.from_cart_id.clone(), DetachLine { sku: sku.clone() }));
            if e.still_held > 0 {
                out.push(ctx.send::<Product, Release>(sku, Release { cart_id: e.from_cart_id.clone(), qty: e.still_held }));
            }
            out
        })
        .behaviors(|scenario| {
            vec![
                scenario("a guest cart asks to move its lines")
                    .when_event("cart_account", Merged { from_cart_id: "cart_guest".into(), lines: vec![crate::cart::MergeLine { sku: "DOG-1".into(), qty: 1 }] })
                    .then("sends TransferHold to Product DOG-1"),
                scenario("moved units are kept and the guest line is taken off")
                    .when_event(
                        "DOG-1",
                        Transferred { from_cart_id: "cart_guest".into(), to_cart_id: "cart_account".into(), qty: 1, still_held: 0, name: "Kibble".into(), unit_cents: 6_499 },
                    )
                    .then("sends ApplyMerge to Cart cart_account")
                    .and("sends DetachLine to Cart cart_guest"),
                scenario("units that did not fit are released")
                    .when_event(
                        "DOG-1",
                        Transferred { from_cart_id: "cart_guest".into(), to_cart_id: "cart_account".into(), qty: 1, still_held: 2, name: "Kibble".into(), unit_cents: 6_499 },
                    )
                    .then("sends Release to Product DOG-1"),
            ]
        })
}

/// Every process, for [`crate::app`].
#[must_use]
pub fn all() -> Vec<Process> {
    vec![checkout(), stock(), restock(), merge()]
}
