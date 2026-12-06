//! `Product`: a listing and its stock. The stream id is the SKU.
//!
//! Stock is held per cart: adding to a cart reserves units (or records that it could not), a
//! paid order commits them, and removing an item releases them.

use std::collections::BTreeMap;

use thiserror::Error;
use triad_core::blocks::{Aggregate, AggregateBlock, Command, aggregate, command};
use triad_core::prelude::*;

use crate::access;
use crate::shared::Category;

/// Largest price, in cents.
pub const MAX_PRICE_CENTS: u64 = 100_000;
/// Largest quantity in one stock movement.
pub const MAX_QTY: u32 = 10_000;

/// A product in the shop.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Product {
    /// Listed for sale.
    pub listed: bool,
    /// Name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// Price in cents.
    pub price_cents: u64,
    /// Units in the warehouse, reserved or not.
    pub on_hand: u32,
    /// Units held for carts, by cart id.
    pub reservations: BTreeMap<String, u32>,
    /// Units sold.
    pub sold: u32,
}

impl Product {
    /// Units held for carts.
    #[must_use]
    pub fn reserved(&self) -> u32 {
        self.reservations.values().sum()
    }

    /// Units a new cart can still reserve.
    #[must_use]
    pub fn available(&self) -> u32 {
        self.on_hand.saturating_sub(self.reserved())
    }
}

/// Errors from [`Product`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum ProductError {
    /// `List` on a listed product.
    #[error("this product is already listed")]
    AlreadyListed,
    /// Any other command before `List`.
    #[error("this product is not listed")]
    NotListed,
    /// Price is zero or above the maximum.
    #[error("price must be between $0.01 and $1,000.00")]
    InvalidPrice,
    /// Quantity is zero or above the maximum.
    #[error("quantity must be between 1 and 10,000")]
    InvalidQuantity,
    /// Release or commit for a cart that holds nothing.
    #[error("this cart holds no units of this product")]
    NothingReserved,
    /// The caller's role cannot change the price or the stock.
    #[error("your role cannot do that")]
    Forbidden,
}

impl DomainError for ProductError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyListed => "product.already_listed",
            Self::NotListed => "product.not_listed",
            Self::InvalidPrice => "product.invalid_price",
            Self::InvalidQuantity => "product.invalid_quantity",
            Self::NothingReserved => "product.nothing_reserved",
            Self::Forbidden => "product.forbidden",
        }
    }
}

// ---------------------------------------------------------------------------------- events

/// The product was listed for sale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Listed {
    /// Name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// Price in cents.
    pub price_cents: u64,
    /// One paragraph for the product page.
    pub description: String,
    /// Reorder when available stock falls to this.
    pub reorder_point: u32,
    /// Usual supplier.
    pub supplier_id: String,
}

/// The price changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PriceChanged {
    /// New price in cents.
    pub price_cents: u64,
    /// Old price in cents.
    pub previous_cents: u64,
}

/// Stock arrived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Restocked {
    /// Where it came from (a purchase order, `opening stock`).
    pub reference: String,
    /// Units.
    pub qty: u32,
}

/// Units were held for a cart, at this name and price.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reserved {
    /// Cart.
    pub cart_id: String,
    /// Units.
    pub qty: u32,
    /// Name the cart shows.
    pub name: String,
    /// Price the cart charges, in cents.
    pub unit_cents: u64,
}

/// A cart asked for more than was available.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReservationFailed {
    /// Cart.
    pub cart_id: String,
    /// Units asked for.
    pub qty: u32,
    /// Units that were available to other carts.
    pub available: u32,
    /// Units this cart already holds; its line is dropped, so they go back too.
    pub held: u32,
}

/// Units held for a cart went back on the shelf.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Released {
    /// Cart.
    pub cart_id: String,
    /// Units.
    pub qty: u32,
}

/// Units held for one cart moved onto another, topping up from free stock when it can.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Transferred {
    /// Cart the units left.
    pub from_cart_id: String,
    /// Cart the units joined.
    pub to_cart_id: String,
    /// Units now held for `to_cart_id` that were not before.
    pub qty: u32,
    /// Units `from_cart_id` still holds afterwards.
    pub still_held: u32,
    /// Name the cart shows.
    pub name: String,
    /// Price the cart charges, in cents.
    pub unit_cents: u64,
}

/// A paid order took the units its cart held.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Committed {
    /// Cart.
    pub cart_id: String,
    /// Order.
    pub order_id: String,
    /// Units sold.
    pub qty: u32,
    /// Unit price in cents.
    pub unit_cents: u64,
}

triad_core::events! {
    /// Events of [`Product`].
    pub enum ProductEvent for Product {
        /// The product was listed for sale.
        Listed,
        /// The price changed.
        PriceChanged,
        /// Stock arrived.
        Restocked,
        /// Units were held for a cart.
        Reserved,
        /// A cart asked for more than was available.
        ReservationFailed,
        /// Units held for a cart went back on the shelf.
        Released,
        /// Units moved from one cart to another.
        Transferred,
        /// A paid order took the units its cart held.
        Committed,
    }
}

// -------------------------------------------------------------------------------- commands

/// List the product for sale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct List {
    /// Name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// Price in cents.
    pub price_cents: u64,
    /// One paragraph for the product page.
    pub description: String,
    /// Reorder when available stock falls to this.
    pub reorder_point: u32,
    /// Usual supplier.
    pub supplier_id: String,
}

/// Change the price. Carts keep the price they reserved at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChangePrice {
    /// New price in dollars, for example `12.50`. `decide` stores cents.
    pub price: String,
}

/// Add stock that arrived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Restock {
    /// Where it came from.
    pub reference: String,
    /// Units.
    pub qty: u32,
}

/// Hold units for a cart. Sent by the stock process when an item is added.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reserve {
    /// Cart.
    pub cart_id: String,
    /// Units.
    pub qty: u32,
}

/// Put units held for a cart back. Sent when an item leaves a cart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Release {
    /// Cart.
    pub cart_id: String,
    /// Units (at most what the cart holds).
    pub qty: u32,
}

/// Move up to `qty` units from one cart onto another. Guest units are taken first, then free
/// stock. What does not fit stays on the guest cart (`still_held`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TransferHold {
    /// Guest cart.
    pub from_cart_id: String,
    /// Account cart.
    pub to_cart_id: String,
    /// Units the account cart asked to add.
    pub qty: u32,
}

/// Sell what a cart holds. Sent when its order is paid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Commit {
    /// Cart.
    pub cart_id: String,
    /// Order.
    pub order_id: String,
}

triad_core::commands! {
    /// Commands of [`Product`].
    pub enum ProductCommand for Product {
        /// List the product for sale.
        List,
        /// Change the price.
        ChangePrice,
        /// Add stock that arrived.
        Restock,
        /// Hold units for a cart.
        Reserve,
        /// Put units held for a cart back.
        Release,
        /// Move a guest cart's hold onto an account cart.
        TransferHold,
        /// Sell what a cart holds.
        Commit,
    }
}

impl Aggregate for Product {
    const NAME: &'static str = "Product";
    type Id = String;
    type Event = ProductEvent;
    type Error = ProductError;

    fn initial() -> Self {
        Self::default()
    }
}

fn listed() -> Listed {
    Listed {
        name: "Trailhead Salmon Kibble 12 kg".into(),
        category: Category::Dog,
        price_cents: 6_499,
        description: "Wild salmon first.".into(),
        reorder_point: 10,
        supplier_id: "sup-northwood".into(),
    }
}

fn stocked(qty: u32) -> Vec<ProductEvent> {
    vec![
        listed().into(),
        Restocked {
            reference: "opening stock".into(),
            qty,
        }
        .into(),
    ]
}

fn listed_only() -> Vec<ProductEvent> {
    vec![listed().into()]
}

fn check_qty(qty: u32) -> Result<(), ProductError> {
    if qty == 0 || qty > MAX_QTY {
        Err(ProductError::InvalidQuantity)
    } else {
        Ok(())
    }
}

fn list() -> Command<Product, List> {
    command::<Product>("List")
        .summary("List a product")
        .description("Put a product on sale with a name, category, price and reorder point.")
        .input::<List>()
        .emits::<Listed>()
        .rejects(
            ProductError::AlreadyListed,
            409,
            "Change the price instead.",
        )
        .rejects(
            ProductError::InvalidPrice,
            422,
            "Send a price from 1 to 100000 cents.",
        )
        .decide(|product, input| {
            if product.listed {
                return Err(ProductError::AlreadyListed);
            }
            if input.price_cents == 0 || input.price_cents > MAX_PRICE_CENTS {
                return Err(ProductError::InvalidPrice);
            }
            Ok(Listed {
                name: input.name.trim().to_owned(),
                category: input.category,
                price_cents: input.price_cents,
                description: input.description.trim().to_owned(),
                reorder_point: input.reorder_point,
                supplier_id: input.supplier_id.clone(),
            })
        })
        .behaviors(|scenario| {
            let l = listed();
            let input = List {
                name: l.name.clone(),
                category: l.category,
                price_cents: l.price_cents,
                description: l.description.clone(),
                reorder_point: 10,
                supplier_id: l.supplier_id.clone(),
            };
            vec![
                scenario("List a product")
                    .when(input.clone())
                    .then("command emits Listed")
                    .and("event has price_cents 6499")
                    .and("state has listed true")
                    .and("state has on_hand 0"),
                scenario("Listing twice is rejected")
                    .given_events(listed_only())
                    .when(input.clone())
                    .then("command is rejected with already_listed"),
                scenario("A free product is rejected")
                    .when(List {
                        price_cents: 0,
                        ..input
                    })
                    .then("command is rejected with invalid_price"),
            ]
        })
}

fn change_price() -> Command<Product, ChangePrice> {
    command::<Product>("ChangePrice")
        .summary("Change the price")
        .description("Carts keep the price they reserved at; new reservations use this one. The form sends dollars, and this command stores cents.")
        .input::<ChangePrice>()
        .emits::<PriceChanged>()
        .rejects(ProductError::NotListed, 404, "List the product first.")
        .rejects(
            ProductError::InvalidPrice,
            422,
            "Send a price from $0.01 to $1,000.00.",
        )
        .rejects(
            ProductError::Forbidden,
            403,
            "Only an admin can change a price.",
        )
        .decide_with_ctx(|product, input, ctx| {
            if !access::permits(ctx, &["admin"]) {
                return Err(ProductError::Forbidden);
            }
            if !product.listed {
                return Err(ProductError::NotListed);
            }
            let Some(price_cents) = crate::shared::cents_from_dollars(&input.price) else {
                return Err(ProductError::InvalidPrice);
            };
            if price_cents == 0 || price_cents > MAX_PRICE_CENTS {
                return Err(ProductError::InvalidPrice);
            }
            Ok(PriceChanged {
                price_cents,
                previous_cents: product.price_cents,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("An admin changes the price")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .when(ChangePrice {
                        price: "59.99".into(),
                    })
                    .then("command emits PriceChanged")
                    .and("event has previous_cents 6499")
                    .and("state has price_cents 5999"),
                scenario("A price typed with one decimal place is stored as cents")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .when(ChangePrice {
                        price: "12.5".into(),
                    })
                    .then("command emits PriceChanged")
                    .and("state has price_cents 1250"),
                scenario("Support cannot change a price")
                    .given_events(listed_only())
                    .as_tenant("support")
                    .as_actor("Jules Park")
                    .when(ChangePrice {
                        price: "59.99".into(),
                    })
                    .then("command is rejected with forbidden"),
                scenario("Pricing an unlisted product is rejected")
                    .as_tenant("admin")
                    .when(ChangePrice {
                        price: "59.99".into(),
                    })
                    .then("command is rejected with not_listed"),
                scenario("A price above the maximum is rejected")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .when(ChangePrice {
                        price: "1000.01".into(),
                    })
                    .then("command is rejected with invalid_price"),
                scenario("A price that is not a number is rejected")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .when(ChangePrice {
                        price: "free".into(),
                    })
                    .then("command is rejected with invalid_price"),
            ]
        })
}

fn restock() -> Command<Product, Restock> {
    command::<Product>("Restock")
        .summary("Add stock")
        .description("Units arrived from a purchase order or a count.")
        .input::<Restock>()
        .emits::<Restocked>()
        .rejects(ProductError::NotListed, 404, "List the product first.")
        .rejects(ProductError::InvalidQuantity, 422, "Send 1 to 10000 units.")
        .rejects(
            ProductError::Forbidden,
            403,
            "Only admin, ops, or the restock process can add stock.",
        )
        .decide_with_ctx(|product, input, ctx| {
            if !access::permits(ctx, &["admin", "ops", "process"]) {
                return Err(ProductError::Forbidden);
            }
            if !product.listed {
                return Err(ProductError::NotListed);
            }
            check_qty(input.qty)?;
            Ok(Restocked {
                reference: input.reference.clone(),
                qty: input.qty,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Restock adds to on hand")
                    .given_events(stocked(5))
                    .as_tenant("admin")
                    .when(Restock {
                        reference: "PO-2306".into(),
                        qty: 20,
                    })
                    .then("command emits Restocked")
                    .and("state has on_hand 25"),
                scenario("Support cannot restock")
                    .given_events(stocked(5))
                    .as_tenant("support")
                    .when(Restock {
                        reference: "PO-1".into(),
                        qty: 1,
                    })
                    .then("command is rejected with forbidden"),
                scenario("Restocking an unlisted product is rejected")
                    .as_tenant("ops")
                    .when(Restock {
                        reference: "PO-1".into(),
                        qty: 1,
                    })
                    .then("command is rejected with not_listed"),
                scenario("Restocking zero units is rejected")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .when(Restock {
                        reference: "PO-1".into(),
                        qty: 0,
                    })
                    .then("command is rejected with invalid_quantity"),
            ]
        })
}

fn reserve() -> Command<Product, Reserve> {
    command::<Product>("Reserve")
        .summary("Hold units for a cart")
        .description("Holds the units if they are available; otherwise records that they were not, so the cart can say so.")
        .input::<Reserve>()
        .emits::<Reserved>()
        .emits::<ReservationFailed>()
        .rejects(ProductError::NotListed, 404, "List the product first.")
        .rejects(ProductError::InvalidQuantity, 422, "Send 1 to 10000 units.")
        // region: tour-reserve
        .decide(|product, input| {
            if !product.listed {
                return Err(ProductError::NotListed);
            }
            check_qty(input.qty)?;
            let available = product.available();
            Ok(vec![if input.qty <= available {
                Reserved { cart_id: input.cart_id.clone(), qty: input.qty, name: product.name.clone(), unit_cents: product.price_cents }.into()
            } else {
                ReservationFailed { cart_id: input.cart_id.clone(), qty: input.qty, available, held: product.reservations.get(&input.cart_id).copied().unwrap_or(0) }.into()
            }])
        })
        // endregion
        .behaviors(|scenario| {
            vec![
                scenario("Reserve available units at the current price")
                    .given_events(stocked(5))
                    .when(Reserve { cart_id: "cart_1".into(), qty: 2 })
                    .then("command emits Reserved")
                    .and("event has unit_cents 6499")
                    .and("state has reservations.cart_1 2")
                    .and("state has on_hand 5"),
                scenario("Asking for more than is available records a failed reservation")
                    .given_events(stocked(1))
                    .when(Reserve { cart_id: "cart_1".into(), qty: 2 })
                    .then("command emits ReservationFailed")
                    .and("event has available 1"),
                scenario("Reserving an unlisted product is rejected")
                    .when(Reserve { cart_id: "cart_1".into(), qty: 1 })
                    .then("command is rejected with not_listed"),
                scenario("Reserving zero units is rejected")
                    .given_events(stocked(5))
                    .when(Reserve { cart_id: "cart_1".into(), qty: 0 })
                    .then("command is rejected with invalid_quantity"),
            ]
        })
}

fn release() -> Command<Product, Release> {
    command::<Product>("Release")
        .summary("Put held units back")
        .description("Releases up to `qty` units held for the cart.")
        .input::<Release>()
        .emits::<Released>()
        .rejects(
            ProductError::NothingReserved,
            409,
            "The cart holds none of this product.",
        )
        .decide(|product, input| {
            let held = product
                .reservations
                .get(&input.cart_id)
                .copied()
                .unwrap_or(0);
            if held == 0 {
                return Err(ProductError::NothingReserved);
            }
            Ok(Released {
                cart_id: input.cart_id.clone(),
                qty: input.qty.min(held),
            })
        })
        .behaviors(|scenario| {
            let mut events = stocked(5);
            events.push(
                Reserved {
                    cart_id: "cart_1".into(),
                    qty: 2,
                    name: "Kibble".into(),
                    unit_cents: 6_499,
                }
                .into(),
            );
            vec![
                scenario("Release puts units back, at most what the cart holds")
                    .given_events(events)
                    .when(Release {
                        cart_id: "cart_1".into(),
                        qty: 5,
                    })
                    .then("command emits Released")
                    .and("event has qty 2"),
                scenario("Releasing for a cart that holds nothing is rejected")
                    .given_events(stocked(5))
                    .when(Release {
                        cart_id: "cart_1".into(),
                        qty: 1,
                    })
                    .then("command is rejected with nothing_reserved"),
            ]
        })
}

fn transfer_hold() -> Command<Product, TransferHold> {
    command::<Product>("TransferHold")
        .summary("Move a hold onto another cart")
        .description("Takes the guest cart's units first, then free stock, up to the quantity asked. What is left stays on the guest cart.")
        .input::<TransferHold>()
        .emits::<Transferred>()
        .rejects(ProductError::NotListed, 404, "List the product first.")
        .rejects(ProductError::InvalidQuantity, 422, "Send 1 to 10000 units.")
        .decide(|product, input| {
            if !product.listed {
                return Err(ProductError::NotListed);
            }
            check_qty(input.qty)?;
            let from_held = product.reservations.get(&input.from_cart_id).copied().unwrap_or(0);
            let movable = input.qty.min(from_held.saturating_add(product.available()));
            let taken = movable.min(from_held);
            let still_held = from_held.saturating_sub(taken);
            Ok(Transferred {
                from_cart_id: input.from_cart_id.clone(),
                to_cart_id: input.to_cart_id.clone(),
                qty: movable,
                still_held,
                name: product.name.clone(),
                unit_cents: product.price_cents,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Guest units move onto the account cart")
                    .given_events(stocked(5))
                    .given_events([Reserved { cart_id: "cart_guest".into(), qty: 2, name: "Kibble".into(), unit_cents: 6_499 }.into()])
                    .when(TransferHold { from_cart_id: "cart_guest".into(), to_cart_id: "cart_account".into(), qty: 2 })
                    .then("command emits Transferred")
                    .and("event has qty 2")
                    .and("event has still_held 0")
                    .and("state has reservations.cart_account 2"),
                scenario("Units the account cart does not ask for stay on the guest cart")
                    .given_events(stocked(3))
                    .given_events([Reserved { cart_id: "cart_guest".into(), qty: 3, name: "Kibble".into(), unit_cents: 6_499 }.into()])
                    .when(TransferHold { from_cart_id: "cart_guest".into(), to_cart_id: "cart_account".into(), qty: 1 })
                    .then("command emits Transferred")
                    .and("event has qty 1")
                    .and("event has still_held 2"),
                scenario("Transferring an unlisted product is rejected")
                    .when(TransferHold { from_cart_id: "cart_guest".into(), to_cart_id: "cart_account".into(), qty: 1 })
                    .then("command is rejected with not_listed"),
                scenario("Transferring zero units is rejected")
                    .given_events(stocked(5))
                    .when(TransferHold { from_cart_id: "cart_guest".into(), to_cart_id: "cart_account".into(), qty: 0 })
                    .then("command is rejected with invalid_quantity"),
            ]
        })
}

fn commit() -> Command<Product, Commit> {
    command::<Product>("Commit")
        .summary("Sell what a cart holds")
        .description(
            "A paid order takes every unit its cart held: on hand goes down, sold goes up.",
        )
        .input::<Commit>()
        .emits::<Committed>()
        .rejects(
            ProductError::NothingReserved,
            409,
            "The cart holds none of this product.",
        )
        .decide(|product, input| {
            let held = product
                .reservations
                .get(&input.cart_id)
                .copied()
                .unwrap_or(0);
            if held == 0 {
                return Err(ProductError::NothingReserved);
            }
            Ok(Committed {
                cart_id: input.cart_id.clone(),
                order_id: input.order_id.clone(),
                qty: held,
                unit_cents: product.price_cents,
            })
        })
        .behaviors(|scenario| {
            let mut events = stocked(5);
            events.push(
                Reserved {
                    cart_id: "cart_1".into(),
                    qty: 2,
                    name: "Kibble".into(),
                    unit_cents: 6_499,
                }
                .into(),
            );
            vec![
                scenario("Commit sells the held units")
                    .given_events(events)
                    .when(Commit {
                        cart_id: "cart_1".into(),
                        order_id: "ord-1".into(),
                    })
                    .then("command emits Committed")
                    .and("event has qty 2")
                    .and("state has on_hand 3")
                    .and("state has sold 2"),
                scenario("Committing for a cart that holds nothing is rejected")
                    .given_events(stocked(5))
                    .when(Commit {
                        cart_id: "cart_1".into(),
                        order_id: "ord-1".into(),
                    })
                    .then("command is rejected with nothing_reserved"),
            ]
        })
}

/// The product block.
pub fn product() -> AggregateBlock<Product> {
    aggregate::<Product>()
        .doc("A product on sale and its stock: on hand, held for carts, and sold.")
        .evolve(|p, event| match event {
            ProductEvent::Listed(e) => {
                p.listed = true;
                p.name.clone_from(&e.name);
                p.category = e.category;
                p.price_cents = e.price_cents;
            }
            ProductEvent::PriceChanged(e) => p.price_cents = e.price_cents,
            ProductEvent::Restocked(e) => p.on_hand = p.on_hand.saturating_add(e.qty),
            ProductEvent::Reserved(e) => {
                *p.reservations.entry(e.cart_id.clone()).or_default() += e.qty
            }
            ProductEvent::ReservationFailed(_) => {}
            ProductEvent::Transferred(e) => {
                if e.still_held == 0 {
                    p.reservations.remove(&e.from_cart_id);
                } else {
                    p.reservations.insert(e.from_cart_id.clone(), e.still_held);
                }
                if e.qty > 0 {
                    *p.reservations.entry(e.to_cart_id.clone()).or_default() += e.qty;
                }
            }
            ProductEvent::Released(e) => {
                if let Some(held) = p.reservations.get_mut(&e.cart_id) {
                    *held = held.saturating_sub(e.qty);
                    if *held == 0 {
                        p.reservations.remove(&e.cart_id);
                    }
                }
            }
            ProductEvent::Committed(e) => {
                p.reservations.remove(&e.cart_id);
                p.on_hand = p.on_hand.saturating_sub(e.qty);
                p.sold = p.sold.saturating_add(e.qty);
            }
        })
        .invariant(
            "reserved_within_on_hand",
            "Carts never hold more units than are on hand.",
            |p| p.reserved() <= p.on_hand,
        )
        .command(list())
        .command(change_price())
        .command(restock())
        .command(reserve())
        .command(release())
        .command(transfer_hold())
        .command(commit())
}

triad_core::bind_aggregate!(Product, ProductCommand, product);
