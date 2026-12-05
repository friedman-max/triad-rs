//! `dropdown_menu`: a native `<details>` menu of links.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

/// One menu entry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MenuItem {
    /// Text.
    pub label: String,
    /// Link target.
    pub href: String,
}

/// A menu behind a button.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DropdownProps {
    /// The visible text of the summary button.
    pub label: String,
    /// Words read after the label by screen readers only, when the label is just initials.
    /// The accessible name still starts with the visible label (WCAG 2.5.3, label in name).
    pub detail: Option<String>,
    /// Entries.
    pub items: Vec<MenuItem>,
    /// Align the panel to the right edge of the button.
    pub align_end: bool,
    /// Open on load (for the gallery).
    pub open: bool,
}

/// Renders the menu. Enter and Space open it (native), Tab moves through the links, Escape
/// closes it.
#[must_use]
pub fn dropdown_menu(props: &DropdownProps) -> Markup {
    html! {
        details.dropdown.dropdown-end[props.align_end] open[props.open]
            data-on:keydown="evt.key === 'Escape' && (el.open = false)" {
            summary.dropdown-button {
                (props.label)
                @if let Some(detail) = &props.detail { span.sr-only { ", " (detail) } }
            }
            ul.dropdown-panel {
                @for item in &props.items {
                    li { a href=(item.href) { (item.label) } }
                }
            }
        }
    }
}

fn items() -> Vec<MenuItem> {
    [
        ("Store settings", "/admin/settings"),
        ("View storefront", "/"),
        ("Dev dashboard", "/_triad"),
    ]
    .iter()
    .map(|(label, href)| MenuItem {
        label: (*label).into(),
        href: (*href).into(),
    })
    .collect()
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<DropdownProps> {
    Component::new("dropdown_menu", dropdown_menu)
        .group("Navigation")
        .notes("No script: `<details>`/`<summary>` give keyboard and screen-reader support. Escape closes it through one Datastar handler.")
        .example("closed", DropdownProps { label: "SA".into(), detail: Some("account menu, signed in as Store Admin".into()), items: items(), align_end: false, open: false })
        .example("open", DropdownProps { label: "Account".into(), detail: None, items: items(), align_end: false, open: true })
}
