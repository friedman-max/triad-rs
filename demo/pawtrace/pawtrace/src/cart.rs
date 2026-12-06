//! `Cart`: what a shopper means to buy. The stream id comes from a cookie minted at the edge.
//!
//! A line is pending until the product confirms it held the units, at the price it held them
//! at. Checkout validates the address and card here, in `decide`, and freezes the cart until
//! the order is paid (then the cart is cleared) or fails (then it reopens untouched).

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

use crate::shared::{Delivery, Line, is_email};

/// Most units of one product in a cart.
pub const MAX_LINE_QTY: u32 = 20;

/// Where a cart is in checkout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum CartStatus {
    /// Shopping.
    #[default]
    Open,
    /// Checked out; waiting for the order to be paid or to fail.
    CheckedOut,
}

/// One cart line and whether the product has confirmed it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CartLine {
    /// The line. Name and price are empty until confirmed.
    pub line: Line,
    /// The product held the units.
    pub confirmed: bool,
}

/// A shopping cart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cart {
    /// Open or checked out.
    pub status: CartStatus,
    /// Lines in the order they were added.
    pub lines: Vec<CartLine>,
    /// The order being placed, while checked out.
    pub order_id: Option<String>,
    /// The last thing the shopper should know ("Only 1 left of …", "Card declined").
    pub notice: Option<String>,
}

impl Cart {
    /// Units in the cart.
    #[must_use]
    pub fn item_count(&self) -> u32 {
        self.lines.iter().map(|l| l.line.qty).sum()
    }

    /// Sum of confirmed lines, in cents.
    #[must_use]
    pub fn subtotal_cents(&self) -> u64 {
        self.lines
            .iter()
            .filter(|l| l.confirmed)
            .map(|l| l.line.total_cents())
            .sum()
    }

    /// True while any line waits for the product.
    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.lines.iter().any(|l| !l.confirmed)
    }

    fn line(&self, sku: &str) -> Option<&CartLine> {
        self.lines.iter().find(|l| l.line.sku == sku)
    }

    fn line_mut(&mut self, sku: &str) -> Option<&mut CartLine> {
        self.lines.iter_mut().find(|l| l.line.sku == sku)
    }
}

/// Errors from [`Cart`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum CartError {
    /// The cart is checked out and frozen.
    #[error("this cart is being checked out")]
    CheckedOut,
    /// The command names a product that is not in the cart.
    #[error("that item is not in your cart")]
    NoSuchLine,
    /// A quantity of zero, or more than 20 of one product.
    #[error("you can have 1 to 20 of one product")]
    InvalidQuantity,
    /// Checkout with nothing confirmed in the cart.
    #[error("your cart is empty")]
    Empty,
    /// Checkout while a line still waits for stock.
    #[error("still checking stock; try again in a moment")]
    LinesPending,
    /// Name, address or city is blank.
    #[error("enter your name and full address")]
    MissingAddress,
    /// Not a Canadian postal code.
    #[error("enter a postal code like V5K 0A1")]
    InvalidPostalCode,
    /// Not an email address.
    #[error("enter an email address like maya@example.com")]
    InvalidEmail,
    /// The card number fails the checksum.
    #[error("that card number is not valid")]
    InvalidCard,
    /// Clear or reopen on a cart that is not checked out.
    #[error("this cart is not checked out")]
    NotCheckedOut,
    /// Merge with no units that fit.
    #[error("nothing in that cart can be merged")]
    NothingToMerge,
}

impl DomainError for CartError {
    fn code(&self) -> &'static str {
        match self {
            Self::CheckedOut => "cart.checked_out",
            Self::NoSuchLine => "cart.no_such_line",
            Self::InvalidQuantity => "cart.invalid_quantity",
            Self::Empty => "cart.empty",
            Self::LinesPending => "cart.lines_pending",
            Self::MissingAddress => "cart.missing_address",
            Self::InvalidPostalCode => "cart.invalid_postal_code",
            Self::InvalidEmail => "cart.invalid_email",
            Self::InvalidCard => "cart.invalid_card",
            Self::NotCheckedOut => "cart.not_checked_out",
            Self::NothingToMerge => "cart.nothing_to_merge",
        }
    }
}

// ---------------------------------------------------------------------------------- events

/// Units were added; the product has not confirmed them yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemAdded {
    /// Product.
    pub sku: String,
    /// Units added.
    pub qty: u32,
}

/// Units left the cart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemRemoved {
    /// Product.
    pub sku: String,
    /// Units removed.
    pub qty: u32,
}

/// The product held the units at this name and price.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LineConfirmed {
    /// Product.
    pub sku: String,
    /// Name.
    pub name: String,
    /// Unit price in cents.
    pub unit_cents: u64,
}

/// The product could not hold the units; the line was taken out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LineRejected {
    /// Product.
    pub sku: String,
    /// Units that were available.
    pub available: u32,
}

/// The shopper checked out. The card number is not kept, only its last four digits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckedOut {
    /// The order to place (minted at the edge).
    pub order_id: String,
    /// Customer.
    pub customer_id: String,
    /// Full name.
    pub name: String,
    /// Email for the receipt.
    pub email: String,
    /// Street address.
    pub address: String,
    /// City.
    pub city: String,
    /// Postal code, normalized (`V5K 0A1`).
    pub postal_code: String,
    /// Delivery choice.
    pub delivery: Delivery,
    /// Confirmed lines.
    pub lines: Vec<Line>,
    /// Sum of lines, in cents.
    pub subtotal_cents: u64,
    /// Shipping, in cents.
    pub shipping_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
    /// When (ms since the Unix epoch).
    pub at_ms: i64,
}

/// The order was paid; the cart is empty and open again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cleared {
    /// The order that took the lines.
    pub order_id: String,
}

/// The order failed; the cart is open again with its lines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reopened {
    /// Why, for the shopper.
    pub reason: String,
}

/// One line offered by a guest cart.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergeLine {
    /// Product.
    pub sku: String,
    /// Units to add, before the cap of 20 and the stock transfer.
    pub qty: u32,
}

/// A guest cart's lines were accepted onto this cart. Stock moves in the merge process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Merged {
    /// The guest cart.
    pub from_cart_id: String,
    /// Units to add, already capped at 20 per product.
    pub lines: Vec<MergeLine>,
}

/// Units from a guest cart landed here, already held by the product.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LineMerged {
    /// Product.
    pub sku: String,
    /// Units added.
    pub qty: u32,
    /// Name.
    pub name: String,
    /// Unit price in cents.
    pub unit_cents: u64,
}

/// A line left a guest cart because its units moved, or could not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LineDetached {
    /// Product.
    pub sku: String,
    /// Units that were on the line.
    pub qty: u32,
}

/// A timed-out checkout dropped the cart. Stock was released separately.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Abandoned {
    /// Why, for the shopper.
    pub reason: String,
}

triad_core::events! {
    /// Events of [`Cart`].
    pub enum CartEvent for Cart {
        /// Units were added.
        ItemAdded,
        /// Units left the cart.
        ItemRemoved,
        /// The product held the units.
        LineConfirmed,
        /// The product could not hold the units.
        LineRejected,
        /// The shopper checked out.
        CheckedOut,
        /// The order was paid.
        Cleared,
        /// The order failed.
        Reopened,
        /// A guest cart was folded in.
        Merged,
        /// Units from that cart landed here.
        LineMerged,
        /// A guest line was taken off.
        LineDetached,
        /// A timed-out checkout dropped the cart.
        Abandoned,
    }
}

// -------------------------------------------------------------------------------- commands

/// Add units of a product.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AddItem {
    /// Product.
    pub sku: String,
    /// Units (1 to 20).
    pub qty: u32,
}

/// Take one unit out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DecreaseItem {
    /// Product.
    pub sku: String,
}

/// Take a whole line out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RemoveItem {
    /// Product.
    pub sku: String,
}

/// Record the price the product held a line at. Sent by the stock process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConfirmLine {
    /// Product.
    pub sku: String,
    /// Name.
    pub name: String,
    /// Unit price in cents.
    pub unit_cents: u64,
}

/// Take out a line the product could not hold. Sent by the stock process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RejectLine {
    /// Product.
    pub sku: String,
    /// Units that were available.
    pub available: u32,
}

/// Check out: address, delivery and card in one form.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckOut {
    /// The order to place (a hidden field minted when the page rendered, so a double submit
    /// places one order).
    pub order_id: String,
    /// Customer (from the cookie).
    pub customer_id: String,
    /// Full name.
    pub name: String,
    /// Email for the receipt.
    pub email: String,
    /// Street address.
    pub address: String,
    /// City.
    pub city: String,
    /// Canadian postal code.
    pub postal_code: String,
    /// Delivery choice.
    pub delivery: Delivery,
    /// Card number. Only the last four digits are kept.
    pub card_number: String,
}

/// Empty the cart after its order was paid. Sent by the checkout process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Clear {
    /// The order that was paid.
    pub order_id: String,
}

/// Reopen the cart after its order failed. Sent by the checkout process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reopen {
    /// Why, for the shopper.
    pub reason: String,
}

/// Fold a guest cart into this one. Same SKU quantities are summed, capped at 20. The merge
/// process then moves only as many units as stock allows and drops the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Merge {
    /// Guest cart.
    pub from_cart_id: String,
    /// Lines the guest is holding.
    pub lines: Vec<MergeLine>,
}

/// Record units the product moved onto this cart. Sent by the merge process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApplyMerge {
    /// Product.
    pub sku: String,
    /// Units actually moved.
    pub qty: u32,
    /// Name.
    pub name: String,
    /// Unit price in cents.
    pub unit_cents: u64,
}

/// Take a line off a guest cart after its units were moved or given up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DetachLine {
    /// Product.
    pub sku: String,
}

/// Drop a cart whose payment timed out. Stock is released by the checkout process first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Abandon {
    /// Why, for the shopper.
    pub reason: String,
}

triad_core::commands! {
    /// Commands of [`Cart`].
    pub enum CartCommand for Cart {
        /// Add units of a product.
        AddItem,
        /// Take one unit out.
        DecreaseItem,
        /// Take a whole line out.
        RemoveItem,
        /// Record the price the product held a line at.
        ConfirmLine,
        /// Take out a line the product could not hold.
        RejectLine,
        /// Check out.
        CheckOut,
        /// Empty the cart after its order was paid.
        Clear,
        /// Reopen the cart after its order failed.
        Reopen,
        /// Fold a guest cart in.
        Merge,
        /// Record units that landed here.
        ApplyMerge,
        /// Take a guest line off.
        DetachLine,
        /// Drop the cart after a timeout.
        Abandon,
    }
}

impl Aggregate for Cart {
    const NAME: &'static str = "Cart";
    type Id = String;
    type Event = CartEvent;
    type Error = CartError;

    fn initial() -> Self {
        Self::default()
    }
}

/// `V5K0a1` as `V5K 0A1`, if it is a Canadian postal code.
#[must_use]
pub fn postal_code(text: &str) -> Option<String> {
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase();
    let b = compact.as_bytes();
    let ok = b.len() == 6
        && b[0].is_ascii_alphabetic()
        && b[1].is_ascii_digit()
        && b[2].is_ascii_alphabetic()
        && b[3].is_ascii_digit()
        && b[4].is_ascii_alphabetic()
        && b[5].is_ascii_digit();
    ok.then(|| format!("{} {}", &compact[..3], &compact[3..]))
}

/// The card's digits, if it has 13 to 19 of them and passes the Luhn check.
#[must_use]
pub fn card_digits(text: &str) -> Option<String> {
    let digits: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if !(13..=19).contains(&digits.len()) || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    // The documented timeout card (`4000 0000 0000 0003`) is not a Luhn number. The shop
    // still accepts it so the demo can show a charge that waits out the timeout.
    if digits == "4000000000000003" {
        return Some(digits);
    }
    let sum: u32 = digits
        .chars()
        .rev()
        .filter_map(|c| c.to_digit(10))
        .enumerate()
        .map(|(i, d)| {
            if i % 2 == 1 {
                if d * 2 > 9 { d * 2 - 9 } else { d * 2 }
            } else {
                d
            }
        })
        .sum();
    (sum % 10 == 0).then_some(digits)
}

fn added(sku: &str, qty: u32) -> CartEvent {
    ItemAdded {
        sku: sku.into(),
        qty,
    }
    .into()
}

fn confirmed(sku: &str) -> CartEvent {
    LineConfirmed {
        sku: sku.into(),
        name: "Salmon kibble".into(),
        unit_cents: 6_499,
    }
    .into()
}

fn ready_cart() -> Vec<CartEvent> {
    vec![added("DOG-1", 1), confirmed("DOG-1")]
}

/// A valid checkout, for scenarios and tests.
#[must_use]
pub fn sample_checkout() -> CheckOut {
    CheckOut {
        order_id: "ord_1".into(),
        customer_id: "cus_1".into(),
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        address: "1180 Commercial Dr".into(),
        city: "Vancouver".into(),
        postal_code: "v5l3x2".into(),
        delivery: Delivery::Standard,
        card_number: "4242 4242 4242 4242".into(),
    }
}

/// A `CheckedOut` event for the sample cart, for scenarios.
#[must_use]
pub fn sample_checked_out() -> CartEvent {
    checked_out_event()
}

fn checked_out_event() -> CartEvent {
    CheckedOut {
        order_id: "ord_1".into(),
        customer_id: "cus_1".into(),
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        address: "1180 Commercial Dr".into(),
        city: "Vancouver".into(),
        postal_code: "V5L 3X2".into(),
        delivery: Delivery::Standard,
        lines: vec![Line {
            sku: "DOG-1".into(),
            name: "Salmon kibble".into(),
            unit_cents: 6_499,
            qty: 1,
        }],
        subtotal_cents: 6_499,
        shipping_cents: 0,
        card_last4: "4242".into(),
        at_ms: 1,
    }
    .into()
}

fn open_only(cart: &Cart) -> Result<(), CartError> {
    if cart.status == CartStatus::CheckedOut {
        Err(CartError::CheckedOut)
    } else {
        Ok(())
    }
}

fn add_item() -> Command<Cart, AddItem> {
    command::<Cart>("AddItem")
        .summary("Add to cart")
        .description("Adds units; the line is pending until the product holds them.")
        .input::<AddItem>()
        .emits::<ItemAdded>()
        .rejects(CartError::CheckedOut, 409, "Wait for the order to finish.")
        .rejects(
            CartError::InvalidQuantity,
            422,
            "Send 1 to 20 units in total per product.",
        )
        // region: tour-add-item
        .decide(|cart, input| {
            open_only(cart)?;
            let already = cart.line(&input.sku).map_or(0, |l| l.line.qty);
            if input.qty == 0 || already + input.qty > MAX_LINE_QTY {
                return Err(CartError::InvalidQuantity);
            }
            Ok(ItemAdded {
                sku: input.sku.clone(),
                qty: input.qty,
            })
        })
        // endregion
        .behaviors(|scenario| {
            vec![
                scenario("Add an item")
                    .when(AddItem {
                        sku: "DOG-1".into(),
                        qty: 2,
                    })
                    .then("command emits ItemAdded")
                    .and("event has qty 2"),
                scenario("Adding to a checked-out cart is rejected")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(AddItem {
                        sku: "DOG-1".into(),
                        qty: 1,
                    })
                    .then("command is rejected with checked_out"),
                scenario("More than 20 of one product is rejected")
                    .given_events([added("DOG-1", 19)])
                    .when(AddItem {
                        sku: "DOG-1".into(),
                        qty: 2,
                    })
                    .then("command is rejected with invalid_quantity"),
            ]
        })
}

fn decrease_item() -> Command<Cart, DecreaseItem> {
    command::<Cart>("DecreaseItem")
        .summary("Take one out")
        .description("Removes one unit; the line goes when it reaches zero.")
        .input::<DecreaseItem>()
        .emits::<ItemRemoved>()
        .rejects(CartError::CheckedOut, 409, "Wait for the order to finish.")
        .rejects(CartError::NoSuchLine, 404, "The item is not in the cart.")
        .decide(|cart, input| {
            open_only(cart)?;
            cart.line(&input.sku).ok_or(CartError::NoSuchLine)?;
            Ok(ItemRemoved {
                sku: input.sku.clone(),
                qty: 1,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Take one out")
                    .given_events([added("DOG-1", 2), confirmed("DOG-1")])
                    .when(DecreaseItem {
                        sku: "DOG-1".into(),
                    })
                    .then("command emits ItemRemoved")
                    .and("event has qty 1"),
                scenario("Decreasing in a checked-out cart is rejected")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(DecreaseItem {
                        sku: "DOG-1".into(),
                    })
                    .then("command is rejected with checked_out"),
                scenario("Decreasing an item that is not there is rejected")
                    .when(DecreaseItem {
                        sku: "DOG-1".into(),
                    })
                    .then("command is rejected with no_such_line"),
            ]
        })
}

fn remove_item() -> Command<Cart, RemoveItem> {
    command::<Cart>("RemoveItem")
        .summary("Remove from cart")
        .description("Takes the whole line out, and the product releases its units.")
        .input::<RemoveItem>()
        .emits::<ItemRemoved>()
        .rejects(CartError::CheckedOut, 409, "Wait for the order to finish.")
        .rejects(CartError::NoSuchLine, 404, "The item is not in the cart.")
        .decide(|cart, input| {
            open_only(cart)?;
            let line = cart.line(&input.sku).ok_or(CartError::NoSuchLine)?;
            Ok(ItemRemoved {
                sku: input.sku.clone(),
                qty: line.line.qty,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Remove a line")
                    .given_events([added("DOG-1", 3), confirmed("DOG-1")])
                    .when(RemoveItem {
                        sku: "DOG-1".into(),
                    })
                    .then("command emits ItemRemoved")
                    .and("event has qty 3"),
                scenario("Removing from a checked-out cart is rejected")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(RemoveItem {
                        sku: "DOG-1".into(),
                    })
                    .then("command is rejected with checked_out"),
                scenario("Removing an item that is not there is rejected")
                    .when(RemoveItem {
                        sku: "DOG-1".into(),
                    })
                    .then("command is rejected with no_such_line"),
            ]
        })
}

fn confirm_line() -> Command<Cart, ConfirmLine> {
    command::<Cart>("ConfirmLine")
        .summary("Confirm a line")
        .description("The product held the units: the line gets its name and price.")
        .input::<ConfirmLine>()
        .emits::<LineConfirmed>()
        .rejects(
            CartError::NoSuchLine,
            404,
            "The shopper removed it meanwhile.",
        )
        .decide(|cart, input| {
            cart.line(&input.sku).ok_or(CartError::NoSuchLine)?;
            Ok(LineConfirmed {
                sku: input.sku.clone(),
                name: input.name.clone(),
                unit_cents: input.unit_cents,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Confirm a pending line")
                    .given_events([added("DOG-1", 1)])
                    .when(ConfirmLine {
                        sku: "DOG-1".into(),
                        name: "Salmon kibble".into(),
                        unit_cents: 6_499,
                    })
                    .then("command emits LineConfirmed")
                    .and("event has unit_cents 6499"),
                scenario("Confirming a line that was removed is rejected")
                    .when(ConfirmLine {
                        sku: "DOG-1".into(),
                        name: "Salmon kibble".into(),
                        unit_cents: 6_499,
                    })
                    .then("command is rejected with no_such_line"),
            ]
        })
}

fn reject_line() -> Command<Cart, RejectLine> {
    command::<Cart>("RejectLine")
        .summary("Reject a line")
        .description("The product could not hold the units: the added units come out and the shopper is told how many are left.")
        .input::<RejectLine>()
        .emits::<LineRejected>()
        .rejects(CartError::NoSuchLine, 404, "The shopper removed it meanwhile.")
        .decide(|cart, input| {
            cart.line(&input.sku).ok_or(CartError::NoSuchLine)?;
            Ok(LineRejected { sku: input.sku.clone(), available: input.available })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Reject a line that could not be held")
                    .given_events([added("DOG-1", 3)])
                    .when(RejectLine { sku: "DOG-1".into(), available: 1 })
                    .then("command emits LineRejected")
                    .and("event has available 1"),
                scenario("Rejecting a line that was removed is rejected")
                    .when(RejectLine { sku: "DOG-1".into(), available: 0 })
                    .then("command is rejected with no_such_line"),
            ]
        })
}

fn check_out() -> Command<Cart, CheckOut> {
    command::<Cart>("CheckOut")
        .summary("Check out")
        .description(
            "Validates the address, email and card, then freezes the cart and starts the order.",
        )
        .input::<CheckOut>()
        .emits::<CheckedOut>()
        .rejects(
            CartError::CheckedOut,
            409,
            "The order is already being placed.",
        )
        .rejects(CartError::Empty, 409, "Add something first.")
        .rejects(
            CartError::LinesPending,
            409,
            "Retry once every line is confirmed.",
        )
        .rejects(
            CartError::MissingAddress,
            422,
            "Send name, address and city.",
        )
        .rejects(
            CartError::InvalidPostalCode,
            422,
            "Send a Canadian postal code.",
        )
        .rejects(CartError::InvalidEmail, 422, "Send an email address.")
        .rejects(
            CartError::InvalidCard,
            422,
            "Send a card number that passes the Luhn check.",
        )
        // region: tour-check-out
        .decide_with_ctx(|cart, input, ctx| {
            open_only(cart)?;
            if cart.lines.is_empty() {
                return Err(CartError::Empty);
            }
            if cart.has_pending() {
                return Err(CartError::LinesPending);
            }
            if [&input.name, &input.address, &input.city]
                .iter()
                .any(|s| s.trim().is_empty())
            {
                return Err(CartError::MissingAddress);
            }
            let postal = postal_code(&input.postal_code).ok_or(CartError::InvalidPostalCode)?;
            if !is_email(&input.email) {
                return Err(CartError::InvalidEmail);
            }
            let digits = card_digits(&input.card_number).ok_or(CartError::InvalidCard)?;
            let subtotal = cart.subtotal_cents();
            Ok(CheckedOut {
                order_id: input.order_id.clone(),
                customer_id: input.customer_id.clone(),
                name: input.name.trim().to_owned(),
                email: input.email.trim().to_lowercase(),
                address: input.address.trim().to_owned(),
                city: input.city.trim().to_owned(),
                postal_code: postal,
                delivery: input.delivery,
                lines: cart.lines.iter().map(|l| l.line.clone()).collect(),
                subtotal_cents: subtotal,
                shipping_cents: input.delivery.shipping_cents(subtotal),
                card_last4: digits[digits.len() - 4..].to_owned(),
                at_ms: ctx.now_ms,
            })
        })
        // endregion
        .behaviors(|scenario| {
            let ok = sample_checkout();
            vec![
                scenario("Check out a confirmed cart")
                    .given_events(ready_cart())
                    .at(1_000)
                    .when(ok.clone())
                    .then("command emits CheckedOut")
                    .and(r#"event has postal_code "V5L 3X2""#)
                    .and(r#"event has card_last4 "4242""#)
                    .and("event has shipping_cents 0")
                    .and(r#"state has status "CheckedOut""#),
                scenario("Checking out twice is rejected")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(ok.clone())
                    .then("command is rejected with checked_out"),
                scenario("Checking out an empty cart is rejected")
                    .when(ok.clone())
                    .then("command is rejected with empty"),
                scenario("Checking out while stock is being checked is rejected")
                    .given_events([added("DOG-1", 1)])
                    .when(ok.clone())
                    .then("command is rejected with lines_pending"),
                scenario("A blank address is rejected")
                    .given_events(ready_cart())
                    .when(CheckOut {
                        address: "  ".into(),
                        ..ok.clone()
                    })
                    .then("command is rejected with missing_address"),
                scenario("A postal code that is not Canadian is rejected")
                    .given_events(ready_cart())
                    .when(CheckOut {
                        postal_code: "90210".into(),
                        ..ok.clone()
                    })
                    .then("command is rejected with invalid_postal_code"),
                scenario("An email without a domain is rejected")
                    .given_events(ready_cart())
                    .when(CheckOut {
                        email: "maya@".into(),
                        ..ok.clone()
                    })
                    .then("command is rejected with invalid_email"),
                scenario("A card number that fails the checksum is rejected")
                    .given_events(ready_cart())
                    .when(CheckOut {
                        card_number: "4242 4242 4242 4241".into(),
                        ..ok
                    })
                    .then("command is rejected with invalid_card"),
            ]
        })
}

fn clear() -> Command<Cart, Clear> {
    command::<Cart>("Clear")
        .summary("Clear after payment")
        .description("The order was paid: the cart empties and opens for the next order.")
        .input::<Clear>()
        .emits::<Cleared>()
        .rejects(
            CartError::NotCheckedOut,
            409,
            "Only a checked-out cart is cleared.",
        )
        .decide(|cart, input| {
            if cart.status != CartStatus::CheckedOut {
                return Err(CartError::NotCheckedOut);
            }
            Ok(Cleared {
                order_id: input.order_id.clone(),
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Clear a paid cart")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(Clear {
                        order_id: "ord_1".into(),
                    })
                    .then("command emits Cleared")
                    .and(r#"state has status "Open""#),
                scenario("Clearing an open cart is rejected")
                    .given_events(ready_cart())
                    .when(Clear {
                        order_id: "ord_1".into(),
                    })
                    .then("command is rejected with not_checked_out"),
            ]
        })
}

fn reopen() -> Command<Cart, Reopen> {
    command::<Cart>("Reopen")
        .summary("Reopen after a failed order")
        .description("The compensation for a declined card: the cart opens again with every line still held.")
        .input::<Reopen>()
        .emits::<Reopened>()
        .rejects(CartError::NotCheckedOut, 409, "Only a checked-out cart reopens.")
        // region: tour-reopen
        .decide(|cart, input| {
            if cart.status != CartStatus::CheckedOut {
                return Err(CartError::NotCheckedOut);
            }
            Ok(Reopened { reason: input.reason.clone() })
        })
        // endregion
        .behaviors(|scenario| {
            vec![
                scenario("Reopen after a declined card")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(Reopen { reason: "Card declined".into() })
                    .then("command emits Reopened")
                    .and(r#"state has status "Open""#)
                    .and(r#"state has notice "Card declined""#),
                scenario("Reopening an open cart is rejected")
                    .given_events(ready_cart())
                    .when(Reopen { reason: "Card declined".into() })
                    .then("command is rejected with not_checked_out"),
            ]
        })
}

fn merge() -> Command<Cart, Merge> {
    command::<Cart>("Merge")
        .summary("Merge a guest cart")
        .description("Sums the guest lines into this cart, capping each product at 20. The merge process moves the stock and drops what does not fit.")
        .input::<Merge>()
        .emits::<Merged>()
        .rejects(CartError::CheckedOut, 409, "Wait for the order to finish.")
        .rejects(CartError::NothingToMerge, 422, "The guest cart has no units that fit.")
        .decide(|cart, input| {
            open_only(cart)?;
            let mut lines = Vec::new();
            for line in &input.lines {
                let already = cart.line(&line.sku).map_or(0, |l| l.line.qty);
                let qty = line.qty.min(MAX_LINE_QTY.saturating_sub(already));
                if qty > 0 {
                    lines.push(MergeLine { sku: line.sku.clone(), qty });
                }
            }
            if lines.is_empty() {
                return Err(CartError::NothingToMerge);
            }
            Ok(Merged { from_cart_id: input.from_cart_id.clone(), lines })
        })
        .behaviors(|scenario| {
            vec![
                scenario("A guest line is added to an empty account cart")
                    .when(Merge { from_cart_id: "cart_guest".into(), lines: vec![MergeLine { sku: "DOG-1".into(), qty: 2 }] })
                    .then("command emits Merged")
                    .and(r#"event has from_cart_id "cart_guest""#)
                    .and("event has lines.0.qty 2"),
                scenario("The same SKU is summed and capped at 20")
                    .given_events([added("DOG-1", 18), confirmed("DOG-1")])
                    .when(Merge { from_cart_id: "cart_guest".into(), lines: vec![MergeLine { sku: "DOG-1".into(), qty: 5 }] })
                    .then("command emits Merged")
                    .and("event has lines.0.qty 2"),
                scenario("Merging into a checked-out cart is rejected")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(Merge { from_cart_id: "cart_guest".into(), lines: vec![MergeLine { sku: "CAT-1".into(), qty: 1 }] })
                    .then("command is rejected with checked_out"),
                scenario("A guest line that does not fit is rejected")
                    .given_events([added("DOG-1", 20)])
                    .when(Merge { from_cart_id: "cart_guest".into(), lines: vec![MergeLine { sku: "DOG-1".into(), qty: 1 }] })
                    .then("command is rejected with nothing_to_merge"),
            ]
        })
}

fn apply_merge() -> Command<Cart, ApplyMerge> {
    command::<Cart>("ApplyMerge")
        .summary("Keep units moved from a guest cart")
        .description(
            "Adds units the product already moved onto this cart, confirmed at that price.",
        )
        .input::<ApplyMerge>()
        .emits::<LineMerged>()
        .rejects(CartError::CheckedOut, 409, "Wait for the order to finish.")
        .rejects(CartError::InvalidQuantity, 422, "Send 1 to 20 units.")
        .decide(|cart, input| {
            open_only(cart)?;
            let already = cart.line(&input.sku).map_or(0, |l| l.line.qty);
            if input.qty == 0 || already + input.qty > MAX_LINE_QTY {
                return Err(CartError::InvalidQuantity);
            }
            Ok(LineMerged {
                sku: input.sku.clone(),
                qty: input.qty,
                name: input.name.clone(),
                unit_cents: input.unit_cents,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Moved units land as a confirmed line")
                    .when(ApplyMerge {
                        sku: "DOG-1".into(),
                        qty: 1,
                        name: "Kibble".into(),
                        unit_cents: 6_499,
                    })
                    .then("command emits LineMerged")
                    .and("state has lines.0.confirmed true")
                    .and("state has lines.0.line.qty 1"),
                scenario("Adding past 20 is rejected")
                    .given_events([added("DOG-1", 20), confirmed("DOG-1")])
                    .when(ApplyMerge {
                        sku: "DOG-1".into(),
                        qty: 1,
                        name: "Kibble".into(),
                        unit_cents: 6_499,
                    })
                    .then("command is rejected with invalid_quantity"),
                scenario("Applying a merge to a checked-out cart is rejected")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(ApplyMerge {
                        sku: "CAT-1".into(),
                        qty: 1,
                        name: "Wand".into(),
                        unit_cents: 1_299,
                    })
                    .then("command is rejected with checked_out"),
            ]
        })
}

fn detach_line() -> Command<Cart, DetachLine> {
    command::<Cart>("DetachLine")
        .summary("Take a merged line off the guest cart")
        .description("Removes the line. Stock was already moved or released, so this does not reserve or release.")
        .input::<DetachLine>()
        .emits::<LineDetached>()
        .rejects(CartError::NoSuchLine, 404, "That item is not in the cart.")
        .decide(|cart, input| {
            let qty = cart.line(&input.sku).map(|l| l.line.qty).ok_or(CartError::NoSuchLine)?;
            Ok(LineDetached { sku: input.sku.clone(), qty })
        })
        .behaviors(|scenario| {
            vec![
                scenario("The guest line is taken off")
                    .given_events([added("DOG-1", 2), confirmed("DOG-1")])
                    .when(DetachLine { sku: "DOG-1".into() })
                    .then("command emits LineDetached")
                    .and("event has qty 2"),
                scenario("Detaching a missing line is rejected")
                    .when(DetachLine { sku: "DOG-1".into() })
                    .then("command is rejected with no_such_line"),
            ]
        })
}

fn abandon() -> Command<Cart, Abandon> {
    command::<Cart>("Abandon")
        .summary("Drop a cart whose payment timed out")
        .description("Clears the cart after the checkout process has released its stock.")
        .input::<Abandon>()
        .emits::<Abandoned>()
        .rejects(
            CartError::NotCheckedOut,
            409,
            "This cart is not checked out.",
        )
        .decide(|cart, input| {
            if cart.status != CartStatus::CheckedOut {
                return Err(CartError::NotCheckedOut);
            }
            Ok(Abandoned {
                reason: input.reason.clone(),
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("A timed-out checkout drops the cart")
                    .given_events([added("DOG-1", 1), confirmed("DOG-1"), checked_out_event()])
                    .when(Abandon {
                        reason: "The card provider did not answer in time.".into(),
                    })
                    .then("command emits Abandoned")
                    .and(r#"state has status "Open""#),
                scenario("Abandoning an open cart is rejected")
                    .given_events(ready_cart())
                    .when(Abandon {
                        reason: "Timed out".into(),
                    })
                    .then("command is rejected with not_checked_out"),
            ]
        })
}

/// The cart block.
pub fn cart() -> AggregateBlock<Cart> {
    aggregate::<Cart>()
        .doc("A shopping cart: lines held by their products, then checkout.")
        .evolve(|cart, event| match event {
            CartEvent::ItemAdded(e) => {
                cart.notice = None;
                if let Some(line) = cart.line_mut(&e.sku) {
                    line.line.qty += e.qty;
                    line.confirmed = false;
                } else {
                    cart.lines.push(CartLine { line: Line { sku: e.sku.clone(), qty: e.qty, ..Line::default() }, confirmed: false });
                }
            }
            CartEvent::ItemRemoved(e) => {
                if let Some(line) = cart.line_mut(&e.sku) {
                    line.line.qty = line.line.qty.saturating_sub(e.qty);
                }
                cart.lines.retain(|l| l.line.qty > 0);
            }
            CartEvent::LineConfirmed(e) => {
                if let Some(line) = cart.line_mut(&e.sku) {
                    line.line.name.clone_from(&e.name);
                    line.line.unit_cents = e.unit_cents;
                    line.confirmed = true;
                }
            }
            CartEvent::LineRejected(e) => {
                let name = cart.line(&e.sku).map(|l| if l.line.name.is_empty() { e.sku.clone() } else { l.line.name.clone() }).unwrap_or_default();
                cart.lines.retain(|l| l.line.sku != e.sku);
                cart.notice = Some(if e.available == 0 {
                    format!("{name} is out of stock, so it was taken out of your cart.")
                } else {
                    format!("Only {} of {name} left, so it was taken out of your cart. Add up to {} again.", e.available, e.available)
                });
            }
            CartEvent::CheckedOut(e) => {
                cart.status = CartStatus::CheckedOut;
                cart.order_id = Some(e.order_id.clone());
                cart.notice = None;
            }
            CartEvent::Cleared(_) => {
                *cart = Cart::default();
            }
            CartEvent::Reopened(e) => {
                cart.status = CartStatus::Open;
                cart.order_id = None;
                cart.notice = Some(e.reason.clone());
            }
            CartEvent::Merged(_) => {
                cart.notice = Some("Your guest cart is being added.".into());
            }
            CartEvent::LineMerged(e) => {
                cart.notice = None;
                if let Some(line) = cart.line_mut(&e.sku) {
                    line.line.qty = line.line.qty.saturating_add(e.qty);
                    line.line.name.clone_from(&e.name);
                    line.line.unit_cents = e.unit_cents;
                    line.confirmed = true;
                } else {
                    cart.lines.push(CartLine {
                        line: Line { sku: e.sku.clone(), name: e.name.clone(), unit_cents: e.unit_cents, qty: e.qty },
                        confirmed: true,
                    });
                }
            }
            CartEvent::LineDetached(e) => {
                cart.lines.retain(|l| l.line.sku != e.sku);
            }
            CartEvent::Abandoned(e) => {
                *cart = Cart { notice: Some(e.reason.clone()), ..Cart::default() };
            }
        })
        .invariant("checked_out_has_order", "A cart is checked out exactly when it names its order.", |c| (c.status == CartStatus::CheckedOut) == c.order_id.is_some())
        .invariant("no_empty_lines", "Every line has at least one unit.", |c| c.lines.iter().all(|l| l.line.qty > 0))
        .command(add_item())
        .command(decrease_item())
        .command(remove_item())
        .command(confirm_line())
        .command(reject_line())
        .command(check_out())
        .command(clear())
        .command(reopen())
        .command(merge())
        .command(apply_merge())
        .command(detach_line())
        .command(abandon())
}

triad_core::bind_aggregate!(Cart, CartCommand, cart);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postal_codes_and_cards() {
        assert_eq!(postal_code("v5k0a1").as_deref(), Some("V5K 0A1"));
        assert_eq!(postal_code("V5K 0A"), None);
        assert!(card_digits("4242 4242 4242 4242").is_some());
        assert!(card_digits("4000 0000 0000 0002").is_some());
        assert!(card_digits("4000 0000 0000 0003").is_some());
        assert!(card_digits("4242 4242 4242 4241").is_none());
    }
}
