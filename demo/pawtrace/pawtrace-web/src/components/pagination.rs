//! `pagination`: previous, numbered pages, next. Links work without script; with Datastar they
//! fetch the next page in place.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::icon::{Icon, svg};

/// Where we are in a long list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PaginationProps {
    /// Current page, from 1.
    pub page: u32,
    /// Number of pages.
    pub pages: u32,
    /// The list's URL with its query so far, without `page` (`/admin/customers?q=ana`).
    pub href: String,
    /// Fetch pages with `@get` (the response patches the list by id) instead of navigating.
    pub fetch: bool,
}

/// The URL of page `n`.
#[must_use]
pub fn page_href(base: &str, n: u32) -> String {
    let sep = if base.contains('?') { '&' } else { '?' };
    format!("{base}{sep}page={n}")
}

/// The pages to show: first, last, and two around the current one, with gaps as `None`.
fn window(page: u32, pages: u32) -> Vec<Option<u32>> {
    let mut out = Vec::new();
    for n in 1..=pages {
        if n == 1 || n == pages || n.abs_diff(page) <= 1 {
            out.push(Some(n));
        } else if out.last().is_some_and(Option::is_some) {
            out.push(None);
        }
    }
    out
}

/// Quotes `href` for a Datastar expression.
fn js_quote(href: &str) -> String {
    href.replace('\\', "\\\\").replace('\'', "\\'")
}

/// `@get` the URL and push it, so back, forward and refresh show the same view.
#[must_use]
pub fn history_get(href: &str) -> String {
    let href = js_quote(href);
    format!("@get('{href}'); history.pushState(null, '', '{href}')")
}

/// A link that navigates, or fetches in place and pushes history when `fetch` is set.
#[must_use]
pub fn fetch_link(
    href: &str,
    fetch: bool,
    class: &str,
    label: Option<&str>,
    current: bool,
    body: Markup,
) -> Markup {
    html! {
        a class=(class) href=(href) aria-label=[label] aria-current=[current.then_some("page")]
            data-on:click__prevent=[fetch.then(|| history_get(href))] { (body) }
    }
}

/// Renders the pager (nothing for a single page).
#[must_use]
pub fn pagination(props: &PaginationProps) -> Markup {
    if props.pages <= 1 {
        return html! {};
    }
    let prev = props.page.saturating_sub(1).max(1);
    let next = (props.page + 1).min(props.pages);
    html! {
        nav.pagination aria-label="Pagination" {
            @if props.page > 1 {
                (fetch_link(&page_href(&props.href, prev), props.fetch, "page-link", Some("Previous page"), false, svg(Icon::ArrowLeft, 16)))
            }
            @for n in window(props.page, props.pages) {
                @match n {
                    Some(n) => (fetch_link(&page_href(&props.href, n), props.fetch, "page-link", Some(&format!("Page {n}")), n == props.page, html! { (n) })),
                    None => span.page-gap aria-hidden="true" { "…" },
                }
            }
            @if props.page < props.pages {
                (fetch_link(&page_href(&props.href, next), props.fetch, "page-link", Some("Next page"), false, svg(Icon::ArrowRight, 16)))
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<PaginationProps> {
    Component::new("pagination", pagination)
        .group("Data")
        .layout(Layout::Centered)
        .notes("Real links with `aria-current`. With `fetch`, a click runs `@get`, pushes the URL, and the server patches the list. Back and forward run the same `@get` from `popstate`.")
        .example("middle", PaginationProps { page: 5, pages: 12, href: "/admin/customers".into(), fetch: true })
        .example("first", PaginationProps { page: 1, pages: 3, href: "/admin/orders?status=paid".into(), fetch: false })
}
