//! `product_card`: one product in a grid, with its price and stock.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

use super::Tone;
use super::badge::{BadgeProps, badge};
use super::icon::{Icon, svg};

/// A product card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProductCardProps {
    /// SKU; the card links to `/products/{sku}`.
    pub sku: String,
    /// Name.
    pub name: String,
    /// Category label.
    pub category: String,
    /// The category's icon, drawn on the tile.
    pub icon: Icon,
    /// Price in cents.
    pub price_cents: u64,
    /// Units a cart can take.
    pub available: u32,
    /// At or below the reorder point.
    pub low: bool,
}

/// The stock badge: out, only N left, or in stock. A word, never only a colour.
#[must_use]
pub fn stock_badge(available: u32, low: bool) -> BadgeProps {
    let (label, tone) = if available == 0 {
        ("Out of stock".to_owned(), Tone::Bad)
    } else if low {
        (format!("Only {available} left"), Tone::Warn)
    } else {
        ("In stock".to_owned(), Tone::Ok)
    };
    BadgeProps {
        label,
        tone,
        ..BadgeProps::default()
    }
}

/// Renders the card. The whole card is one link, named by the product.
#[must_use]
pub fn product_card(props: &ProductCardProps) -> Markup {
    html! {
        a.product-card href=(format!("/products/{}", props.sku)) {
            span.product-tile aria-hidden="true" { (svg(props.icon, 40)) }
            span.product-body {
                span.product-category { (props.category) }
                span.product-name { (props.name) }
                span.product-foot {
                    span.product-price { (pawtrace::shared::money(props.price_cents)) }
                    (badge(&stock_badge(props.available, props.low)))
                }
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<ProductCardProps> {
    let kibble = ProductCardProps {
        sku: "SKU-1042".into(),
        name: "Trailhead Salmon Kibble, 12 kg".into(),
        category: "Dog".into(),
        icon: Icon::Bone,
        price_cents: 6_400,
        available: 42,
        low: false,
    };
    Component::new("product_card", product_card)
        .group("Shop")
        .notes(
            "One link per card. Stock is a badge with a word: in stock, only N left, out of stock.",
        )
        .example("in_stock", kibble.clone())
        .example(
            "low",
            ProductCardProps {
                available: 3,
                low: true,
                ..kibble.clone()
            },
        )
        .example(
            "out",
            ProductCardProps {
                sku: "SKU-3002".into(),
                name: "Nano Aquarium Filter".into(),
                category: "Fish".into(),
                icon: Icon::Fish,
                price_cents: 3_499,
                available: 0,
                low: true,
            },
        )
}
