//! Pawtrace's components: typed functions that return markup, each with named examples in the
//! gallery (`/_triad/components` in debug builds). Pages are built only from these.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Gallery;

pub mod admin_shell;
pub mod alert;
pub mod auth_layout;
pub mod badge;
pub mod button;
pub mod card;
pub mod cart_line;
pub mod category_tile;
pub mod charts;
pub mod checkbox;
pub mod code_block;
pub mod data_table;
pub mod drawer;
pub mod dropdown_menu;
pub mod empty_state;
pub mod form_field;
pub mod hero;
pub mod icon;
pub mod input;
pub mod link;
pub mod modal;
pub mod order_steps;
pub mod order_totals;
pub mod page_header;
pub mod pagination;
pub mod product_card;
pub mod select;
pub mod shop_header;
pub mod stat_tile;
pub mod stock_card;
pub mod tabs;
pub mod theme_toggle;
pub mod timeline;
pub mod tour_step;

/// What a colour means. Status tones are reserved for status and always come with a word or an
/// icon, never colour alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Tone {
    /// No meaning.
    #[default]
    Neutral,
    /// The brand colour.
    Accent,
    /// Done, healthy, paid.
    Ok,
    /// Needs attention soon.
    Warn,
    /// Failed, declined, out of stock.
    Bad,
    /// In progress, for your information.
    Info,
    /// Something else that needs its own colour (a segment, a tag).
    Violet,
}

impl Tone {
    /// The CSS class that sets `--tone` and `--tone-soft`.
    #[must_use]
    pub fn class(self) -> &'static str {
        match self {
            Tone::Neutral => "tone-neutral",
            Tone::Accent => "tone-accent",
            Tone::Ok => "tone-ok",
            Tone::Warn => "tone-warn",
            Tone::Bad => "tone-bad",
            Tone::Info => "tone-info",
            Tone::Violet => "tone-violet",
        }
    }
}

/// Control height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Size {
    /// Toolbars and table rows.
    Sm,
    /// Forms.
    #[default]
    Md,
    /// The one big call to action.
    Lg,
}

/// Every component, for the gallery and its snapshot and accessibility tests.
#[must_use]
pub fn gallery() -> Gallery {
    Gallery::new()
        .brand("Shop", "brand-shop")
        .brand("Admin", "brand-admin")
        // Base
        .component(icon::component())
        .component(icon::sheet_component())
        .component(button::component())
        .component(link::component())
        .component(link::breadcrumb_component())
        .component(badge::component())
        // Forms
        .component(input::component())
        .component(select::component())
        .component(checkbox::component())
        .component(form_field::component())
        // Layout and feedback
        .component(card::component())
        .component(page_header::component())
        .component(alert::component())
        .component(modal::component())
        .component(empty_state::component())
        // Navigation
        .component(tabs::component())
        .component(dropdown_menu::component())
        .component(theme_toggle::component())
        .component(pagination::component())
        // Data
        .component(data_table::component())
        .component(stat_tile::component())
        .component(charts::sparkline_component())
        .component(charts::line_chart_component())
        .component(charts::bar_chart_component())
        .component(charts::share_bar_component())
        // Shells
        .component(shop_header::component())
        .component(shop_header::footer_component())
        .component(admin_shell::component())
        .component(auth_layout::component())
        .component(drawer::component())
        // Shop
        .component(hero::component())
        .component(category_tile::component())
        .component(product_card::component())
        .component(stock_card::component())
        .component(cart_line::component())
        .component(order_totals::component())
        .component(order_steps::component())
        .component(timeline::component())
        // Tour
        .component(code_block::component())
        .component(tour_step::component())
}
