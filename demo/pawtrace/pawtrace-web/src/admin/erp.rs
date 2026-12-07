//! Inventory, purchase orders and suppliers (the ERP side).

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pawtrace::product::Product;
use pawtrace::purchase_order::{PoStatus, PurchaseOrder};
use pawtrace::queries::{Keyed, Page, Reorder};
use pawtrace::supplier::Supplier;
use pawtrace::views::{CatalogRow, ProductHistory, PurchaseOrderRow, SupplierRow};
use serde_json::json;
use triad_http::Shared;
use triad_runtime::Store;
use triad_web::maud::{Markup, html};
use triad_web::{WebApp, live_query_path, query_element_id};

use super::forms::{self, PRODUCTS, PURCHASE_ORDERS, STOCK, SUPPLIERS};
use super::sales::{Keep, view_of};
use super::{TableParams, page_or_table, respond};
use crate::components::Tone;
use crate::components::badge::{BadgeProps, badge};
use crate::components::card::{CardProps, card_with};
use crate::components::data_table::{Column, DataTableProps, data_table_with};
use crate::components::link::{BreadcrumbProps, Crumb};
use crate::components::page_header::{PageHeaderProps, page_header, page_header_with};
use crate::components::product_card::stock_badge;
use crate::components::tabs::{Tab, TabsProps, tabs};
use crate::format::{date, date_time, money, plural};
use crate::read::{parse, query, query_fresh};
use crate::shell::live_query;
use crate::shop::pages::stock_panel;

/// The ERP's live queries: purchase orders and a product's movements. (A product's stock is
/// the shop's live `ProductDetail`, shared.)
pub fn live<S: Store + 'static>(web: WebApp<S>, runtime: &Shared<S>) -> WebApp<S> {
    web.live_query_rendered(crate::identity::guarded_query(runtime, "PurchaseOrders"), |id, _params, value| {
        html! { div id=(id) class="triad-query" { (po_table(&parse::<Vec<_>>(value).unwrap_or_default())) } }
    })
    // region: tour-movements-live
    .live_query_rendered(crate::identity::guarded_query(runtime, "ProductMovements"), |id, _params, value| {
        let row: Option<CatalogRow> = parse(value);
        html! { div id=(id) class="triad-query" { @if let Some(row) = row { (movements(&row)) } } }
    })
    // endregion
    .live_query_rendered(crate::identity::guarded_query(runtime, "ProductHistory"), |id, params, value| {
        let sku = params.get("sku").and_then(serde_json::Value::as_str).unwrap_or_default();
        let page = params.get("page").and_then(serde_json::Value::as_str).and_then(|s| s.parse().ok()).unwrap_or(1);
        html! { div id=(id) class="triad-query" { (history(sku, &parse::<ProductHistory>(value).unwrap_or_default(), page)) } }
    })
}

fn crumbs(section: (&str, &str), here: &str) -> Option<BreadcrumbProps> {
    Some(BreadcrumbProps {
        crumbs: vec![
            Crumb {
                label: section.0.into(),
                href: Some(section.1.into()),
            },
            Crumb {
                label: here.into(),
                href: None,
            },
        ],
    })
}

/// A supplier's cost for one unit: the demo buys at 55% of the shelf price.
fn unit_cost(price_cents: u64) -> u64 {
    (price_cents * 55).div_ceil(100)
}

// ------------------------------------------------------------------- inventory

/// `GET /admin/inventory?low&q&sort&dir&page`.
pub async fn inventory<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Query(params): Query<TableParams>,
    headers: HeaderMap,
) -> Response {
    let status = params
        .status
        .as_deref()
        .unwrap_or(if params.low.as_deref() == Some("true") {
            "low"
        } else {
            "all"
        });
    let page: Page<Keyed<CatalogRow>> = query(
        &runtime,
        "Inventory",
        params.json(&[("status", Some(status))]),
    )
    .await
    .unwrap_or(Page {
        items: Vec::new(),
        page: 1,
        pages: 1,
        total: 0,
    });
    let table = DataTableProps {
        id: "inventory".into(),
        caption: format!(
            "Products, {}",
            plural(page.total as u64, "match", "matches")
        ),
        columns: vec![
            Column::text("sku", "SKU").fixed(),
            Column::text("name", "Name"),
            Column::text("category", "Category").fixed(),
            Column::num("price", "Price").fixed(),
            Column::num("available", "Available"),
            Column::num("reserved", "In carts").fixed(),
            Column::num("sold", "Sold"),
            Column::text("stock", "Stock").fixed(),
        ],
        href: format!("/admin/inventory?status={status}"),
        sort: params.sort(),
        filter: Some(params.q()),
        page: u32::try_from(page.page).unwrap_or(1),
        pages: u32::try_from(page.pages).unwrap_or(1),
        empty: "No products match.".into(),
        ..DataTableProps::default()
    };
    let rows = page
        .items
        .iter()
        .map(|p| {
            vec![
                html! { a.link.mono href=(format!("/admin/inventory/{}", p.id)) { (p.id) } },
                html! { (p.row.name) },
                html! { (p.row.category.label()) },
                html! { (money(p.row.price_cents)) },
                html! { (p.row.available()) },
                html! { (p.row.reserved) },
                html! { (p.row.sold) },
                html! { @if p.row.archived { "Archived" } @else { (badge(&stock_badge(p.row.available(), p.row.low()))) } },
            ]
        })
        .collect();
    let table = data_table_with(&table, rows);
    let filter = TabsProps {
        label: "Stock".into(),
        id: "stock-filter".into(),
        tabs: vec![
            Tab {
                key: "listed".into(),
                label: "Listed".into(),
                href: Some("/admin/inventory?status=listed".into()),
                body: String::new(),
            },
            Tab {
                key: "archived".into(),
                label: "Archived".into(),
                href: Some("/admin/inventory?status=archived".into()),
                body: String::new(),
            },
            Tab {
                key: "all".into(),
                label: "All products".into(),
                href: Some("/admin/inventory".into()),
                body: String::new(),
            },
            Tab {
                key: "low".into(),
                label: "Low stock".into(),
                href: Some("/admin/inventory?low=true".into()),
                body: String::new(),
            },
        ],
        selected: status.into(),
        ..TabsProps::default()
    };
    page_or_table(&headers, "Inventory", "/admin/inventory", table, |table| {
        html! {
            (page_header(&PageHeaderProps {
                title: "Inventory".into(),
                description: Some("Stock on the shelf, held in carts, and sold. Available is on hand minus what carts hold.".into()),
                ..PageHeaderProps::default()
            }))
            @if crate::identity::staff_authorize(&["admin"])(&headers).is_ok() {
                a.link href="/admin/inventory/new" { "Add product" }
            }
            (tabs(&filter))
            (card_with(&CardProps::default().flush(), None, table))
        }
    })
}

/// `GET /admin/inventory/{sku}`.
pub async fn product<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(sku): Path<String>,
    Query(table_params): Query<TableParams>,
    headers: HeaderMap,
) -> Response {
    let written = runtime
        .load::<Product>(&sku)
        .await
        .is_ok_and(|l| l.version > 0);
    let Some(row) =
        query_fresh::<CatalogRow, S>(&runtime, "ProductDetail", json!({"sku": sku}), written)
            .await
            .filter(|r| !r.name.is_empty())
    else {
        return super::not_found(&headers, "Product", ("Inventory", "/admin/inventory"));
    };
    let price = view_of::<Product, S>(
        &runtime,
        (PRODUCTS, Keep::Static),
        &sku,
        "price",
        forms::price_view,
    )
    .await;
    let listing = view_of::<Product, S>(
        &runtime,
        (PRODUCTS, Keep::Static),
        &sku,
        "listing",
        forms::listing_view,
    )
    .await;
    let stock = view_of::<Product, S>(
        &runtime,
        (STOCK, Keep::Static),
        &sku,
        "stock",
        forms::stock_view,
    )
    .await;
    let suppliers = supplier_picker(&runtime).await;
    let audit: ProductHistory = query(&runtime, "ProductHistory", json!({"sku": sku}))
        .await
        .unwrap_or_default();
    let page = table_params
        .page
        .as_deref()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let page_text = page.to_string();
    let history_params = [("sku", sku.as_str()), ("page", page_text.as_str())];
    let params = [("sku", sku.as_str())];
    let body = html! {
        (page_header_with(&PageHeaderProps {
            eyebrow: Some(format!("{} · {}", sku, row.category.label())),
            title: row.name.clone(),
            crumbs: crumbs(("Inventory", "/admin/inventory"), &sku),
            ..PageHeaderProps::default()
        }, Some(badge(&stock_badge(row.available(), row.low())))))
        a.link href=(format!("/admin/inventory/{sku}/events")) { "Full event history (including cart holds)" }
        div.detail-grid {
            div.detail-main {
                (card_with(&CardProps::titled("Stock", "p-stock").aside("Live"), None,
                    live_query(&live_query_path("/q/products/{sku}", &params), &query_element_id("ProductDetail", &params), stock_panel(Some(&row)))))
                (card_with(&CardProps::titled("Recent movements", "p-moves").flush().aside("Live"), None,
                    live_query(&live_query_path("/q/products/{sku}/movements", &params), &query_element_id("ProductMovements", &params), movements(&row))))
                (card_with(&CardProps::titled("Stock and price history", "p-history"), None,
                    live_query(&live_query_path("/q/products/{sku}/history", &history_params), &query_element_id("ProductHistory", &history_params), history(&sku, &audit, page))))
                // Every staff member can read stock; only admin and ops may change it.
                @if crate::identity::staff_authorize(&["admin", "ops"])(&headers).is_ok() {
                    (card_with(&CardProps::titled("Stock commands", "p-stock-commands"), None, stock))
                }
                @if crate::identity::staff_authorize(&["admin"])(&headers).is_ok() {
                    (suppliers)
                    (card_with(&CardProps::titled("Listing", "p-listing"), None, listing))
                }
            }
            div.detail-side {
                @if crate::identity::staff_authorize(&["admin"])(&headers).is_ok() {
                    (card_with(&CardProps::titled("Price", "p-price"), None, price))
                }
                (card_with(&CardProps::titled("Supply", "p-supply"), None, html! {
                    dl.facts {
                        dt { "Supplier" } dd { a.link href="/admin/suppliers" { (row.supplier_id) } }
                        dt { "Reorder at" } dd { (row.reorder_point) " available" }
                        dt { "Sold" } dd { (row.sold) " for " (money(row.revenue_cents)) }
                    }
                    a.link href=(format!("/products/{sku}")) { "See it in the shop" }
                }))
            }
        }
    };
    respond(
        &headers,
        StatusCode::OK,
        &row.name,
        "/admin/inventory",
        body,
    )
}

/// SKU selected for the create-product form.
#[derive(serde::Deserialize, Default)]
pub struct CreateParams {
    sku: Option<String>,
}

/// Choose an immutable SKU, then render its typed List form.
pub async fn new_product<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Query(params): Query<CreateParams>,
    headers: HeaderMap,
) -> Response {
    if crate::identity::staff_authorize(&["admin"])(&headers).is_err() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let sku = params.sku.as_deref().unwrap_or_default();
    let body = if pawtrace::product::valid_sku(sku) {
        let created = view_of::<Product, S>(
            &runtime,
            (PRODUCTS, Keep::Static),
            sku,
            "created",
            forms::product_created,
        )
        .await;
        html! {
            h1 { "Add product: " (sku) }
            (supplier_picker(&runtime).await)
            (created)
            (forms::create_product_form(sku))
        }
    } else {
        html! {
            h1 { "Add product" }
            p { "Choose the permanent SKU: 3–32 capital letters, digits or dashes, starting with a letter." }
            @if !sku.is_empty() { p role="alert" { "Invalid SKU." } }
            form action="/admin/inventory/new" method="get" {
                label { "SKU" input.input name="sku" value=(sku) required pattern=(r"[A-Z][A-Z0-9\-]{2,31}"); }
                button.btn type="submit" { "Continue" }
            }
        }
    };
    respond(
        &headers,
        StatusCode::OK,
        "Add product",
        "/admin/inventory",
        body,
    )
}

async fn supplier_picker<S: Store + 'static>(runtime: &Shared<S>) -> Markup {
    let suppliers: Vec<Keyed<SupplierRow>> = query(runtime, "Suppliers", json!({}))
        .await
        .unwrap_or_default();
    html! { datalist id="product-suppliers" { @for supplier in suppliers { option value=(supplier.id) { (supplier.row.name) } } } }
}

fn history(sku: &str, row: &ProductHistory, page: usize) -> Markup {
    let pages = row.stock.len().max(row.prices.len()).div_ceil(10).max(1);
    let page = page.clamp(1, pages);
    let skip = (page - 1).saturating_mul(10);
    html! {
        h3 { "Stock history" }
        table.table { thead { tr { th { "Movement" } th { "Units" } th { "On hand" } th { "Reference" } th { "Actor" } th { "Time" } } }
            tbody { @for entry in row.stock.iter().rev().skip(skip).take(10) { tr {
                td { (entry.kind) } td { (entry.change) } td { (entry.on_hand_after) } td { (entry.reference) }
                td { (entry.by) } td { @if entry.at_ms == 0 { "Unknown (legacy event)" } @else { (date_time(entry.at_ms)) } }
            } } }
        }
        h3 { "Price history" }
        table.table { thead { tr { th { "Previous" } th { "Price" } th { "Actor" } th { "Time" } } }
            tbody { @for entry in row.prices.iter().rev().skip(skip).take(10) { tr {
                td { @if let Some(previous) = entry.previous_cents { (money(previous)) } @else { "Listed" } }
                td { (money(entry.price_cents)) } td { (entry.by) }
                td { @if entry.at_ms == 0 { "Unknown (legacy event)" } @else { (date_time(entry.at_ms)) } }
            } } }
        }
        nav aria-label="History pages" {
            @if page > 1 { a.link href=(format!("/admin/inventory/{sku}?page={}", page - 1)) { "Newer" } }
            " Page " (page) " of " (pages) " "
            @if page < pages { a.link href=(format!("/admin/inventory/{sku}?page={}", page + 1)) { "Older" } }
        }
    }
}

fn movements(row: &CatalogRow) -> Markup {
    let table = DataTableProps {
        id: "movements".into(),
        caption: "The last stock movements, newest first".into(),
        columns: vec![
            Column::text("kind", "Movement").fixed(),
            Column::num("qty", "Units").fixed(),
            Column::text("reference", "Reference").fixed(),
        ],
        href: "/admin/inventory".into(),
        page: 1,
        pages: 1,
        empty: "No movements yet.".into(),
        ..DataTableProps::default()
    };
    let rows = row
        .movements
        .iter()
        .rev()
        .map(|m| {
            vec![
                html! { (m.kind) },
                html! { (m.qty) },
                html! { span.mono { (m.reference) } },
            ]
        })
        .collect();
    data_table_with(&table, rows)
}

// ------------------------------------------------------------------- purchase orders

const PO_TABS: [(&str, &str); 5] = [
    ("", "All"),
    ("Draft", "Drafts"),
    ("Submitted", "Submitted"),
    ("Received", "Received"),
    ("Cancelled", "Cancelled"),
];

fn po_badge(status: PoStatus) -> BadgeProps {
    let (label, tone) = match status {
        PoStatus::New | PoStatus::Draft => ("Draft", Tone::Neutral),
        PoStatus::Submitted => ("Submitted", Tone::Info),
        PoStatus::Received => ("Received", Tone::Ok),
        PoStatus::Cancelled => ("Cancelled", Tone::Bad),
    };
    BadgeProps::pill(label, tone)
}

fn po_table(rows: &[Keyed<PurchaseOrderRow>]) -> Markup {
    let table = DataTableProps {
        id: "purchase-orders".into(),
        caption: plural(rows.len() as u64, "purchase order", "purchase orders"),
        columns: vec![
            Column::text("id", "PO").fixed(),
            Column::text("supplier", "Supplier").fixed(),
            Column::text("sku", "SKU").fixed(),
            Column::num("qty", "Units").fixed(),
            Column::num("total", "Cost").fixed(),
            Column::text("status", "Status").fixed(),
            Column::text("drafted", "Drafted").fixed(),
        ],
        href: "/admin/purchase-orders".into(),
        page: 1,
        pages: 1,
        empty: "No purchase orders here.".into(),
        ..DataTableProps::default()
    };
    let rows = rows
        .iter()
        .map(|p| {
            vec![
                html! { a.link.mono href=(format!("/admin/purchase-orders/{}", p.id)) { (p.id) } },
                html! { (p.row.supplier_id) },
                html! { a.link.mono href=(format!("/admin/inventory/{}", p.row.sku)) { (p.row.sku) } },
                html! { (p.row.qty) },
                html! { (money(p.row.total_cents())) },
                html! { (badge(&po_badge(p.row.status))) },
                html! { (date(p.row.drafted_at)) },
            ]
        })
        .collect();
    data_table_with(&table, rows)
}

/// `GET /admin/purchase-orders?status`.
pub async fn purchase_orders<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Query(params): Query<TableParams>,
    headers: HeaderMap,
) -> Response {
    let status = params
        .status
        .clone()
        .filter(|s| !s.is_empty() && PO_TABS.iter().any(|(k, _)| k == s));
    let qp: Vec<(&str, &str)> = status
        .as_deref()
        .map(|s| vec![("status", s)])
        .unwrap_or_default();
    let list: Vec<Keyed<PurchaseOrderRow>> = query(
        &runtime,
        "PurchaseOrders",
        json!(qp.iter().copied().collect::<BTreeMap<_, _>>()),
    )
    .await
    .unwrap_or_default();
    let reorder: Vec<Reorder> = query(&runtime, "ReorderQueue", json!({}))
        .await
        .unwrap_or_default();
    let catalog: Vec<Keyed<CatalogRow>> = query(&runtime, "Catalog", json!({}))
        .await
        .unwrap_or_default();
    let prices: BTreeMap<&str, u64> = catalog
        .iter()
        .map(|c| (c.id.as_str(), c.row.price_cents))
        .collect();
    let mut drafts = Vec::new();
    for r in &reorder {
        let id = forms::fresh_id("PO-");
        let created = view_of::<PurchaseOrder, S>(
            &runtime,
            (PURCHASE_ORDERS, Keep::Static),
            &id,
            "created",
            forms::purchase_order_created,
        )
        .await;
        let cost = unit_cost(prices.get(r.sku.as_str()).copied().unwrap_or(100));
        drafts.push((
            r,
            created,
            forms::draft_form(&id, &r.supplier_id, &r.sku, r.suggested, cost),
            cost,
        ));
    }
    let filter = TabsProps {
        label: "Purchase order status".into(),
        id: "po-status".into(),
        tabs: PO_TABS
            .iter()
            .map(|(k, l)| Tab {
                key: (*k).into(),
                label: (*l).into(),
                href: Some(if k.is_empty() {
                    "/admin/purchase-orders".into()
                } else {
                    format!("/admin/purchase-orders?status={k}")
                }),
                body: String::new(),
            })
            .collect(),
        selected: status.clone().unwrap_or_default(),
        ..TabsProps::default()
    };
    let body = html! {
        (page_header(&PageHeaderProps {
            title: "Purchase orders".into(),
            description: Some("Restock what is running low. Receiving a purchase order puts its units on the shelf.".into()),
            ..PageHeaderProps::default()
        }))
        (card_with(&CardProps::titled("Needs reordering", "po-reorder").aside(plural(drafts.len() as u64, "product", "products")), None, html! {
            @if drafts.is_empty() {
                p.muted { "Everything is above its reorder point." }
            }
            ul.plain-list {
                @for (r, created, form, cost) in &drafts {
                    li.reorder-row {
                        div {
                            a.link href=(format!("/admin/inventory/{}", r.sku)) { (r.name) }
                            p.muted.small { (r.available) " available, reorder at " (r.reorder_point) " · " (r.supplier_id) " · " (money(*cost)) " a unit" }
                        }
                        div { (created) (form) }
                    }
                }
            }
        }))
        (tabs(&filter))
        (card_with(&CardProps::default().flush().aside("Live"), None,
            live_query(&live_query_path("/q/purchase-orders", &qp), &query_element_id("PurchaseOrders", &qp), po_table(&list))))
    };
    respond(
        &headers,
        StatusCode::OK,
        "Purchase orders",
        "/admin/purchase-orders",
        body,
    )
}

/// `GET /admin/purchase-orders/{id}`.
pub async fn purchase_order<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    // "Open it" follows straight after the draft, so the row may not be projected yet.
    let written = runtime
        .load::<PurchaseOrder>(&id)
        .await
        .is_ok_and(|loaded| loaded.version > 0);
    let Some(row) = query_fresh::<PurchaseOrderRow, S>(
        &runtime,
        "PurchaseOrderDetail",
        json!({"po_id": id}),
        written,
    )
    .await
    .filter(|r| r.status != PoStatus::New) else {
        return super::not_found(
            &headers,
            "Purchase order",
            ("Purchase orders", "/admin/purchase-orders"),
        );
    };
    let card = view_of::<PurchaseOrder, S>(
        &runtime,
        (PURCHASE_ORDERS, Keep::Static),
        &id,
        "card",
        forms::purchase_order_card,
    )
    .await;
    let body = html! {
        (page_header(&PageHeaderProps {
            eyebrow: Some(format!("Drafted {}", date(row.drafted_at))),
            title: id.clone(),
            crumbs: crumbs(("Purchase orders", "/admin/purchase-orders"), &id),
            ..PageHeaderProps::default()
        }))
        div.detail-grid {
            div.detail-main {
                (card_with(&CardProps::titled("Order", "po-order"), None, html! {
                    dl.facts {
                        dt { "Supplier" } dd { (row.supplier_id) }
                        dt { "Product" } dd { a.link.mono href=(format!("/admin/inventory/{}", row.sku)) { (row.sku) } }
                        dt { "Units" } dd { (row.qty) }
                        dt { "Unit cost" } dd { (money(row.unit_cost_cents)) }
                        dt { "Total" } dd { strong { (money(row.total_cents())) } }
                        @if let Some(at) = row.submitted_at { dt { "Submitted" } dd { (date(at)) } }
                        @if let Some(at) = row.received_at { dt { "Received" } dd { (date(at)) } }
                        @if let Some(reason) = &row.cancel_reason { dt { "Cancelled" } dd { (reason) } }
                    }
                }))
            }
            div.detail-side {
                (card_with(&CardProps::titled("Next step", "po-actions"), None, card))
            }
        }
    };
    respond(
        &headers,
        StatusCode::OK,
        &id,
        "/admin/purchase-orders",
        body,
    )
}

// ------------------------------------------------------------------- suppliers

/// `GET /admin/suppliers`.
pub async fn suppliers<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let list: Vec<Keyed<SupplierRow>> = query(&runtime, "Suppliers", json!({}))
        .await
        .unwrap_or_default();
    let mut cards = Vec::new();
    for s in &list {
        cards.push((
            s,
            view_of::<Supplier, S>(
                &runtime,
                (SUPPLIERS, Keep::Static),
                &s.id,
                "terms",
                forms::supplier_terms,
            )
            .await,
        ));
    }
    let fresh = forms::fresh_id("sup-");
    let created = view_of::<Supplier, S>(
        &runtime,
        (SUPPLIERS, Keep::Static),
        &fresh,
        "created",
        forms::supplier_created,
    )
    .await;
    let body = html! {
        (page_header(&PageHeaderProps {
            title: "Suppliers".into(),
            description: Some(format!("{} we order stock from, with their terms.", plural(list.len() as u64, "supplier", "suppliers"))),
            ..PageHeaderProps::default()
        }))
        div.panel-grid {
            @for (s, terms) in &cards {
                (card_with(&CardProps::titled(&s.row.name, format!("s-{}", s.id)).aside(&s.id), None, html! {
                    (terms)
                    (forms::terms_form(&s.id, &s.row.email, s.row.lead_time_days))
                }))
            }
            (card_with(&CardProps::titled("Register a supplier", "s-new"), None, html! {
                (created)
                (forms::register_form(&fresh))
            }))
        }
    };
    respond(
        &headers,
        StatusCode::OK,
        "Suppliers",
        "/admin/suppliers",
        body,
    )
}

/// Keyset cursor and search for the full product event history.
#[derive(serde::Deserialize, Default)]
pub struct EventParams {
    #[serde(default)]
    after: u64,
    #[serde(default)]
    q: String,
}

/// Every product event, including holds, releases and edits; ten records per page.
/// This reads the event log's metadata, so legacy events retain their recorded actor/time.
pub async fn product_events<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(sku): Path<String>,
    Query(params): Query<EventParams>,
    headers: HeaderMap,
) -> Response {
    let filter = triad_runtime::LogFilter {
        aggregate: Some("Product".into()),
        stream_id: Some(sku.clone()),
        after_position: params.after,
        search: Some(params.q.clone()),
        limit: 11,
        ..Default::default()
    };
    let Ok(events) = runtime.store().read_filtered(&filter).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let more = events.len() > 10;
    let body = html! {
        h1 { "Event history: " (sku) }
        a.link href=(format!("/admin/inventory/{sku}")) { "Manage product" }
        form method="get" {
            label { "Search history" input.input name="q" value=(params.q); }
            button.btn type="submit" { "Search" }
        }
        table.table {
            thead { tr { th { "Version" } th { "Event" } th { "Units" } th { "Reason / reference" } th { "Actor" } th { "Recorded at" } } }
            tbody { @for event in events.iter().take(10) {
                @let payload = &event.payload[&event.event_type];
                @let qty = payload.get("change").or_else(|| payload.get("qty"));
                @let reference = ["reason", "note", "reference", "cart_id", "order_id"].iter()
                    .filter_map(|key| payload.get(*key).and_then(serde_json::Value::as_str)).collect::<Vec<_>>().join(" · ");
                tr {
                    td { (event.stream_version) } td { (event.event_type) }
                    td { @if let Some(qty) = qty { (qty) } }
                    td { (reference) } td { (event.meta.actor.as_deref().unwrap_or("Unknown")) }
                    td { (date_time(event.recorded_at_ms)) }
                }
            } }
        }
        nav aria-label="Event history pages" {
            a.link href=(format!("/admin/inventory/{sku}/events")) { "First page" }
            @if more { a.link href=(format!("/admin/inventory/{sku}/events?after={}&q={}", events[9].position, crate::components::data_table::encode(&params.q))) { "Next events" } }
        }
    };
    respond(
        &headers,
        StatusCode::OK,
        "Product event history",
        "/admin/inventory",
        body,
    )
}
