//! The back office, one test per page, over a seeded store, and each form's command through
//! its route. Every page stays under the weight budget (HTML + CSS, gzipped).

mod support;

use axum::http::StatusCode;
use support::{
    assert_light, datastar_get, get, live_streams, open_live, post, read_until, router, seeded,
    settle,
};

#[tokio::test]
async fn overview_shows_kpis_revenue_and_lazy_panels() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/admin").await;
    assert_eq!(status, StatusCode::OK);
    for text in ["Revenue", "Average order", "Paid orders", "Revenue per day"] {
        assert!(html.contains(text), "{text}");
    }
    assert!(
        html.contains("Sisal Scratching Post") && html.contains("ord_1064"),
        "lazy panels are in the first response"
    );
    assert!(!html.contains("data-on-intersect__once"));
    assert!(html.contains("/q/dashboard/live"), "the KPIs are live");
    assert_light("/admin", &html);

    for (panel, text) in [
        ("status", "Orders by status"),
        ("reorder", "Sisal Scratching Post"),
        ("follow-ups", "Send a bulk quote"),
        ("latest", "ord_1064"),
    ] {
        let (status, sse) = datastar_get(&app, &format!("/admin/panels/{panel}")).await;
        assert_eq!(status, StatusCode::OK, "{panel}");
        assert!(
            sse.contains(&format!("panel-{panel}")) && sse.contains(text),
            "{panel}: {sse}"
        );
    }
    let (status, _) = get(&app, "/admin/panels/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn orders_filter_by_status_sort_and_patch_the_table() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/admin/orders?status=Cancelled").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("ord_1010"));
    assert!(!html.contains("Delivered</span>"), "only cancelled orders");
    assert_light("/admin/orders", &html);

    let (_, sse) = datastar_get(&app, "/admin/orders?sort=total&dir=desc").await;
    assert!(sse.starts_with("event: datastar-patch-elements"), "{sse}");
    assert!(sse.contains(r#"id="orders""#) && sse.contains("aria-sort=\"descending\""));
    assert!(!sse.contains("<html"), "a patch, not a page");
}

#[tokio::test]
async fn an_order_page_ships_and_delivers() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let (status, html) = get(&app, "/admin/orders/ord_1064").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Mark shipped"), "a paid order can ship");
    assert_light("/admin/orders/ord_1064", &html);

    let (status, sse) = post(
        &app,
        "/admin/forms/orders/ord_1064/commands/Ship",
        "carrier=UPS&_triad_key=s1&_triad_view=actions",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sse}");
    assert!(sse.contains("Mark delivered"), "{sse}");
    settle(&runtime).await;
    let (_, html) = get(&app, "/admin/orders/ord_1064").await;
    assert!(html.contains("Shipped with UPS"));

    let (status, _) = get(&app, "/admin/orders/ord_9999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn customers_list_and_search() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/admin/customers?q=maya").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Maya Chen"));
    assert!(!html.contains("Ravi Patel"));
    assert_light("/admin/customers", &html);
}

#[tokio::test]
async fn a_customer_page_keeps_notes_and_follow_ups() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let (status, html) = get(&app, "/admin/customers/cus_maya").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Has two huskies"));
    assert!(html.contains("Send a bulk quote"));
    assert!(html.contains("Schedule follow-up"));
    assert_light("/admin/customers/cus_maya", &html);

    let (status, sse) = post(
        &app,
        "/admin/forms/customers/cus_maya/commands/AddNote",
        "body=Prefers+Express&_triad_key=n1&_triad_view=note",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sse}");
    let (_, sse) = post(
        &app,
        "/admin/forms/customers/cus_maya/commands/AddNote",
        "body=&_triad_key=n2&_triad_view=note",
    )
    .await;
    assert!(
        sse.contains("write a note"),
        "decide rejects an empty note: {sse}"
    );

    let (status, sse) = post(
        &app,
        "/admin/forms/follow-ups/fu-test0001/commands/Schedule",
        "customer_id=cus_maya&due_on=2026-12-09&note=Call+about+the+bed&_triad_key=f1&_triad_view=created",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sse}");
    assert!(sse.contains("Follow-up scheduled"), "{sse}");
    settle(&runtime).await;
    let (_, html) = get(&app, "/admin/customers/cus_maya").await;
    assert!(html.contains("Prefers Express"));
    assert!(html.contains("Call about the bed"));

    let (status, _) = get(&app, "/admin/customers/cus_nobody").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn inventory_filters_low_stock() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/admin/inventory?low=true").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("SKU-3002"));
    assert!(!html.contains("SKU-1042"), "kibble is well stocked");
    assert_light("/admin/inventory", &html);
}

#[tokio::test]
async fn a_product_page_changes_the_price() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let (status, html) = get(&app, "/admin/inventory/SKU-3002").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Nano Aquarium Filter"));
    assert!(html.contains(r#"name="price""#));
    assert!(!html.contains("Math.round"), "{html}");
    assert_light("/admin/inventory/SKU-3002", &html);

    let (status, sse) = post(
        &app,
        "/admin/forms/products/SKU-3002/commands/ChangePrice",
        "price=29.99&_triad_key=p1&_triad_view=price",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sse}");
    assert!(sse.contains("$29.99"), "{sse}");
    let (_, sse) = post(
        &app,
        "/admin/forms/products/SKU-3002/commands/ChangePrice",
        "price=0&_triad_key=p2&_triad_view=price",
    )
    .await;
    assert!(sse.contains("price must be between"), "{sse}");
}

#[tokio::test]
async fn a_purchase_order_is_drafted_submitted_and_received_into_stock() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let (status, html) = get(&app, "/admin/purchase-orders").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Needs reordering"));
    assert!(html.contains("PO-2301"));
    assert_light("/admin/purchase-orders", &html);

    let base = "/admin/forms/purchase-orders/PO-test01/commands";
    let (_, sse) = post(&app, &format!("{base}/Draft"), "supplier_id=sup-northwood&sku=SKU-2013&qty=12&unit_cost_cents=2475&_triad_key=d1&_triad_view=created").await;
    assert!(sse.contains("PO-test01 drafted"), "{sse}");
    post(
        &app,
        &format!("{base}/Submit"),
        "_triad_key=d2&_triad_view=card",
    )
    .await;
    let (_, sse) = post(
        &app,
        &format!("{base}/Receive"),
        "_triad_key=d3&_triad_view=card",
    )
    .await;
    assert!(sse.contains("on the shelf"), "{sse}");
    settle(&runtime).await;

    let (status, html) = get(&app, "/admin/purchase-orders/PO-test01").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Received"));
    assert_light("/admin/purchase-orders/PO-test01", &html);
    let (_, html) = get(&app, "/admin/inventory/SKU-2013").await;
    assert!(
        html.contains("PO-test01"),
        "the restock is a movement: {html}"
    );
}

#[tokio::test]
async fn suppliers_update_terms_and_register() {
    let runtime = seeded().await;
    let app = router(&runtime);
    let (status, html) = get(&app, "/admin/suppliers").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Northwood Pet Supply"));
    assert_light("/admin/suppliers", &html);

    let (_, sse) = post(
        &app,
        "/admin/forms/suppliers/sup-northwood/commands/UpdateTerms",
        "email=orders%40northwood.example&lead_time_days=3&_triad_key=t1&_triad_view=terms",
    )
    .await;
    assert!(sse.contains("3 days from order to delivery"), "{sse}");
    let (_, sse) = post(&app, "/admin/forms/suppliers/sup-test01/commands/Register", "name=Paws+Wholesale&email=hi%40paws.example&lead_time_days=200&_triad_key=r1&_triad_view=created").await;
    assert!(sse.contains("lead time must be"), "{sse}");
    let (_, sse) = post(&app, "/admin/forms/suppliers/sup-test01/commands/Register", "name=Paws+Wholesale&email=hi%40paws.example&lead_time_days=4&_triad_key=r2&_triad_view=created").await;
    assert!(sse.contains("Supplier registered"), "{sse}");
}

#[tokio::test]
async fn analytics_draws_the_charts_for_a_period() {
    let app = router(&seeded().await);
    let (status, html) = get(&app, "/admin/analytics?days=7").await;
    assert_eq!(status, StatusCode::OK);
    for text in [
        "Revenue per day, last 7 days",
        "Orders per day",
        "From cart to delivered door",
        "Revenue by category",
        "Best sellers",
    ] {
        assert!(html.contains(text), "{text}");
    }
    assert!(html.contains("<svg"), "charts are server-rendered SVG");
    assert_light("/admin/analytics", &html);
}

#[tokio::test]
async fn the_overview_holds_one_live_stream_for_all_its_live_queries() {
    let app = router(&seeded().await);
    let (_, html) = get(&app, "/admin").await;
    let regions = html.matches("data-triad-live=").count();
    assert!(
        regions >= 2,
        "the KPIs and the reorder queue are live: {regions}"
    );
    let streams = live_streams(&html);
    assert_eq!(
        streams.len(),
        1,
        "one connection for {regions} live regions: {streams:?}"
    );
    assert!(streams[0].starts_with("/_triad/web/live?s="), "{streams:?}");
    let mut body = open_live(&app, "/admin", &streams[0]).await;
    let events = read_until(
        &mut body,
        &[
            "id=\"query-dashboard-all\"",
            "id=\"query-reorder-queue-all\"",
        ],
    )
    .await;
    assert!(
        events.contains("event: datastar-patch-elements"),
        "{events}"
    );
}
