//! The benchmark contract on triad-rs: the `tasks` example over Postgres, mounted with `Api`.
//!
//! `POST /tasks/{id}/commands` runs the full command path: load the state row, `decide`, check the
//! result against the declaration, then one transaction that writes the state row, the global
//! log and the outbox.

use std::sync::Arc;

use axum::Json;
use axum::routing::get;
use serde_json::json;
use tasks::Task;
use triad_http::Api;
use triad_runtime::Runtime;
use triad_store_postgres::{PoolConfig, PostgresStore};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".into());
    let pool = PoolConfig {
        max_connections: 10,
        ..PoolConfig::default()
    };
    let store = PostgresStore::connect_with(&url, pool)
        .await
        .map_err(std::io::Error::other)?;
    store.migrate().await.map_err(std::io::Error::other)?;
    let runtime = Arc::new(Runtime::new(&tasks::app(), store));
    let app = Api::new(runtime)
        .aggregate::<Task>()
        .build()
        .route("/health", get(|| async { Json(json!({ "status": "ok" })) }));
    let listener = tokio::net::TcpListener::bind(format!("127.0.0.1:{port}")).await?;
    axum::serve(listener, app).await
}
