//! `badge`: short status text with a tone.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::Tone;

/// Pill or dot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum BadgeStyle {
    /// A tinted pill.
    #[default]
    Pill,
    /// A coloured dot before plain text (stock levels).
    Dot,
    /// A round counter (cart, notifications).
    Count,
}

/// A badge.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BadgeProps {
    /// Text. Colour is never the only signal, so the words carry the meaning.
    pub label: String,
    /// Colour.
    pub tone: Tone,
    /// Shape.
    pub style: BadgeStyle,
}

impl BadgeProps {
    /// A pill.
    #[must_use]
    pub fn pill(label: impl Into<String>, tone: Tone) -> Self {
        Self {
            label: label.into(),
            tone,
            style: BadgeStyle::Pill,
        }
    }

    /// A dot and text.
    #[must_use]
    pub fn dot(label: impl Into<String>, tone: Tone) -> Self {
        Self {
            label: label.into(),
            tone,
            style: BadgeStyle::Dot,
        }
    }
}

/// Renders a badge.
#[must_use]
pub fn badge(props: &BadgeProps) -> Markup {
    let tone = props.tone.class();
    match props.style {
        BadgeStyle::Pill => html! { span class=(format!("badge {tone}")) { (props.label) } },
        BadgeStyle::Dot => {
            html! { span class=(format!("badge-dot {tone}")) { span.dot aria-hidden="true" {} (props.label) } }
        }
        BadgeStyle::Count => html! { span class=(format!("badge-count {tone}")) { (props.label) } },
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<BadgeProps> {
    Component::new("badge", badge)
        .group("Base")
        .layout(Layout::Centered)
        .notes("Status in a word or two. Pair the colour with words; the colour alone means nothing to a screen reader.")
        .example("ok", BadgeProps::pill("Paid", Tone::Ok))
        .example("warn", BadgeProps::pill("Awaiting stock", Tone::Warn))
        .example("bad", BadgeProps::pill("4 items need action", Tone::Bad))
        .example("info", BadgeProps::pill("Query", Tone::Info))
        .example("neutral", BadgeProps::pill("Inventory", Tone::Neutral))
        .example("stock_dot", BadgeProps::dot("14 available · 8 reserved", Tone::Ok))
        .example("low_dot", BadgeProps::dot("Only 3 left", Tone::Warn))
        .example("count", BadgeProps { label: "2".into(), tone: Tone::Accent, style: BadgeStyle::Count })
}
