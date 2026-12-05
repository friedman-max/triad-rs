//! The seed runs through the real commands and processes, and the read side agrees with it.

mod support;

use pawtrace::queries::{Dashboard, FunnelStep, Keyed, Page};
use pawtrace::views::{CatalogRow, OrderRow};
use pawtrace_web::driver;
use serde_json::json;
use support::{NOW, seeded};
use triad_runtime::Store;

#[tokio::test]
async fn the_seed_builds_a_month_of_history() {
    let runtime = seeded().await;
    let dash: Dashboard = serde_json::from_value(
        runtime
            .query("Dashboard", &json!({"now_ms": NOW.to_string()}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(dash.orders > 40, "{dash:?}");
    assert!(dash.paid > 35, "{dash:?}");
    assert!(dash.revenue_cents > 100_000, "{dash:?}");
    assert_eq!(dash.daily.len(), 30);

    let funnel: Vec<FunnelStep> =
        serde_json::from_value(runtime.query("Funnel", &json!({})).await.unwrap()).unwrap();
    let counts: Vec<u32> = funnel.iter().map(|s| s.count).collect();
    assert!(
        counts.windows(2).all(|w| w[0] >= w[1]),
        "a funnel narrows: {counts:?}"
    );

    // Stock in the catalog matches what was sold: opening + received - sold.
    let kibble: CatalogRow = serde_json::from_value(
        runtime
            .query("ProductDetail", &json!({"sku": "SKU-1042"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(kibble.sold > 0);
    assert_eq!(kibble.on_hand, 60 + 24 - kibble.sold, "{kibble:?}");
    assert_eq!(kibble.reserved, 2, "the open cart holds two");

    // A declined card cancelled its order and reopened the cart.
    let declined: OrderRow = serde_json::from_value(
        runtime
            .query("OrderDetail", &json!({"order_id": "ord_1010"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        declined.status,
        pawtrace::order::OrderStatus::Cancelled,
        "{declined:?}"
    );

    let low: Page<Keyed<CatalogRow>> = serde_json::from_value(
        runtime
            .query("Inventory", &json!({"low": "true"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(low.items.iter().any(|r| r.id == "SKU-3002"), "{low:?}");
}

#[tokio::test]
async fn the_driver_is_idempotent() {
    let runtime = seeded().await;
    let before = runtime.store().log_head().await.unwrap();
    // Replaying every process step from the start sends commands that already ran.
    runtime
        .store()
        .write_checkpoint(driver::CHECKPOINT, 0)
        .await
        .unwrap();
    driver::settle(&runtime, &|| NOW).await.unwrap();
    assert_eq!(runtime.store().log_head().await.unwrap(), before);
}
