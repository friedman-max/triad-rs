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
    };
    triad_web::page(
        &format!("{title} · Pawtrace"),
        html! {
            div.app.brand-shop data-theme=(session.theme.as_str()) {
                (shop_header_with(&header, cart))
                main.shop-main id="main" tabindex="-1" { (body) }
                (shop_footer())
            }
        },
    )
}

/// A back office page: sidebar, top bar, `body` in `<main>`.
#[must_use]
pub fn admin_page(title: &str, theme: ThemeChoice, section: &str, body: Markup) -> Markup {
    let props = AdminShellProps {
        current: section.to_owned(),
        theme,
        body: String::new(),
    };
    triad_web::page(
        &format!("{title} · Pawtrace admin"),
        html! {
            div.app.brand-admin data-theme=(theme.as_str()) { (admin_shell_with(&props, body)) }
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
