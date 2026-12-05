//! `page_header`: the page's `h1`, with breadcrumbs, a line of context and actions.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::button::{ButtonProps, ButtonVariant, button};
use super::link::{BreadcrumbProps, breadcrumb};

/// A page heading.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageHeaderProps {
    /// Small text above the title ("Back office").
    pub eyebrow: Option<String>,
    /// The `h1`.
    pub title: String,
    /// One sentence under it.
    pub description: Option<String>,
    /// Breadcrumbs above it.
    pub crumbs: Option<BreadcrumbProps>,
    /// Link buttons at the right.
    pub actions: Vec<ButtonProps>,
}

/// The header with `extra` markup at the right (a form, a badge) after the action buttons.
#[must_use]
pub fn page_header_with(props: &PageHeaderProps, extra: Option<Markup>) -> Markup {
    html! {
        header.page-header {
            @if let Some(crumbs) = &props.crumbs { (breadcrumb(crumbs)) }
            div.page-header-row {
                div.page-header-text {
                    @if let Some(eyebrow) = &props.eyebrow { p.eyebrow { (eyebrow) } }
                    h1.page-title { (props.title) }
                    @if let Some(description) = &props.description { p.page-description { (description) } }
                }
                @if !props.actions.is_empty() || extra.is_some() {
                    div.page-actions {
                        @for action in &props.actions { (button(action)) }
                        @if let Some(extra) = extra { (extra) }
                    }
                }
            }
        }
    }
}

/// Renders the header.
#[must_use]
pub fn page_header(props: &PageHeaderProps) -> Markup {
    page_header_with(props, None)
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<PageHeaderProps> {
    Component::new("page_header", page_header)
        .group("Layout")
        .layout(Layout::Fullscreen)
        .notes("Exactly one per page: it holds the page's only `h1`.")
        .example(
            "admin",
            PageHeaderProps {
                eyebrow: Some("CRM".into()),
                title: "Customers".into(),
                description: Some(
                    "Everyone who has bought, with their notes and follow-ups.".into(),
                ),
                crumbs: None,
                actions: vec![
                    ButtonProps::new("Export CSV")
                        .variant(ButtonVariant::Secondary)
                        .href("/admin/customers.csv"),
                ],
            },
        )
        .example(
            "with_crumbs",
            PageHeaderProps {
                eyebrow: None,
                title: "Order PT-1042".into(),
                description: Some("Placed Nov 14, paid, packing.".into()),
                crumbs: Some(BreadcrumbProps::of(&[
                    ("Account", Some("/account")),
                    ("Orders", Some("/account/orders")),
                    ("PT-1042", None),
                ])),
                actions: vec![],
            },
        )
}
