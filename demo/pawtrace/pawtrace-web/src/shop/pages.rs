//! Shop pages. Each reads triad queries (and the cart aggregate for the header), renders
//! components, and keeps its live parts current over SSE.

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use pawtrace::Category;
use pawtrace::cart::Cart;
use pawtrace::order::OrderStatus;
use pawtrace::payment::PaymentStatus;
use pawtrace::queries::{Keyed, OrderSummary};
use pawtrace::views::{CatalogRow, OrderRow};
use serde::Deserialize;
use serde_json::{Value, json};
use triad_http::{QueryRoute, Shared};
use triad_runtime::Store;
use triad_web::maud::{Markup, html};
use triad_web::{CommandForm, View, WebApp, busy, live_query_path, live_view, query_element_id};

use super::cart::{self as cart_views, BASE as CART_BASE};
use crate::components::alert::{AlertProps, alert};
use crate::components::badge::{BadgeProps, badge};
use crate::components::button::{ButtonProps, ButtonState, ButtonVariant, button};
use crate::components::card::{CardProps, card_with};
use crate::components::cart_line::{CartLineProps, cart_line};
use crate::components::category_tile::{CategoryTileProps, category_tile};
use crate::components::data_table::{Column, DataTableProps, data_table_with};
use crate::components::drawer::{DrawerProps, drawer_with, log_line};
use crate::components::empty_state::{EmptyStateProps, empty_state};
use crate::components::hero::{HeroProps, hero};
use crate::components::icon::{Icon, svg};
use crate::components::link::{BreadcrumbProps, Crumb};
use crate::components::order_steps::{OrderStepsProps, order_steps};
use crate::components::order_totals::{OrderTotalsProps, order_totals};
use crate::components::page_header::{PageHeaderProps, page_header, page_header_with};
use crate::components::product_card::{ProductCardProps, product_card};
use crate::components::select::{Choice, SelectKind, SelectProps, select};
use crate::components::shop_header::CATEGORIES;
use crate::components::stock_card::{StockCardProps, stock_card};
use crate::components::timeline::{TimelineItem, TimelineProps, timeline};
use crate::components::{Size, Tone};
use crate::format::{date, date_time, money, plural};
use crate::read::{parse, query};
use crate::session::Session;
use crate::shell::{ShopNav, live_query, respond, shop_page};

/// Mounts the shop's live queries on the web app.
pub fn live<S: Store + 'static>(web: WebApp<S>, runtime: &Shared<S>) -> WebApp<S> {
    web.live_query_rendered(QueryRoute::new("ProductDetail"), |id, _params, value| {
        html! { div id=(id) class="triad-query" { (stock_panel(parse(value).as_ref())) } }
    })
    .live_query_rendered(QueryRoute::new("Catalog"), |id, _params, value| {
        html! { div id=(id) class="triad-query" { (grid(&parse::<Vec<Keyed<CatalogRow>>>(value).unwrap_or_default())) } }
    })
    .live_query_rendered(crate::identity::guarded_query(runtime, "OrderDetail"), |id, params, value| {
        let order_id = params
            .get("order_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        html! { div id=(id) class="triad-query" { (order_body(&order_id, parse(value).as_ref())) } }
    })
}

/// The shop's pages.
pub fn routes<S: Store + 'static>(runtime: Shared<S>) -> Router {
    Router::new()
        .route("/", get(home::<S>))
        .route("/products", get(catalog::<S>))
        .route("/products/{slug}", get(by_slug::<S>))
        .route("/c/{slug}", get(redirect_category))
        .route("/search", get(search::<S>))
        .route("/cart", get(cart_page::<S>))
        .route("/checkout", get(checkout::<S>))
        .route("/orders/{id}", get(redirect_order))
        .route("/account/orders/{id}", get(order::<S>))
        .route("/account/orders", get(history::<S>))
        .with_state(runtime)
}

/// The live cart button for the header.
pub async fn cart_badge<S: Store + 'static>(runtime: &Shared<S>, session: &Session) -> Markup {
    let id = session.cart_id();
    let loaded = runtime.load::<Cart>(&id).await.ok();
    let (state, version) = loaded.map_or_else(|| (Cart::default(), 0), |l| (l.state, l.version));
    live_view::<Cart>(
        CART_BASE,
        &id,
        "badge",
        version,
        cart_views::badge_view(View {
            id: &id,
            state: &state,
            version,
        }),
    )
}

fn icon_for(category: Category) -> Icon {
    CATEGORIES
        .iter()
        .find(|(slug, _, _)| *slug == category.slug())
        .map_or(Icon::Paw, |(_, _, icon)| *icon)
}

fn card_props(row: &Keyed<CatalogRow>) -> ProductCardProps {
    ProductCardProps {
        sku: row.id.clone(),
        name: row.row.name.clone(),
        category: row.row.category.label().into(),
        icon: icon_for(row.row.category),
        price_cents: row.row.price_cents,
        available: row.row.available(),
        low: row.row.low(),
    }
}

fn grid(rows: &[Keyed<CatalogRow>]) -> Markup {
    html! { div.product-grid { @for row in rows { (product_card(&card_props(row))) } } }
}

fn live_catalog(params: &[(&str, &str)], rows: &[Keyed<CatalogRow>]) -> Markup {
    live_query(
        &live_query_path("/q/catalog", params),
        &query_element_id("Catalog", params),
        grid(rows),
    )
}

async fn home<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let all: Vec<Keyed<CatalogRow>> = query(&runtime, "Catalog", json!({}))
        .await
        .unwrap_or_default();
    let best: Vec<Keyed<CatalogRow>> = query(&runtime, "BestSellers", json!({"limit": "4"}))
        .await
        .unwrap_or_default();
    let body = html! {
        (hero(&HeroProps {
            promise: format!("Free delivery over {}", money(pawtrace::shared::FREE_SHIPPING_CENTS)),
            ..HeroProps::default()
        }))
        section.section aria-labelledby="categories-title" {
            h2.section-title id="categories-title" { "Shop by pet" }
            div.category-grid {
                @for c in Category::ALL {
                    (category_tile(&CategoryTileProps { slug: c.slug().into(), label: c.label().into(), icon: icon_for(c), count: all.iter().filter(|r| r.row.category == c).count() }))
                }
            }
        }
        section.section id="best-sellers" aria-labelledby="best-title" {
            h2.section-title id="best-title" { "Best sellers" }
            (grid(&best))
        }
        section.section aria-labelledby="all-title" {
            h2.section-title id="all-title" { "All products" }
            (live_catalog(&[], &all))
        }
    };
    let cart = cart_badge(&runtime, &session).await;
    respond(
        &session,
        StatusCode::OK,
        shop_page("Pet supplies", &session, &ShopNav::at("/"), cart, body),
    )
}

/// The sort control: a GET form that submits itself on change.
fn sort_form(action: &str, sort: &str, q: Option<&str>) -> Markup {
    html! {
        form.sort-form action=(action) method="get" data-on:change="el.requestSubmit()" {
            @if let Some(q) = q { input type="hidden" name="q" value=(q); }
            (select(&SelectProps {
                name: "sort".into(),
                label: "Sort by".into(),
                kind: SelectKind::Native,
                selected: Some(sort.to_owned()),
                choices: vec![
                    Choice::new("featured", "Featured"),
                    Choice::new("price_asc", "Price, low to high"),
                    Choice::new("price_desc", "Price, high to low"),
                    Choice::new("name", "Name"),
                ],
                ..SelectProps::default()
            }))
            noscript { (button(&ButtonProps::new("Sort").variant(ButtonVariant::Secondary).size(Size::Sm))) }
        }
    }
}

/// Query string of the list pages.
#[derive(Debug, Default, Deserialize)]
pub struct ListParams {
    sort: Option<String>,
    q: Option<String>,
}

fn not_found(session: &Session, cart: Markup, what: &str) -> Response {
    let body = empty_state(&EmptyStateProps {
        icon: Icon::Search,
        title: format!("{what} not found"),
        body: "It may have moved, or the link has a typo.".into(),
        action: Some(("Back to the shop".into(), "/".into())),
    });
    respond(
        session,
        StatusCode::NOT_FOUND,
        shop_page("Not found", session, &ShopNav::default(), cart, body),
    )
}

async fn catalog<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Query(params): Query<ListParams>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let sort = params.sort.unwrap_or_else(|| "featured".into());
    let rows: Vec<Keyed<CatalogRow>> = query(&runtime, "Catalog", json!({"sort": sort}))
        .await
        .unwrap_or_default();
    let body = html! {
        (page_header_with(&PageHeaderProps {
            eyebrow: Some(plural(rows.len() as u64, "product", "products")),
            title: "Products".into(),
            ..PageHeaderProps::default()
        }, Some(sort_form("/products", &sort, None))))
        (live_catalog(&[("sort", sort.as_str())], &rows))
    };
    let cart = cart_badge(&runtime, &session).await;
    respond(
        &session,
        StatusCode::OK,
        shop_page("Products", &session, &ShopNav::at("/products"), cart, body),
    )
}

/// A category slug and a product SKU share `/products/{slug}`.
async fn by_slug<S: Store + 'static>(
    state: State<Shared<S>>,
    Path(slug): Path<String>,
    Query(params): Query<ListParams>,
    headers: HeaderMap,
) -> Response {
    if pawtrace::Category::from_slug(&slug).is_some() {
        return category(state, Path(slug), Query(params), headers).await;
    }
    product(state, Path(slug), headers).await
}

async fn redirect_category(Path(slug): Path<String>, Query(params): Query<ListParams>) -> Response {
    let mut loc = format!("/products/{slug}");
    let mut pairs = Vec::new();
    if let Some(sort) = params.sort.as_deref().filter(|s| !s.is_empty()) {
        pairs.push(format!("sort={sort}"));
    }
    if let Some(q) = params.q.as_deref().filter(|s| !s.is_empty()) {
        pairs.push(format!("q={}", crate::components::data_table::encode(q)));
    }
    if !pairs.is_empty() {
        loc.push('?');
        loc.push_str(&pairs.join("&"));
    }
    Redirect::permanent(&loc).into_response()
}

async fn redirect_order(Path(id): Path<String>) -> Response {
    Redirect::permanent(&format!("/account/orders/{id}")).into_response()
}

async fn category<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(slug): Path<String>,
    Query(params): Query<ListParams>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let cart = cart_badge(&runtime, &session).await;
    let Some(category) = Category::from_slug(&slug) else {
        return not_found(&session, cart, "Category");
    };
    let sort = params.sort.unwrap_or_else(|| "featured".into());
    let rows: Vec<Keyed<CatalogRow>> =
        query(&runtime, "Catalog", json!({"category": slug, "sort": sort}))
            .await
            .unwrap_or_default();
    let body = html! {
        (page_header_with(&PageHeaderProps {
            eyebrow: Some(plural(rows.len() as u64, "product", "products")),
            title: category.label().into(),
            crumbs: Some(BreadcrumbProps { crumbs: vec![Crumb { label: "Products".into(), href: Some("/products".into()) }, Crumb { label: category.label().into(), href: None }] }),
            ..PageHeaderProps::default()
        }, Some(sort_form(&format!("/products/{slug}"), &sort, None))))
        (live_catalog(&[("sort", sort.as_str()), ("category", slug.as_str())], &rows))
    };
    let nav = ShopNav {
        category: Some(slug.clone()),
        search: String::new(),
        path: format!("/products/{slug}"),
    };
    respond(
        &session,
        StatusCode::OK,
        shop_page(category.label(), &session, &nav, cart, body),
    )
}

async fn search<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Query(params): Query<ListParams>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let q = params.q.unwrap_or_default();
    let sort = params.sort.unwrap_or_else(|| "featured".into());
    let rows: Vec<Keyed<CatalogRow>> = query(&runtime, "Catalog", json!({"q": q, "sort": sort}))
        .await
        .unwrap_or_default();
    let title = if q.is_empty() {
        "Search".to_owned()
    } else {
        format!("Results for “{q}”")
    };
    let body = html! {
        (page_header_with(&PageHeaderProps {
            eyebrow: Some(plural(rows.len() as u64, "product", "products")),
            title: title.clone(),
            ..PageHeaderProps::default()
        }, Some(sort_form("/search", &sort, Some(&q)))))
        @if rows.is_empty() {
            (empty_state(&EmptyStateProps {
                icon: Icon::Search,
                title: "Nothing matches".into(),
                body: "Try a shorter word, or browse by pet.".into(),
                action: Some(("Browse all products".into(), "/products".into())),
            }))
        }
        (live_catalog(&[("sort", sort.as_str()), ("q", q.as_str())], &rows))
    };
    let cart = cart_badge(&runtime, &session).await;
    let nav = ShopNav {
        category: None,
        search: q,
        path: "/search".into(),
    };
    respond(
        &session,
        StatusCode::OK,
        shop_page(&title, &session, &nav, cart, body),
    )
}

/// The stock card for a product row, shared with the back office.
#[must_use]
pub fn stock_panel(row: Option<&CatalogRow>) -> Markup {
    match row {
        Some(r) => html! {
            h1.product-title { (r.name) }
            p.product-price-lg { (money(r.price_cents)) }
            p.product-description { (r.description) }
            @for path in &r.images { img src=(path) alt=(&r.name) width="160" height="160" loading="lazy"; }
            @if r.archived { p role="status" { "Archived — no longer for sale." } }
            (stock_card(&StockCardProps { on_hand: r.on_hand, reserved: r.reserved, reorder_point: r.reorder_point }))
        },
        None => html! { p.muted { "Stock unknown." } },
    }
}

async fn product<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(sku): Path<String>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let cart = cart_badge(&runtime, &session).await;
    let Some(row) = query::<CatalogRow, S>(&runtime, "ProductDetail", json!({"sku": sku}))
        .await
        .filter(CatalogRow::on_sale)
    else {
        return not_found(&session, cart, "Product");
    };
    let variants: Vec<Keyed<CatalogRow>> = query(&runtime, "Variants", json!({"sku": sku}))
        .await
        .unwrap_or_default();
    let cart_id = session.cart_id();
    // region: tour-add-form
    let add = CommandForm::new::<Cart>(&cart_id, "AddItem")
        .at(CART_BASE)
        .view("badge");
    // endregion
    let available = row.available();
    let params = [("sku", sku.as_str())];
    let live_url = live_query_path("/q/products/{sku}", &params);
    let element = query_element_id("ProductDetail", &params);
    let body = html! {
        (crate::components::link::breadcrumb(&BreadcrumbProps { crumbs: vec![
            Crumb { label: "Products".into(), href: Some("/products".into()) },
            Crumb { label: row.category.label().into(), href: Some(format!("/products/{}", row.category.slug())) },
            Crumb { label: row.name.clone(), href: None },
        ] }))
        div.product-layout {
            div.product-hero aria-hidden="true" { (svg(icon_for(row.category), 160)) }
            div.product-info {
                p.eyebrow { (row.category.label()) " · " (sku) }
                @if variants.len() > 1 { nav aria-label="Other sizes" {
                    @for variant in &variants { a.link href=(format!("/products/{}", variant.id)) { (variant.row.name) " " } }
                } }
                (live_query(&live_url, &element, stock_panel(Some(&row))))
                (add.render(html! {
                    input type="hidden" name="sku" value=(sku);
                    div.add-row {
                        label.qty-field {
                            span.field-label { "Quantity" }
                            input.input.qty-input type="number" name="qty" value="1" min="1" max="20" inputmode="numeric" required;
                        }
                        @if available == 0 {
                            (button(&ButtonProps::new("Out of stock").variant(ButtonVariant::Dark).size(Size::Lg).state(ButtonState::Disabled)))
                        } @else {
                            (button(&ButtonProps::new("Add to cart").variant(ButtonVariant::Dark).size(Size::Lg).icon(Icon::Cart).busy(busy(&add))))
                        }
                    }
                }))
                p.muted.small { "Added items are held for you; the price is the product's price when it is reserved." }
            }
        }
        (drawer_with(&DrawerProps { title: "Under the hood".into(), badge: Some(plural(row.movements.len() as u64, "movement", "movements")), open: false, lines: vec![] }, html! {
            p { "This page reads the " code { "ProductDetail" } " query over the " code { "CatalogView" } " projection, live. \"Add to cart\" sends " code { "Cart.AddItem" } "; the stock process answers with " code { "Product.Reserve" } "." }
            ol.log {
                @for m in row.movements.iter().rev() { (log_line("event", &format!("Product.{} {} × {} ({})", m.kind, sku, m.qty, m.reference))) }
            }
            p {
                a href="/_triad" { "Open the dev dashboard" }
                @if cfg!(debug_assertions) { " or " a href="/_triad/tour/add-to-cart" { "follow this button through the code" } }
            }
        }))
    };
    let nav = ShopNav::at(format!("/products/{sku}"));
    respond(
        &session,
        StatusCode::OK,
        shop_page(&row.name, &session, &nav, cart, body),
    )
}

async fn cart_page<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let id = session.cart_id();
    let loaded = runtime.load::<Cart>(&id).await.ok();
    let (state, version) = loaded.map_or_else(|| (Cart::default(), 0), |l| (l.state, l.version));
    let view = cart_views::cart_view(View {
        id: &id,
        state: &state,
        version,
    });
    let body = html! {
        (page_header(&PageHeaderProps { title: "Your cart".into(), ..PageHeaderProps::default() }))
        (live_view::<Cart>(CART_BASE, &id, "", version, view))
    };
    let cart = cart_badge(&runtime, &session).await;
    respond(
        &session,
        StatusCode::OK,
        shop_page("Cart", &session, &ShopNav::at("/cart"), cart, body),
    )
}

async fn checkout<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let id = session.cart_id();
    let loaded = runtime.load::<Cart>(&id).await.ok();
    let (state, version) = loaded.map_or_else(|| (Cart::default(), 0), |l| (l.state, l.version));
    let view = cart_views::checkout_view(View {
        id: &id,
        state: &state,
        version,
    });
    let body = html! {
        (page_header(&PageHeaderProps {
            title: "Checkout".into(),
            crumbs: Some(BreadcrumbProps { crumbs: vec![Crumb { label: "Cart".into(), href: Some("/cart".into()) }, Crumb { label: "Checkout".into(), href: None }] }),
            ..PageHeaderProps::default()
        }))
        (live_view::<Cart>(CART_BASE, &id, "checkout", version, view))
    };
    let cart = cart_badge(&runtime, &session).await;
    respond(
        &session,
        StatusCode::OK,
        shop_page("Checkout", &session, &ShopNav::at("/checkout"), cart, body),
    )
}

/// Status words and tones, shared with the back office.
#[must_use]
pub fn status_badge(status: OrderStatus) -> BadgeProps {
    let tone = match status {
        OrderStatus::New | OrderStatus::Placed => Tone::Info,
        OrderStatus::Paid => Tone::Accent,
        OrderStatus::Shipped => Tone::Violet,
        OrderStatus::Delivered => Tone::Ok,
        OrderStatus::Cancelled => Tone::Bad,
    };
    BadgeProps {
        label: status.label().into(),
        tone,
        ..BadgeProps::default()
    }
}

fn steps(row: &OrderRow) -> OrderStepsProps {
    let done = match row.status {
        OrderStatus::New => 0,
        OrderStatus::Placed | OrderStatus::Cancelled => 1,
        OrderStatus::Paid => 2,
        OrderStatus::Shipped => 3,
        OrderStatus::Delivered => 4,
    };
    OrderStepsProps {
        steps: ["Placed", "Paid", "Shipped", "Delivered"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        done,
        failed: row.status == OrderStatus::Cancelled,
    }
}

/// The timeline of an order's steps.
#[must_use]
pub fn order_timeline(row: &OrderRow) -> Markup {
    timeline(&TimelineProps {
        items: row
            .steps
            .iter()
            .map(|s| TimelineItem {
                title: s.label.clone(),
                detail: Some(s.event.clone()),
                at: date_time(s.at_ms),
                tone: if s.event.contains("Declined") || s.event.contains("Cancelled") {
                    Tone::Bad
                } else if s.event.contains("Placed") {
                    Tone::Info
                } else {
                    Tone::Ok
                },
            })
            .collect(),
    })
}

/// An order's lines and totals.
#[must_use]
pub fn order_lines(row: &OrderRow) -> Markup {
    html! {
        ul.cart-lines.cart-lines-compact {
            @for l in &row.lines {
                (cart_line(&CartLineProps { sku: l.sku.clone(), name: l.name.clone(), unit_cents: l.unit_cents, qty: l.qty, pending: false }))
            }
        }
        (order_totals(&OrderTotalsProps { subtotal_cents: row.subtotal_cents, shipping_cents: Some(row.shipping_cents), delivery: Some(row.delivery.label().into()) }))
    }
}

/// The order page's live part.
fn order_body(order_id: &str, row: Option<&OrderRow>) -> Markup {
    let Some(row) = row else {
        return html! {
            div.placing role="status" {
                span.btn-spinner aria-hidden="true" {}
                p { "Placing order " (order_id) "…" }
            }
        };
    };
    let timed_out = row
        .problem
        .as_deref()
        .is_some_and(|text| text.contains("did not answer"));
    html! {
        div.order-page {
            div.order-head {
                (badge(&status_badge(row.status)))
                span.muted { "Placed " (date_time(row.placed_at)) }
            }
            (order_steps(&steps(row)))
            @match row.status {
                OrderStatus::Cancelled => (alert(&AlertProps {
                        title: if timed_out { "The payment timed out, so the order was cancelled".into() } else { "Payment failed, so the order was cancelled".into() },
                        body: Some(if timed_out {
                            "The card provider did not answer in time. The reserved stock was released.".into()
                        } else {
                            format!("{} Your cart was reopened with everything still in it.", row.problem.clone().unwrap_or_default())
                        }),
                        tone: Tone::Bad,
                        action: Some(if timed_out { ("Back to the shop".into(), "/".into()) } else { ("Try another card".into(), "/checkout".into()) }),
                        ..AlertProps::default()
                    })),
                OrderStatus::Placed => (alert(&AlertProps { title: "Awaiting approval".into(), body: Some("The card provider has the charge. This page updates when it answers.".into()), tone: Tone::Info, ..AlertProps::default() })),
                OrderStatus::Paid => (alert(&AlertProps {
                    title: format!("Thanks, {}! Your order is paid.", row.name.split(' ').next().unwrap_or_default()),
                    body: Some(format!("We sent a receipt to {}. It ships within a day.", row.email)),
                    tone: Tone::Ok,
                    ..AlertProps::default()
                })),
                _ => {}
            }
            div.order-grid {
                (card_with(&CardProps::titled("Items", "order-items"), None, order_lines(row)))
                div.order-side {
                    (card_with(&CardProps::titled("Delivery", "order-delivery"), None, html! {
                        p { strong { (row.name) } br; (row.address) br; (row.city) " " (row.postal_code) }
                        p.muted { (row.delivery.label()) @if let Some(c) = &row.carrier { " · " (c) } }
                    }))
                    (card_with(&CardProps::titled("Payment", "order-payment"), None, html! {
                        p { "Card ending " (row.card_last4) " · "
                            @match row.payment {
                                PaymentStatus::Approved => "approved",
                                PaymentStatus::Declined => "declined",
                                PaymentStatus::TimedOut => "timed out",
                                PaymentStatus::Requested => "awaiting approval",
                                PaymentStatus::New => "awaiting approval",
                            }
                        }
                    }))
                    (card_with(&CardProps::titled("Timeline", "order-timeline"), None, order_timeline(row)))
                }
            }
        }
    }
}

async fn order<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(order_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let row = query::<OrderRow, S>(&runtime, "OrderDetail", json!({"order_id": order_id})).await;
    if row
        .as_ref()
        .is_some_and(|row| row.customer_id != session.customer_id())
    {
        return respond(
            &session,
            StatusCode::NOT_FOUND,
            shop_page(
                "Order",
                &session,
                &ShopNav::at("/account/orders"),
                html! {},
                html! { h1 { "Order not found" } },
            ),
        );
    }
    let customer_id = session.customer_id();
    let params = [
        ("order_id", order_id.as_str()),
        ("customer_id", customer_id.as_str()),
    ];
    let body = html! {
        (crate::shop::account::account_nav(&format!("/account/orders/{order_id}")))
        (page_header(&PageHeaderProps {
            eyebrow: Some("Order".into()),
            title: order_id.clone(),
            crumbs: Some(BreadcrumbProps { crumbs: vec![Crumb { label: "Your orders".into(), href: Some("/account/orders".into()) }, Crumb { label: order_id.clone(), href: None }] }),
            ..PageHeaderProps::default()
        }))
        (live_query(&live_query_path("/q/orders/{order_id}", &params), &query_element_id("OrderDetail", &params), order_body(&order_id, row.as_ref())))
    };
    let cart = cart_badge(&runtime, &session).await;
    respond(
        &session,
        StatusCode::OK,
        shop_page(
            &format!("Order {order_id}"),
            &session,
            &ShopNav::at(format!("/account/orders/{order_id}")),
            cart,
            body,
        ),
    )
}

async fn history<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let orders: Vec<OrderSummary> = query(
        &runtime,
        "OrderHistory",
        json!({"customer_id": session.customer_id()}),
    )
    .await
    .unwrap_or_default();
    let table = DataTableProps {
        id: "order-history".into(),
        caption: "Your orders".into(),
        columns: vec![
            Column::text("id", "Order").fixed(),
            Column::text("placed", "Placed").fixed(),
            Column::num("items", "Items").fixed(),
            Column::text("status", "Status").fixed(),
            Column::num("total", "Total").fixed(),
        ],
        href: "/account/orders".into(),
        page: 1,
        pages: 1,
        empty: "No orders yet.".into(),
        ..DataTableProps::default()
    };
    let rows = orders
        .iter()
        .map(|o| {
            vec![
                html! { a.link href=(format!("/account/orders/{}", o.id)) { (o.id) } },
                html! { (date(o.placed_at)) },
                html! { (o.items) },
                html! { (badge(&status_badge(o.status))) },
                html! { (money(o.total_cents)) },
            ]
        })
        .collect();
    let body = html! {
        (crate::shop::account::account_nav("/account/orders"))
        (page_header(&PageHeaderProps { title: "Your orders".into(), description: Some("Orders placed from this browser.".into()), ..PageHeaderProps::default() }))
        @if orders.is_empty() {
            (empty_state(&EmptyStateProps { icon: Icon::Bag, title: "No orders yet".into(), body: "When you check out, your orders show up here.".into(), action: Some(("Start shopping".into(), "/".into())) }))
        } @else {
            (data_table_with(&table, rows))
        }
    };
    let cart = cart_badge(&runtime, &session).await;
    respond(
        &session,
        StatusCode::OK,
        shop_page(
            "Your orders",
            &session,
            &ShopNav::at("/account/orders"),
            cart,
            body,
        ),
    )
}
