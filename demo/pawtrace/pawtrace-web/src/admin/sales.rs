//! Orders and customers (the CRM side): tables, an order's page with its actions, and a
//! customer's page with notes and follow-ups.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use pawtrace::customer::Customer;
use pawtrace::follow_up::FollowUp;
use pawtrace::order::Order;
use pawtrace::queries::{FollowUpItem, Keyed, OrderSummary, Page};
use pawtrace::views::{CustomerRow, OrderRow};
use serde_json::json;
use triad_http::Shared;
use triad_runtime::Store;
use triad_web::maud::{Markup, html};
use triad_web::{View, WebApp, live_query_path, live_view, query_element_id, view_frame};

use super::forms::{self, CUSTOMERS, FOLLOW_UPS, ORDERS};
use super::overview::today;
use super::{TableParams, page_or_table, respond};
use crate::components::badge::badge;
use crate::components::card::{CardProps, card_with};
use crate::components::data_table::{Column, DataTableProps, data_table_with};
use crate::components::link::{BreadcrumbProps, Crumb};
use crate::components::page_header::{PageHeaderProps, page_header, page_header_with};
use crate::components::tabs::{Tab, TabsProps, tabs};
use crate::components::timeline::{TimelineItem, TimelineProps, timeline};
use crate::components::{Tone, badge::BadgeProps};
use crate::format::{date, date_time, iso_day, money, plural};
use crate::read::{parse, query};
use crate::session::Session;
use crate::shell::live_query;
use crate::shop::pages::{order_lines, order_timeline, status_badge};

/// The CRM's live query: a customer's profile and notes.
pub fn live<S: Store + 'static>(web: WebApp<S>, runtime: &Shared<S>) -> WebApp<S> {
    web.live_query_rendered(
        crate::identity::guarded_query(runtime, "CustomerDetail"),
        |id, _params, value| {
            html! { div id=(id) class="triad-query" { (profile(parse(value).as_ref())) } }
        },
    )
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

/// Whether a view changes when someone else changes the aggregate ([`live_view`], carried by
/// the page's one live stream) or only when its own forms answer ([`view_frame`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Keep {
    Live,
    Static,
}

/// A view of aggregate `A` (feature at `base`), loaded now.
pub(super) async fn view_of<A, S>(
    runtime: &Shared<S>,
    (base, keep): (&str, Keep),
    id: &str,
    name: &'static str,
    render: fn(View<'_, A>) -> Markup,
) -> Markup
where
    A: triad_core::Aggregate<Id = String> + Default,
    S: Store + 'static,
{
    let id = id.to_owned();
    let (state, version) = runtime
        .load::<A>(&id)
        .await
        .map_or_else(|_| (A::default(), 0), |l| (l.state, l.version));
    let markup = render(View {
        id: &id,
        state: &state,
        version,
    });
    match keep {
        Keep::Live => live_view::<A>(base, &id, name, version, markup),
        Keep::Static => view_frame::<A>(&id, name, version, markup),
    }
}

// ------------------------------------------------------------------- orders

const STATUS_TABS: [(&str, &str); 6] = [
    ("", "All"),
    ("Placed", "Awaiting payment"),
    ("Paid", "To ship"),
    ("Shipped", "Shipped"),
    ("Delivered", "Delivered"),
    ("Cancelled", "Cancelled"),
];

/// `GET /admin/orders?status&q&sort&dir&page`.
pub async fn orders<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Query(params): Query<TableParams>,
    headers: HeaderMap,
) -> Response {
    let status = params
        .status
        .clone()
        .filter(|s| STATUS_TABS.iter().any(|(k, _)| k == s) && !s.is_empty());
    let page: Page<OrderSummary> = query(
        &runtime,
        "Orders",
        params.json(&[("status", status.as_deref())]),
    )
    .await
    .unwrap_or(Page {
        items: Vec::new(),
        page: 1,
        pages: 1,
        total: 0,
    });
    let href = status.as_ref().map_or_else(
        || "/admin/orders".to_owned(),
        |s| format!("/admin/orders?status={s}"),
    );
    let table = DataTableProps {
        id: "orders".into(),
        caption: format!("Orders, {}", plural(page.total as u64, "match", "matches")),
        columns: vec![
            Column::text("id", "Order").fixed(),
            Column::text("placed", "Placed"),
            Column::text("customer", "Customer"),
            Column::text("city", "City").fixed(),
            Column::num("items", "Items").fixed(),
            Column::text("status", "Status").fixed(),
            Column::num("total", "Total"),
        ],
        href,
        sort: params.sort(),
        filter: Some(params.q()),
        page: u32::try_from(page.page).unwrap_or(1),
        pages: u32::try_from(page.pages).unwrap_or(1),
        empty: "No orders match.".into(),
        ..DataTableProps::default()
    };
    let rows = page
        .items
        .iter()
        .map(|o| {
            vec![
                html! { a.link href=(format!("/admin/orders/{}", o.id)) { (o.id) } },
                html! { (date_time(o.placed_at)) },
                html! { a.link href=(format!("/admin/customers/{}", o.customer_id)) { (o.name) } },
                html! { (o.city) },
                html! { (o.items) },
                html! { (badge(&status_badge(o.status))) },
                html! { (money(o.total_cents)) },
            ]
        })
        .collect();
    let table = data_table_with(&table, rows);
    let filter = TabsProps {
        label: "Order status".into(),
        id: "order-status".into(),
        tabs: STATUS_TABS
            .iter()
            .map(|(k, l)| Tab {
                key: (*k).into(),
                label: (*l).into(),
                href: Some(if k.is_empty() {
                    "/admin/orders".into()
                } else {
                    format!("/admin/orders?status={k}")
                }),
                body: String::new(),
            })
            .collect(),
        selected: status.clone().unwrap_or_default(),
        ..TabsProps::default()
    };
    page_or_table(&headers, "Orders", "/admin/orders", table, |table| {
        html! {
            (page_header(&PageHeaderProps {
                title: "Orders".into(),
                description: Some("Every order placed in the shop. Paid orders are waiting to ship.".into()),
                ..PageHeaderProps::default()
            }))
            (tabs(&filter))
            (card_with(&CardProps::default().flush(), None, table))
        }
    })
}

/// `GET /admin/orders/{id}`.
pub async fn order<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(row) = query::<OrderRow, S>(&runtime, "OrderDetail", json!({"order_id": id})).await
    else {
        return super::not_found(&headers, "Order", ("Orders", "/admin/orders"));
    };
    let actions = view_of::<Order, S>(
        &runtime,
        (ORDERS, Keep::Live),
        &id,
        "actions",
        forms::order_actions,
    )
    .await;
    let body = html! {
        (page_header_with(&PageHeaderProps {
            eyebrow: Some(format!("Placed {}", date_time(row.placed_at))),
            title: id.clone(),
            crumbs: crumbs(("Orders", "/admin/orders"), &id),
            ..PageHeaderProps::default()
        }, Some(badge(&status_badge(row.status)))))
        div.detail-grid {
            div.detail-main {
                (card_with(&CardProps::titled("Items", "o-items"), None, order_lines(&row)))
                (card_with(&CardProps::titled("Timeline", "o-timeline"), None, order_timeline(&row)))
                (card_with(&CardProps::titled("Audit", "o-audit"), None, super::audit(&runtime, &[("Order", id.as_str()), ("Payment", id.as_str())]).await))
            }
            div.detail-side {
                (card_with(&CardProps::titled("Next step", "o-actions"), None, actions))
                (card_with(&CardProps::titled("Customer", "o-customer").action("Profile", format!("/admin/customers/{}", row.customer_id)), None, html! {
                    dl.facts {
                        dt { "Name" } dd { (row.name) }
                        dt { "Email" } dd { a.link href=(format!("mailto:{}", row.email)) { (row.email) } }
                        dt { "Ship to" } dd { (row.address) ", " (row.city) " " (row.postal_code) }
                        dt { "Delivery" } dd { (row.delivery.label()) @if let Some(c) = &row.carrier { " · " (c) } }
                    }
                }))
                (card_with(&CardProps::titled("Payment", "o-payment"), None, html! {
                    dl.facts {
                        dt { "Card" } dd { "Ending " (row.card_last4) }
                        dt { "Status" } dd { (format!("{:?}", row.payment).to_lowercase()) }
                        @if let Some(p) = &row.problem { dt { "Problem" } dd { (p) } }
                        dt { "Total" } dd { strong { (money(row.total_cents)) } }
                    }
                }))
            }
        }
    };
    respond(
        &headers,
        StatusCode::OK,
        &format!("Order {id}"),
        "/admin/orders",
        body,
    )
}

// ------------------------------------------------------------------- customers

/// `GET /admin/customers?q&sort&dir&page`.
pub async fn customers<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Query(params): Query<TableParams>,
    headers: HeaderMap,
) -> Response {
    let page: Page<Keyed<CustomerRow>> = query(&runtime, "Customers", params.json(&[]))
        .await
        .unwrap_or(Page {
            items: Vec::new(),
            page: 1,
            pages: 1,
            total: 0,
        });
    let table = DataTableProps {
        id: "customers".into(),
        caption: format!(
            "Customers, {}",
            plural(page.total as u64, "match", "matches")
        ),
        columns: vec![
            Column::text("name", "Name"),
            Column::text("email", "Email").fixed(),
            Column::text("city", "City").fixed(),
            Column::num("orders", "Orders"),
            Column::num("spent", "Lifetime spend"),
            Column::text("last", "Last order"),
        ],
        href: "/admin/customers".into(),
        sort: params.sort(),
        filter: Some(params.q()),
        page: u32::try_from(page.page).unwrap_or(1),
        pages: u32::try_from(page.pages).unwrap_or(1),
        empty: "No customers match.".into(),
        ..DataTableProps::default()
    };
    let rows = page
        .items
        .iter()
        .map(|c| {
            vec![
                html! { a.link href=(format!("/admin/customers/{}", c.id)) { (c.row.name) } },
                html! { (c.row.email) },
                html! { (c.row.city) },
                html! { (c.row.orders) },
                html! { (money(c.row.spent_cents)) },
                html! { (date(c.row.last_order_at)) },
            ]
        })
        .collect();
    let table = data_table_with(&table, rows);
    page_or_table(&headers, "Customers", "/admin/customers", table, |table| {
        html! {
            (page_header(&PageHeaderProps {
                title: "Customers".into(),
                description: Some("Everyone who has ordered, with what they spent. Open one for notes and follow-ups.".into()),
                ..PageHeaderProps::default()
            }))
            (card_with(&CardProps::default().flush(), None, table))
        }
    })
}

fn profile(row: Option<&CustomerRow>) -> Markup {
    let Some(c) = row else {
        return html! { p.muted { "No record yet." } };
    };
    html! {
        div.profile {
            dl.facts.facts-row {
                div { dt { "Orders" } dd { (c.orders) } }
                div { dt { "Lifetime spend" } dd { (money(c.spent_cents)) } }
                div { dt { "Customer since" } dd { (date(c.first_order_at)) } }
                div { dt { "Last order" } dd { (date(c.last_order_at)) } }
            }
            h3.subhead { "Notes" }
            @if c.notes.is_empty() {
                p.muted { "No notes yet." }
            } @else {
                (timeline(&TimelineProps {
                    items: c.notes.iter().rev().map(|n| TimelineItem {
                        title: n.body.clone(),
                        detail: Some(n.author.clone()),
                        at: date_time(n.at_ms),
                        tone: Tone::Neutral,
                    }).collect(),
                }))
            }
        }
    }
}

/// `GET /admin/customers/{id}`.
pub async fn customer<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(row) =
        query::<CustomerRow, S>(&runtime, "CustomerDetail", json!({"customer_id": id})).await
    else {
        return super::not_found(&headers, "Customer", ("Customers", "/admin/customers"));
    };
    let orders: Vec<OrderSummary> = query(&runtime, "OrderHistory", json!({"customer_id": id}))
        .await
        .unwrap_or_default();
    let day = today();
    let follow_ups: Vec<FollowUpItem> = query(
        &runtime,
        "FollowUps",
        json!({"customer_id": id, "today": day}),
    )
    .await
    .unwrap_or_default();
    let mut open_cards = Vec::new();
    for f in follow_ups.iter().filter(|f| !f.row.done) {
        open_cards.push((
            f,
            view_of::<FollowUp, S>(
                &runtime,
                (FOLLOW_UPS, Keep::Static),
                &f.id,
                "card",
                forms::follow_up_card,
            )
            .await,
        ));
    }
    let note = view_of::<Customer, S>(
        &runtime,
        (CUSTOMERS, Keep::Static),
        &id,
        "note",
        forms::note_view,
    )
    .await;
    let fresh = forms::fresh_id("fu-");
    let created = view_of::<FollowUp, S>(
        &runtime,
        (FOLLOW_UPS, Keep::Static),
        &fresh,
        "created",
        forms::follow_up_created,
    )
    .await;
    let staff = Session::from_headers(&headers).staff_role.is_some();
    let params = [
        ("customer_id", id.as_str()),
        ("staff", if staff { "1" } else { "" }),
    ];
    let live_params: Vec<(&str, &str)> = params
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
    let body = html! {
        (page_header(&PageHeaderProps {
            eyebrow: Some(format!("{} · {}", row.email, row.city)),
            title: row.name.clone(),
            crumbs: crumbs(("Customers", "/admin/customers"), &row.name),
            ..PageHeaderProps::default()
        }))
        div.detail-grid {
            div.detail-main {
                (card_with(&CardProps::titled("Profile", "c-profile").aside("Live"), None, html! {
                    (live_query(&live_query_path("/q/customers/{customer_id}", &live_params), &query_element_id("CustomerDetail", &live_params), profile(Some(&row))))
                    (note)
                }))
                (card_with(&CardProps::titled("Orders", "c-orders").flush(), None, order_table(&orders)))
                (card_with(&CardProps::titled("Audit", "c-audit"), None, super::audit(&runtime, &[("Customer", id.as_str())]).await))
            }
            div.detail-side {
                (card_with(&CardProps::titled("Follow-ups", "c-follow-ups"), None, html! {
                    @for (f, card) in &open_cards {
                        div.follow-up-item {
                            p { strong { (f.row.note) } @if f.overdue { " " (badge(&BadgeProps::pill("Overdue", Tone::Bad))) } }
                            p.muted.small { "For " (f.row.owner) }
                            (card)
                        }
                    }
                    @for f in follow_ups.iter().filter(|f| f.row.done) {
                        div.follow-up-item.follow-up-done {
                            p { (f.row.note) }
                            p.muted.small { "Done · " (f.row.outcome) " · was due " (iso_day(&f.row.due_on)) }
                        }
                    }
                    h3.subhead { "Schedule a follow-up" }
                    (created)
                    (forms::schedule_form(&fresh, &id, &day))
                }))
            }
        }
    };
    respond(
        &headers,
        StatusCode::OK,
        &row.name,
        "/admin/customers",
        body,
    )
}

fn order_table(orders: &[OrderSummary]) -> Markup {
    let table = DataTableProps {
        id: "customer-orders".into(),
        caption: format!(
            "{} by this customer",
            plural(orders.len() as u64, "order", "orders")
        ),
        columns: vec![
            Column::text("id", "Order").fixed(),
            Column::text("placed", "Placed").fixed(),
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
        .map(|o| {
            vec![
                html! { a.link href=(format!("/admin/orders/{}", o.id)) { (o.id) } },
                html! { (date(o.placed_at)) },
                html! { (badge(&status_badge(o.status))) },
                html! { (money(o.total_cents)) },
            ]
        })
        .collect();
    data_table_with(&table, rows)
}
