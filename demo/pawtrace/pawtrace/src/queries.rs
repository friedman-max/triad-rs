//! Queries: what the pages read. Detail pages read one row by key; lists, the dashboard and the
//! funnel run a `select` over a projection's rows. Parameters arrive as strings from a query
//! string, so every number is parsed here and a bad one falls back to its default.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use triad_core::blocks::query;
use triad_core::prelude::*;
use triad_core::{QueryDecl, QueryScenario};

use triad_core::blocks::Problem;
use triad_core::query::{AuthFailure, HeaderView};

use crate::access;
use crate::customer::{CustomerEvent, NoteAdded, PurchaseRecorded};
use crate::follow_up::{Completed, FollowUpEvent, Scheduled};
use crate::order::{OrderEvent, OrderStatus, placed_from, sample_place};
use crate::product::{
    Archived, Committed, Listed, PriceChanged, ProductEvent, ReorderPointChanged, Restocked,
};
use crate::purchase_order::{Drafted, PoStatus, PurchaseOrderEvent, Submitted};
use crate::shared::{Category, DAY_MS, day_of};
use crate::supplier::{Registered, SupplierEvent};
use crate::views::{
    CatalogRow, CustomerRow, FollowUpRow, FunnelRow, OrderRow, PriceEntry, ProductHistory,
    PurchaseOrderRow, StockEntry, SupplierRow, order_row_placed,
};

/// Rows per page in the back office tables.
pub const PAGE_SIZE: usize = 10;

/// A row with its key (the stream id: a SKU, an order id, a customer id).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Keyed<R> {
    /// The key.
    pub id: String,
    /// The row.
    #[serde(flatten)]
    pub row: R,
}

impl<R> Keyed<R> {
    /// A keyed row.
    pub fn new(id: impl Into<String>, row: R) -> Self {
        Self { id: id.into(), row }
    }
}

/// One page of a list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Page<T> {
    /// The rows on this page.
    pub items: Vec<T>,
    /// This page, from 1.
    pub page: usize,
    /// How many pages.
    pub pages: usize,
    /// Rows across every page.
    pub total: usize,
}

impl<T> Page<T> {
    /// Cuts `all` to page `page` (from 1) of [`PAGE_SIZE`].
    #[must_use]
    pub fn of(all: Vec<T>, page: usize) -> Self {
        let total = all.len();
        let pages = total.div_ceil(PAGE_SIZE).max(1);
        let page = page.clamp(1, pages);
        let items = all
            .into_iter()
            .skip((page - 1) * PAGE_SIZE)
            .take(PAGE_SIZE)
            .collect();
        Self {
            items,
            page,
            pages,
            total,
        }
    }
}

/// A text parameter, if present and not blank.
#[must_use]
pub fn text(params: &Map<String, Value>, name: &str) -> Option<String> {
    match params.get(name)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A number parameter, if present and parseable.
#[must_use]
pub fn number(params: &Map<String, Value>, name: &str) -> Option<i64> {
    match params.get(name)? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn page_param(params: &Map<String, Value>) -> usize {
    number(params, "page")
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(1)
}

fn matches(haystack: &[&str], needle: &str) -> bool {
    let needle = needle.to_lowercase();
    haystack.iter().any(|h| h.to_lowercase().contains(&needle))
}

fn desc(dir: Option<&str>) -> bool {
    dir == Some("desc")
}

// ------------------------------------------------------------------------- shared fixtures

fn listed(name: &str, category: Category, price_cents: u64) -> ProductEvent {
    Listed {
        name: name.into(),
        category,
        price_cents,
        description: String::new(),
        reorder_point: 5,
        supplier_id: "sup-northwood".into(),
        ..Listed::default()
    }
    .into()
}

fn restocked(qty: u32) -> ProductEvent {
    Restocked {
        reference: "opening stock".into(),
        qty,
        ..Restocked::default()
    }
    .into()
}

fn sold(qty: u32, unit_cents: u64) -> ProductEvent {
    Committed {
        cart_id: "cart_1".into(),
        order_id: "ord_1".into(),
        qty,
        unit_cents,
        ..Committed::default()
    }
    .into()
}

fn row(name: &str, category: Category, price_cents: u64, on_hand: u32) -> CatalogRow {
    CatalogRow {
        name: name.into(),
        category,
        price_cents,
        reorder_point: 5,
        supplier_id: "sup-northwood".into(),
        on_hand,
        movements: vec![crate::views::Movement {
            kind: "Restocked".into(),
            qty: on_hand,
            reference: "opening stock".into(),
        }],
        ..CatalogRow::default()
    }
}

fn office_headers() -> Vec<(String, String)> {
    vec![
        (access::HDR_ROLE.into(), "support".into()),
        (access::HDR_STAFF.into(), "staff_jules".into()),
    ]
}

fn require_office(headers: &HeaderView) -> Result<(), AuthFailure> {
    access::require_staff(headers)
        .map(|_| ())
        .map_err(|problem| AuthFailure {
            status: problem.status,
            detail: problem.detail,
        })
}

fn office(name: &str) -> QueryScenario {
    QueryScenario::new(name).headers(office_headers())
}

fn refused(name: &str) -> QueryScenario {
    QueryScenario::new(name).phrases(vec!["response status is 401".into()])
}

fn three_products(q: QueryScenario) -> QueryScenario {
    q.given(
        "Product",
        "DOG-1",
        listed("Salmon Kibble", Category::Dog, 6_499),
    )
    .given("Product", "DOG-1", restocked(20))
    .given(
        "Product",
        "CAT-1",
        listed("Feather Wand", Category::Cat, 1_299),
    )
    .given("Product", "CAT-1", restocked(3))
    .given("Product", "DOG-2", listed("Rope Toy", Category::Dog, 899))
    .given("Product", "DOG-2", restocked(12))
}

// ---------------------------------------------------------------------------- by key

/// One product, for its page.
pub fn product_detail() -> QueryDecl {
    query::<CatalogRow>("ProductDetail")
        .get("/q/products/{sku}")
        .summary("One product: listing, price, stock and recent movements.")
        .by_key("sku")
        .live()
        .behaviors(|scenario| {
            vec![
                scenario("a listed product")
                    .given::<crate::product::Product>(
                        "DOG-1",
                        listed("Salmon Kibble", Category::Dog, 6_499),
                    )
                    .given::<crate::product::Product>("DOG-1", restocked(20))
                    .param("sku", "DOG-1")
                    .then_row(
                        row("Salmon Kibble", Category::Dog, 6_499, 20),
                        "response status is 200",
                    ),
                scenario("an unknown product")
                    .param("sku", "NOPE")
                    .then("response status is 404"),
            ]
        })
        .into()
}

/// One product's stock movements, for the back office. Live: a delivery received from a
/// supplier shows up as it lands. The same row as `ProductDetail`, on its own live route.
pub fn product_movements() -> QueryDecl {
    // region: tour-movements-query
    query::<CatalogRow>("ProductMovements")
        .get("/q/products/{sku}/movements")
        .summary("One product's recent stock movements: sales, restocks and receipts.")
        .by_key("sku")
        .live()
        // endregion
        .behaviors(|scenario| {
            vec![
                scenario("a restocked product")
                    .given::<crate::product::Product>(
                        "DOG-1",
                        listed("Salmon Kibble", Category::Dog, 6_499),
                    )
                    .given::<crate::product::Product>("DOG-1", restocked(20))
                    .param("sku", "DOG-1")
                    .then_row(
                        row("Salmon Kibble", Category::Dog, 6_499, 20),
                        "response status is 200",
                    ),
                scenario("an unknown product")
                    .param("sku", "NOPE")
                    .then("response status is 404"),
            ]
        })
        .into()
}

fn sees_stock(headers: &HeaderView) -> Result<(), Problem> {
    access::require_role(headers, &[access::Role::Admin, access::Role::Ops]).map(|_| ())
}

/// One product's full stock and price history, for its back-office page. Admin and ops only.
pub fn product_history() -> QueryDecl {
    let declaration: QueryDecl = query::<ProductHistory>("ProductHistory")
        .get("/q/products/{sku}/history")
        .summary("One product's every on-hand change and every price, with who and when.")
        .by_key("sku")
        .live()
        .authorize(sees_stock)
        .behaviors(|scenario| {
            vec![
                scenario("a priced and restocked product")
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(Listed {
                            name: "Salmon Kibble".into(),
                            price_cents: 6_499,
                            by: "Sam Rivera".into(),
                            ..Listed::default()
                        }),
                    )
                    .given::<crate::product::Product>(
                        "DOG-1",
                        ProductEvent::from(PriceChanged {
                            price_cents: 5_999,
                            previous_cents: 6_499,
                            by: "Sam Rivera".into(),
                            at_ms: 7,
                        }),
                    )
                    .given::<crate::product::Product>("DOG-1", restocked(4))
                    .header(access::HDR_ROLE, "ops")
                    .header(access::HDR_STAFF, "staff_riley")
                    .param("sku", "DOG-1")
                    .then_row(
                        ProductHistory {
                            on_hand: 4,
                            stock: vec![StockEntry {
                                kind: "Received".into(),
                                change: 4,
                                on_hand_after: 4,
                                reference: "opening stock".into(),
                                ..StockEntry::default()
                            }],
                            prices: vec![
                                PriceEntry {
                                    price_cents: 6_499,
                                    previous_cents: None,
                                    by: "Sam Rivera".into(),
                                    at_ms: 0,
                                },
                                PriceEntry {
                                    price_cents: 5_999,
                                    previous_cents: Some(6_499),
                                    by: "Sam Rivera".into(),
                                    at_ms: 7,
                                },
                            ],
                        },
                        "response status is 200",
                    ),
                scenario("an unknown product")
                    .header(access::HDR_ROLE, "ops")
                    .header(access::HDR_STAFF, "staff_riley")
                    .param("sku", "NOPE")
                    .then("response status is 404"),
                scenario("a shopper is refused")
                    .header(access::HDR_CUSTOMER, "cus_maya")
                    .param("sku", "DOG-1")
                    .then("response status is 401"),
            ]
        })
        .into();
    declaration.optional_param("page")
}

/// The variants of a product on sale: every SKU grouped under the same parent, the parent
/// included, cheapest first. The shop's product page links them as "Other sizes".
pub fn variants() -> QueryDecl {
    QueryDecl::new("Variants")
        .route("/q/variants")
        .doc("Products on sale in the same group as `sku` (its parent and the parent's variants), cheapest first.")
        .param("sku")
        .select(|rows: &BTreeMap<String, CatalogRow>, params| {
            let sku = text(params, "sku").unwrap_or_default();
            let Some(this) = rows.get(&sku) else {
                return Ok(Vec::new());
            };
            let group = this.group(&sku).to_owned();
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(id, r)| r.on_sale() && r.group(id) == group)
                .map(|(id, r)| Keyed::new(id.clone(), r.clone()))
                .collect();
            out.sort_by(|a, b| a.row.price_cents.cmp(&b.row.price_cents).then(a.id.cmp(&b.id)));
            Ok(out)
        })
        .scenario(
            three_products(QueryScenario::new("a 6 kg bag next to the 12 kg"))
                .given(
                    "Product",
                    "DOG-1-6KG",
                    ProductEvent::from(Listed {
                        name: "Salmon Kibble 6 kg".into(),
                        price_cents: 3_699,
                        reorder_point: 5,
                        supplier_id: "sup-northwood".into(),
                        variant_of: Some("DOG-1".into()),
                        ..Listed::default()
                    }),
                )
                .given("Product", "DOG-1-6KG", restocked(8))
                .params(json!({"sku": "DOG-1"}))
                .expect(vec![
                    Keyed::new(
                        "DOG-1-6KG",
                        CatalogRow {
                            variant_of: Some("DOG-1".into()),
                            ..row("Salmon Kibble 6 kg", Category::Dog, 3_699, 8)
                        },
                    ),
                    Keyed::new("DOG-1", row("Salmon Kibble", Category::Dog, 6_499, 20)),
                ]),
        )
}

fn sees_shoppers(headers: &HeaderView) -> bool {
    access::role(headers).is_some_and(|role| role.sees_customers())
        && headers.get(access::HDR_STAFF).is_some()
}

fn shopper_or_staff(headers: &HeaderView) -> Result<(), Problem> {
    if sees_shoppers(headers) || access::customer(headers).is_some() {
        Ok(())
    } else {
        Err(access::sign_in())
    }
}

/// A shopper's id is forced from the session. A forged `customer_id` is refused. Staff who can
/// see customers are marked `staff=1` and may name any id.
fn scope_owner(
    headers: &HeaderView,
    params: &mut serde_json::Map<String, Value>,
) -> Result<(), Problem> {
    if sees_shoppers(headers) {
        params.insert("staff".into(), Value::String("1".into()));
        return Ok(());
    }
    let me = access::customer(headers).ok_or_else(access::sign_in)?;
    if let Some(asked) = params.get("customer_id").and_then(Value::as_str) {
        if asked != me {
            return Err(access::forbidden("That account belongs to someone else."));
        }
    }
    params.insert("customer_id".into(), Value::String(me.to_owned()));
    params.remove("staff");
    Ok(())
}

fn owns_order(row: &OrderRow, params: &serde_json::Map<String, Value>) -> bool {
    if params.get("staff").and_then(Value::as_str) == Some("1") {
        return true;
    }
    match text(params, "customer_id").as_deref() {
        Some(id) => id == row.customer_id.as_str(),
        // HTTP scope always sets customer_id. An in-process read (the admin page) does not.
        None => true,
    }
}

/// One order with its payment and timeline. Live: the confirmation page follows it.
pub fn order_detail() -> QueryDecl {
    with_owner_params(query::<OrderRow>("OrderDetail")
        .get("/q/orders/{order_id}")
        .summary("One order: lines, totals, address, payment and every step. A shopper only sees their own.")
        .by_key("order_id")
        .keep_row(owns_order)
        .live()
        .authorize(shopper_or_staff)
        .scope(scope_owner)
        .behaviors(|scenario| {
            vec![
                scenario("a placed order")
                    .given::<crate::order::Order>(
                        "ord_1",
                        OrderEvent::from(placed_from(&sample_place(), 10)),
                    )
                    .header(access::HDR_CUSTOMER, sample_place().customer_id.clone())
                    .param("order_id", "ord_1")
                    .then_row(order_row_placed(), "response status is 200"),
                scenario("an unknown order")
                    .header(access::HDR_CUSTOMER, sample_place().customer_id.clone())
                    .param("order_id", "ord_9")
                    .then("response status is 404"),
                scenario("another customer's order is not found")
                    .given::<crate::order::Order>(
                        "ord_1",
                        OrderEvent::from(placed_from(&sample_place(), 10)),
                    )
                    .header(access::HDR_CUSTOMER, "cus_other")
                    .param("order_id", "ord_1")
                    .param("customer_id", "cus_other")
                    .then("response status is 404"),
                scenario("a stranger is refused")
                    .param("order_id", "ord_1")
                    .then("response status is 401"),
            ]
        })
        .into())
}

fn with_owner_params(decl: QueryDecl) -> QueryDecl {
    // Scope writes these. They must be declared or the live route rejects the subscription.
    decl.optional_param("customer_id").optional_param("staff")
}

fn maya_purchase(order_id: &str, total_cents: u64, at_ms: i64) -> CustomerEvent {
    PurchaseRecorded {
        order_id: order_id.into(),
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        city: "Vancouver".into(),
        total_cents,
        at_ms,
    }
    .into()
}

fn maya_row() -> CustomerRow {
    CustomerRow {
        name: "Maya Chen".into(),
        email: "maya@example.com".into(),
        city: "Vancouver".into(),
        orders: 1,
        spent_cents: 6_499,
        first_order_at: 10,
        last_order_at: 10,
        order_ids: vec!["ord_1".into()],
        notes: vec![],
        registered: false,
        phone: String::new(),
        addresses: vec![],
    }
}

/// One customer, for the CRM page.
pub fn customer_detail() -> QueryDecl {
    let decl: QueryDecl = query::<CustomerRow>("CustomerDetail")
        .get("/q/customers/{customer_id}")
        .summary("One customer: contact details, orders, lifetime spend and notes. A shopper only sees their own.")
        .by_key("customer_id")
        .live()
        .authorize(shopper_or_staff)
        .scope(scope_owner)
        .behaviors(|scenario| {
            vec![
                scenario("a customer with one order")
                    .given::<crate::customer::Customer>("cus_1", maya_purchase("ord_1", 6_499, 10))
                    .header(access::HDR_CUSTOMER, "cus_1")
                    .param("customer_id", "cus_1")
                    .then_row(maya_row(), "response status is 200"),
                scenario("an unknown customer")
                    .header(access::HDR_CUSTOMER, "cus_9")
                    .param("customer_id", "cus_9")
                    .then("response status is 404"),
                scenario("another customer's profile is refused")
                    .header(access::HDR_CUSTOMER, "cus_1")
                    .param("customer_id", "cus_9")
                    .then("response status is 403"),
                scenario("a stranger is refused")
                    .param("customer_id", "cus_1")
                    .then("response status is 401"),
            ]
        })
        .into();
    // `scope_owner` writes `staff` for a back-office session. The live route rejects an
    // undeclared parameter, and the page must pass the same value or the SSE patch misses.
    decl.optional_param("staff")
}

// -------------------------------------------------------------------------------- shop

/// How the catalog is sorted.
fn sort_catalog(rows: &mut [Keyed<CatalogRow>], sort: Option<&str>) {
    match sort {
        Some("price_asc") => rows.sort_by_key(|r| r.row.price_cents),
        Some("price_desc") => rows.sort_by_key(|r| std::cmp::Reverse(r.row.price_cents)),
        Some("name") => rows.sort_by(|a, b| a.row.name.cmp(&b.row.name)),
        // Featured: best sellers first, then in stock, then by name.
        _ => rows.sort_by(|a, b| {
            b.row
                .sold
                .cmp(&a.row.sold)
                .then((b.row.available() > 0).cmp(&(a.row.available() > 0)))
                .then(a.row.name.cmp(&b.row.name))
        }),
    }
}

/// The shop's product grid: optional category slug, search text and sort.
pub fn catalog() -> QueryDecl {
    QueryDecl::new("Catalog").live()
        .route("/q/catalog")
        .doc("Listed products, filtered by category slug and search text, sorted by featured, price or name.")
        .optional_param("category")
        .optional_param("q")
        .optional_param("sort")
        .select(|rows: &BTreeMap<String, CatalogRow>, params| {
            let category = text(params, "category").and_then(|c| Category::from_slug(&c));
            let q = text(params, "q");
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| r.on_sale())
                .filter(|(_, r)| category.is_none_or(|c| r.category == c))
                .filter(|(sku, r)| q.as_deref().is_none_or(|q| matches(&[&r.name, sku, &r.description], q)))
                .map(|(sku, r)| Keyed::new(sku.clone(), r.clone()))
                .collect();
            sort_catalog(&mut out, text(params, "sort").as_deref());
            Ok(out)
        })
        .scenario(
            three_products(QueryScenario::new("dog products by price"))
                .params(json!({"category": "dog", "sort": "price_asc"}))
                .expect(vec![
                    Keyed::new("DOG-2", row("Rope Toy", Category::Dog, 899, 12)),
                    Keyed::new("DOG-1", row("Salmon Kibble", Category::Dog, 6_499, 20)),
                ]),
        )
        .scenario(
            three_products(QueryScenario::new("search by name"))
                .params(json!({"q": "feather"}))
                .expect(vec![Keyed::new("CAT-1", row("Feather Wand", Category::Cat, 1_299, 3))]),
        )
        .scenario(
            three_products(QueryScenario::new("an archived product leaves the shop"))
                .given("Product", "DOG-2", ProductEvent::from(Archived::default()))
                .params(json!({"category": "dog"}))
                .expect(vec![Keyed::new("DOG-1", row("Salmon Kibble", Category::Dog, 6_499, 20))]),
        )
        .scenario(
            three_products(QueryScenario::new("a newly listed product is in the shop"))
                .given("Product", "FISH-9", listed("Reef Flakes", Category::Fish, 799))
                .given("Product", "FISH-9", restocked(6))
                .params(json!({"category": "fish"}))
                .expect(vec![Keyed::new("FISH-9", row("Reef Flakes", Category::Fish, 799, 6))]),
        )
}

/// The best sellers for the home page: most units sold, `limit` of them (4 by default).
pub fn best_sellers() -> QueryDecl {
    QueryDecl::new("BestSellers")
        .route("/q/best-sellers")
        .doc("The products with the most units sold, best first; `limit` of them, 4 by default.")
        .optional_param("limit")
        .select(|rows: &BTreeMap<String, CatalogRow>, params| {
            let limit = number(params, "limit")
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(4);
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| r.on_sale())
                .map(|(sku, r)| Keyed::new(sku.clone(), r.clone()))
                .collect();
            out.sort_by(|a, b| {
                b.row
                    .sold
                    .cmp(&a.row.sold)
                    .then(a.row.name.cmp(&b.row.name))
            });
            out.truncate(limit);
            Ok(out)
        })
        .scenario(
            three_products(QueryScenario::new("the top seller first"))
                .given("Product", "CAT-1", sold(2, 1_299))
                .params(json!({"limit": "2"}))
                .expect(vec![
                    Keyed::new(
                        "CAT-1",
                        CatalogRow {
                            on_hand: 1,
                            sold: 2,
                            revenue_cents: 2_598,
                            movements: vec![
                                crate::views::Movement {
                                    kind: "Restocked".into(),
                                    qty: 3,
                                    reference: "opening stock".into(),
                                },
                                crate::views::Movement {
                                    kind: "Sold".into(),
                                    qty: 2,
                                    reference: "ord_1".into(),
                                },
                            ],
                            ..row("Feather Wand", Category::Cat, 1_299, 3)
                        },
                    ),
                    Keyed::new("DOG-2", row("Rope Toy", Category::Dog, 899, 12)),
                ]),
        )
}

/// One order in a list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OrderSummary {
    /// Order id.
    pub id: String,
    /// Customer.
    pub customer_id: String,
    /// Customer name.
    pub name: String,
    /// City.
    pub city: String,
    /// Where it is.
    pub status: OrderStatus,
    /// Units across lines.
    pub items: u32,
    /// Total, in cents.
    pub total_cents: u64,
    /// When it was placed.
    pub placed_at: i64,
}

impl OrderSummary {
    fn of(id: &str, r: &OrderRow) -> Self {
        Self {
            id: id.to_owned(),
            customer_id: r.customer_id.clone(),
            name: r.name.clone(),
            city: r.city.clone(),
            status: r.status,
            items: r.lines.iter().map(|l| l.qty).sum(),
            total_cents: r.total_cents,
            placed_at: r.placed_at,
        }
    }
}

fn sample_summary() -> OrderSummary {
    let r = order_row_placed();
    OrderSummary::of("ord_1", &r)
}

/// A customer's orders, newest first.
pub fn order_history() -> QueryDecl {
    QueryDecl::new("OrderHistory")
        .route("/q/order-history")
        .doc("One customer's orders, newest first. The customer id is taken from the session.")
        .param("customer_id")
        .http_phrases()
        .authorize(Arc::new(|headers| {
            shopper_or_staff(headers).map_err(|problem| triad_core::query::AuthFailure {
                status: problem.status,
                detail: problem.detail,
            })
        }))
        .scope(Arc::new(|headers, params| {
            scope_owner(headers, params).map_err(|problem| triad_core::query::AuthFailure {
                status: problem.status,
                detail: problem.detail,
            })
        }))
        .select(|rows: &BTreeMap<String, OrderRow>, params| {
            let customer = text(params, "customer_id").unwrap_or_default();
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| r.customer_id == customer && r.status != OrderStatus::New)
                .map(|(id, r)| OrderSummary::of(id, r))
                .collect();
            out.sort_by_key(|o| std::cmp::Reverse(o.placed_at));
            Ok(out)
        })
        .scenario(
            QueryScenario::new("only this customer's orders")
                .given(
                    "Order",
                    "ord_1",
                    OrderEvent::from(placed_from(&sample_place(), 10)),
                )
                .given(
                    "Order",
                    "ord_2",
                    OrderEvent::from(crate::order::Placed {
                        customer_id: "cus_2".into(),
                        ..placed_from(&sample_place(), 20)
                    }),
                )
                .headers(vec![(
                    access::HDR_CUSTOMER.into(),
                    sample_place().customer_id.clone(),
                )])
                .params(json!({"customer_id": sample_place().customer_id}))
                .phrases(vec!["response status is 200".into()])
                .expect(vec![sample_summary()]),
        )
        .scenario(
            QueryScenario::new("another customer's history is refused")
                .headers(vec![(access::HDR_CUSTOMER.into(), "cus_1".into())])
                .params(json!({"customer_id": "cus_2"}))
                .phrases(vec!["response status is 403".into()]),
        )
        .scenario(
            QueryScenario::new("a stranger is refused")
                .params(json!({"customer_id": "cus_1"}))
                .phrases(vec!["response status is 401".into()]),
        )
}

// --------------------------------------------------------------------------- back office

/// Every order for the back office: optional status, search, sort and page.
pub fn orders() -> QueryDecl {
    QueryDecl::new("Orders")
        .authorize(Arc::new(require_office))
        .route("/q/orders")
        .doc("Every placed order, newest first: filter by status or search by order, customer or city; sort by `total` or `placed`; pages of 10.")
        .optional_param("status")
        .optional_param("q")
        .optional_param("sort")
        .optional_param("dir")
        .optional_param("page")
        .live()
        .select(|rows: &BTreeMap<String, OrderRow>, params| {
            let status = text(params, "status");
            let q = text(params, "q");
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| r.status != OrderStatus::New)
                .filter(|(_, r)| status.as_deref().is_none_or(|s| format!("{:?}", r.status) == s))
                .filter(|(id, r)| q.as_deref().is_none_or(|q| matches(&[id, &r.name, &r.email, &r.city], q)))
                .map(|(id, r)| OrderSummary::of(id, r))
                .collect();
            let dir = text(params, "dir");
            match text(params, "sort").as_deref() {
                Some("total") => out.sort_by_key(|o| o.total_cents),
                Some("customer") => out.sort_by(|a, b| a.name.cmp(&b.name)),
                _ => out.sort_by_key(|o| o.placed_at),
            }
            if text(params, "sort").is_none() || desc(dir.as_deref()) {
                out.reverse();
            }
            Ok(Page::of(out, page_param(params)))
        })
        .scenario(
            office("paid orders only")
                .given("Order", "ord_1", OrderEvent::from(placed_from(&sample_place(), 10)))
                .given("Order", "ord_2", OrderEvent::from(placed_from(&sample_place(), 20)))
                .given("Order", "ord_2", OrderEvent::from(crate::order::sample_paid(vec![], 1, 21)))
                .params(json!({"status": "Paid"}))
                .expect(Page {
                    items: vec![OrderSummary { id: "ord_2".into(), status: OrderStatus::Paid, placed_at: 20, ..sample_summary() }],
                    page: 1,
                    pages: 1,
                    total: 1,
                }),
        )
        .scenario(refused("a stranger cannot list orders"))
}

/// The inventory table: search, a low-stock filter, sort and page.
pub fn inventory() -> QueryDecl {
    QueryDecl::new("Inventory")
        .authorize(Arc::new(require_office))
        .route("/q/inventory")
        .doc("Every product with stock figures: search by SKU or name, `status` = `listed`, `low` (at or below the reorder point) or `archived` (`low=true` still works), sort by `sku`, `name`, `available` or `sold`; pages of 10.")
        .optional_param("q")
        .optional_param("low")
        .optional_param("status")
        .optional_param("sort")
        .optional_param("dir")
        .optional_param("page")
        .live()
        .select(|rows: &BTreeMap<String, CatalogRow>, params| {
            let q = text(params, "q");
            let status = text(params, "status")
                .or_else(|| (text(params, "low").as_deref() == Some("true")).then(|| "low".into()));
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| !r.name.is_empty())
                .filter(|(_, r)| match status.as_deref() {
                    Some("low") => r.low(),
                    Some("listed") => !r.archived,
                    Some("archived") => r.archived,
                    _ => true,
                })
                .filter(|(sku, r)| q.as_deref().is_none_or(|q| matches(&[sku, &r.name], q)))
                .map(|(sku, r)| Keyed::new(sku.clone(), r.clone()))
                .collect();
            match text(params, "sort").as_deref() {
                Some("name") => out.sort_by(|a, b| a.row.name.cmp(&b.row.name)),
                Some("available") => out.sort_by_key(|r| r.row.available()),
                Some("sold") => out.sort_by_key(|r| r.row.sold),
                _ => {}
            }
            if desc(text(params, "dir").as_deref()) {
                out.reverse();
            }
            Ok(Page::of(out, page_param(params)))
        })
        .scenario(
            three_products(office("low stock only"))
                .params(json!({"low": "true"}))
                .expect(Page { items: vec![Keyed::new("CAT-1", row("Feather Wand", Category::Cat, 1_299, 3))], page: 1, pages: 1, total: 1 }),
        )
        .scenario(
            three_products(office("sorted by available, most first"))
                .params(json!({"sort": "available", "dir": "desc"}))
                .expect(Page {
                    items: vec![
                        Keyed::new("DOG-1", row("Salmon Kibble", Category::Dog, 6_499, 20)),
                        Keyed::new("DOG-2", row("Rope Toy", Category::Dog, 899, 12)),
                        Keyed::new("CAT-1", row("Feather Wand", Category::Cat, 1_299, 3)),
                    ],
                    page: 1,
                    pages: 1,
                    total: 3,
                }),
        )
        .scenario(
            three_products(office("archived products only"))
                .given("Product", "DOG-2", ProductEvent::from(Archived::default()))
                .params(json!({"status": "archived"}))
                .expect(Page {
                    items: vec![Keyed::new(
                        "DOG-2",
                        CatalogRow { archived: true, ..row("Rope Toy", Category::Dog, 899, 12) },
                    )],
                    page: 1,
                    pages: 1,
                    total: 1,
                }),
        )
        .scenario(
            three_products(office("a raised reorder point makes a product low"))
                .given(
                    "Product",
                    "DOG-2",
                    ProductEvent::from(ReorderPointChanged { reorder_point: 12, previous: 5, ..ReorderPointChanged::default() }),
                )
                .params(json!({"status": "low"}))
                .expect(Page {
                    items: vec![
                        Keyed::new("CAT-1", row("Feather Wand", Category::Cat, 1_299, 3)),
                        Keyed::new("DOG-2", CatalogRow { reorder_point: 12, ..row("Rope Toy", Category::Dog, 899, 12) }),
                    ],
                    page: 1,
                    pages: 1,
                    total: 2,
                }),
        )
        .scenario(refused("a stranger cannot list inventory"))
}

/// A product to reorder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reorder {
    /// SKU.
    pub sku: String,
    /// Name.
    pub name: String,
    /// Units a cart can take.
    pub available: u32,
    /// Reorder point.
    pub reorder_point: u32,
    /// Suggested units: back to three times the reorder point.
    pub suggested: u32,
    /// Usual supplier.
    pub supplier_id: String,
}

/// Products at or below their reorder point, emptiest first.
pub fn reorder_queue() -> QueryDecl {
    QueryDecl::new("ReorderQueue")
        .authorize(Arc::new(require_office))
        .route("/q/reorder-queue")
        .doc("Products at or below their reorder point, emptiest first, with a suggested quantity.")
        .live()
        .select(|rows: &BTreeMap<String, CatalogRow>, _| {
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| !r.name.is_empty() && r.low())
                .map(|(sku, r)| Reorder {
                    sku: sku.clone(),
                    name: r.name.clone(),
                    available: r.available(),
                    reorder_point: r.reorder_point,
                    suggested: (r.reorder_point * 3).saturating_sub(r.available()).max(1),
                    supplier_id: r.supplier_id.clone(),
                })
                .collect();
            out.sort_by(|a, b| a.available.cmp(&b.available).then(a.sku.cmp(&b.sku)));
            Ok(out)
        })
        .scenario(
            three_products(office("the low product, with a suggestion"))
                .params(json!({}))
                .expect(vec![Reorder {
                    sku: "CAT-1".into(),
                    name: "Feather Wand".into(),
                    available: 3,
                    reorder_point: 5,
                    suggested: 12,
                    supplier_id: "sup-northwood".into(),
                }]),
        )
        .scenario(
            three_products(office("a changed reorder point is used at once"))
                .given(
                    "Product",
                    "DOG-2",
                    ProductEvent::from(ReorderPointChanged {
                        reorder_point: 15,
                        previous: 5,
                        ..ReorderPointChanged::default()
                    }),
                )
                .given("Product", "CAT-1", ProductEvent::from(Archived::default()))
                .params(json!({}))
                .expect(vec![Reorder {
                    sku: "DOG-2".into(),
                    name: "Rope Toy".into(),
                    available: 12,
                    reorder_point: 15,
                    suggested: 33,
                    supplier_id: "sup-northwood".into(),
                }]),
        )
        .scenario(refused("a stranger cannot list the reorder queue"))
}

/// Revenue and units for one category.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CategorySales {
    /// Category.
    pub category: Category,
    /// Revenue, in cents.
    pub revenue_cents: u64,
    /// Units sold.
    pub units: u32,
}

/// Revenue by category, every category, largest first.
pub fn sales_by_category() -> QueryDecl {
    QueryDecl::new("SalesByCategory")
        .authorize(Arc::new(require_office))
        .route("/q/sales-by-category")
        .doc("Revenue and units sold per category, largest first; every category appears.")
        .select(|rows: &BTreeMap<String, CatalogRow>, _| {
            let mut out: Vec<_> = Category::ALL
                .iter()
                .map(|&category| {
                    let mine = rows
                        .values()
                        .filter(|r| r.category == category && !r.name.is_empty());
                    let (revenue_cents, units) =
                        mine.fold((0, 0), |(c, u), r| (c + r.revenue_cents, u + r.sold));
                    CategorySales {
                        category,
                        revenue_cents,
                        units,
                    }
                })
                .collect();
            out.sort_by_key(|c| std::cmp::Reverse(c.revenue_cents));
            Ok(out)
        })
        .scenario(
            three_products(office("cat first, then the rest"))
                .given("Product", "CAT-1", sold(2, 1_299))
                .given("Product", "DOG-2", sold(1, 899))
                .params(json!({}))
                .expect(vec![
                    CategorySales {
                        category: Category::Cat,
                        revenue_cents: 2_598,
                        units: 2,
                    },
                    CategorySales {
                        category: Category::Dog,
                        revenue_cents: 899,
                        units: 1,
                    },
                    CategorySales {
                        category: Category::Fish,
                        revenue_cents: 0,
                        units: 0,
                    },
                    CategorySales {
                        category: Category::Bird,
                        revenue_cents: 0,
                        units: 0,
                    },
                    CategorySales {
                        category: Category::SmallPets,
                        revenue_cents: 0,
                        units: 0,
                    },
                ]),
        )
        .scenario(refused("a stranger cannot read sales by category"))
}

/// One day on the dashboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DayTotal {
    /// `YYYY-MM-DD`.
    pub day: String,
    /// Revenue from orders paid that day, in cents.
    pub revenue_cents: u64,
    /// Orders placed that day.
    pub orders: u32,
}

/// Orders in one status.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StatusCount {
    /// Status.
    pub status: OrderStatus,
    /// Orders in it, across all time.
    pub count: u32,
}

/// Headline numbers for a period and the one before it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Dashboard {
    /// Days in the period.
    pub days: u32,
    /// Revenue from orders paid in the period, in cents.
    pub revenue_cents: u64,
    /// The same, for the period before.
    pub prev_revenue_cents: u64,
    /// Orders placed in the period.
    pub orders: u32,
    /// The same, for the period before.
    pub prev_orders: u32,
    /// Paid orders in the period.
    pub paid: u32,
    /// The same, for the period before.
    pub prev_paid: u32,
    /// One entry per day of the period, oldest first.
    pub daily: Vec<DayTotal>,
    /// Orders per status, across all time, in lifecycle order.
    pub by_status: Vec<StatusCount>,
}

impl Dashboard {
    /// Average paid order in the period, in cents.
    #[must_use]
    pub fn average_cents(&self) -> u64 {
        self.revenue_cents
            .checked_div(u64::from(self.paid))
            .unwrap_or(0)
    }

    /// Average paid order in the period before, in cents.
    #[must_use]
    pub fn prev_average_cents(&self) -> u64 {
        self.prev_revenue_cents
            .checked_div(u64::from(self.prev_paid))
            .unwrap_or(0)
    }
}

/// Lifecycle order, for status counts.
pub const STATUSES: [OrderStatus; 5] = [
    OrderStatus::Placed,
    OrderStatus::Paid,
    OrderStatus::Shipped,
    OrderStatus::Delivered,
    OrderStatus::Cancelled,
];

/// Revenue and orders for the `days` (30) days up to `now_ms` (the latest order), with the
/// period before for comparison.
pub fn dashboard() -> QueryDecl {
    // region: tour-dashboard-query
    QueryDecl::new("Dashboard")
        .authorize(Arc::new(require_office))
        .route("/q/dashboard")
        .doc("Revenue, orders and paid orders for the `days` days (30 by default) ending on the day of `now_ms` (by default the latest order), the period before for comparison, a daily series and status counts.")
        .optional_param("now_ms")
        .optional_param("days")
        .live()
    // endregion
        .select(|rows: &BTreeMap<String, OrderRow>, params| {
            let days = number(params, "days").filter(|d| (1..=365).contains(d)).unwrap_or(30);
            let latest = rows.values().map(|r| r.placed_at).max().unwrap_or(0);
            let now = number(params, "now_ms").unwrap_or(latest);
            // Periods are whole days: today counts as the last day of the period.
            let end = (now.div_euclid(DAY_MS) + 1) * DAY_MS;
            let start = end - days * DAY_MS;
            let prev = start - days * DAY_MS;
            let mut daily: Vec<DayTotal> = (0..days)
                .map(|i| DayTotal { day: day_of(start + i * DAY_MS), revenue_cents: 0, orders: 0 })
                .collect();
            let mut out = Dashboard {
                days: u32::try_from(days).unwrap_or(30),
                revenue_cents: 0,
                prev_revenue_cents: 0,
                orders: 0,
                prev_orders: 0,
                paid: 0,
                prev_paid: 0,
                daily: Vec::new(),
                by_status: STATUSES.iter().map(|&status| StatusCount { status, count: 0 }).collect(),
            };
            let index = |ms: i64| usize::try_from((ms - start).div_euclid(DAY_MS)).ok();
            for r in rows.values().filter(|r| r.status != OrderStatus::New) {
                if let Some(s) = out.by_status.iter_mut().find(|s| s.status == r.status) {
                    s.count += 1;
                }
                if (start..end).contains(&r.placed_at) {
                    out.orders += 1;
                    if let Some(d) = index(r.placed_at).and_then(|i| daily.get_mut(i)) {
                        d.orders += 1;
                    }
                } else if (prev..start).contains(&r.placed_at) {
                    out.prev_orders += 1;
                }
                if let Some(paid_at) = r.paid_at {
                    if (start..end).contains(&paid_at) {
                        out.paid += 1;
                        out.revenue_cents += r.total_cents;
                        if let Some(d) = index(paid_at).and_then(|i| daily.get_mut(i)) {
                            d.revenue_cents += r.total_cents;
                        }
                    } else if (prev..start).contains(&paid_at) {
                        out.prev_paid += 1;
                        out.prev_revenue_cents += r.total_cents;
                    }
                }
            }
            out.daily = std::mem::take(&mut daily);
            Ok(out)
        })
        .scenario({
            // Day 3 (3 * DAY_MS + 10): one order placed and paid. Day 1: one placed, unpaid.
            let day3 = 3 * DAY_MS + 10;
            office("two days, against the two before")
                .given("Order", "ord_1", OrderEvent::from(placed_from(&sample_place(), DAY_MS + 5)))
                .given("Order", "ord_2", OrderEvent::from(placed_from(&sample_place(), day3)))
                .given("Order", "ord_2", OrderEvent::from(crate::order::sample_paid(vec![], 1, day3 + 1)))
                .params(json!({"now_ms": day3.to_string(), "days": "2"}))
                .expect(Dashboard {
                    days: 2,
                    revenue_cents: 6_499,
                    prev_revenue_cents: 0,
                    orders: 1,
                    prev_orders: 1,
                    paid: 1,
                    prev_paid: 0,
                    daily: vec![
                        DayTotal { day: "1970-01-03".into(), revenue_cents: 0, orders: 0 },
                        DayTotal { day: "1970-01-04".into(), revenue_cents: 6_499, orders: 1 },
                    ],
                    by_status: vec![
                        StatusCount { status: OrderStatus::Placed, count: 1 },
                        StatusCount { status: OrderStatus::Paid, count: 1 },
                        StatusCount { status: OrderStatus::Shipped, count: 0 },
                        StatusCount { status: OrderStatus::Delivered, count: 0 },
                        StatusCount { status: OrderStatus::Cancelled, count: 0 },
                    ],
                })
        })
        .scenario(refused("a stranger cannot read the dashboard"))
}

/// One step of the checkout funnel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FunnelStep {
    /// What the step is.
    pub label: String,
    /// How many got this far.
    pub count: u32,
}

/// The checkout funnel, from "Added to cart" to "Shipped".
pub fn funnel() -> QueryDecl {
    QueryDecl::new("Funnel")
        .authorize(Arc::new(require_office))
        .route("/q/funnel")
        .doc("Carts with an item, checkouts, orders placed, paid and shipped, across all time.")
        .live()
        .select(|rows: &BTreeMap<String, FunnelRow>, _| {
            let sum = |f: fn(&FunnelRow) -> u32| rows.values().map(f).sum::<u32>();
            Ok(vec![
                FunnelStep {
                    label: "Added to cart".into(),
                    count: sum(|r| r.carts),
                },
                FunnelStep {
                    label: "Checked out".into(),
                    count: sum(|r| r.checkouts),
                },
                FunnelStep {
                    label: "Placed".into(),
                    count: sum(|r| r.placed),
                },
                FunnelStep {
                    label: "Paid".into(),
                    count: sum(|r| r.paid),
                },
                FunnelStep {
                    label: "Shipped".into(),
                    count: sum(|r| r.shipped),
                },
            ])
        })
        .scenario(
            office("two carts, one order paid")
                .given(
                    "Cart",
                    "cart_1",
                    crate::cart::CartEvent::from(crate::cart::ItemAdded {
                        sku: "DOG-1".into(),
                        qty: 1,
                    }),
                )
                .given(
                    "Cart",
                    "cart_2",
                    crate::cart::CartEvent::from(crate::cart::ItemAdded {
                        sku: "DOG-1".into(),
                        qty: 1,
                    }),
                )
                .given("Cart", "cart_1", crate::cart::sample_checked_out())
                .given(
                    "Order",
                    "ord_1",
                    OrderEvent::from(placed_from(&sample_place(), 1)),
                )
                .given(
                    "Order",
                    "ord_1",
                    OrderEvent::from(crate::order::sample_paid(vec![], 1, 2)),
                )
                .params(json!({}))
                .expect(vec![
                    FunnelStep {
                        label: "Added to cart".into(),
                        count: 2,
                    },
                    FunnelStep {
                        label: "Checked out".into(),
                        count: 1,
                    },
                    FunnelStep {
                        label: "Placed".into(),
                        count: 1,
                    },
                    FunnelStep {
                        label: "Paid".into(),
                        count: 1,
                    },
                    FunnelStep {
                        label: "Shipped".into(),
                        count: 0,
                    },
                ]),
        )
        .scenario(refused("a stranger cannot read the funnel"))
}

/// Every customer: search, sort by `spent`, `orders` or `last`, pages of 10.
pub fn customers() -> QueryDecl {
    QueryDecl::new("Customers")
        .authorize(Arc::new(require_office))
        .route("/q/customers")
        .doc("Every customer: search by name, email or city; sort by `name`, `orders`, `spent` or `last` (latest order); pages of 10.")
        .optional_param("q")
        .optional_param("sort")
        .optional_param("dir")
        .optional_param("page")
        .select(|rows: &BTreeMap<String, CustomerRow>, params| {
            let q = text(params, "q");
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| q.as_deref().is_none_or(|q| matches(&[&r.name, &r.email, &r.city], q)))
                .map(|(id, r)| Keyed::new(id.clone(), r.clone()))
                .collect();
            match text(params, "sort").as_deref() {
                Some("orders") => out.sort_by_key(|c| c.row.orders),
                Some("spent") => out.sort_by_key(|c| c.row.spent_cents),
                Some("last") => out.sort_by_key(|c| c.row.last_order_at),
                _ => out.sort_by(|a, b| a.row.name.cmp(&b.row.name)),
            }
            if desc(text(params, "dir").as_deref()) {
                out.reverse();
            }
            Ok(Page::of(out, page_param(params)))
        })
        .scenario(
            office("biggest spender first")
                .given("Customer", "cus_1", maya_purchase("ord_1", 6_499, 10))
                .given("Customer", "cus_2", CustomerEvent::from(PurchaseRecorded { order_id: "ord_2".into(), name: "Ravi Patel".into(), email: "ravi@example.com".into(), city: "Surrey".into(), total_cents: 9_000, at_ms: 20 }))
                .params(json!({"sort": "spent", "dir": "desc"}))
                .expect(Page {
                    items: vec![
                        Keyed::new("cus_2", CustomerRow { name: "Ravi Patel".into(), email: "ravi@example.com".into(), city: "Surrey".into(), spent_cents: 9_000, first_order_at: 20, last_order_at: 20, order_ids: vec!["ord_2".into()], ..maya_row() }),
                        Keyed::new("cus_1", maya_row()),
                    ],
                    page: 1,
                    pages: 1,
                    total: 2,
                }),
        )
        .scenario(
            office("search by city")
                .given("Customer", "cus_1", maya_purchase("ord_1", 6_499, 10))
                .given("Customer", "cus_1", CustomerEvent::from(NoteAdded { body: "VIP".into(), author: "Sam".into(), at_ms: 11 }))
                .params(json!({"q": "vancouver"}))
                .expect(Page {
                    items: vec![Keyed::new("cus_1", CustomerRow { notes: vec![crate::views::Note { body: "VIP".into(), author: "Sam".into(), at_ms: 11 }], ..maya_row() })],
                    page: 1,
                    pages: 1,
                    total: 1,
                }),
        )
        .scenario(refused("a stranger cannot list customers"))
}

/// A follow-up in a list, with whether it is late.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FollowUpItem {
    /// Follow-up id.
    pub id: String,
    /// The follow-up.
    #[serde(flatten)]
    pub row: FollowUpRow,
    /// Open and due before `today`.
    pub overdue: bool,
}

/// Follow-ups: open ones first by due date, then done ones. Optional `customer_id`; `today`
/// (`YYYY-MM-DD`) marks the late ones.
pub fn follow_ups() -> QueryDecl {
    QueryDecl::new("FollowUps")
        .authorize(Arc::new(require_office))
        .route("/q/follow-ups")
        .doc("Follow-ups, open first by due date, then done; optionally one customer's. Open ones due before `today` (YYYY-MM-DD) are overdue.")
        .optional_param("customer_id")
        .optional_param("today")
        .live()
        .select(|rows: &BTreeMap<String, FollowUpRow>, params| {
            let customer = text(params, "customer_id");
            let today = text(params, "today").unwrap_or_default();
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| customer.as_deref().is_none_or(|c| r.customer_id == c))
                .map(|(id, r)| FollowUpItem { id: id.clone(), overdue: !r.done && !today.is_empty() && r.due_on < today, row: r.clone() })
                .collect();
            out.sort_by(|a, b| a.row.done.cmp(&b.row.done).then(a.row.due_on.cmp(&b.row.due_on)));
            Ok(out)
        })
        .scenario(
            office("open first, the late one flagged")
                .given("FollowUp", "fu_1", FollowUpEvent::from(Scheduled { customer_id: "cus_1".into(), due_on: "2026-12-01".into(), note: "Call".into(), owner: "Sam".into() }))
                .given("FollowUp", "fu_1", FollowUpEvent::from(Completed { outcome: "Done".into(), at_ms: 1 }))
                .given("FollowUp", "fu_2", FollowUpEvent::from(Scheduled { customer_id: "cus_1".into(), due_on: "2026-12-10".into(), note: "Email".into(), owner: "Sam".into() }))
                .given("FollowUp", "fu_3", FollowUpEvent::from(Scheduled { customer_id: "cus_1".into(), due_on: "2026-12-02".into(), note: "Visit".into(), owner: "Sam".into() }))
                .params(json!({"today": "2026-12-05"}))
                .expect(vec![
                    FollowUpItem { id: "fu_3".into(), overdue: true, row: FollowUpRow { customer_id: "cus_1".into(), due_on: "2026-12-02".into(), note: "Visit".into(), owner: "Sam".into(), done: false, outcome: String::new() } },
                    FollowUpItem { id: "fu_2".into(), overdue: false, row: FollowUpRow { customer_id: "cus_1".into(), due_on: "2026-12-10".into(), note: "Email".into(), owner: "Sam".into(), done: false, outcome: String::new() } },
                    FollowUpItem { id: "fu_1".into(), overdue: false, row: FollowUpRow { customer_id: "cus_1".into(), due_on: "2026-12-01".into(), note: "Call".into(), owner: "Sam".into(), done: true, outcome: "Done".into() } },
                ]),
        )
        .scenario(refused("a stranger cannot list follow-ups"))
}

/// Every supplier, by name.
pub fn suppliers() -> QueryDecl {
    QueryDecl::new("Suppliers")
        .authorize(Arc::new(require_office))
        .route("/q/suppliers")
        .doc("Every supplier, by name.")
        .select(|rows: &BTreeMap<String, SupplierRow>, _| {
            let mut out: Vec<_> = rows
                .iter()
                .map(|(id, r)| Keyed::new(id.clone(), r.clone()))
                .collect();
            out.sort_by(|a, b| a.row.name.cmp(&b.row.name));
            Ok(out)
        })
        .scenario(
            office("by name")
                .given(
                    "Supplier",
                    "sup-b",
                    SupplierEvent::from(Registered {
                        name: "Northwood".into(),
                        email: "po@n.example".into(),
                        lead_time_days: 5,
                    }),
                )
                .given(
                    "Supplier",
                    "sup-a",
                    SupplierEvent::from(Registered {
                        name: "Aqua Depot".into(),
                        email: "po@a.example".into(),
                        lead_time_days: 9,
                    }),
                )
                .params(json!({}))
                .expect(vec![
                    Keyed::new(
                        "sup-a",
                        SupplierRow {
                            name: "Aqua Depot".into(),
                            email: "po@a.example".into(),
                            lead_time_days: 9,
                        },
                    ),
                    Keyed::new(
                        "sup-b",
                        SupplierRow {
                            name: "Northwood".into(),
                            email: "po@n.example".into(),
                            lead_time_days: 5,
                        },
                    ),
                ]),
        )
        .scenario(refused("a stranger cannot list suppliers"))
}

/// Purchase orders, newest first; optional status and supplier.
pub fn purchase_orders() -> QueryDecl {
    QueryDecl::new("PurchaseOrders")
        .route("/q/purchase-orders")
        .doc("Purchase orders, newest first; filter by status (`Draft`, `Submitted`, `Received`, `Cancelled`) or supplier.")
        .optional_param("status")
        .optional_param("supplier_id")
        .live()
        .authorize(Arc::new(|headers| {
            access::require_role(headers, &[access::Role::Admin, access::Role::Ops]).map(|_| ()).map_err(|problem| {
                triad_core::query::AuthFailure { status: problem.status, detail: problem.detail }
            })
        }))
        .select(|rows: &BTreeMap<String, PurchaseOrderRow>, params| {
            let status = text(params, "status");
            let supplier = text(params, "supplier_id");
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, r)| r.status != PoStatus::New)
                .filter(|(_, r)| status.as_deref().is_none_or(|s| format!("{:?}", r.status) == s))
                .filter(|(_, r)| supplier.as_deref().is_none_or(|s| r.supplier_id == s))
                .map(|(id, r)| Keyed::new(id.clone(), r.clone()))
                .collect();
            out.sort_by(|a, b| b.row.drafted_at.cmp(&a.row.drafted_at).then(b.id.cmp(&a.id)));
            Ok(out)
        })
        .scenario({
            let drafted = |at_ms| PurchaseOrderEvent::from(Drafted { supplier_id: "sup-northwood".into(), sku: "DOG-1".into(), qty: 24, unit_cost_cents: 3_900, at_ms });
            let base = PurchaseOrderRow { supplier_id: "sup-northwood".into(), sku: "DOG-1".into(), qty: 24, unit_cost_cents: 3_900, status: PoStatus::Draft, drafted_at: 1, submitted_at: None, received_at: None, cancel_reason: None };
            QueryScenario::new("drafts only")
                .headers(vec![
                    (access::HDR_ROLE.into(), "ops".into()),
                    (access::HDR_STAFF.into(), "staff_riley".into()),
                ])
                .given("PurchaseOrder", "PO-1", drafted(1))
                .given("PurchaseOrder", "PO-2", drafted(2))
                .given("PurchaseOrder", "PO-2", PurchaseOrderEvent::from(Submitted { at_ms: 3 }))
                .params(json!({"status": "Draft"}))
                .phrases(vec!["response status is 200".into()])
                .expect(vec![Keyed::new("PO-1", base)])
        })
        .scenario(
            QueryScenario::new("support cannot list purchase orders")
                .headers(vec![
                    (access::HDR_ROLE.into(), "support".into()),
                    (access::HDR_STAFF.into(), "staff_jules".into()),
                ])
                .phrases(vec!["response status is 403".into()]),
        )
        .scenario(
            QueryScenario::new("a stranger cannot list purchase orders")
                .phrases(vec!["response status is 401".into()]),
        )
}

/// One purchase order.
pub fn purchase_order_detail() -> QueryDecl {
    query::<PurchaseOrderRow>("PurchaseOrderDetail")
        .get("/q/purchase-orders/{po_id}")
        .summary(
            "One purchase order: supplier, product, units, cost and status. Admin and ops only.",
        )
        .by_key("po_id")
        .authorize(|headers| {
            access::require_role(headers, &[access::Role::Admin, access::Role::Ops]).map(|_| ())
        })
        .behaviors(|scenario| {
            vec![
                scenario("a drafted purchase order")
                    .given::<crate::purchase_order::PurchaseOrder>(
                        "PO-1",
                        PurchaseOrderEvent::from(Drafted {
                            supplier_id: "sup-northwood".into(),
                            sku: "DOG-1".into(),
                            qty: 24,
                            unit_cost_cents: 3_900,
                            at_ms: 1,
                        }),
                    )
                    .header(access::HDR_ROLE, "admin")
                    .header(access::HDR_STAFF, "staff_sam")
                    .param("po_id", "PO-1")
                    .then_row(
                        PurchaseOrderRow {
                            supplier_id: "sup-northwood".into(),
                            sku: "DOG-1".into(),
                            qty: 24,
                            unit_cost_cents: 3_900,
                            status: PoStatus::Draft,
                            drafted_at: 1,
                            submitted_at: None,
                            received_at: None,
                            cancel_reason: None,
                        },
                        "response status is 200",
                    ),
                scenario("an unknown purchase order")
                    .header(access::HDR_ROLE, "ops")
                    .header(access::HDR_STAFF, "staff_riley")
                    .param("po_id", "PO-9")
                    .then("response status is 404"),
                scenario("support cannot read a purchase order")
                    .header(access::HDR_ROLE, "support")
                    .header(access::HDR_STAFF, "staff_jules")
                    .param("po_id", "PO-1")
                    .then("response status is 403"),
                scenario("a stranger cannot read a purchase order")
                    .param("po_id", "PO-1")
                    .then("response status is 401"),
            ]
        })
        .into()
}

/// An order waiting on the card provider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PendingPayment {
    /// Order id.
    pub id: String,
    /// Customer.
    pub customer_id: String,
    /// Customer name.
    pub name: String,
    /// Amount in cents.
    pub amount_cents: u64,
    /// Card's last four digits.
    pub card_last4: String,
    /// When the shop asked, in ms.
    pub requested_at: i64,
}

/// Orders whose card has been requested and not yet approved, declined or timed out.
pub fn pending_payments() -> QueryDecl {
    QueryDecl::new("PendingPayments")
        .route("/q/pending-payments")
        .doc("Orders waiting for the card provider, oldest first. Admin, ops and support.")
        .live()
        .http_phrases()
        .authorize(Arc::new(|headers| {
            access::require_role(
                headers,
                &[
                    access::Role::Admin,
                    access::Role::Ops,
                    access::Role::Support,
                ],
            )
            .map(|_| ())
            .map_err(|problem| triad_core::query::AuthFailure {
                status: problem.status,
                detail: problem.detail,
            })
        }))
        .select(|rows: &BTreeMap<String, OrderRow>, _params| {
            let mut out: Vec<_> = rows
                .iter()
                .filter(|(_, row)| row.payment == crate::payment::PaymentStatus::Requested)
                .filter_map(|(id, row)| {
                    let requested_at = row
                        .steps
                        .iter()
                        .find(|step| step.event == "Payment.Requested")
                        .map(|step| step.at_ms)?;
                    Some(PendingPayment {
                        id: id.clone(),
                        customer_id: row.customer_id.clone(),
                        name: row.name.clone(),
                        amount_cents: row.total_cents,
                        card_last4: row.card_last4.clone(),
                        requested_at,
                    })
                })
                .collect();
            out.sort_by_key(|row| row.requested_at);
            Ok(out)
        })
        .scenario(
            QueryScenario::new("a requested payment is pending")
                .headers(vec![
                    (access::HDR_ROLE.into(), "support".into()),
                    (access::HDR_STAFF.into(), "staff_jules".into()),
                ])
                .given(
                    "Order",
                    "ord_1",
                    OrderEvent::from(placed_from(&sample_place(), 10)),
                )
                .given(
                    "Payment",
                    "ord_1",
                    crate::payment::PaymentEvent::from(crate::payment::Requested {
                        amount_cents: 6_499,
                        card_last4: "4242".into(),
                        at_ms: 11,
                    }),
                )
                .phrases(vec!["response status is 200".into()])
                .expect(vec![PendingPayment {
                    id: "ord_1".into(),
                    customer_id: sample_place().customer_id,
                    name: sample_place().name,
                    amount_cents: sample_place().subtotal_cents + sample_place().shipping_cents,
                    card_last4: sample_place().card_last4,
                    requested_at: 11,
                }]),
        )
        .scenario(
            QueryScenario::new("a shopper cannot list pending payments")
                .headers(vec![(access::HDR_CUSTOMER.into(), "cus_1".into())])
                .phrases(vec!["response status is 401".into()]),
        )
}

/// Every query, for [`crate::app`].
#[must_use]
pub fn all() -> Vec<QueryDecl> {
    vec![
        product_detail(),
        product_movements(),
        product_history(),
        variants(),
        order_detail(),
        customer_detail(),
        purchase_order_detail(),
        catalog(),
        best_sellers(),
        order_history(),
        pending_payments(),
        orders(),
        inventory(),
        reorder_queue(),
        sales_by_category(),
        dashboard(),
        funnel(),
        customers(),
        follow_ups(),
        suppliers(),
        purchase_orders(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_past_the_end_shows_the_last_page() {
        let page = Page::of((0..25).collect::<Vec<_>>(), 9);
        assert_eq!(
            (page.page, page.pages, page.total, page.items.len()),
            (3, 3, 25, 5)
        );
    }

    #[test]
    fn parameters_parse_strings_and_numbers() {
        let params = json!({"a": "12", "b": 7, "c": " ", "d": "x"});
        let params = params.as_object().cloned().unwrap_or_default();
        assert_eq!(number(&params, "a"), Some(12));
        assert_eq!(number(&params, "b"), Some(7));
        assert_eq!(text(&params, "c"), None);
        assert_eq!(number(&params, "d"), None);
    }
}
