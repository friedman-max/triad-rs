//! The overview (KPIs, revenue, and panels that load as they scroll in) and analytics.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use pawtrace::queries::{
    CategorySales, Dashboard, FollowUpItem, FunnelStep, Keyed, OrderSummary, Page, Reorder,
};
use pawtrace::views::CatalogRow;
use serde_json::json;
use triad_http::Shared;
use triad_runtime::Store;
use triad_web::maud::{Markup, html};
use triad_web::{WebApp, live_query_path, query_element_id};

use super::{TableParams, change, respond, short_day};
use crate::components::Tone;
use crate::components::badge::{BadgeProps, badge};
use crate::components::card::{CardProps, card_with};
use crate::components::charts::{
    Bar, BarChartProps, LineChartProps, Part, Series, ShareBarProps, ValueFormat, bar_chart,
    line_chart, share_bar,
};
use crate::components::data_table::{Column, DataTableProps, data_table_with};
use crate::components::empty_state::{EmptyStateProps, empty_state};
use crate::components::icon::Icon;
use crate::components::page_header::{PageHeaderProps, page_header, page_header_with};
use crate::components::stat_tile::{StatTileProps, stat_tile};
use crate::components::tabs::{Tab, TabsProps, tabs};
use crate::format::{date_time, iso_day, money};
use crate::read::{parse, query};
use crate::shell::{is_datastar, live_query, patch};
use crate::shop::pages::status_badge;

/// The overview's and analytics' live queries.
pub fn live<S: Store + 'static>(web: WebApp<S>, runtime: &Shared<S>) -> WebApp<S> {
    // region: tour-dashboard-live
    web.live_query_rendered(crate::identity::guarded_query(runtime, "Dashboard"), |id, _params, value| {
        html! { div id=(id) class="triad-query" { (kpis(parse(value).as_ref())) } }
    })
    // endregion
    .live_query_rendered(crate::identity::guarded_query(runtime, "ReorderQueue"), |id, _params, value| {
        html! { div id=(id) class="triad-query" { (reorder_list(&parse::<Vec<_>>(value).unwrap_or_default())) } }
    })
    .live_query_rendered(crate::identity::guarded_query(runtime, "FollowUps"), |id, _params, value| {
        html! { div id=(id) class="triad-query" { (follow_up_list(&parse::<Vec<_>>(value).unwrap_or_default())) } }
    })
    .live_query_rendered(crate::identity::guarded_query(runtime, "Funnel"), |id, _params, value| {
        html! { div id=(id) class="triad-query" { (funnel(&parse::<Vec<_>>(value).unwrap_or_default())) } }
    })
}

fn kpis(d: Option<&Dashboard>) -> Markup {
    let Some(d) = d else {
        return html! { p.muted { "No orders yet." } };
    };
    let period = format!("vs previous {} days", d.days);
    let revenue: Vec<f64> = d
        .daily
        .iter()
        .map(|t| t.revenue_cents as f64 / 100.0)
        .collect();
    let orders: Vec<f64> = d.daily.iter().map(|t| f64::from(t.orders)).collect();
    let prev_average = if d.prev_orders == 0 {
        0.0
    } else {
        d.prev_revenue_cents as f64 / f64::from(d.prev_orders)
    };
    let tile =
        |label: &str, value: f64, format, now: f64, before: f64, trend: Vec<f64>| StatTileProps {
            label: label.into(),
            value,
            format,
            delta: change(now, before),
            period: period.clone(),
            up_is_good: true,
            trend,
        };
    html! {
        div.kpi-grid {
            (stat_tile(&tile("Revenue", d.revenue_cents as f64 / 100.0, ValueFormat::Money, d.revenue_cents as f64, d.prev_revenue_cents as f64, revenue)))
            (stat_tile(&tile("Orders", f64::from(d.orders), ValueFormat::Count, f64::from(d.orders), f64::from(d.prev_orders), orders)))
            (stat_tile(&tile("Average order", d.average_cents() as f64 / 100.0, ValueFormat::Money, d.average_cents() as f64, prev_average, Vec::new())))
            (stat_tile(&tile("Paid orders", f64::from(d.paid), ValueFormat::Count, f64::from(d.paid), f64::from(d.prev_paid), Vec::new())))
        }
    }
}

fn revenue_chart(d: &Dashboard) -> Markup {
    line_chart(&LineChartProps {
        title: format!("Revenue per day, last {} days", d.days),
        labels: d.daily.iter().map(|t| short_day(&t.day)).collect(),
        series: vec![Series {
            name: "Revenue".into(),
            values: d
                .daily
                .iter()
                .map(|t| t.revenue_cents as f64 / 100.0)
                .collect(),
        }],
        format: ValueFormat::Money,
    })
}

fn orders_chart(d: &Dashboard) -> Markup {
    line_chart(&LineChartProps {
        title: format!("Orders per day, last {} days", d.days),
        labels: d.daily.iter().map(|t| short_day(&t.day)).collect(),
        series: vec![Series {
            name: "Orders".into(),
            values: d.daily.iter().map(|t| f64::from(t.orders)).collect(),
        }],
        format: ValueFormat::Count,
    })
}

fn by_status(d: &Dashboard) -> Markup {
    share_bar(&ShareBarProps {
        title: "Orders by status".into(),
        parts: d
            .by_status
            .iter()
            .map(|s| Part {
                label: s.status.label().into(),
                value: f64::from(s.count),
            })
            .collect(),
        format: ValueFormat::Count,
    })
}

fn reorder_list(items: &[Reorder]) -> Markup {
    if items.is_empty() {
        return html! { p.muted { "Everything is above its reorder point." } };
    }
    html! {
        ul.plain-list {
            @for r in items {
                li.plain-row {
                    a.link href=(format!("/admin/inventory/{}", r.sku)) { (r.name) }
                    span.muted.small { (r.available) " left · reorder at " (r.reorder_point) }
                    (badge(&BadgeProps::pill(if r.available == 0 { "Out" } else { "Low" }, if r.available == 0 { Tone::Bad } else { Tone::Warn })))
                }
            }
        }
        a.link href="/admin/purchase-orders" { "Draft purchase orders" }
    }
}

fn follow_up_list(items: &[FollowUpItem]) -> Markup {
    let open: Vec<&FollowUpItem> = items.iter().filter(|f| !f.row.done).collect();
    if open.is_empty() {
        return html! { p.muted { "No follow-ups open." } };
    }
    html! {
        ul.plain-list {
            @for f in open {
                li.plain-row {
                    a.link href=(format!("/admin/customers/{}", f.row.customer_id)) { (f.row.note) }
                    span.muted.small { "Due " (iso_day(&f.row.due_on)) " · " (f.row.owner) }
                    @if f.overdue { (badge(&BadgeProps::pill("Overdue", Tone::Bad))) }
                }
            }
        }
    }
}

fn funnel(steps: &[FunnelStep]) -> Markup {
    if steps.is_empty() {
        return html! { p.muted { "No carts yet." } };
    }
    bar_chart(&BarChartProps {
        title: "From cart to delivered door".into(),
        bars: steps
            .iter()
            .map(|s| Bar {
                label: s.label.clone(),
                value: f64::from(s.count),
                note: None,
            })
            .collect(),
        format: ValueFormat::Count,
        funnel: true,
    })
}

/// Today, `YYYY-MM-DD`.
pub(crate) fn today() -> String {
    crate::format::iso_date(crate::driver::now_ms())
}

/// `GET /admin`.
pub async fn page<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let params = json!({});
    let dashboard: Option<Dashboard> = query(&runtime, "Dashboard", params.clone()).await;
    let through = dashboard
        .as_ref()
        .and_then(|d| d.daily.last())
        .map(|t| iso_day(&t.day))
        .unwrap_or_default();
    let no = [("days", ""); 0];
    let body = html! {
        (page_header(&PageHeaderProps {
            title: "Overview".into(),
            description: Some(format!("The last 30 days, through {through}. Figures update as orders come in.")),
            ..PageHeaderProps::default()
        }))
        (live_query(&live_query_path("/q/dashboard", &no), &query_element_id("Dashboard", &no), kpis(dashboard.as_ref())))
        @if let Some(d) = &dashboard {
            (card_with(&CardProps::titled("Revenue", "revenue-title").action("Analytics", "/admin/analytics"), None, revenue_chart(d)))
        }
        div.panel-grid {
            (card_with(&CardProps::titled("Orders by status", "status-title"), None, panel_body(&runtime, "status").await))
            (card_with(&CardProps::titled("Needs reordering", "reorder-title").action("Purchase orders", "/admin/purchase-orders"), None, panel_body(&runtime, "reorder").await))
            (card_with(&CardProps::titled("Follow-ups", "follow-title").action("Customers", "/admin/customers"), None, panel_body(&runtime, "follow-ups").await))
        }
        (card_with(&CardProps::titled("Latest orders", "latest-title").action("All orders", "/admin/orders").flush(), None, panel_body(&runtime, "latest").await))
    };
    respond(&headers, StatusCode::OK, "Overview", "/admin", body)
}

/// One overview panel, rendered in full. The overview includes these on the first response;
/// `/admin/panels/{name}` is the same markup for a direct load or a Datastar refresh.
async fn panel_body<S: Store + 'static>(runtime: &Shared<S>, name: &str) -> Markup {
    let content = match name {
        "status" => {
            let d: Option<Dashboard> = query(runtime, "Dashboard", json!({})).await;
            d.as_ref()
                .map_or_else(|| html! { p.muted { "No orders yet." } }, by_status)
        }
        "reorder" => {
            let items: Vec<Reorder> = query(runtime, "ReorderQueue", json!({}))
                .await
                .unwrap_or_default();
            let no = [("q", ""); 0];
            live_query(
                &live_query_path("/q/reorder-queue", &no),
                &query_element_id("ReorderQueue", &no),
                reorder_list(&items),
            )
        }
        "follow-ups" => {
            let day = today();
            let params = [("today", day.as_str())];
            let items: Vec<FollowUpItem> = query(runtime, "FollowUps", json!({"today": day}))
                .await
                .unwrap_or_default();
            live_query(
                &live_query_path("/q/follow-ups", &params),
                &query_element_id("FollowUps", &params),
                follow_up_list(&items),
            )
        }
        "latest" => {
            let page: Option<Page<OrderSummary>> = query(runtime, "Orders", json!({})).await;
            latest(&page.map(|p| p.items).unwrap_or_default())
        }
        _ => html! { p.muted { "That panel is not on the overview." } },
    };
    html! { div id=(format!("panel-{name}")) { (content) } }
}

/// `GET /admin/panels/{name}`: one panel, patched over its placeholder or rendered on its own.
pub async fn panel<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !matches!(
        name.as_str(),
        "status" | "reorder" | "follow-ups" | "latest"
    ) {
        return super::not_found(&headers, "Panel", ("Overview", "/admin"));
    }
    let markup = panel_body(&runtime, &name).await;
    if is_datastar(&headers) {
        patch(&markup)
    } else {
        respond(&headers, StatusCode::OK, "Panel", "/admin", markup)
    }
}

fn latest(orders: &[OrderSummary]) -> Markup {
    let table = DataTableProps {
        id: "latest-orders".into(),
        caption: "The five most recent orders".into(),
        columns: vec![
            Column::text("id", "Order").fixed(),
            Column::text("placed", "Placed").fixed(),
            Column::text("customer", "Customer").fixed(),
            Column::text("status", "Status").fixed(),
            Column::num("total", "Total").fixed(),
        ],
        href: "/admin/orders".into(),
        page: 1,
        pages: 1,
        empty: "No orders yet.".into(),
        ..DataTableProps::default()
    };
    let rows = orders
        .iter()
        .take(5)
        .map(|o| {
            vec![
                html! { a.link href=(format!("/admin/orders/{}", o.id)) { (o.id) } },
                html! { (date_time(o.placed_at)) },
                html! { (o.name) },
                html! { (badge(&status_badge(o.status))) },
                html! { (money(o.total_cents)) },
            ]
        })
        .collect();
    data_table_with(&table, rows)
}

/// `GET /admin/analytics?days=7|30|90`.
pub async fn analytics<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Query(params): Query<TableParams>,
    headers: HeaderMap,
) -> Response {
    let days = params
        .days
        .clone()
        .filter(|d| ["7", "30", "90"].contains(&d.as_str()))
        .unwrap_or_else(|| "30".into());
    let dashboard: Option<Dashboard> = query(&runtime, "Dashboard", json!({"days": days})).await;
    let steps: Vec<FunnelStep> = query(&runtime, "Funnel", json!({}))
        .await
        .unwrap_or_default();
    let categories: Vec<CategorySales> = query(&runtime, "SalesByCategory", json!({}))
        .await
        .unwrap_or_default();
    let best: Vec<Keyed<CatalogRow>> = query(&runtime, "BestSellers", json!({"limit": "8"}))
        .await
        .unwrap_or_default();
    let period = TabsProps {
        label: "Period".into(),
        id: "period".into(),
        tabs: [("7", "7 days"), ("30", "30 days"), ("90", "90 days")]
            .iter()
            .map(|(k, l)| Tab {
                key: (*k).into(),
                label: (*l).into(),
                href: Some(format!("/admin/analytics?days={k}")),
                body: String::new(),
            })
            .collect(),
        selected: days.clone(),
        ..TabsProps::default()
    };
    let no = [("q", ""); 0];
    let body = html! {
        (page_header_with(&PageHeaderProps {
            title: "Analytics".into(),
            description: Some("Revenue and orders by day, the checkout funnel, and what sells.".into()),
            ..PageHeaderProps::default()
        }, Some(tabs(&period))))
        @match &dashboard {
            Some(d) => {
                div.chart-row {
                    (card_with(&CardProps::titled("Revenue", "a-revenue"), None, revenue_chart(d)))
                    (card_with(&CardProps::titled("Orders", "a-orders"), None, orders_chart(d)))
                }
            }
            None => (empty_state(&EmptyStateProps { icon: Icon::Analytics, title: "No orders yet".into(), body: "Charts appear with the first order.".into(), action: None })),
        }
        div.chart-row {
            (card_with(&CardProps::titled("Checkout funnel", "a-funnel").aside("Live"), None,
                live_query(&live_query_path("/q/funnel", &no), &query_element_id("Funnel", &no), funnel(&steps))))
            (card_with(&CardProps::titled("Sales by category", "a-categories"), None, bar_chart(&BarChartProps {
                title: "Revenue by category, all time".into(),
                bars: categories.iter().map(|c| Bar { label: c.category.label().into(), value: c.revenue_cents as f64 / 100.0, note: Some(format!("{} units", c.units)) }).collect(),
                format: ValueFormat::Money,
                funnel: false,
            })))
        }
        (card_with(&CardProps::titled("Best sellers", "a-best").flush(), None, best_sellers(&best)))
    };
    respond(
        &headers,
        StatusCode::OK,
        "Analytics",
        "/admin/analytics",
        body,
    )
}

fn best_sellers(rows: &[Keyed<CatalogRow>]) -> Markup {
    let table = DataTableProps {
        id: "best-sellers".into(),
        caption: "Best sellers, all time".into(),
        columns: vec![
            Column::text("name", "Product").fixed(),
            Column::text("category", "Category").fixed(),
            Column::num("sold", "Units sold").fixed(),
            Column::num("revenue", "Revenue").fixed(),
        ],
        href: "/admin/analytics".into(),
        page: 1,
        pages: 1,
        empty: "Nothing sold yet.".into(),
        ..DataTableProps::default()
    };
    let rows = rows
        .iter()
        .map(|r| {
            vec![
                html! { a.link href=(format!("/admin/inventory/{}", r.id)) { (r.row.name) } },
                html! { (r.row.category.label()) },
                html! { (r.row.sold) },
                html! { (money(r.row.revenue_cents)) },
            ]
        })
        .collect();
    data_table_with(&table, rows)
}
