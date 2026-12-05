//! `link`: inline links, navigation links and breadcrumbs.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

/// Where the link sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum LinkKind {
    /// In running text: underlined.
    #[default]
    Inline,
    /// In a navigation bar: an underline grows on hover; `current` marks the page.
    Nav,
    /// A quiet link in a panel header ("View all").
    Subtle,
}

/// A link.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LinkProps {
    /// Visible text.
    pub label: String,
    /// Target.
    pub href: String,
    /// Look.
    pub kind: LinkKind,
    /// This link is the current page (`aria-current="page"`).
    pub current: bool,
}

/// Renders a link.
#[must_use]
pub fn link(props: &LinkProps) -> Markup {
    let class = match props.kind {
        LinkKind::Inline => "link",
        LinkKind::Nav => "nav-link",
        LinkKind::Subtle => "link link-subtle",
    };
    html! {
        a class=(class) href=(props.href) aria-current=[props.current.then_some("page")] { (props.label) }
    }
}

/// One step of a breadcrumb trail. The last step is the current page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Crumb {
    /// Text.
    pub label: String,
    /// Target, absent for the current page.
    pub href: Option<String>,
}

/// A breadcrumb trail.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BreadcrumbProps {
    /// Steps, outermost first.
    pub crumbs: Vec<Crumb>,
}

impl BreadcrumbProps {
    /// `[("Shop", Some("/")), ("Dogs", None)]`.
    #[must_use]
    pub fn of(steps: &[(&str, Option<&str>)]) -> Self {
        Self {
            crumbs: steps
                .iter()
                .map(|(label, href)| Crumb {
                    label: (*label).to_owned(),
                    href: href.map(str::to_owned),
                })
                .collect(),
        }
    }
}

/// Renders a breadcrumb `nav`.
#[must_use]
pub fn breadcrumb(props: &BreadcrumbProps) -> Markup {
    let last = props.crumbs.len().saturating_sub(1);
    html! {
        nav.breadcrumb aria-label="Breadcrumb" {
            ol {
                @for (index, crumb) in props.crumbs.iter().enumerate() {
                    li {
                        @match (&crumb.href, index == last) {
                            (Some(href), false) => a href=(href) { (crumb.label) },
                            _ => span aria-current=[(index == last).then_some("page")] { (crumb.label) },
                        }
                    }
                }
            }
        }
    }
}

/// The gallery entry for links.
#[must_use]
pub fn component() -> Component<LinkProps> {
    Component::new("link", link)
        .group("Base")
        .notes(
            "Links navigate; buttons act. A nav link marks the current page with `aria-current`.",
        )
        .example(
            "inline",
            LinkProps {
                label: "Replay an order".into(),
                href: "/orders".into(),
                ..LinkProps::default()
            },
        )
        .example(
            "nav",
            LinkProps {
                label: "Dogs".into(),
                href: "/c/dogs".into(),
                kind: LinkKind::Nav,
                current: false,
            },
        )
        .example(
            "nav_current",
            LinkProps {
                label: "Cats".into(),
                href: "/c/cats".into(),
                kind: LinkKind::Nav,
                current: true,
            },
        )
        .example(
            "subtle",
            LinkProps {
                label: "View all".into(),
                href: "/admin/purchase-orders".into(),
                kind: LinkKind::Subtle,
                current: false,
            },
        )
}

/// The gallery entry for breadcrumbs.
#[must_use]
pub fn breadcrumb_component() -> Component<BreadcrumbProps> {
    Component::new("breadcrumb", breadcrumb)
        .group("Base")
        .notes("An ordered list in a labelled `nav`. The last step is the current page and is not a link.")
        .example("shop", BreadcrumbProps::of(&[("Shop", Some("/")), ("Dogs", Some("/c/dogs")), ("Food", None)]))
        .example("admin", BreadcrumbProps::of(&[("Admin", Some("/admin")), ("Customers", None)]))
}
