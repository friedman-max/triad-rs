//! `stock_card`: how many a cart can take now, and why.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::badge::badge;
use super::product_card::stock_badge;

/// Stock figures.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StockCardProps {
    /// In the warehouse.
    pub on_hand: u32,
    /// Held for carts.
    pub reserved: u32,
    /// Reorder at or below this many available.
    pub reorder_point: u32,
}

/// Renders the card: a badge, the numbers in words, and a meter.
#[must_use]
pub fn stock_card(props: &StockCardProps) -> Markup {
    let available = props.on_hand.saturating_sub(props.reserved);
    let low = available <= props.reorder_point;
    let pct = (available * 100).checked_div(props.on_hand).unwrap_or(0);
    html! {
        div.stock-card {
            (badge(&stock_badge(available, low)))
            p.stock-figures {
                // Alternates with the number, so a live change replays the tick.
                strong.(if available % 2 == 0 { "tick-a" } else { "tick-b" }) { (available) " available" }
                " · " (props.reserved) " in other carts · " (props.on_hand) " in the warehouse"
            }
            meter.stock-meter min="0" max=(props.on_hand.max(1)) value=(available) low=(props.reorder_point) optimum=(props.on_hand.max(1))
                aria-label=(format!("{available} of {} available", props.on_hand)) { (pct) "%" }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<StockCardProps> {
    Component::new("stock_card", stock_card)
        .group("Shop")
        .layout(Layout::Centered)
        .notes("Live on the product page: every reservation in any cart changes it. A native `<meter>` with the numbers in words beside it.")
        .example("plenty", StockCardProps { on_hand: 22, reserved: 8, reorder_point: 10 })
        .example("low", StockCardProps { on_hand: 6, reserved: 3, reorder_point: 4 })
        .example("out", StockCardProps { on_hand: 3, reserved: 3, reorder_point: 3 })
}
