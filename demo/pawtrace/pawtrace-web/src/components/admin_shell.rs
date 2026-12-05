//! `admin_shell`: the back office's frame, a sidebar and a top bar around the page.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::dropdown_menu::{DropdownProps, MenuItem, dropdown_menu};
use super::icon::{Icon, svg};
use super::theme_toggle::{ThemeChoice, ThemeToggleProps, theme_toggle};

/// The back office sections: path, label, icon.
pub const SECTIONS: [(&str, &str, Icon); 5] = [
    ("/admin", "Overview", Icon::Overview),
    ("/admin/orders", "Orders", Icon::Bag),
    ("/admin/customers", "Customers", Icon::Crm),
    ("/admin/inventory", "Inventory", Icon::Erp),
    ("/admin/analytics", "Analytics", Icon::Analytics),
];

/// More ERP links, under Inventory: path, label, icon.
pub const ERP: [(&str, &str, Icon); 2] = [
    ("/admin/purchase-orders", "Purchase orders", Icon::Clipboard),
    ("/admin/suppliers", "Suppliers", Icon::Truck),
];

/// The back office frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AdminShellProps {
    /// The path of this section ("/admin/customers").
    pub current: String,
    /// Theme choice.
    pub theme: ThemeChoice,
    /// Page body text, for the gallery.
    pub body: String,
}

fn nav_link(path: &str, label: &str, icon: Icon, current: &str) -> Markup {
    let here = if path == "/admin" {
        current == path
    } else {
        current.starts_with(path)
    };
    html! {
        a.side-link href=(path) aria-current=[here.then_some("page")] {
            (svg(icon, 18))
            span { (label) }
        }
    }
}

/// The frame around `body` (which holds the page's header and content).
#[must_use]
pub fn admin_shell_with(props: &AdminShellProps, body: Markup) -> Markup {
    html! {
        a.skip-link href="#main" { "Skip to content" }
        div.admin-shell {
            nav.sidebar aria-label="Back office" {
                a.logo href="/admin" {
                    span.logo-mark { (svg(Icon::Paw, 18)) }
                    span.logo-text { "Pawtrace" }
                    span.logo-tag { "Admin" }
                }
                ul.side-list {
                    @for (path, label, icon) in SECTIONS {
                        li {
                            (nav_link(path, label, icon, &props.current))
                            @if path == "/admin/inventory" {
                                ul.side-sub {
                                    @for (sub, sub_label, sub_icon) in ERP { li { (nav_link(sub, sub_label, sub_icon, &props.current)) } }
                                }
                            }
                        }
                    }
                }
                div.side-foot {
                    a.side-link href="/" { (svg(Icon::Store, 18)) span { "View storefront" } }
                }
            }
            div.admin-main {
                header.topbar {
                    (theme_toggle(&ThemeToggleProps { current: props.theme }))
                    (dropdown_menu(&DropdownProps {
                        label: "SA".into(),
                        detail: Some("account menu, signed in as Store Admin".into()),
                        items: vec![
                            MenuItem { label: "View storefront".into(), href: "/".into() },
                            MenuItem { label: "Dev dashboard".into(), href: "/_triad".into() },
                        ],
                        align_end: true,
                        open: false,
                    }))
                }
                main.admin-content id="main" tabindex="-1" { (body) }
            }
        }
    }
}

/// Renders the frame with its body text.
#[must_use]
pub fn admin_shell(props: &AdminShellProps) -> Markup {
    admin_shell_with(
        props,
        html! { h1.page-title { "Overview" } p.muted { (props.body) } },
    )
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<AdminShellProps> {
    Component::new("admin_shell", admin_shell)
        .group("Admin")
        .layout(Layout::Fullscreen)
        .notes("A labelled sidebar `nav` with `aria-current` on this section, a top bar `header` (the banner landmark), and the page's `main`.")
        .example("customers", AdminShellProps { current: "/admin/customers".into(), theme: ThemeChoice::System, body: "Page content goes here.".into() })
}
