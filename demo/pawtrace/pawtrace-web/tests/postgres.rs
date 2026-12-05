//! Pawtrace on Postgres: the seed is written once, its events and read models are in the
//! database, and the pages render from it the same as from memory.
//!
//! Skipped (with a note on stderr) unless `TRIAD_TEST_DATABASE_URL` is set. The test creates
//! its own database beside that one and drops it at the end, so it never meets another test's
//! rows; the role needs `CREATEDB`.
//!
//! ```text
//! TRIAD_TEST_DATABASE_URL=postgres://triad:triad@localhost:5432/triad cargo test -p pawtrace-web --test postgres
//! ```

mod support;

use std::sync::Arc;

use axum::http::StatusCode;
use pawtrace::queries::Dashboard;
use pawtrace_web::seed::{self, Seeded};
use serde_json::json;
use support::{NOW, get, seeded};
use triad_runtime::{ProjectionRunner, Runtime, Store};
use triad_store_postgres::PostgresStore;

/// `url` with its database name replaced by `name`.
fn with_database(url: &str, name: &str) -> String {
    let (base, query) = url
        .split_once('?')
        .map_or((url, None), |(b, q)| (b, Some(q)));
    let (server, _) = base.rsplit_once('/').expect("a database URL has a path");
    match query {
        Some(q) => format!("{server}/{name}?{q}"),
        None => format!("{server}/{name}"),
    }
}

async fn dashboard<S: Store + 'static>(runtime: &Arc<Runtime<S>>) -> Dashboard {
    serde_json::from_value(
        runtime
            .query("Dashboard", &json!({"now_ms": NOW.to_string()}))
            .await
            .unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn the_seed_is_written_once_and_the_pages_read_it() {
    let Ok(url) = std::env::var("TRIAD_TEST_DATABASE_URL") else {
        eprintln!("skipped: set TRIAD_TEST_DATABASE_URL to run the Pawtrace Postgres test");
        return;
    };
    let admin = PostgresStore::connect(&url).await.expect("connect");
    let name = format!("pawtrace_test_{}", uuid::Uuid::now_v7().simple());
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(admin.pool())
        .await
        .expect("create the test database");

    let store = Arc::new(
        PostgresStore::connect(&with_database(&url, &name))
            .await
            .expect("connect to the test database"),
    );
    store.migrate().await.expect("migrate");
    let runtime = Arc::new(Runtime::new(&pawtrace::app(), Arc::clone(&store)));

    assert_eq!(
        seed::seed_if_empty(&runtime, NOW).await.unwrap(),
        Seeded::Now
    );
    let head = store.log_head().await.unwrap();
    assert!(head > 500, "a month of history: {head} events");
    // A second start finds the events and writes nothing.
    assert_eq!(
        seed::seed_if_empty(&runtime, NOW).await.unwrap(),
        Seeded::Already(head)
    );
    assert_eq!(store.log_head().await.unwrap(), head);

    ProjectionRunner::new(&pawtrace::app(), Arc::clone(&store))
        .catch_up()
        .await
        .unwrap();
    // The read side in Postgres agrees with the same seed in memory.
    assert_eq!(dashboard(&runtime).await, dashboard(&seeded().await).await);

    let app = pawtrace_web::router(Arc::clone(&runtime));
    for page in [
        "/",
        "/products/SKU-1042",
        "/admin",
        "/admin/orders",
        "/admin/inventory",
    ] {
        let (status, body) = get(&app, page).await;
        assert_eq!(status, StatusCode::OK, "{page}: {body}");
    }
    let (_, body) = get(&app, "/admin/orders").await;
    assert!(body.contains("ord_10"), "the seeded orders are listed");

    store.pool().close().await;
    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(admin.pool())
        .await
        .expect("drop the test database");
}

#[test]
fn the_database_name_is_replaced() {
    assert_eq!(
        with_database("postgres://u:p@h:5432/triad", "x"),
        "postgres://u:p@h:5432/x"
    );
    assert_eq!(
        with_database("postgres://h/triad?sslmode=require", "x"),
        "postgres://h/x?sslmode=require"
    );
}
