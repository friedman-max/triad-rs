//! `shop_header` and `shop_footer`: the storefront's frame. The cart slot holds the live cart
//! view, so adding to the cart anywhere updates the header everywhere.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::icon::{Icon, svg};
use super::theme_toggle::{ThemeChoice, ThemeToggleProps, theme_toggle};

/// The storefront's categories: slug, label, icon.
pub const CATEGORIES: [(&str, &str, Icon); 5] = [
    ("dog", "Dog", Icon::Bone),
    ("cat", "Cat", Icon::Yarn),
    ("fish", "Fish", Icon::Fish),
    ("bird", "Bird", Icon::Bird),
    ("small-pets", "Small pets", Icon::Small),
];

/// The store header.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShopHeaderProps {
    /// The category slug of this page, if any.
    pub current: Option<String>,
    /// Text in the search box.
    pub search: String,
    /// Theme choice.
    pub theme: ThemeChoice,
    /// Items in the cart (the gallery's stand-in for the live cart view).
    pub cart_count: u32,
    /// This request's path. The active item is the one this path is under.
    /// Empty in the gallery, which uses [`Self::current`] instead.
    #[serde(default)]
    pub path: String,
}

fn category_here(props: &ShopHeaderProps, slug: &str) -> bool {
    if props.path.is_empty() {
        return props.current.as_deref() == Some(slug);
    }
    props.path == format!("/products/{slug}")
}

fn products_here(props: &ShopHeaderProps) -> bool {
    let path = props.path.split(['?', '#']).next().unwrap_or("");
    if path == "/products" {
        return true;
    }
    path.strip_prefix("/products/")
        .is_some_and(|slug| !CATEGORIES.iter().any(|(name, _, _)| *name == slug))
}

/// The header with `cart` (the live mini-cart) at the right.
#[must_use]
pub fn shop_header_with(props: &ShopHeaderProps, cart: Markup) -> Markup {
    html! {
        a.skip-link href="#main" { "Skip to content" }
        header.shop-header {
            div.shop-header-inner {
                a.logo href="/" aria-label="Pawtrace home" {
                    span.logo-mark { (svg(Icon::Paw, 20)) }
                    span.logo-text { "Pawtrace" }
                }
                nav.shop-nav aria-label="Shop" {
                    a.nav-link href="/products" aria-current=[products_here(props).then_some("page")] { "Products" }
                    @for (slug, label, _) in CATEGORIES {
                        a.nav-link href=(format!("/products/{slug}")) aria-current=[category_here(props, slug).then_some("page")] { (label) }
                    }
                }
                form.shop-search role="search" action="/search" method="get" {
                    label.sr-only for="site-search" { "Search the shop" }
                    span.input-icon { (svg(Icon::Search, 16)) }
                    input.input.input-search id="site-search" type="search" name="q" value=(props.search) placeholder="Search food, toys, beds";
                }
                div.shop-header-tools {
                    (theme_toggle(&ThemeToggleProps { current: props.theme }))
                    a.icon-button href="/account" aria-label="Your account" aria-current=[props.path.starts_with("/account").then_some("page")] { (svg(Icon::User, 18)) }
                    (cart)
                }
            }
        }
    }
}

/// A stand-in cart button for the gallery: the real header embeds the live cart view.
#[must_use]
pub fn cart_button(count: u32) -> Markup {
    html! {
        a.cart-button href="/cart" aria-label=(format!("Cart, {count} items")) {
            (svg(Icon::Cart, 18))
            // The class alternates with the count, so a live update replays the bump.
            @if count > 0 { span.cart-count.(if count % 2 == 0 { "bump-a" } else { "bump-b" }) aria-hidden="true" { (count) } }
        }
    }
}

/// Renders the header with a plain cart link.
#[must_use]
pub fn shop_header(props: &ShopHeaderProps) -> Markup {
    shop_header_with(props, cart_button(props.cart_count))
}

/// The store footer.
#[must_use]
pub fn shop_footer() -> Markup {
    html! {
        footer.shop-footer {
            div.shop-footer-inner {
                p { span.logo-text { "Pawtrace" } " is a demo shop for triad-rs. Nothing ships and no card is charged." }
                nav aria-label="Footer" {
                    a.link.link-subtle href="/admin" { "Back office" }
                    // `/_triad` is mounted in debug builds only.
                    @if cfg!(debug_assertions) {
                        a.link.link-subtle href="/_triad" { "How it's built" }
                    }
                }
            }
        }
    }
}

/// The gallery entry for the header.
#[must_use]
pub fn component() -> Component<ShopHeaderProps> {
    Component::new("shop_header", shop_header)
        .group("Shop")
        .layout(Layout::Fullscreen)
        .notes("Logo, products and categories (`aria-current` from the request path), search (a GET form), theme, account and the cart. Pages put the live cart view in the cart slot.")
        .example("home", ShopHeaderProps { path: "/".into(), ..ShopHeaderProps::default() })
        .example("in_category", ShopHeaderProps { path: "/products/cat".into(), search: "mouse".into(), theme: ThemeChoice::Light, cart_count: 3, ..ShopHeaderProps::default() })
}

/// Props for the footer's gallery entry (it takes none).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoProps {}

/// The gallery entry for the footer.
#[must_use]
pub fn footer_component() -> Component<NoProps> {
    Component::new("shop_footer", |_: &NoProps| shop_footer())
        .group("Shop")
        .layout(Layout::Fullscreen)
        .example("default", NoProps {})
}
