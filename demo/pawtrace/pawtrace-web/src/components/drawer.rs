//! `drawer`: the inspector, a dark panel docked at the bottom of a page that shows what the
//! page did: the commands it sent and the events they recorded. Native `<details>`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::icon::{Icon, svg};

/// The inspector drawer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawerProps {
    /// Summary text ("Under the hood").
    pub title: String,
    /// A short count or status after the title ("3 events").
    pub badge: Option<String>,
    /// Open on load.
    pub open: bool,
    /// Lines, for the gallery: `(kind, text)` where kind is `command` or `event`.
    pub lines: Vec<(String, String)>,
}

/// The drawer around `body`.
#[must_use]
pub fn drawer_with(props: &DrawerProps, body: Markup) -> Markup {
    html! {
        details.drawer open[props.open] {
            summary.drawer-summary {
                (svg(Icon::Layers, 16))
                span { (props.title) }
                @if let Some(badge) = &props.badge { span.drawer-badge { (badge) } }
                span.drawer-chevron { (svg(Icon::ChevronUp, 16)) }
            }
            div.drawer-body { (body) }
        }
    }
}

/// One line of the inspector log.
#[must_use]
pub fn log_line(kind: &str, text: &str) -> Markup {
    html! {
        li class=(format!("log-line log-{kind}")) {
            span.log-kind { (kind) }
            code { (text) }
        }
    }
}

/// Renders the drawer with its lines.
#[must_use]
pub fn drawer(props: &DrawerProps) -> Markup {
    drawer_with(
        props,
        html! {
            ol.log { @for (kind, text) in &props.lines { (log_line(kind, text)) } }
        },
    )
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<DrawerProps> {
    Component::new("drawer", drawer)
        .group("Inspector")
        .layout(Layout::Fullscreen)
        .notes("Dark in every theme. A `<details>`, so it opens with Enter or Space and needs no script; its body can be a live view.")
        .example("open", DrawerProps {
            title: "Under the hood".into(), badge: Some("3 events".into()), open: true,
            lines: vec![
                ("command".into(), "Cart.AddItem { sku: \"DOG-SALMON-12\", qty: 1 }".into()),
                ("event".into(), "Cart.ItemAdded v4".into()),
                ("event".into(), "StockItem.StockReserved v12".into()),
            ],
        })
        .example("closed", DrawerProps { title: "Under the hood".into(), badge: None, open: false, lines: vec![] })
}
