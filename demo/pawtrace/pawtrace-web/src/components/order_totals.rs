//! `order_totals`: subtotal, shipping and total.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

/// Totals.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OrderTotalsProps {
    /// Sum of lines, in cents.
    pub subtotal_cents: u64,
    /// Shipping in cents; `None` before a delivery is chosen.
    pub shipping_cents: Option<u64>,
    /// The delivery's name ("Standard").
    pub delivery: Option<String>,
}

/// Renders the totals as a description list.
#[must_use]
pub fn order_totals(props: &OrderTotalsProps) -> Markup {
    let money = pawtrace::shared::money;
    html! {
        dl.totals {
            div { dt { "Subtotal" } dd { (money(props.subtotal_cents)) } }
            div {
                dt { "Shipping" @if let Some(d) = &props.delivery { " · " (d) } }
                dd {
                    @match props.shipping_cents {
                        Some(0) => "Free",
                        Some(c) => (money(c)),
                        None => "At checkout",
                    }
                }
            }
            div.totals-total { dt { "Total" } dd { (money(props.subtotal_cents + props.shipping_cents.unwrap_or(0))) } }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<OrderTotalsProps> {
    Component::new("order_totals", order_totals)
        .group("Shop")
        .layout(Layout::Centered)
        .notes("A `<dl>`: each row is a term and its amount. Shipping reads \"Free\", never $0.00.")
        .example(
            "cart",
            OrderTotalsProps {
                subtotal_cents: 7_699,
                shipping_cents: None,
                delivery: None,
            },
        )
        .example(
            "free",
            OrderTotalsProps {
                subtotal_cents: 7_699,
                shipping_cents: Some(0),
                delivery: Some("Standard".into()),
            },
        )
        .example(
            "express",
            OrderTotalsProps {
                subtotal_cents: 2_398,
                shipping_cents: Some(1_200),
                delivery: Some("Express".into()),
            },
        )
}
