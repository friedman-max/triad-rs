//! `empty_state`: what an empty list says, and what to do next.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

use super::button::{ButtonProps, ButtonVariant, button};
use super::icon::{Icon, svg};

/// An empty state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EmptyStateProps {
    /// Picture.
    pub icon: Icon,
    /// One line.
    pub title: String,
    /// Why it is empty.
    pub body: String,
    /// The next step, as a link button.
    pub action: Option<(String, String)>,
}

/// Renders the empty state.
#[must_use]
pub fn empty_state(props: &EmptyStateProps) -> Markup {
    html! {
        div.empty-state {
            span.empty-icon { (svg(props.icon, 32)) }
            p.empty-title { (props.title) }
            p.empty-body { (props.body) }
            @if let Some((label, href)) = &props.action {
                (button(&ButtonProps::new(label.clone()).variant(ButtonVariant::Secondary).href(href.clone())))
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<EmptyStateProps> {
    Component::new("empty_state", empty_state)
        .group("Data")
        .notes("Say what would be here and how to get it there.")
        .example(
            "cart",
            EmptyStateProps {
                icon: Icon::Cart,
                title: "Your cart is empty".into(),
                body: "Add something and it shows up here, reserved for 30 minutes.".into(),
                action: Some(("Shop best sellers".into(), "/".into())),
            },
        )
        .example(
            "no_action",
            EmptyStateProps {
                icon: Icon::Note,
                title: "No notes yet".into(),
                body: "Notes you add are kept on the customer's record.".into(),
                action: None,
            },
        )
}
