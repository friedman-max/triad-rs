//! The back office: overview and analytics, orders and customers (CRM), inventory, purchase
//! orders and suppliers (ERP). Every page reads triad queries; its forms are the features in
//! [`forms`]. Tables sort, filter and page with `@get` and are patched in place; panels below
//! the fold load when they scroll into view; the parts that change on their own are live.

pub mod auth;
pub(crate) mod catalog_validation;
pub mod erp;
pub mod forms;
pub mod overview;
pub mod sales;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use triad_http::Shared;
use triad_runtime::Store;
use triad_web::WebApp;
use triad_web::maud::Markup;

use crate::components::data_table::SortDir;
use crate::components::empty_state::{EmptyStateProps, empty_state};
use crate::components::icon::Icon;
use crate::session::Session;
use crate::shell::{admin_page, is_datastar, patch};

/// Mounts the back office: its features, its live queries and its pages.
pub fn mount<S: Store + 'static>(web: WebApp<S>, runtime: Shared<S>) -> WebApp<S> {
    let web = forms::features(web);
    let web = overview::live(web, &runtime);
    let web = sales::live(web, &runtime);
    let web = erp::live(web, &runtime);
    web.merge(routes(runtime))
}

fn routes<S: Store + 'static>(runtime: Shared<S>) -> Router {
    let gated = Router::new()
        .route("/admin", get(overview::page::<S>))
        .route("/admin/panels/{name}", get(overview::panel::<S>))
        .route("/admin/analytics", get(overview::analytics::<S>))
        .route("/admin/orders", get(sales::orders::<S>))
        .route("/admin/orders/{id}", get(sales::order::<S>))
        .route("/admin/payments", get(payments::<S>))
        .route("/admin/audit", get(audit_page::<S>))
        .route("/admin/customers", get(sales::customers::<S>))
        .route("/admin/customers/{id}", get(sales::customer::<S>))
        .route("/admin/inventory", get(erp::inventory::<S>))
        .route("/admin/inventory/new", get(erp::new_product::<S>))
        .route("/admin/inventory/{sku}", get(erp::product::<S>))
        .route(
            "/admin/inventory/{sku}/events",
            get(erp::product_events::<S>),
        )
        .route("/admin/purchase-orders", get(erp::purchase_orders::<S>))
        .route("/admin/purchase-orders/{id}", get(erp::purchase_order::<S>))
        .route("/admin/suppliers", get(erp::suppliers::<S>))
        .route("/admin/logout", post(auth::logout))
        .layer(middleware::from_fn(crate::identity::require_staff))
        .with_state(runtime.clone());
    let open = Router::new()
        .route("/admin/login", get(auth::login_page).post(auth::login))
        .with_state(runtime);
    gated.merge(open)
}

async fn payments<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    use pawtrace::queries::PendingPayment;
    use triad_web::maud::html;
    let rows: Vec<PendingPayment> =
        crate::read::query(&runtime, "PendingPayments", serde_json::json!({}))
            .await
            .unwrap_or_default();
    let body = html! {
        h1.page-title { "Pending payments" }
        @if rows.is_empty() {
            p.muted { "No card is waiting on the provider." }
        } @else {
            table.table {
                thead { tr { th { "Order" } th { "Customer" } th { "Card" } th { "Amount" } } }
                tbody {
                    @for row in &rows {
                        tr {
                            td { a.link href=(format!("/admin/orders/{}", row.id)) { (row.id) } }
                            td { (row.name) }
                            td { (row.card_last4) }
                            td { (crate::format::money(row.amount_cents)) }
                        }
                    }
                }
            }
        }
    };
    page_or_table(
        &headers,
        "Pending payments",
        "/admin/payments",
        body.clone(),
        |_| body,
    )
}

/// Who did what, read from the event log (the actor stored with each event).
pub async fn audit<S: Store + 'static>(
    runtime: &Shared<S>,
    streams: &[(&str, &str)],
) -> triad_web::maud::Markup {
    use triad_web::maud::html;
    let mut rows = Vec::new();
    for (aggregate, id) in streams {
        if let Ok(events) = runtime.store().load_enriched(aggregate, id).await {
            for event in events {
                rows.push((
                    event.meta.actor.unwrap_or_else(|| "system".into()),
                    event.event_type,
                ));
            }
        }
    }
    html! {
        ol.audit {
            @for (actor, event) in &rows {
                li { strong { (actor) } " · " (event) }
            }
        }
    }
}

/// A back office page in the theme the visitor chose.
fn respond(
    headers: &HeaderMap,
    status: StatusCode,
    title: &str,
    section: &str,
    body: Markup,
) -> Response {
    let session = Session::from_headers(headers);
    (
        status,
        admin_page(title, session.theme, section, &session.name, body),
    )
        .into_response()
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

/// `GET /admin/audit?q&page`. Recent events from the orders and customers on the first page,
/// so a direct load of a filter or a page is the whole table.
async fn audit_page<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    axum::extract::Query(params): axum::extract::Query<TableParams>,
    headers: HeaderMap,
) -> Response {
    use crate::components::data_table::{Column, DataTableProps, data_table_with};
    use pawtrace::queries::{Keyed, OrderSummary, Page};
    use pawtrace::views::{CatalogRow, CustomerRow};
    use triad_web::maud::html;

    let mut hits: Vec<(String, String, String, String)> = Vec::new();
    let mut push = |actor: String, event: String, label: String, href: String| {
        hits.push((actor, event, label, href));
    };
    let orders: Page<OrderSummary> = crate::read::query(&runtime, "Orders", serde_json::json!({}))
        .await
        .unwrap_or(Page {
            items: Vec::new(),
            page: 1,
            pages: 1,
            total: 0,
        });
    for order in orders.items.iter().take(12) {
        if let Ok(events) = runtime.store().load_enriched("Order", &order.id).await {
            for event in events.iter().rev().take(4) {
                push(
                    event.meta.actor.clone().unwrap_or_else(|| "system".into()),
                    event.event_type.clone(),
                    format!("Order {}", order.id),
                    format!("/admin/orders/{}", order.id),
                );
            }
        }
    }
    let customers: Page<Keyed<CustomerRow>> =
        crate::read::query(&runtime, "Customers", serde_json::json!({}))
            .await
            .unwrap_or(Page {
                items: Vec::new(),
                page: 1,
                pages: 1,
                total: 0,
            });
    for customer in customers.items.iter().take(8) {
        if let Ok(events) = runtime
            .store()
            .load_enriched("Customer", &customer.id)
            .await
        {
            for event in events.iter().rev().take(3) {
                push(
                    event.meta.actor.clone().unwrap_or_else(|| "system".into()),
                    event.event_type.clone(),
                    customer.row.name.clone(),
                    format!("/admin/customers/{}", customer.id),
                );
            }
        }
    }
    let catalog: Vec<Keyed<CatalogRow>> =
        crate::read::query(&runtime, "Catalog", serde_json::json!({}))
            .await
            .unwrap_or_default();
    for product in catalog.iter().take(6) {
        if let Ok(events) = runtime.store().load_enriched("Product", &product.id).await {
            for event in events.iter().rev().take(2) {
                push(
                    event.meta.actor.clone().unwrap_or_else(|| "system".into()),
                    event.event_type.clone(),
                    product.row.name.clone(),
                    format!("/admin/inventory/{}", product.id),
                );
            }
        }
    }
    let q = params.q().to_lowercase();
    if !q.is_empty() {
        hits.retain(|(actor, event, label, _)| {
            actor.to_lowercase().contains(&q)
                || event.to_lowercase().contains(&q)
                || label.to_lowercase().contains(&q)
        });
    }
    let page_size = 15usize;
    let pages = hits.len().div_ceil(page_size).max(1);
    let page = params
        .page
        .as_deref()
        .and_then(|raw| raw.parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(1)
        .min(pages);
    let slice = hits.iter().skip((page - 1) * page_size).take(page_size);
    let rows = slice
        .map(|(actor, event, label, href)| {
            vec![
                html! { (actor) },
                html! { span.mono { (event) } },
                html! { a.link href=(href) { (label) } },
            ]
        })
        .collect();
    let table = data_table_with(
        &DataTableProps {
            id: "audit".into(),
            caption: format!("{} events", hits.len()),
            columns: vec![
                Column::text("actor", "Actor").fixed(),
                Column::text("event", "Event").fixed(),
                Column::text("record", "Record").fixed(),
            ],
            href: "/admin/audit".into(),
            filter: Some(params.q()),
            page: u32::try_from(page).unwrap_or(1),
            pages: u32::try_from(pages).unwrap_or(1),
            empty: "No events match.".into(),
            ..DataTableProps::default()
        },
        rows,
    );
    page_or_table(&headers, "Audit", "/admin/audit", table, |table| {
        html! {
            h1.page-title { "Audit" }
            p.muted { "Who did what, from the event log. Filter and page are part of the URL." }
            (table)
        }
    })
}
