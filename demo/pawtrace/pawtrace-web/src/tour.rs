//! The walkthrough at `/_triad/tour`: the explorer's guide, then five journeys through Pawtrace,
//! each told step by step beside the code that does it. Debug builds only. The page uses the
//! explorer's own header and `Explorer / Tour` breadcrumbs ([`triad_http::explorer_shell`], the
//! same component as `/_triad`), not the shop's header and footer. `/_triad#guide` and
//! `/_triad#tour` open it.
//!
//! The code is not copied into this file. Each piece is marked in its own file with
//! `// region: tour-…` and `// endregion`, read here with `include_str!`, and cut out with
//! [`triad_web::teach::region`]. The tests fail if a region named here is missing or empty, or
//! if a marked region is not used, so the tour cannot drift from the code that runs.

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use triad_http::{Crumb, DashboardLink, ExplorerChrome, Shared, explorer_banner, guide_body};
use triad_runtime::Store;
use triad_web::maud::{Markup, html};
use triad_web::teach::{self, Stage};

use crate::components::card::{CardProps, card_with};
use crate::components::code_block::CodeBlockProps;
use crate::components::page_header::{PageHeaderProps, page_header};
use crate::components::tour_step::{TourStepProps, prose, tour_step};
use crate::session::Session;
use crate::shell::respond;

/// The tour's index. It is also the explorer's walkthrough: the guide, then these journeys.
pub const TOUR: &str = "/_triad/tour";

/// Links the explorer shows for Pawtrace. A plain triad-rs app names none of these.
#[must_use]
pub fn surfaces() -> Vec<DashboardLink> {
    vec![
        DashboardLink::new("/", "Storefront"),
        DashboardLink::new("/admin", "Back office"),
    ]
}

/// What the explorer shell shows on the tour: the same as `/_triad` (see `crate::app`).
fn chrome(app: &str) -> ExplorerChrome {
    ExplorerChrome {
        guide_href: TOUR.into(),
        surfaces: surfaces(),
        app: app.into(),
        // The tour and the component gallery are both mounted in debug builds only.
        components: true,
    }
}

/// The tour's trail after `Explorer`: `Tour`, then `extra` (a journey's title).
fn trail(extra: Option<&str>) -> Vec<Crumb<'_>> {
    let mut crumbs = vec![("Tour", Some(TOUR))];
    crumbs.extend(extra.map(|label| (label, None)));
    crumbs
}

/// The walkthrough document: the explorer's header and breadcrumbs, then `body`. No shop header
/// or footer.
fn tour_document(
    title: &str,
    app: &str,
    crumbs: &[Crumb<'_>],
    session: &Session,
    body: Markup,
) -> Markup {
    triad_web::page(
        &format!("{title} · triad"),
        html! {
            div.app data-theme=(session.theme.as_str()) {
                (explorer_banner("guide", &chrome(app), crumbs))
                main.xmain id="main" { (body) }
            }
        },
    )
}

/// Every file the tour quotes: its path from the repository root, and its text.
const SOURCES: &[(&str, &str)] = &[
    (
        "demo/pawtrace/pawtrace/src/cart.rs",
        include_str!("../../pawtrace/src/cart.rs"),
    ),
    (
        "demo/pawtrace/pawtrace/src/product.rs",
        include_str!("../../pawtrace/src/product.rs"),
    ),
    (
        "demo/pawtrace/pawtrace/src/payment.rs",
        include_str!("../../pawtrace/src/payment.rs"),
    ),
    (
        "demo/pawtrace/pawtrace/src/purchase_order.rs",
        include_str!("../../pawtrace/src/purchase_order.rs"),
    ),
    (
        "demo/pawtrace/pawtrace/src/processes.rs",
        include_str!("../../pawtrace/src/processes.rs"),
    ),
    (
        "demo/pawtrace/pawtrace/src/views.rs",
        include_str!("../../pawtrace/src/views.rs"),
    ),
    (
        "demo/pawtrace/pawtrace/src/queries.rs",
        include_str!("../../pawtrace/src/queries.rs"),
    ),
    (
        "demo/pawtrace/pawtrace-web/src/shop/pages.rs",
        include_str!("shop/pages.rs"),
    ),
    (
        "demo/pawtrace/pawtrace-web/src/admin/overview.rs",
        include_str!("admin/overview.rs"),
    ),
    (
        "demo/pawtrace/pawtrace-web/src/admin/erp.rs",
        include_str!("admin/erp.rs"),
    ),
    (
        "demo/pawtrace/pawtrace-web/src/driver.rs",
        include_str!("driver.rs"),
    ),
];

/// What a page shows in place of a region that is not marked. The tests make sure no page does.
const MISSING: &str = "// This region is not marked in the source.";

/// The code between `// region: {name}` and `// endregion` in one of [`SOURCES`], titled.
#[must_use]
pub fn snippet(name: &str, title: &str) -> CodeBlockProps {
    SOURCES
        .iter()
        .find_map(|(file, text)| {
            teach::region(text, name).map(|code| CodeBlockProps::new(title, *file, code))
        })
        .unwrap_or_else(|| CodeBlockProps::new(title, name, MISSING))
}

/// One step of a journey.
struct Step {
    title: &'static str,
    body: &'static [&'static str],
    stages: &'static [Stage],
    /// `(region, title)`.
    code: &'static [(&'static str, &'static str)],
}

/// One journey: something a visitor does, followed through the system.
struct Journey {
    slug: &'static str,
    title: &'static str,
    summary: &'static str,
    stages: &'static [Stage],
    /// `(label, href)`: where to do it.
    try_it: (&'static str, &'static str),
    /// `(aggregate, event)`: the event a trace of this journey starts from.
    trace: (&'static str, &'static str),
    steps: &'static [Step],
}

use Stage::{Command, Decide, Live, Log, Process, Projection, Query, Read, Request};

const JOURNEYS: &[Journey] = &[
    Journey {
        slug: "add-to-cart",
        title: "Add to cart",
        summary: "One button press becomes a command, an event, a stock reservation and a page that updates itself.",
        stages: &[
            Request, Command, Decide, Log, Process, Projection, Read, Query, Live,
        ],
        try_it: (
            "Open a product and add it to your cart",
            "/products/SKU-1042",
        ),
        trace: ("Cart", "ItemAdded"),
        steps: &[
            Step {
                title: "The button is a form that names a command",
                body: &[
                    "\"Add to cart\" sits in a `CommandForm` for `Cart.AddItem`. Its fields are the command's input, and posting it runs that command against your cart, `cart_<session>`.",
                    "The page never writes state itself. Every change in Pawtrace starts as a command like this one.",
                ],
                stages: &[Request, Command],
                code: &[("tour-add-form", "The form on the product page")],
            },
            Step {
                title: "The cart decides",
                body: &[
                    "triad-rs loads the cart by replaying its events, then calls `decide` with that state and the input. It returns an `ItemAdded` event or a `CartError`, and does no IO, so a test can check every rule without a server.",
                    "The event is appended to the cart's stream at the version the cart was loaded at. If another write got there first, the append is refused instead of overwriting it, and the form runs the command again on the new state.",
                ],
                stages: &[Decide, Log],
                code: &[("tour-add-item", "Cart.AddItem decides")],
            },
            Step {
                title: "A process reacts",
                body: &[
                    "The cart knows nothing about stock. The `stock` process sees `ItemAdded` and sends `Product.Reserve` to that product. A process is a pure function from an event to commands.",
                    "The driver loop runs every process over each new event. Each command it sends has a key made of the process, the event and the command's index, so an event delivered twice sends nothing twice.",
                ],
                stages: &[Process],
                code: &[
                    ("tour-stock-reserve", "The stock process"),
                    ("tour-driver", "The driver runs the processes"),
                ],
            },
            Step {
                title: "The product holds the units",
                body: &[
                    "The product decides whether it has the units: `Reserved` or `ReservationFailed`. Both are events, so a failed reservation is in the log too.",
                    "`Reserved` goes back through the stock process, which sends `Cart.ConfirmLine` with the name and price, and the cart line stops being pending.",
                ],
                stages: &[Decide, Log, Process],
                code: &[("tour-reserve", "Product.Reserve decides")],
            },
            Step {
                title: "The page updates itself",
                body: &[
                    "The `CatalogView` projection folds product events into one row per product: on hand, reserved, sold and the latest movements.",
                    "The product page reads that row through the `ProductDetail` query and keeps it live over server-sent events, so the stock count changes in every open tab without a reload.",
                ],
                stages: &[Projection, Read, Query, Live],
                code: &[("tour-catalog-fold", "CatalogView folds stock events")],
            },
        ],
    },
    Journey {
        slug: "checkout",
        title: "Checkout",
        summary: "One form post starts a chain: the cart checks out, an order is placed, the card is charged and the stock is sold.",
        stages: &[
            Request, Command, Decide, Log, Process, Projection, Read, Live,
        ],
        try_it: ("Check out with the card 4242 4242 4242 4242", "/cart"),
        trace: ("Cart", "CheckedOut"),
        steps: &[
            Step {
                title: "Checking out is one command",
                body: &[
                    "The checkout form posts `Cart.CheckOut`. `decide` checks that the cart is open, not empty and has no pending lines, and that the address, email and card number are valid.",
                    "Every rule is in this one function. It returns `CheckedOut`, which carries everything the order will need.",
                ],
                stages: &[Request, Command, Decide, Log],
                code: &[("tour-check-out", "Cart.CheckOut decides")],
            },
            Step {
                title: "The checkout process places the order",
                body: &[
                    "The `checkout` process turns `CheckedOut` into `Order.Place`, with the order id the cart chose. The cart and the order are separate aggregates; this process is what connects them.",
                ],
                stages: &[Process],
                code: &[("tour-checkout-place", "CheckedOut places the order")],
            },
            Step {
                title: "Then it asks for the money",
                body: &[
                    "`Placed` sends `Payment.Request` for the total. That records the request. It does not approve or decline the card.",
                    "The driver waits out the delay, then sends `Payment.Settle`. `settlement` approves a card ending in 4242, declines 0002, and times out 0003. `Approved` sends `Order.MarkPaid`.",
                ],
                stages: &[Process, Decide, Log],
                code: &[
                    ("tour-checkout-pay", "Placed asks for payment"),
                    ("tour-settlement", "Settle waits, then decides"),
                ],
            },
            Step {
                title: "A paid order fans out",
                body: &[
                    "`Paid` sends one `Product.Commit` per line, so the held units become sold, then `Cart.Clear` and `Customer.RecordPurchase`.",
                    "Each is its own command on its own aggregate, so each succeeds, fails or is retried on its own.",
                ],
                stages: &[Process],
                code: &[("tour-checkout-paid", "Paid commits the stock")],
            },
            Step {
                title: "The order page follows along",
                body: &[
                    "The `OrderView` projection keeps one row per order, payment included, and adds a step to its timeline for each event.",
                    "The order page shows that row live, so it moves from placed to paid as the events land. Trace the checkout to see every event one form post caused.",
                ],
                stages: &[Projection, Read, Live],
                code: &[("tour-order-fold", "OrderView records each step")],
            },
        ],
    },
    Journey {
        slug: "declined",
        title: "A declined card",
        summary: "When the payment fails, nothing is rolled back: the order is cancelled and the cart reopens, and both are in the log.",
        stages: &[Decide, Log, Process],
        try_it: ("Check out with the card 4000 0000 0000 0002", "/cart"),
        trace: ("Order", "Cancelled"),
        steps: &[
            Step {
                title: "The payment says no",
                body: &[
                    "Check out with the card 4000 0000 0000 0002. The order stays on awaiting approval until the delay elapses. `Settle` then returns `Declined`: an event, not an error, because a decline is a fact the business wants to keep.",
                ],
                stages: &[Decide, Log],
                code: &[("tour-settlement", "The 0002 card declines after the delay")],
            },
            Step {
                title: "The process cancels the order",
                body: &["`Declined` sends `Order.Cancel` with the reason."],
                stages: &[Process],
                code: &[("tour-checkout-pay", "Declined cancels the order")],
            },
            Step {
                title: "The cart reopens",
                body: &[
                    "`Cancelled` sends `Cart.Reopen`. The cart, checked out until now, opens again with its lines, so the shopper can try another card.",
                ],
                stages: &[Process, Decide, Log],
                code: &[
                    ("tour-checkout-cancelled", "Cancelled reopens the cart"),
                    ("tour-reopen", "Cart.Reopen decides"),
                ],
            },
            Step {
                title: "Why not a transaction?",
                body: &[
                    "The cart, the order and the payment are separate aggregates, each with its own stream. Instead of one transaction across them, each step is a command that succeeds or fails alone, and a failure is answered by a compensating command: `Cancel`, then `Reopen`.",
                    "Every step is in the log, so a trace shows exactly how far a checkout got.",
                ],
                stages: &[],
                code: &[],
            },
        ],
    },
    Journey {
        slug: "restock",
        title: "Restock",
        summary: "Receiving a purchase order in the back office adds stock to the product, and the stock page shows it live.",
        stages: &[
            Request, Command, Decide, Log, Process, Projection, Read, Query, Live,
        ],
        try_it: (
            "Receive a submitted purchase order",
            "/admin/purchase-orders",
        ),
        trace: ("PurchaseOrder", "Received"),
        steps: &[
            Step {
                title: "Receiving is a command on the purchase order",
                body: &[
                    "In the back office, Receive posts `PurchaseOrder.Receive`. Only a submitted order can be received. `Received` records the SKU, the quantity and the time.",
                    "The time is `ctx.now_ms`, passed in rather than read from a clock, so a test can fix it.",
                ],
                stages: &[Request, Command, Decide, Log],
                code: &[("tour-receive", "PurchaseOrder.Receive decides")],
            },
            Step {
                title: "The restock process adds the stock",
                body: &[
                    "The `restock` process turns `Received` into `Product.Restock`, with the purchase order's id as the reference.",
                ],
                stages: &[Process],
                code: &[("tour-restock", "Received restocks the product")],
            },
            Step {
                title: "The catalog row moves",
                body: &[
                    "`Restocked` adds to the product's units on hand and records a movement. The shop and the back office read the same row.",
                ],
                stages: &[Projection, Read],
                code: &[("tour-catalog-fold", "CatalogView folds stock events")],
            },
            Step {
                title: "The movements list is a live query",
                body: &[
                    "`ProductMovements` is declared once in the domain, with its route and its key. The back office renders it with `live_query_rendered`, so the receipt shows up as soon as the projection has it.",
                ],
                stages: &[Query, Live],
                code: &[
                    ("tour-movements-query", "The query, in the domain"),
                    ("tour-movements-live", "The live list, in the back office"),
                ],
            },
        ],
    },
    Journey {
        slug: "live-dashboard",
        title: "The live dashboard",
        summary: "The back office's numbers are a query over a read table, and they change while you watch.",
        stages: &[Log, Projection, Read, Query, Live],
        try_it: ("Open the back office", "/admin"),
        trace: ("Order", "Placed"),
        steps: &[
            Step {
                title: "Orders become rows",
                body: &[
                    "The dashboard never reads the event log. The `OrderView` projection folds every order's events into one row, and the dashboard reads those rows.",
                ],
                stages: &[Log, Projection, Read],
                code: &[("tour-order-fold", "OrderView records each step")],
            },
            Step {
                title: "One query computes the numbers",
                body: &[
                    "`Dashboard` is a query over the order rows: revenue, orders and paid orders for a period, the period before, a daily series and a count per status. `.live()` lets a page subscribe to it.",
                ],
                stages: &[Query],
                code: &[("tour-dashboard-query", "The Dashboard query")],
            },
            Step {
                title: "The page subscribes",
                body: &[
                    "The overview page renders the query with `live_query_rendered`. When the order rows change, the query runs again and the new markup is pushed to the page over server-sent events.",
                ],
                stages: &[Live],
                code: &[("tour-dashboard-live", "The live numbers")],
            },
            Step {
                title: "Try it in two windows",
                body: &[
                    "Open `/admin` in one window and place an order in another. The revenue and order counts change without a reload.",
                ],
                stages: &[Live],
                code: &[],
            },
        ],
    },
];

fn stage_ids(stages: &[Stage]) -> Vec<String> {
    stages.iter().map(|s| s.id().to_owned()).collect()
}

fn step_props(number: usize, step: &Step) -> TourStepProps {
    TourStepProps {
        number: u32::try_from(number).unwrap_or(u32::MAX),
        title: step.title.into(),
        body: step.body.iter().map(|&p| p.to_owned()).collect(),
        stages: stage_ids(step.stages),
        code: step
            .code
            .iter()
            .map(|(region, title)| snippet(region, title))
            .collect(),
        links: vec![],
    }
}

/// How far back the tour looks for an event to trace.
const SCAN_LIMIT: u64 = 200_000;

/// The position of the latest `aggregate`.`event` in the log, if there is one.
async fn latest<S: Store + 'static>(
    runtime: &Shared<S>,
    aggregate: &str,
    event: &str,
) -> Option<u64> {
    let store = runtime.store();
    let mut after = 0;
    let mut found = None;
    while after < SCAN_LIMIT {
        let records = store.read_all(after, 1_000).await.ok()?;
        let Some(last) = records.last().map(|r| r.position) else {
            break;
        };
        found = records
            .iter()
            .rev()
            .find(|r| r.aggregate == aggregate && r.event_type == event)
            .map(|r| r.position)
            .or(found);
        after = last;
    }
    found
}

/// A walkthrough page. It is the explorer, not a frame inside the shop, so it uses the
/// default policy (`frame-ancestors 'none'`).
fn tour_page(session: &Session, status: StatusCode, page: Markup) -> Response {
    respond(session, status, page)
}

fn top_link(label: &str, href: &str) -> Markup {
    html! { a.link href=(href) { (label) } }
}

fn stage_list(stages: &[Stage]) -> Markup {
    html! {
        ol.tour-stages aria-label="Stages" {
            @for stage in stages { li.tour-stage { (stage.title()) } }
        }
    }
}

fn index_body() -> Markup {
    html! {
        (page_header(&PageHeaderProps {
            eyebrow: Some("Guided tour".into()),
            title: "How Pawtrace works".into(),
            description: Some("Pick something a visitor does and follow it through the code: the command, the decision, the event, what reacts to it and the page that shows it. Every piece of code here is read from the file that runs.".into()),
            ..PageHeaderProps::default()
        }))
        div.tour {
            (card_with(&CardProps::titled("The flow every journey follows", "tour-flow"), None, html! {
                figure.tour-flow { (teach::flow("tour-flow", &[])) }
                dl.tour-glossary {
                    @for stage in Stage::ALL {
                        dt { (stage.title()) }
                        dd { (stage.explain()) }
                    }
                }
            }))
            div.tour-journeys {
                @for journey in JOURNEYS {
                    @let id = format!("journey-{}", journey.slug);
                    (card_with(&CardProps::titled(journey.title, id.as_str()).action("Follow it", format!("{TOUR}/{}", journey.slug)), None, html! {
                        p { (journey.summary) }
                        (stage_list(journey.stages))
                    }))
                }
            }
        }
    }
}

fn journey_body(index: usize, journey: &Journey, traced: Option<u64>) -> Markup {
    let next = JOURNEYS.get(index + 1);
    html! {
        (page_header(&PageHeaderProps {
            eyebrow: Some(format!("Journey {} of {}", index + 1, JOURNEYS.len())),
            title: journey.title.into(),
            description: Some(journey.summary.into()),
            ..PageHeaderProps::default()
        }))
        div.tour {
            div.tour-intro {
                (card_with(&CardProps::titled("Where this journey goes", "tour-map"), None, html! {
                    figure.tour-flow { (teach::flow("tour-map", journey.stages)) }
                }))
                (card_with(&CardProps::titled("See it happen", "tour-try"), None, html! {
                    ol.tour-try {
                        li { (top_link(journey.try_it.0, journey.try_it.1)) }
                        li {
                            @match traced {
                                Some(position) => {
                                    (top_link(&format!("Trace the latest {}.{}", journey.trace.0, journey.trace.1), &format!("/_triad#trace={position}")))
                                    " and see every event it caused, in order."
                                }
                                None => {
                                    "Then reload this page: it links to a trace of the "
                                    code { (journey.trace.0) "." (journey.trace.1) }
                                    " event you caused."
                                }
                            }
                        }
                    }
                    p.muted.small { (prose("A trace follows `causation_id`: each event a process causes points at the event it reacted to.")) }
                }))
            }
            @for (n, step) in journey.steps.iter().enumerate() {
                (tour_step(&step_props(n + 1, step)))
            }
            @if let Some(next) = next {
                (card_with(&CardProps::titled(format!("Next: {}", next.title), "tour-next").action("Continue", format!("{TOUR}/{}", next.slug)), None, html! {
                    p { (next.summary) }
                }))
            } @else {
                (card_with(&CardProps::titled("That's the tour", "tour-next").action("Back to the start", TOUR), None, html! {
                    p { "The Model tab has every aggregate, scenario, projection and query, with its source." }
                    p { (top_link("Open the model", "/_triad#model")) }
                }))
            }
        }
    }
}

async fn index<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let body = html! {
        (guide_body(runtime.catalog()))
        section id="tour" { (index_body()) }
    };
    let app = &runtime.catalog().app;
    tour_page(
        &session,
        StatusCode::OK,
        tour_document("Guide", app, &trail(None), &session, body),
    )
}

async fn journey<S: Store + 'static>(
    State(runtime): State<Shared<S>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
) -> Response {
    let session = Session::from_headers(&headers);
    let app = &runtime.catalog().app;
    let Some((index, journey)) = JOURNEYS.iter().enumerate().find(|(_, j)| j.slug == slug) else {
        let body = html! {
            (page_header(&PageHeaderProps { title: "No such journey".into(), ..PageHeaderProps::default() }))
            p { (top_link("See every journey", TOUR)) }
        };
        return tour_page(
            &session,
            StatusCode::NOT_FOUND,
            tour_document(
                "Guide",
                app,
                &trail(Some("No such journey")),
                &session,
                body,
            ),
        );
    };
    let traced = latest(&runtime, journey.trace.0, journey.trace.1).await;
    tour_page(
        &session,
        StatusCode::OK,
        tour_document(
            journey.title,
            app,
            &trail(Some(journey.title)),
            &session,
            journey_body(index, journey, traced),
        ),
    )
}

/// The tour's pages. Mount them in debug builds only, next to the dev dashboard.
pub fn routes<S: Store + 'static>(runtime: Shared<S>) -> Router {
    Router::new()
        .route(TOUR, get(index::<S>))
        .route("/_triad/tour/{slug}", get(journey::<S>))
        .with_state(runtime)
}

/// Every journey's address and title (the last crumb of its trail).
#[must_use]
pub fn journeys() -> Vec<(String, &'static str)> {
    JOURNEYS
        .iter()
        .map(|j| (format!("{TOUR}/{}", j.slug), j.title))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_region_the_tour_names_is_marked_and_not_empty() {
        for journey in JOURNEYS {
            for step in journey.steps {
                for (region, title) in step.code {
                    let block = snippet(region, title);
                    assert_ne!(
                        block.code, MISSING,
                        "{}: region `{region}` is not marked in any source",
                        journey.slug
                    );
                    assert!(
                        !block.code.trim().is_empty(),
                        "{}: region `{region}` is empty",
                        journey.slug
                    );
                    assert!(
                        block.file.starts_with("demo/pawtrace/"),
                        "{region} has no file"
                    );
                }
            }
        }
    }

    #[test]
    fn every_marked_region_is_in_the_tour() {
        let used: BTreeSet<&str> = JOURNEYS
            .iter()
            .flat_map(|j| j.steps.iter())
            .flat_map(|s| s.code.iter().map(|(region, _)| *region))
            .collect();
        for (file, text) in SOURCES {
            for line in text.lines() {
                if let Some(name) = line.trim().strip_prefix("// region: ") {
                    assert!(
                        used.contains(name),
                        "{file} marks `{name}` but no journey shows it; remove the marker or use it"
                    );
                }
            }
        }
    }

    #[test]
    fn the_stylesheet_draws_the_flow() {
        assert!(
            crate::STYLESHEET.contains(teach::FLOW_CSS),
            "copy triad_web::teach::FLOW_CSS into the end of assets/app.css again"
        );
    }

    #[test]
    fn journeys_are_distinct_and_complete() {
        let slugs: BTreeSet<&str> = JOURNEYS.iter().map(|j| j.slug).collect();
        assert_eq!(slugs.len(), JOURNEYS.len(), "slugs are unique");
        for journey in JOURNEYS {
            assert!(!journey.steps.is_empty(), "{} has steps", journey.slug);
            assert!(
                journey.try_it.1.starts_with('/'),
                "{} links inside the app",
                journey.slug
            );
            for step in journey.steps {
                for stage in step.stages {
                    assert!(
                        journey.stages.contains(stage),
                        "{}: step `{}` is in {:?}, which the journey's map leaves out",
                        journey.slug,
                        step.title,
                        stage
                    );
                }
            }
        }
    }

    #[test]
    fn pages_render_without_placeholders() {
        let index = index_body().into_string();
        for journey in JOURNEYS {
            assert!(
                index.contains(&format!("{TOUR}/{}", journey.slug)),
                "the index links {}",
                journey.slug
            );
        }
        for (i, journey) in JOURNEYS.iter().enumerate() {
            let page = journey_body(i, journey, Some(7)).into_string();
            assert!(
                !page.contains("not marked in the source"),
                "{} shows a missing region",
                journey.slug
            );
            assert!(
                page.contains("/_triad#trace=7"),
                "{} links its trace",
                journey.slug
            );
            assert!(
                page.contains("class=\"hl-"),
                "{} highlights code",
                journey.slug
            );
        }
        let last = JOURNEYS.len() - 1;
        let end = journey_body(last, &JOURNEYS[last], None).into_string();
        assert!(
            end.contains("/_triad#model"),
            "the last journey opens the model, not the walkthrough again"
        );
    }
}
