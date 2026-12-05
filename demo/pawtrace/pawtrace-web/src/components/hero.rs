//! `hero`: the storefront's opening section. A two-line headline, a lede, two actions, and a
//! grid of three tiles: a large drifting icon, a small one, and a dark promise tile.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::Size;
use super::button::{ButtonProps, ButtonVariant, button};
use super::icon::{Icon, IconProps, icon_view};

/// The hero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HeroProps {
    /// The headline's first line.
    pub title: String,
    /// The headline's second line, in the accent colour.
    pub accent: String,
    /// The paragraph under the headline.
    pub lede: String,
    /// The primary action: label, href.
    pub primary: (String, String),
    /// The secondary action: label, href.
    pub secondary: (String, String),
    /// The dark tile's heading.
    pub promise: String,
    /// The dark tile's line of detail.
    pub promise_detail: String,
    /// The large tile's icon.
    pub art: Icon,
    /// The small tile's icon.
    pub art_small: Icon,
}

impl Default for HeroProps {
    fn default() -> Self {
        Self {
            title: "Everything your pet needs.".into(),
            accent: "Every change on the record.".into(),
            lede: "Pawtrace is a full pet store running on triad-rs. Carts, stock, payments and \
                   shipping are aggregates in their own bounded contexts, and every page you \
                   browse is served from a read model built from the event log."
                .into(),
            primary: ("Shop best sellers".into(), "#best-sellers".into()),
            secondary: ("See how it's built".into(), "/_triad".into()),
            promise: "Free delivery over $49.00".into(),
            promise_detail: "Most orders arrive in 2 days across BC and Alberta.".into(),
            art: Icon::Bone,
            art_small: Icon::Yarn,
        }
    }
}

/// Renders the hero.
#[must_use]
pub fn hero(props: &HeroProps) -> Markup {
    html! {
        section.hero aria-labelledby="hero-title" {
            div.hero-text {
                h1.hero-title id="hero-title" {
                    span.hero-line { (props.title) }
                    " "
                    span.hero-line.hero-accent { (props.accent) }
                }
                p.hero-lede.motion-rise.motion-d1 { (props.lede) }
                div.hero-actions.motion-rise.motion-d2 {
                    (button(&ButtonProps::new(&props.primary.0).size(Size::Lg).icon(Icon::ArrowRight).href(&props.primary.1)))
                    (button(&ButtonProps::new(&props.secondary.0).variant(ButtonVariant::Secondary).size(Size::Lg).href(&props.secondary.1)))
                }
            }
            div.hero-tiles {
                div.hero-tile.hero-tile-art aria-hidden="true" {
                    span.drift { (icon_view(&IconProps { icon: props.art, size: 128, stroke: 1.0 })) }
                }
                div.hero-tile.hero-tile-small aria-hidden="true" {
                    span.drift.drift-late { (icon_view(&IconProps { icon: props.art_small, size: 64, stroke: 1.2 })) }
                }
                div.hero-tile.hero-tile-promise {
                    p.hero-promise { (props.promise) }
                    p.hero-promise-detail { (props.promise_detail) }
                }
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<HeroProps> {
    Component::new("hero", hero)
        .group("Shop")
        .layout(Layout::Padded)
        .notes(
            "The home page's `h1`. The headline's lines rise in one after the other, the lede and \
             actions follow, the tiles scale in and the two icons drift. With reduced motion \
             nothing moves. The icon tiles are decoration (`aria-hidden`); the dark tile is text.",
        )
        .example("home", HeroProps::default())
        .example(
            "cats",
            HeroProps {
                title: "Cat supplies.".into(),
                accent: "Held the moment you add them.".into(),
                lede: "Stock is reserved for your cart until you check out or leave.".into(),
                art: Icon::Yarn,
                art_small: Icon::Fish,
                ..HeroProps::default()
            },
        )
}
