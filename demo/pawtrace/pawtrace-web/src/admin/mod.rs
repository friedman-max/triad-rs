//! The back office: overview and analytics, orders and customers (CRM), inventory, purchase
//! orders and suppliers (ERP). Every page reads triad queries; its forms are the features in
//! [`forms`]. Tables sort, filter and page with `@get` and are patched in place; panels below
//! the fold load when they scroll into view; the parts that change on their own are live.

pub mod erp;
pub mod forms;
pub mod overview;
pub mod sales;

use axum::Router;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;
use triad_http::Shared;
use triad_runtime::Store;
use triad_web::WebApp;
use triad_web::maud::{Markup, html};

use crate::components::data_table::SortDir;
use crate::components::empty_state::{EmptyStateProps, empty_state};
use crate::components::icon::Icon;
use crate::session::Session;
use crate::shell::{admin_page, is_datastar, patch};

/// Mounts the back office: its features, its live queries and its pages.
pub fn mount<S: Store + 'static>(web: WebApp<S>, runtime: Shared<S>) -> WebApp<S> {
    let web = forms::features(web);
    let web = overview::live(web);
    let web = sales::live(web);
    let web = erp::live(web);
    web.merge(routes(runtime))
}

fn routes<S: Store + 'static>(runtime: Shared<S>) -> Router {
    Router::new()
        .route("/admin", get(overview::page::<S>))
        .route("/admin/panels/{name}", get(overview::panel::<S>))
        .route("/admin/analytics", get(overview::analytics::<S>))
        .route("/admin/orders", get(sales::orders::<S>))
        .route("/admin/orders/{id}", get(sales::order::<S>))
        .route("/admin/customers", get(sales::customers::<S>))
        .route("/admin/customers/{id}", get(sales::customer::<S>))
        .route("/admin/inventory", get(erp::inventory::<S>))
        .route("/admin/inventory/{sku}", get(erp::product::<S>))
        .route("/admin/purchase-orders", get(erp::purchase_orders::<S>))
        .route("/admin/purchase-orders/{id}", get(erp::purchase_order::<S>))
        .route("/admin/suppliers", get(erp::suppliers::<S>))
        .with_state(runtime)
}

/// A back office page in the theme the visitor chose.
fn respond(
    headers: &HeaderMap,
    status: StatusCode,
    title: &str,
    section: &str,
    body: Markup,
) -> Response {
    let theme = Session::from_headers(headers).theme;
    (status, admin_page(title, theme, section, body)).into_response()
}

/// The page, or for a table's `@get` (sort, filter, page) just the table, patched by its id.
fn page_or_table(
    headers: &HeaderMap,
    title: &str,
    section: &str,
    table: Markup,
    page: impl FnOnce(Markup) -> Markup,
) -> Response {
    if is_datastar(headers) {
        patch(&table)
    } else {
        respond(headers, StatusCode::OK, title, section, page(table))
    }
}

fn not_found(headers: &HeaderMap, what: &str, back: (&str, &str)) -> Response {
    let body = empty_state(&EmptyStateProps {
        icon: Icon::Search,
        title: format!("{what} not found"),
        body: "It may have been removed, or the link has a typo.".into(),
        action: Some((back.0.into(), back.1.into())),
    });
    respond(headers, StatusCode::NOT_FOUND, "Not found", back.1, body)
}

/// A table page's query string.
#[derive(Debug, Default, Deserialize)]
pub struct TableParams {
    q: Option<String>,
    sort: Option<String>,
    dir: Option<String>,
    page: Option<String>,
    status: Option<String>,
    low: Option<String>,
    days: Option<String>,
}

impl TableParams {
    fn sort(&self) -> Option<(String, SortDir)> {
        let key = self.sort.clone().filter(|s| !s.is_empty())?;
        let dir = if self.dir.as_deref() == Some("desc") {
            SortDir::Desc
        } else {
            SortDir::Asc
        };
        Some((key, dir))
    }

    fn q(&self) -> String {
        self.q.clone().unwrap_or_default()
    }

    /// The query's parameters: only the ones given.
    fn json(&self, extra: &[(&str, Option<&str>)]) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        let mut put = |k: &str, v: Option<&str>| {
            if let Some(v) = v.filter(|v| !v.is_empty()) {
                map.insert(k.into(), v.into());
            }
        };
        put("q", self.q.as_deref());
        put("sort", self.sort.as_deref());
        put("dir", self.dir.as_deref());
        put("page", self.page.as_deref());
        for (k, v) in extra {
            put(k, *v);
        }
        serde_json::Value::Object(map)
    }
}

/// Percent change from `before` to `now`; `None` when there is nothing to compare with.
fn change(now: f64, before: f64) -> Option<f64> {
    (before > 0.0).then(|| ((now - before) / before * 100.0).round())
}

/// "Dec 5" from `YYYY-MM-DD`.
fn short_day(text: &str) -> String {
    pawtrace::shared::parse_day(text)
        .map_or_else(|| text.to_owned(), |d| crate::format::day(d * 86_400_000))
}

/// A section that loads when it scrolls into view.
fn lazy(id: &str, url: &str, label: &str) -> Markup {
    html! {
        div id=(id) class="lazy-panel" data-on-intersect__once=(format!("@get('{url}')")) aria-busy="true" {
            p.muted.small { "Loading " (label) "…" }
        }
    }
}
