//! `cart_line`: one line in the cart, with its quantity controls.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

use super::Tone;
use super::badge::{BadgeProps, badge};
use super::icon::{Icon, svg};

/// A cart line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CartLineProps {
    /// SKU.
    pub sku: String,
    /// Name; empty until stock confirms the line.
    pub name: String,
    /// Price per unit in cents, set by the product when it reserved the stock.
    pub unit_cents: u64,
    /// Units.
    pub qty: u32,
    /// Stock has not answered yet.
    pub pending: bool,
}

/// The line with `controls` (the quantity forms) at the right.
#[must_use]
pub fn cart_line_with(props: &CartLineProps, controls: Markup) -> Markup {
    let name = if props.name.is_empty() {
        props.sku.as_str()
    } else {
        props.name.as_str()
    };
    html! {
        li.cart-line aria-busy=[props.pending.then_some("true")] {
            span.cart-line-tile aria-hidden="true" { (svg(Icon::Box, 22)) }
            span.cart-line-main {
                a.cart-line-name href=(format!("/products/{}", props.sku)) { (name) }
                @if props.pending {
                    (badge(&BadgeProps { label: "Checking stock…".into(), tone: Tone::Info, ..BadgeProps::default() }))
                } @else {
                    span.cart-line-unit { (pawtrace::shared::money(props.unit_cents)) " each" }
                }
            }
            span.cart-line-controls { (controls) }
            span.cart-line-total {
                @if props.pending { "—" } @else { (pawtrace::shared::money(props.unit_cents * u64::from(props.qty))) }
            }
        }
    }
}

/// Renders the line with a read-only quantity, for the gallery and the checkout summary.
#[must_use]
pub fn cart_line(props: &CartLineProps) -> Markup {
    cart_line_with(props, html! { span.qty-readonly { "× " (props.qty) } })
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<CartLineProps> {
    // A line is a list item, so the gallery shows it in the list the cart page puts it in.
    Component::new("cart_line", |props: &CartLineProps| {
        html! { ul.cart-lines { (cart_line(props)) } }
    })
        .group("Shop")
        .notes("In the cart, the controls slot holds three command forms: one less (`DecreaseItem`), one more (`AddItem`) and remove (`RemoveItem`). A line is pending until the product reserves stock and sets the price.")
        .example("confirmed", CartLineProps { sku: "SKU-1042".into(), name: "Trailhead Salmon Kibble, 12 kg".into(), unit_cents: 6_400, qty: 2, pending: false })
        .example("pending", CartLineProps { sku: "SKU-2010".into(), name: String::new(), unit_cents: 0, qty: 1, pending: true })
}
