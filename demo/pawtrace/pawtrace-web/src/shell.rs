//! The frames every page sits in: the shop's header and footer, the back office's sidebar,
//! the theme and brand wrapper, and the HTML document.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use triad_web::maud::{Markup, html};

use crate::components::admin_shell::{AdminShellProps, admin_shell_with};
use crate::components::shop_header::{ShopHeaderProps, shop_footer, shop_header_with};
use crate::components::theme_toggle::ThemeChoice;
use crate::session::Session;

/// Where a shop page is, for the header.
#[derive(Clone, Debug, Default)]
pub struct ShopNav {
    /// The category slug, if the page is in one.
    pub category: Option<String>,
    /// Search text to keep in the box.
    pub search: String,
    /// This request's path, so the header marks the item that matches it.
    pub path: String,
}

impl ShopNav {
    /// A page at `path`.
    #[must_use]
    pub fn at(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }
}

/// A shop page: header (with the live cart badge), `body` in `<main>`, footer.
#[must_use]
pub fn shop_page(
    title: &str,
    session: &Session,
    nav: &ShopNav,
    cart: Markup,
    body: Markup,
) -> Markup {
    let header = ShopHeaderProps {
        current: nav.category.clone(),
        search: nav.search.clone(),
        theme: session.theme,
        cart_count: 0,
        path: nav.path.clone(),
    };
    triad_web::page(
        &format!("{title} · Pawtrace"),
        html! {
            div.app.brand-shop data-theme=(session.theme.as_str()) data-on:popstate__window="@get(location.pathname + location.search)" {
                (shop_header_with(&header, cart))
                main.shop-main id="main" tabindex="-1" { (body) }
                (shop_footer())
            }
        },
    )
}

/// A sign-in page: the auth card only, no shop or admin navigation.
#[must_use]
pub fn auth_document(title: &str, theme: ThemeChoice, admin: bool, body: Markup) -> Markup {
    let brand = if admin { "brand-admin" } else { "brand-shop" };
    triad_web::page(
        &format!("{title} · Pawtrace"),
        html! {
            div class=(format!("app {brand}")) data-theme=(theme.as_str()) { (body) }
        },
    )
}

/// A back office page: sidebar, top bar, `body` in `<main>`.
#[must_use]
pub fn admin_page(
    title: &str,
    theme: ThemeChoice,
    section: &str,
    who: &str,
    body: Markup,
) -> Markup {
    let props = AdminShellProps {
        current: section.to_owned(),
        theme,
        body: String::new(),
        who: who.to_owned(),
    };
    triad_web::page(
        &format!("{title} · Pawtrace admin"),
        html! {
            div.app.brand-admin data-theme=(theme.as_str()) data-on:popstate__window="@get(location.pathname + location.search)" { (admin_shell_with(&props, body)) }
        },
    )
}

/// A full page with the session cookie set if it is new.
#[must_use]
pub fn respond(session: &Session, status: StatusCode, page: Markup) -> Response {
    let mut response = (status, page).into_response();
    session.stamp(&mut response);
    response
}

/// `true` for a Datastar `@get`: answer with a patch, not a page.
#[must_use]
pub fn is_datastar(headers: &HeaderMap) -> bool {
    headers.contains_key("datastar-request")
}

/// An SSE patch that replaces `#auth-go` with an element whose `data-init` navigates.
/// Datastar expressions are allowed by the page policy; an inline script is not.
#[must_use]
pub fn auth_redirect(location: &str) -> String {
    let location = location.replace('\\', "\\\\").replace('\'', "\\'");
    let markup =
        format!("<div id=\"auth-go\" data-init=\"window.location.assign('{location}')\"></div>");
    triad_web::sse::PatchElements::new(&markup)
        .mode(triad_web::sse::Mode::Replace)
        .to_event()
}

/// An SSE response that patches `markup` into the page by its id.
#[must_use]
pub fn patch(markup: &Markup) -> Response {
    (
        StatusCode::OK,
        [
            (CONTENT_TYPE, "text/event-stream"),
            (CACHE_CONTROL, "no-cache"),
        ],
        triad_web::sse::patch_elements(&markup.clone().into_string()),
    )
        .into_response()
}

/// The element of a live query: rendered now, then kept current over SSE from `url`.
/// `element_id` is [`triad_web::query_element_id`] for the same parameters.
#[must_use]
pub fn live_query(url: &str, element_id: &str, body: Markup) -> Markup {
    let open = url.replace('\\', "\\\\").replace('\'', "\\'");
    html! {
        div.triad-live data-init=(format!("@get('{open}')")) {
            div id=(element_id) class="triad-query" { (body) }
        }
    }
}
