//! Back-office catalog commands and their live shop/read-model effects.
mod support;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use pawtrace::product::Product;
use serde_json::json;
use support::{get, open_live, post, read_until, router, seeded, settle};
use tower::ServiceExt as _;

const FIELDS: &str = "name=Test+kibble&category=Dog&price=12.50&description=Small+bag&supplier_id=sup-northwood&reorder_point=5&images=%2Fassets%2Fproducts%2Fpaw-v1.svg";

#[tokio::test]
async fn admin_creates_receives_edits_and_archives_a_variant_without_losing_history() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let (_, form) = get(&app, "/admin/inventory/new?sku=DOG-TEST").await;
    assert!(form.contains("product-suppliers") && form.contains("sup-northwood"));
    let (_, answer) = post(
        &app,
        "/admin/forms/products/DOG-TEST/commands/List",
        &format!("{FIELDS}&variant_of=SKU-1042&_triad_view=created&_triad_key=create"),
    )
    .await;
    assert!(answer.contains("Product created"), "{answer}");
    let (_, duplicate) = post(
        &app,
        "/admin/forms/products/DOG-TEST/commands/List",
        &format!("{FIELDS}&_triad_view=created&_triad_key=duplicate"),
    )
    .await;
    assert!(duplicate.contains("already listed"), "{duplicate}");
    post(
        &app,
        "/admin/forms/stock/DOG-TEST/commands/Restock",
        "qty=12&reference=Delivery-1&_triad_view=stock&_triad_version=1",
    )
    .await;
    settle(&runtime).await;
    let (_, shop) = get(&app, "/products/DOG-TEST").await;
    assert!(shop.contains("Test kibble") && shop.contains("Other sizes"));
    assert!(shop.contains("/assets/products/paw-v1.svg"));
    post(&app, "/admin/forms/products/DOG-TEST/commands/EditListing", "name=Edited+kibble&category=Cat&description=New+description&supplier_id=sup-northwood&images=&_triad_view=listing&_triad_version=2").await;
    post(
        &app,
        "/admin/forms/products/DOG-TEST/commands/ChangePrice",
        "price=14.00&_triad_view=price&_triad_version=3",
    )
    .await;
    post(
        &app,
        "/admin/forms/stock/DOG-TEST/commands/AdjustStock",
        "reason=Damage&change=-2&note=Torn+bag&_triad_view=stock&_triad_version=4",
    )
    .await;
    post(
        &app,
        "/admin/forms/stock/DOG-TEST/commands/SetReorderPoint",
        "reorder_point=10&_triad_view=stock&_triad_version=5",
    )
    .await;
    settle(&runtime).await;
    let state = runtime.load::<Product>(&"DOG-TEST".into()).await.unwrap();
    assert_eq!(state.version, 6);
    assert_eq!(state.state.on_hand, 10);
    assert_eq!(state.state.name, "Edited kibble");
    let queue = runtime.query("ReorderQueue", &json!({})).await.unwrap();
    assert!(
        queue
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["sku"] == "DOG-TEST")
    );
    let (_, admin) = get(&app, "/admin/inventory/DOG-TEST").await;
    for text in [
        "Damage",
        "Torn bag",
        "Delivery-1",
        "$12.50",
        "$14.00",
        "Sam Rivera",
        "Price history",
    ] {
        assert!(admin.contains(text), "{text}: {admin}");
    }
    post(
        &app,
        "/admin/forms/products/DOG-TEST/commands/Archive",
        "reason=Discontinued&_triad_view=listing&_triad_version=6",
    )
    .await;
    settle(&runtime).await;
    assert_eq!(
        get(&app, "/products/DOG-TEST").await.0,
        StatusCode::NOT_FOUND
    );
    assert!(
        get(&app, "/admin/inventory?status=archived")
            .await
            .1
            .contains("DOG-TEST")
    );
    assert!(
        get(&app, "/admin/inventory/DOG-TEST")
            .await
            .1
            .contains("Delivery-1")
    );
}

#[tokio::test]
async fn stale_forms_conflict_and_validation_does_not_write_events() {
    let runtime = seeded().await;
    let app = router(&runtime);
    for (fields, expected) in [
        (FIELDS.replace("price=12.50", "price=0"), "price must be"),
        (
            FIELDS.replace("name=Test+kibble", "name=+"),
            "name cannot be blank",
        ),
        (
            FIELDS.replace("category=Dog", "category=Unknown"),
            "Unknown",
        ),
        (
            FIELDS.replace("supplier_id=sup-northwood", "supplier_id=missing"),
            "Pick one of the registered suppliers.",
        ),
        (
            format!("{FIELDS}&variant_of=MISSING-SKU"),
            "name an existing SKU",
        ),
    ] {
        let (_, answer) = post(
            &app,
            "/admin/forms/products/DOG-BAD/commands/List",
            &format!("{fields}&_triad_view=created"),
        )
        .await;
        assert!(answer.contains(expected), "{answer}");
        assert_eq!(
            runtime
                .load::<Product>(&"DOG-BAD".into())
                .await
                .unwrap()
                .version,
            0
        );
    }
    let before = runtime
        .load::<Product>(&"SKU-1042".into())
        .await
        .unwrap()
        .version;
    let url = "/admin/forms/products/SKU-1042/commands/ChangePrice";
    let (_, first) = post(
        &app,
        url,
        &format!("price=60.00&_triad_view=price&_triad_version={before}&_triad_key=first"),
    )
    .await;
    assert!(first.contains("$60.00"));
    let (_, stale) = post(
        &app,
        url,
        &format!("price=70.00&_triad_view=price&_triad_version={before}&_triad_key=second"),
    )
    .await;
    assert!(
        stale.contains("triad.conflict") && stale.contains("$60.00"),
        "{stale}"
    );
    assert_eq!(
        runtime
            .load::<Product>(&"SKU-1042".into())
            .await
            .unwrap()
            .state
            .price_cents,
        6000
    );
}

#[tokio::test]
async fn a_shared_page_stream_updates_the_catalog_when_an_admin_lists_and_receives() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let mut stream = open_live(&app, "/", "/_triad/web/live?s=%2Fq%2Fcatalog%2Flive").await;
    read_until(&mut stream, &["Trailhead"]).await;
    post(
        &app,
        "/admin/forms/products/DOG-LIVE/commands/List",
        &format!("{FIELDS}&_triad_view=created"),
    )
    .await;
    settle(&runtime).await;
    let update = read_until(&mut stream, &["DOG-LIVE"]).await;
    assert!(update.contains("Test kibble"));
    let mut product = open_live(
        &app,
        "/products/DOG-LIVE",
        "/_triad/web/live?s=%2Fq%2Fproducts%2FDOG-LIVE%2Flive",
    )
    .await;
    read_until(&mut product, &["Test kibble"]).await;
    post(
        &app,
        "/admin/forms/stock/DOG-LIVE/commands/Restock",
        "qty=12&reference=Live-delivery&_triad_view=stock",
    )
    .await;
    settle(&runtime).await;
    let update = read_until(&mut product, &["12"]).await;
    assert!(update.contains("12"));
}

fn role_cookie(role: &str) -> String {
    let accounts = pawtrace_web::accounts::Accounts::shared();
    match role {
        "ops" => {
            let staff = accounts
                .check_staff("riley@pawtrace.demo", "demo-ops")
                .unwrap();
            format!("pt_admin={}", accounts.open_admin(&staff))
        }
        "support" => {
            let staff = accounts
                .check_staff("jules@pawtrace.demo", "demo-support")
                .unwrap();
            format!("pt_admin={}", accounts.open_admin(&staff))
        }
        "admin" => {
            let staff = accounts
                .check_staff("sam@pawtrace.demo", "demo-admin")
                .unwrap();
            format!("pt_admin={}", accounts.open_admin(&staff))
        }
        _ => format!("pt_session={}", support::VISITOR),
    }
}

async fn role_get(app: &axum::Router, role: &str, url: &str) -> (StatusCode, String) {
    let req = Request::get(url)
        .header("cookie", role_cookie(role))
        .header("host", "127.0.0.1")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

async fn role_post(
    app: &axum::Router,
    role: &str,
    url: &str,
    fields: &str,
) -> (StatusCode, String) {
    let cookie = role_cookie(role);
    let req = Request::post(url)
        .header("cookie", cookie)
        .header("host", "127.0.0.1")
        .header("origin", "http://127.0.0.1")
        .header("datastar-request", "true")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(fields.to_owned()))
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn roles_guard_catalog_and_stock_commands() {
    let runtime = seeded().await;
    let app = router(&runtime);
    for role in ["shopper", "support", "ops"] {
        let (status, _) = role_post(
            &app,
            role,
            "/admin/forms/products/DOG-ROLE/commands/List",
            FIELDS,
        )
        .await;
        assert!(
            status == StatusCode::FORBIDDEN || status == StatusCode::UNAUTHORIZED,
            "{role}: {status}"
        );
    }
    let before = runtime.load::<Product>(&"SKU-1042".into()).await.unwrap();
    for role in ["shopper", "support"] {
        let (status, response) = role_post(
            &app,
            role,
            "/admin/forms/stock/SKU-1042/commands/AdjustStock",
            "reason=Count&change=1&note=test&_triad_view=stock",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "denials are Datastar form patches");
        assert!(response.contains("triad-error"), "{role}: {response}");
        assert_eq!(
            runtime
                .load::<Product>(&"SKU-1042".into())
                .await
                .unwrap()
                .version,
            before.version
        );
    }
    let (status, body) = role_post(
        &app,
        "ops",
        "/admin/forms/stock/SKU-1042/commands/AdjustStock",
        "reason=Count&change=1&note=test&_triad_view=stock",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        runtime
            .load::<Product>(&"SKU-1042".into())
            .await
            .unwrap()
            .state
            .on_hand,
        before.state.on_hand + 1
    );
}

#[tokio::test]
async fn every_staff_role_reads_a_product_but_only_sees_the_forms_it_may_use() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let forms = [
        (
            "admin",
            ["ChangePrice", "EditListing", "AdjustStock"],
            [true, true, true],
        ),
        (
            "ops",
            ["ChangePrice", "EditListing", "AdjustStock"],
            [false, false, true],
        ),
        (
            "support",
            ["ChangePrice", "EditListing", "AdjustStock"],
            [false, false, false],
        ),
    ];
    for (role, commands, shown) in forms {
        let (status, page) = role_get(&app, role, "/admin/inventory/SKU-1042").await;
        assert_eq!(status, StatusCode::OK, "{role}");
        assert!(page.contains("Stock and price history"), "{role}");
        for (command, shown) in commands.iter().zip(shown) {
            let form = format!("data-triad-command=\"Product.{command}\"");
            assert_eq!(page.contains(&form), shown, "{role} {command}");
        }
    }
    let (status, _) = role_get(&app, "ops", "/admin/inventory/new").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, inventory) = role_get(&app, "support", "/admin/inventory").await;
    assert!(!inventory.contains("Add product"));
}

#[tokio::test]
async fn history_keeps_more_than_eight_movements_and_pages_them() {
    let runtime = seeded().await;
    let app = router(&runtime);
    post(
        &app,
        "/admin/forms/products/DOG-HISTORY/commands/List",
        &format!("{FIELDS}&_triad_view=created"),
    )
    .await;
    for n in 0..12 {
        post(
            &app,
            "/admin/forms/stock/DOG-HISTORY/commands/Restock",
            &format!("qty=1&reference=Receipt-{n:02}&_triad_view=stock&_triad_key=receipt-{n}"),
        )
        .await;
    }
    settle(&runtime).await;
    let (_, first) = get(&app, "/admin/inventory/DOG-HISTORY").await;
    assert!(first.contains("Receipt-11") && first.contains("Page 1 of 2"));
    assert!(!first.contains("Receipt-00"));
    let (_, second) = get(&app, "/admin/inventory/DOG-HISTORY?page=2").await;
    assert!(second.contains("Receipt-00") && second.contains("Page 2 of 2"));
    let (_, events) = get(&app, "/admin/inventory/DOG-HISTORY/events").await;
    assert!(
        events.contains("Listed")
            && events.contains("Sam Rivera")
            && events.contains("Next events")
    );
    let (_, filtered) = get(&app, "/admin/inventory/DOG-HISTORY/events?q=Receipt-11").await;
    assert!(filtered.contains("Receipt-11"));
    assert!(!filtered.contains("Receipt-00"));
}
