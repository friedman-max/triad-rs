//! `Product`: a listing and its stock. The stream id is the SKU.
//!
//! Stock is held per cart: adding to a cart reserves units (or records that it could not), a
//! paid order commits them, and removing an item releases them.
//!
//! The back office lists, edits and archives products, receives and adjusts stock, and sets
//! the reorder point. A variant (the same kibble in 6 kg and 12 kg) is its own `Product`
//! stream with its own SKU, price and stock; `variant_of` names the SKU it is grouped under.
//! The SKU is the stream id and never changes: to rename one, list a new SKU and archive the
//! old one.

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
/// Most image paths on one listing.
pub const MAX_IMAGES: usize = 6;
/// Where product images live. Paths are static files served by the web app; there is no
/// upload service.
pub const IMAGE_PREFIX: &str = "/assets/products/";

/// A product in the shop.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Product {
    /// Listed: the SKU exists. It stays true after an archive, so the history stays.
    pub listed: bool,
    /// Taken off sale: not in the shop, and no new cart can hold it.
    pub archived: bool,
    /// Name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// Price in cents.
    pub price_cents: u64,
    /// One paragraph for the product page.
    pub description: String,
    /// Usual supplier.
    pub supplier_id: String,
    /// Reorder when available stock falls to this.
    pub reorder_point: u32,
    /// Static image paths, first is the main one.
    pub images: Vec<String>,
    /// The SKU this one is a variant of, if any.
    pub variant_of: Option<String>,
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
        self.reservations
            .values()
            .fold(0_u32, |sum, qty| sum.saturating_add(*qty))
    }

    /// Units a new cart can still reserve. None once archived.
    #[must_use]
    pub fn available(&self) -> u32 {
        if self.archived {
            0
        } else {
            self.on_hand.saturating_sub(self.reserved())
        }
    }
}

/// Why on-hand stock was adjusted by hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum AdjustReason {
    /// Broken or spoiled units written off. Always a decrease.
    #[default]
    Damage,
    /// A recount: shrinkage or found stock. Either way.
    Count,
    /// Units back from a customer, onto the shelf. Always an increase.
    Return,
}

impl AdjustReason {
    /// Every reason, in form order.
    pub const ALL: [AdjustReason; 3] = [Self::Damage, Self::Count, Self::Return];

    /// The wire name (`Damage`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Damage => "Damage",
            Self::Count => "Count",
            Self::Return => "Return",
        }
    }

    /// The label (`Damage write-off`).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Damage => "Damage write-off",
            Self::Count => "Recount",
            Self::Return => "Customer return",
        }
    }
}

/// True for a SKU: 3 to 32 characters, a capital letter first, then capitals, digits and
/// dashes (`SKU-1042`, `DOG-KIBBLE-6KG`). The SKU is the stream id, so it is checked where
/// the id is read (the web feature's `map_id`) as well as for `variant_of`.
#[must_use]
pub fn valid_sku(sku: &str) -> bool {
    let bytes = sku.as_bytes();
    (3..=32).contains(&bytes.len())
        && bytes[0].is_ascii_uppercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'-')
}

/// Image paths from a form field: one per line or separated by commas, blanks dropped.
///
/// # Errors
/// More than [`MAX_IMAGES`], or a path that is not a static file under [`IMAGE_PREFIX`] with
/// an image extension.
pub fn image_paths(text: &str) -> Result<Vec<String>, ProductError> {
    let paths: Vec<String> = text
        .split(['\n', ','])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    let ok = |p: &str| {
        let lower = p.to_ascii_lowercase();
        p.len() <= 200
            && p.starts_with(IMAGE_PREFIX)
            && p.len() > IMAGE_PREFIX.len()
            && !p.contains("..")
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
            && [".webp", ".png", ".jpg", ".jpeg", ".avif", ".svg"]
                .iter()
                .any(|ext| lower.ends_with(ext))
    };
    if paths.len() > MAX_IMAGES || !paths.iter().all(|p| ok(p)) {
        return Err(ProductError::InvalidImage);
    }
    Ok(paths)
}

/// Errors from [`Product`].
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, JsonSchema)]
pub enum ProductError {
    /// `List` on a listed product.
    #[error("this SKU is already listed")]
    AlreadyListed,
    /// Any other command before `List`.
    #[error("this product is not listed")]
    NotListed,
    /// A change to a product that was archived.
    #[error("this product is archived")]
    AlreadyArchived,
    /// Price is zero or above the maximum.
    #[error("price must be between $0.01 and $1,000.00")]
    InvalidPrice,
    /// Quantity is zero or above the maximum.
    #[error("quantity must be between 1 and 10,000")]
    InvalidQuantity,
    /// The name is blank.
    #[error("the name cannot be blank")]
    BlankName,
    /// No supplier was chosen.
    #[error("choose the usual supplier")]
    UnknownSupplier,
    /// An image path is not a static file under `/assets/products/`.
    #[error("images are up to 6 paths like /assets/products/SKU-1042.webp")]
    InvalidImage,
    /// `variant_of` is not a SKU.
    #[error("a variant names the SKU it belongs to, like SKU-1042")]
    InvalidVariant,
    /// Reorder point above the maximum.
    #[error("the reorder point must be from 0 to 10,000")]
    InvalidReorderPoint,
    /// Damage that adds units, or a return that takes them away.
    #[error("damage takes units away and a return adds them")]
    InvalidAdjustment,
    /// The adjustment would leave fewer units on hand than carts hold.
    #[error("that would leave fewer units on hand than carts hold")]
    BelowReserved,
    /// Stock arrived without saying where from.
    #[error("say where the stock came from")]
    MissingReference,
    /// Release or commit for a cart that holds nothing.
    #[error("this cart holds no units of this product")]
    NothingReserved,
    /// The caller's role cannot do this.
    #[error("your role cannot do that")]
    Forbidden,
}

impl DomainError for ProductError {
    fn code(&self) -> &'static str {
        match self {
            Self::AlreadyListed => "product.already_listed",
            Self::NotListed => "product.not_listed",
            Self::AlreadyArchived => "product.archived",
            Self::InvalidPrice => "product.invalid_price",
            Self::InvalidQuantity => "product.invalid_quantity",
            Self::BlankName => "product.blank_name",
            Self::UnknownSupplier => "product.unknown_supplier",
            Self::InvalidImage => "product.invalid_image",
            Self::InvalidVariant => "product.invalid_variant",
            Self::InvalidReorderPoint => "product.invalid_reorder_point",
            Self::InvalidAdjustment => "product.invalid_adjustment",
            Self::BelowReserved => "product.below_reserved",
            Self::MissingReference => "product.missing_reference",
            Self::NothingReserved => "product.nothing_reserved",
            Self::Forbidden => "product.forbidden",
        }
    }
}

// ---------------------------------------------------------------------------------- events

/// The product was listed for sale.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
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
    /// Static image paths.
    #[serde(default)]
    pub images: Vec<String>,
    /// The SKU this one is a variant of.
    #[serde(default)]
    pub variant_of: Option<String>,
    /// Who listed it (`ctx.actor`).
    #[serde(default)]
    pub by: String,
    /// When (`ctx.now_ms`).
    #[serde(default)]
    pub at_ms: i64,
}

/// The listing's details changed. The price has its own command.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ListingEdited {
    /// Name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// One paragraph for the product page.
    pub description: String,
    /// Usual supplier.
    pub supplier_id: String,
    /// Static image paths.
    pub images: Vec<String>,
    /// Who.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// The product was taken off sale. Carts that already hold it keep their units.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Archived {
    /// Why.
    pub reason: String,
    /// Units carts still held; they sell or go back as those carts finish.
    pub held: u32,
    /// Who.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// The price changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PriceChanged {
    /// New price in cents.
    pub price_cents: u64,
    /// Old price in cents.
    pub previous_cents: u64,
    /// Who.
    #[serde(default)]
    pub by: String,
    /// When.
    #[serde(default)]
    pub at_ms: i64,
}

/// The reorder point changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReorderPointChanged {
    /// New reorder point.
    pub reorder_point: u32,
    /// Old reorder point.
    pub previous: u32,
    /// Who.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// Stock arrived.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Restocked {
    /// Where it came from (a purchase order, `opening stock`, a delivery note).
    pub reference: String,
    /// Units.
    pub qty: u32,
    /// Who.
    #[serde(default)]
    pub by: String,
    /// When.
    #[serde(default)]
    pub at_ms: i64,
}

/// On-hand stock was corrected by hand.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StockAdjusted {
    /// Why.
    pub reason: AdjustReason,
    /// Units added (positive) or taken away (negative).
    pub change: i32,
    /// On hand afterwards.
    pub on_hand_after: u32,
    /// A note or reference (a count sheet, an RMA number).
    pub note: String,
    /// Who.
    pub by: String,
    /// When.
    pub at_ms: i64,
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

/// A cart asked for more than was available (none, once archived).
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Committed {
    /// Cart.
    pub cart_id: String,
    /// Order.
    pub order_id: String,
    /// Units sold.
    pub qty: u32,
    /// Unit price in cents.
    pub unit_cents: u64,
    /// When.
    #[serde(default)]
    pub at_ms: i64,
}

triad_core::events! {
    /// Events of [`Product`].
    pub enum ProductEvent for Product {
        /// The product was listed for sale.
        Listed,
        /// The listing's details changed.
        ListingEdited,
        /// The product was taken off sale.
        Archived,
        /// The price changed.
        PriceChanged,
        /// The reorder point changed.
        ReorderPointChanged,
        /// Stock arrived.
        Restocked,
        /// On-hand stock was corrected by hand.
        StockAdjusted,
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

/// List a new SKU for sale. The SKU is the stream id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct List {
    /// Name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// Price in dollars, for example `12.50`. `decide` stores cents.
    pub price: String,
    /// One paragraph for the product page.
    pub description: String,
    /// Reorder when available stock falls to this.
    pub reorder_point: u32,
    /// Usual supplier.
    pub supplier_id: String,
    /// Static image paths under `/assets/products/`, one per line or comma separated.
    #[serde(default)]
    pub images: String,
    /// The SKU this one is a variant of (the 12 kg bag of a 6 kg kibble). Blank for none.
    #[serde(default)]
    pub variant_of: Option<String>,
}

/// Change the listing's name, category, description, supplier and images.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EditListing {
    /// Name.
    pub name: String,
    /// Category.
    pub category: Category,
    /// One paragraph for the product page.
    pub description: String,
    /// Usual supplier.
    pub supplier_id: String,
    /// Static image paths under `/assets/products/`, one per line or comma separated.
    #[serde(default)]
    pub images: String,
}

/// Take the product off sale. Its history and past orders stay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Archive {
    /// Why, for the audit trail.
    #[serde(default)]
    pub reason: String,
}

/// Change the price. Carts keep the price they reserved at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChangePrice {
    /// New price in dollars, for example `12.50`. `decide` stores cents.
    pub price: String,
}

/// Change the reorder point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetReorderPoint {
    /// Reorder when available stock falls to this (0 to 10,000).
    pub reorder_point: u32,
}

/// Add stock that arrived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Restock {
    /// Where it came from: a purchase order, a delivery note.
    pub reference: String,
    /// Units.
    pub qty: u32,
}

/// Correct on-hand stock by hand, with a reason.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AdjustStock {
    /// Damage (a decrease), count (either way) or return (an increase).
    pub reason: AdjustReason,
    /// Units to add (positive) or take away (negative).
    pub change: i32,
    /// A note or reference.
    #[serde(default)]
    pub note: String,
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
        /// Change the listing's details.
        EditListing,
        /// Take the product off sale.
        Archive,
        /// Change the price.
        ChangePrice,
        /// Change the reorder point.
        SetReorderPoint,
        /// Add stock that arrived.
        Restock,
        /// Correct on-hand stock with a reason.
        AdjustStock,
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
        ..Listed::default()
    }
}

fn restocked(qty: u32) -> ProductEvent {
    Restocked {
        reference: "opening stock".into(),
        qty,
        ..Restocked::default()
    }
    .into()
}

fn stocked(qty: u32) -> Vec<ProductEvent> {
    vec![listed().into(), restocked(qty)]
}

fn listed_only() -> Vec<ProductEvent> {
    vec![listed().into()]
}

fn archived() -> ProductEvent {
    Archived {
        reason: "Discontinued".into(),
        ..Archived::default()
    }
    .into()
}

fn held(cart_id: &str, qty: u32) -> ProductEvent {
    Reserved {
        cart_id: cart_id.into(),
        qty,
        name: "Kibble".into(),
        unit_cents: 6_499,
    }
    .into()
}

fn check_qty(qty: u32) -> Result<(), ProductError> {
    if qty == 0 || qty > MAX_QTY {
        Err(ProductError::InvalidQuantity)
    } else {
        Ok(())
    }
}

fn actor(ctx: &Ctx) -> String {
    ctx.actor.clone().unwrap_or_default()
}

fn price_cents(text: &str) -> Result<u64, ProductError> {
    match crate::shared::cents_from_dollars(text) {
        Some(cents) if (1..=MAX_PRICE_CENTS).contains(&cents) => Ok(cents),
        _ => Err(ProductError::InvalidPrice),
    }
}

/// Checks shared by `List` and `EditListing`; returns the parsed image paths.
fn listing_fields(
    name: &str,
    supplier_id: &str,
    images: &str,
) -> Result<Vec<String>, ProductError> {
    if name.trim().is_empty() {
        return Err(ProductError::BlankName);
    }
    if supplier_id.trim().is_empty() {
        return Err(ProductError::UnknownSupplier);
    }
    image_paths(images)
}

/// Only listed products that are still on sale.
fn on_sale(product: &Product) -> Result<(), ProductError> {
    if !product.listed {
        Err(ProductError::NotListed)
    } else if product.archived {
        Err(ProductError::AlreadyArchived)
    } else {
        Ok(())
    }
}

fn list_input() -> List {
    let l = listed();
    List {
        name: l.name,
        category: l.category,
        price: "64.99".into(),
        description: l.description,
        reorder_point: 10,
        supplier_id: l.supplier_id,
        images: String::new(),
        variant_of: None,
    }
}

fn list() -> Command<Product, List> {
    command::<Product>("List")
        .summary("List a product")
        .description("Put a new SKU on sale with a name, category, price, description, supplier, reorder point and image paths. The form sends dollars; this command stores cents. The adapter checks the chosen supplier exists; `decide` sees only this product's stream.")
        .input::<List>()
        .emits::<Listed>()
        .rejects(ProductError::Forbidden, 403, "Only an admin can list a product.")
        .rejects(ProductError::AlreadyListed, 409, "This SKU is taken. Pick another SKU, or open the listed one.")
        .rejects(ProductError::BlankName, 422, "Give the product a name.")
        .rejects(ProductError::InvalidPrice, 422, "Send a price from $0.01 to $1,000.00.")
        .rejects(ProductError::UnknownSupplier, 422, "Pick one of the registered suppliers.")
        .rejects(ProductError::InvalidReorderPoint, 422, "Send a reorder point from 0 to 10000.")
        .rejects(ProductError::InvalidImage, 422, "Up to 6 paths under /assets/products/ ending in .webp, .png, .jpg, .avif or .svg.")
        .rejects(ProductError::InvalidVariant, 422, "Leave it blank, or name an existing SKU such as SKU-1042.")
        .decide_with_ctx(|product, input, ctx| {
            if !access::permits(ctx, &["admin"]) {
                return Err(ProductError::Forbidden);
            }
            if product.listed {
                return Err(ProductError::AlreadyListed);
            }
            if input.name.trim().is_empty() {
                return Err(ProductError::BlankName);
            }
            let price_cents = price_cents(&input.price)?;
            let images = listing_fields(&input.name, &input.supplier_id, &input.images)?;
            if input.reorder_point > MAX_QTY {
                return Err(ProductError::InvalidReorderPoint);
            }
            let variant_of = input
                .variant_of
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty());
            if variant_of.is_some_and(|v| !valid_sku(v) || ctx.aggregate_id.as_deref() == Some(v)) {
                return Err(ProductError::InvalidVariant);
            }
            Ok(Listed {
                name: input.name.trim().to_owned(),
                category: input.category,
                price_cents,
                description: input.description.trim().to_owned(),
                reorder_point: input.reorder_point,
                supplier_id: input.supplier_id.trim().to_owned(),
                images,
                variant_of: variant_of.map(str::to_owned),
                by: actor(ctx),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            let input = list_input();
            vec![
                scenario("An admin lists a product")
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .at(1_000)
                    .when(List {
                        images: "/assets/products/SKU-1042.webp, /assets/products/SKU-1042-back.webp".into(),
                        ..input.clone()
                    })
                    .then("command emits Listed")
                    .and("event has price_cents 6499")
                    .and(r#"event has images.1 "/assets/products/SKU-1042-back.webp""#)
                    .and(r#"event has by "Sam Rivera""#)
                    .and("event has at_ms 1000")
                    .and("state has listed true")
                    .and("state has reorder_point 10")
                    .and("state has on_hand 0"),
                scenario("A variant is its own SKU grouped under another")
                    .as_tenant("admin")
                    .when(List {
                        name: "Trailhead Salmon Kibble 6 kg".into(),
                        price: "36.99".into(),
                        variant_of: Some("SKU-1042".into()),
                        ..input.clone()
                    })
                    .then("command emits Listed")
                    .and(r#"event has variant_of "SKU-1042""#)
                    .and(r#"state has variant_of "SKU-1042""#),
                scenario("Ops cannot list a product")
                    .as_tenant("ops")
                    .when(input.clone())
                    .then("command is rejected with forbidden"),
                scenario("A shopper cannot list a product")
                    .as_tenant("cart_1")
                    .when(input.clone())
                    .then("command is rejected with forbidden"),
                scenario("Listing a SKU that is already listed is rejected")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .when(input.clone())
                    .then("command is rejected with already_listed"),
                scenario("An archived SKU cannot be listed again")
                    .given_events([listed().into(), archived()])
                    .as_tenant("admin")
                    .when(input.clone())
                    .then("command is rejected with already_listed"),
                scenario("A blank name is rejected")
                    .as_tenant("admin")
                    .when(List { name: "  ".into(), ..input.clone() })
                    .then("command is rejected with blank_name"),
                scenario("A free product is rejected")
                    .as_tenant("admin")
                    .when(List { price: "0".into(), ..input.clone() })
                    .then("command is rejected with invalid_price"),
                scenario("A listing price that is not a number is rejected")
                    .as_tenant("admin")
                    .when(List { price: "cheap".into(), ..input.clone() })
                    .then("command is rejected with invalid_price"),
                scenario("A product without a supplier is rejected")
                    .as_tenant("admin")
                    .when(List { supplier_id: String::new(), ..input.clone() })
                    .then("command is rejected with unknown_supplier"),
                scenario("A listing reorder point above the maximum is rejected")
                    .as_tenant("admin")
                    .when(List { reorder_point: 10_001, ..input.clone() })
                    .then("command is rejected with invalid_reorder_point"),
                scenario("An image outside /assets/products is rejected")
                    .as_tenant("admin")
                    .when(List { images: "https://example.com/kibble.webp".into(), ..input.clone() })
                    .then("command is rejected with invalid_image"),
                scenario("A variant of something that is not a SKU is rejected")
                    .as_tenant("admin")
                    .when(List { variant_of: Some("kibble please".into()), ..input })
                    .then("command is rejected with invalid_variant"),
            ]
        })
}

fn edit_listing() -> Command<Product, EditListing> {
    command::<Product>("EditListing")
        .summary("Edit the listing")
        .description("Changes the name, category, description, supplier and images. The price stays on ChangePrice, so carts keep the price they reserved at. The SKU never changes.")
        .input::<EditListing>()
        .emits::<ListingEdited>()
        .rejects(ProductError::Forbidden, 403, "Only an admin can edit a listing.")
        .rejects(ProductError::NotListed, 404, "List the product first.")
        .rejects(ProductError::AlreadyArchived, 409, "An archived product is read-only.")
        .rejects(ProductError::BlankName, 422, "Give the product a name.")
        .rejects(ProductError::UnknownSupplier, 422, "Pick one of the registered suppliers.")
        .rejects(ProductError::InvalidImage, 422, "Up to 6 paths under /assets/products/ ending in .webp, .png, .jpg, .avif or .svg.")
        .decide_with_ctx(|product, input, ctx| {
            if !access::permits(ctx, &["admin"]) {
                return Err(ProductError::Forbidden);
            }
            on_sale(product)?;
            let images = listing_fields(&input.name, &input.supplier_id, &input.images)?;
            Ok(ListingEdited {
                name: input.name.trim().to_owned(),
                category: input.category,
                description: input.description.trim().to_owned(),
                supplier_id: input.supplier_id.trim().to_owned(),
                images,
                by: actor(ctx),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            let input = EditListing {
                name: "Trailhead Salmon Kibble, 12 kg bag".into(),
                category: Category::Dog,
                description: "Wild salmon first, then oats.".into(),
                supplier_id: "sup-trailhead".into(),
                images: "/assets/products/SKU-1042.webp".into(),
            };
            vec![
                scenario("An admin edits the listing")
                    .given_events(stocked(5))
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .when(input.clone())
                    .then("command emits ListingEdited")
                    .and(r#"state has name "Trailhead Salmon Kibble, 12 kg bag""#)
                    .and(r#"state has description "Wild salmon first, then oats.""#)
                    .and(r#"state has supplier_id "sup-trailhead""#)
                    .and(r#"state has images.0 "/assets/products/SKU-1042.webp""#)
                    .and("state has price_cents 6499")
                    .and("state has on_hand 5"),
                scenario("Ops cannot edit a listing")
                    .given_events(listed_only())
                    .as_tenant("ops")
                    .when(input.clone())
                    .then("command is rejected with forbidden"),
                scenario("Editing an unlisted product is rejected")
                    .as_tenant("admin")
                    .when(input.clone())
                    .then("command is rejected with not_listed"),
                scenario("An archived product cannot be edited")
                    .given_events([listed().into(), archived()])
                    .as_tenant("admin")
                    .when(input.clone())
                    .then("command is rejected with archived"),
                scenario("Blanking the name is rejected")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .when(EditListing { name: String::new(), ..input.clone() })
                    .then("command is rejected with blank_name"),
                scenario("Clearing the supplier is rejected")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .when(EditListing { supplier_id: " ".into(), ..input.clone() })
                    .then("command is rejected with unknown_supplier"),
                scenario("An image path that climbs out of the folder is rejected")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .when(EditListing { images: "/assets/products/../secret.png".into(), ..input })
                    .then("command is rejected with invalid_image"),
            ]
        })
}

fn archive() -> Command<Product, Archive> {
    command::<Product>("Archive")
        .summary("Archive the product")
        .description("Takes it off sale: it leaves the shop and no new cart can hold it. Carts that already hold units keep them until they check out or let go. Stock history and past orders stay.")
        .input::<Archive>()
        .emits::<Archived>()
        .rejects(ProductError::Forbidden, 403, "Only an admin can archive a product.")
        .rejects(ProductError::NotListed, 404, "There is nothing to archive.")
        .rejects(ProductError::AlreadyArchived, 409, "It is already archived.")
        .decide_with_ctx(|product, input, ctx| {
            if !access::permits(ctx, &["admin"]) {
                return Err(ProductError::Forbidden);
            }
            on_sale(product)?;
            Ok(Archived {
                reason: input.reason.trim().to_owned(),
                held: product.reserved(),
                by: actor(ctx),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            let input = Archive { reason: "Discontinued by the supplier".into() };
            let mut in_a_cart = stocked(5);
            in_a_cart.push(held("cart_1", 2));
            vec![
                scenario("An admin archives a product")
                    .given_events(stocked(5))
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .when(input.clone())
                    .then("command emits Archived")
                    .and("state has archived true")
                    .and("state has listed true")
                    .and("state has on_hand 5"),
                scenario("Carts that hold units keep them after the archive")
                    .given_events(in_a_cart)
                    .as_tenant("admin")
                    .when(input.clone())
                    .then("command emits Archived")
                    .and("event has held 2")
                    .and("state has reservations.cart_1 2"),
                scenario("Support cannot archive a product")
                    .given_events(listed_only())
                    .as_tenant("support")
                    .when(input.clone())
                    .then("command is rejected with forbidden"),
                scenario("Archiving a product that is not listed is rejected")
                    .as_tenant("admin")
                    .when(input.clone())
                    .then("command is rejected with not_listed"),
                scenario("Archiving twice is rejected")
                    .given_events([listed().into(), archived()])
                    .as_tenant("admin")
                    .when(input)
                    .then("command is rejected with archived"),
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
        .rejects(ProductError::AlreadyArchived, 409, "An archived product is read-only.")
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
            on_sale(product)?;
            Ok(PriceChanged {
                price_cents: price_cents(&input.price)?,
                previous_cents: product.price_cents,
                by: actor(ctx),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("An admin changes the price")
                    .given_events(listed_only())
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .at(2_000)
                    .when(ChangePrice {
                        price: "59.99".into(),
                    })
                    .then("command emits PriceChanged")
                    .and("event has previous_cents 6499")
                    .and(r#"event has by "Sam Rivera""#)
                    .and("event has at_ms 2000")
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
                scenario("Pricing an archived product is rejected")
                    .given_events([listed().into(), archived()])
                    .as_tenant("admin")
                    .when(ChangePrice {
                        price: "59.99".into(),
                    })
                    .then("command is rejected with archived"),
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

fn set_reorder_point() -> Command<Product, SetReorderPoint> {
    command::<Product>("SetReorderPoint")
        .summary("Set the reorder point")
        .description("The low-stock tab, the reorder queue and the purchase-order suggestions use the new value as soon as it is saved.")
        .input::<SetReorderPoint>()
        .emits::<ReorderPointChanged>()
        .rejects(ProductError::Forbidden, 403, "Only admin or ops can set the reorder point.")
        .rejects(ProductError::NotListed, 404, "List the product first.")
        .rejects(ProductError::AlreadyArchived, 409, "An archived product is not reordered.")
        .rejects(ProductError::InvalidReorderPoint, 422, "Send a reorder point from 0 to 10000.")
        .decide_with_ctx(|product, input, ctx| {
            if !access::permits(ctx, &["admin", "ops"]) {
                return Err(ProductError::Forbidden);
            }
            on_sale(product)?;
            if input.reorder_point > MAX_QTY {
                return Err(ProductError::InvalidReorderPoint);
            }
            Ok(ReorderPointChanged {
                reorder_point: input.reorder_point,
                previous: product.reorder_point,
                by: actor(ctx),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Ops raises the reorder point")
                    .given_events(stocked(12))
                    .as_tenant("ops")
                    .as_actor("Riley Chen")
                    .when(SetReorderPoint { reorder_point: 15 })
                    .then("command emits ReorderPointChanged")
                    .and("event has previous 10")
                    .and("state has reorder_point 15"),
                scenario("Support cannot set the reorder point")
                    .given_events(stocked(12))
                    .as_tenant("support")
                    .when(SetReorderPoint { reorder_point: 15 })
                    .then("command is rejected with forbidden"),
                scenario("Setting the reorder point of an unlisted product is rejected")
                    .as_tenant("ops")
                    .when(SetReorderPoint { reorder_point: 15 })
                    .then("command is rejected with not_listed"),
                scenario("An archived product has no reorder point to set")
                    .given_events([listed().into(), archived()])
                    .as_tenant("ops")
                    .when(SetReorderPoint { reorder_point: 15 })
                    .then("command is rejected with archived"),
                scenario("A reorder point above the maximum is rejected")
                    .given_events(stocked(12))
                    .as_tenant("admin")
                    .when(SetReorderPoint { reorder_point: 10_001 })
                    .then("command is rejected with invalid_reorder_point"),
            ]
        })
}

fn restock() -> Command<Product, Restock> {
    command::<Product>("Restock")
        .summary("Receive stock")
        .description("Units arrived: from a received purchase order (the restock process), or a small delivery received on the product page. The reference says where they came from. An archived product can still receive what was already on order.")
        .input::<Restock>()
        .emits::<Restocked>()
        .rejects(ProductError::NotListed, 404, "List the product first.")
        .rejects(ProductError::InvalidQuantity, 422, "Send 1 to 10000 units.")
        .rejects(ProductError::MissingReference, 422, "Give a purchase order or delivery note.")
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
            product.on_hand.checked_add(input.qty).ok_or(ProductError::InvalidQuantity)?;
            if input.reference.trim().is_empty() {
                return Err(ProductError::MissingReference);
            }
            Ok(Restocked {
                reference: input.reference.trim().to_owned(),
                qty: input.qty,
                by: actor(ctx),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            vec![
                scenario("Restock adds to on hand")
                    .given_events(stocked(5))
                    .as_tenant("admin")
                    .as_actor("Sam Rivera")
                    .at(3_000)
                    .when(Restock {
                        reference: "PO-2306".into(),
                        qty: 20,
                    })
                    .then("command emits Restocked")
                    .and(r#"event has by "Sam Rivera""#)
                    .and("event has at_ms 3000")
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
                scenario("Receiving beyond the stock counter is rejected")
                    .given_events(stocked(u32::MAX))
                    .as_tenant("ops")
                    .when(Restock { reference: "overflow".into(), qty: 1 })
                    .then_rejected(ProductError::InvalidQuantity),
                scenario("Stock without a reference is rejected")
                    .given_events(listed_only())
                    .as_tenant("ops")
                    .when(Restock {
                        reference: " ".into(),
                        qty: 4,
                    })
                    .then("command is rejected with missing_reference"),
            ]
        })
}

fn adjust_stock() -> Command<Product, AdjustStock> {
    command::<Product>("AdjustStock")
        .summary("Adjust stock")
        .description("Corrects on hand with a reason: damage takes units away, a return adds them, a recount goes either way. On hand can never drop below what carts hold.")
        .input::<AdjustStock>()
        .emits::<StockAdjusted>()
        .rejects(ProductError::Forbidden, 403, "Only admin or ops can adjust stock.")
        .rejects(ProductError::NotListed, 404, "List the product first.")
        .rejects(ProductError::InvalidQuantity, 422, "Send a change from -10000 to 10000, not 0.")
        .rejects(ProductError::InvalidAdjustment, 422, "Use a negative change for damage and a positive one for a return.")
        .rejects(ProductError::BelowReserved, 409, "Carts hold some of these units. Take away at most on hand minus held.")
        .decide_with_ctx(|product, input, ctx| {
            if !access::permits(ctx, &["admin", "ops"]) {
                return Err(ProductError::Forbidden);
            }
            if !product.listed {
                return Err(ProductError::NotListed);
            }
            check_qty(input.change.unsigned_abs())?;
            let wrong_way = match input.reason {
                AdjustReason::Damage => input.change > 0,
                AdjustReason::Return => input.change < 0,
                AdjustReason::Count => false,
            };
            if wrong_way {
                return Err(ProductError::InvalidAdjustment);
            }
            let after = i64::from(product.on_hand) + i64::from(input.change);
            if after < i64::from(product.reserved()) {
                return Err(ProductError::BelowReserved);
            }
            Ok(StockAdjusted {
                reason: input.reason,
                change: input.change,
                on_hand_after: u32::try_from(after).map_err(|_| ProductError::InvalidQuantity)?,
                note: input.note.trim().to_owned(),
                by: actor(ctx),
                at_ms: ctx.now_ms,
            })
        })
        .behaviors(|scenario| {
            let mut in_a_cart = stocked(5);
            in_a_cart.push(held("cart_1", 3));
            let adjust = |reason, change| AdjustStock { reason, change, note: "Aisle 4".into() };
            vec![
                scenario("Damaged units are written off")
                    .given_events(stocked(10))
                    .as_tenant("ops")
                    .as_actor("Riley Chen")
                    .at(4_000)
                    .when(adjust(AdjustReason::Damage, -2))
                    .then("command emits StockAdjusted")
                    .and(r#"event has reason "Damage""#)
                    .and("event has change -2")
                    .and("event has on_hand_after 8")
                    .and(r#"event has note "Aisle 4""#)
                    .and(r#"event has by "Riley Chen""#)
                    .and("event has at_ms 4000")
                    .and("state has on_hand 8"),
                scenario("A recount can find stock")
                    .given_events(stocked(10))
                    .as_tenant("admin")
                    .when(adjust(AdjustReason::Count, 3))
                    .then("command emits StockAdjusted")
                    .and(r#"event has reason "Count""#)
                    .and("state has on_hand 13"),
                scenario("A recount can record shrinkage")
                    .given_events(stocked(10))
                    .as_tenant("admin")
                    .when(adjust(AdjustReason::Count, -1))
                    .then("command emits StockAdjusted")
                    .and("state has on_hand 9"),
                scenario("A customer return goes back on the shelf")
                    .given_events(stocked(10))
                    .as_tenant("ops")
                    .when(adjust(AdjustReason::Return, 1))
                    .then("command emits StockAdjusted")
                    .and(r#"event has reason "Return""#)
                    .and("state has on_hand 11"),
                scenario("A decrease below what carts hold is rejected")
                    .given_events(in_a_cart.clone())
                    .as_tenant("ops")
                    .when(adjust(AdjustReason::Damage, -3))
                    .then("command is rejected with below_reserved"),
                scenario("A decrease down to what carts hold is allowed")
                    .given_events(in_a_cart)
                    .as_tenant("ops")
                    .when(adjust(AdjustReason::Damage, -2))
                    .then("command emits StockAdjusted")
                    .and("state has on_hand 3"),
                scenario("Damage that adds units is rejected")
                    .given_events(stocked(10))
                    .as_tenant("ops")
                    .when(adjust(AdjustReason::Damage, 2))
                    .then("command is rejected with invalid_adjustment"),
                scenario("A return that takes units away is rejected")
                    .given_events(stocked(10))
                    .as_tenant("ops")
                    .when(adjust(AdjustReason::Return, -2))
                    .then("command is rejected with invalid_adjustment"),
                scenario("A count beyond the stock counter is rejected")
                    .given_events(stocked(u32::MAX))
                    .as_tenant("ops")
                    .when(adjust(AdjustReason::Count, 1))
                    .then_rejected(ProductError::InvalidQuantity),
                scenario("A change of zero is rejected")
                    .given_events(stocked(10))
                    .as_tenant("ops")
                    .when(adjust(AdjustReason::Count, 0))
                    .then("command is rejected with invalid_quantity"),
                scenario("Support cannot adjust stock")
                    .given_events(stocked(10))
                    .as_tenant("support")
                    .when(adjust(AdjustReason::Count, 1))
                    .then("command is rejected with forbidden"),
                scenario("A shopper cannot adjust stock")
                    .given_events(stocked(10))
                    .as_tenant("cart_1")
                    .when(adjust(AdjustReason::Count, 1))
                    .then("command is rejected with forbidden"),
                scenario("Adjusting an unlisted product is rejected")
                    .as_tenant("ops")
                    .when(adjust(AdjustReason::Count, 1))
                    .then("command is rejected with not_listed"),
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
                scenario("An archived product records a failed reservation, so the cart drops the line")
                    .given_events(stocked(5))
                    .given_events([archived()])
                    .when(Reserve { cart_id: "cart_1".into(), qty: 1 })
                    .then("command emits ReservationFailed")
                    .and("event has available 0"),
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
                scenario("After an archive only the guest's own units move")
                    .given_events(stocked(5))
                    .given_events([held("cart_guest", 1), archived()])
                    .when(TransferHold { from_cart_id: "cart_guest".into(), to_cart_id: "cart_account".into(), qty: 3 })
                    .then("command emits Transferred")
                    .and("event has qty 1"),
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
        .decide_with_ctx(|product, input, ctx| {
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
                at_ms: ctx.now_ms,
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
                scenario("A cart that held units before the archive can still buy them")
                    .given_events(stocked(5))
                    .given_events([held("cart_1", 2), archived()])
                    .when(Commit {
                        cart_id: "cart_1".into(),
                        order_id: "ord-2".into(),
                    })
                    .then("command emits Committed")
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
        .doc("A product on sale and its stock: on hand, held for carts, and sold. Admins list, edit and archive it; admin or ops receive and adjust stock and set the reorder point.")
        .evolve(|p, event| match event {
            ProductEvent::Listed(e) => {
                p.listed = true;
                p.name.clone_from(&e.name);
                p.category = e.category;
                p.price_cents = e.price_cents;
                p.description.clone_from(&e.description);
                p.supplier_id.clone_from(&e.supplier_id);
                p.reorder_point = e.reorder_point;
                p.images.clone_from(&e.images);
                p.variant_of.clone_from(&e.variant_of);
            }
            ProductEvent::ListingEdited(e) => {
                p.name.clone_from(&e.name);
                p.category = e.category;
                p.description.clone_from(&e.description);
                p.supplier_id.clone_from(&e.supplier_id);
                p.images.clone_from(&e.images);
            }
            ProductEvent::Archived(_) => p.archived = true,
            ProductEvent::PriceChanged(e) => p.price_cents = e.price_cents,
            ProductEvent::ReorderPointChanged(e) => p.reorder_point = e.reorder_point,
            ProductEvent::Restocked(e) => p.on_hand = p.on_hand.saturating_add(e.qty),
            ProductEvent::StockAdjusted(e) => p.on_hand = e.on_hand_after,
            ProductEvent::Reserved(e) => {
                let held = p.reservations.entry(e.cart_id.clone()).or_default();
                *held = held.saturating_add(e.qty);
            }
            ProductEvent::ReservationFailed(_) => {}
            ProductEvent::Transferred(e) => {
                if e.still_held == 0 {
                    p.reservations.remove(&e.from_cart_id);
                } else {
                    p.reservations.insert(e.from_cart_id.clone(), e.still_held);
                }
                if e.qty > 0 {
                    let held = p.reservations.entry(e.to_cart_id.clone()).or_default();
                    *held = held.saturating_add(e.qty);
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
        // Version 1 events predate image paths and audit payload fields. Defaults mean
        // unknown historical actor/time, never an invented identity or timestamp.
        .event(triad_core::blocks::event::<Listed>().version(2).upcast_from(1, legacy_product_event))
        .event(triad_core::blocks::event::<PriceChanged>().version(2).upcast_from(1, legacy_product_event))
        .event(triad_core::blocks::event::<Restocked>().version(2).upcast_from(1, legacy_product_event))
        .event(triad_core::blocks::event::<Committed>().version(2).upcast_from(1, legacy_product_event))
        .command(list())
        .command(edit_listing())
        .command(archive())
        .command(change_price())
        .command(set_reorder_point())
        .command(restock())
        .command(adjust_stock())
        .command(reserve())
        .command(release())
        .command(transfer_hold())
        .command(commit())
}

triad_core::bind_aggregate!(Product, ProductCommand, product);

// Deserialize with the explicit legacy defaults, then serialize the current payload.
fn legacy_product_event(value: serde_json::Value) -> Result<serde_json::Value, String> {
    let event: ProductEvent = serde_json::from_value(value).map_err(|e| e.to_string())?;
    serde_json::to_value(event).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_listing_upcasts_without_inventing_audit_data() {
        let before = serde_json::json!({"Listed": {
            "name": "Kibble", "category": "Dog", "price_cents": 6499,
            "description": "Original listing", "reorder_point": 10,
            "supplier_id": "sup-northwood"
        }});
        let after = legacy_product_event(before.clone()).unwrap();
        assert_eq!(
            after["Listed"]["price_cents"],
            before["Listed"]["price_cents"]
        );
        assert_eq!(after["Listed"]["images"], serde_json::json!([]));
        assert_eq!(after["Listed"]["by"], "");
        assert_eq!(after["Listed"]["at_ms"], 0);
        assert!(serde_json::from_value::<ProductEvent>(after).is_ok());
    }

    #[test]
    fn skus() {
        assert!(valid_sku("SKU-1042"));
        assert!(valid_sku("DOG-KIBBLE-6KG"));
        assert!(!valid_sku("sku-1042"));
        assert!(!valid_sku("1042"));
        assert!(!valid_sku("AB"));
        assert!(!valid_sku("SKU 1042"));
    }

    #[test]
    fn image_paths_split_and_check() {
        assert_eq!(
            image_paths(" /assets/products/a.webp,\n/assets/products/b.PNG \n"),
            Ok(vec![
                "/assets/products/a.webp".into(),
                "/assets/products/b.PNG".into()
            ])
        );
        assert_eq!(image_paths(""), Ok(Vec::new()));
        assert!(image_paths("/assets/products/").is_err());
        assert!(image_paths("/assets/products/a.exe").is_err());
        assert!(image_paths("/assets/products/a\".webp").is_err());
    }
}
