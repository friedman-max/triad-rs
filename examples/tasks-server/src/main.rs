//! `cargo run -p tasks-server` (in-memory), or with `DATABASE_URL=postgres://...` (Postgres).
//! Then: `curl -X POST localhost:3000/tasks/t1/commands -d '{"Create":{"title":"Buy milk"}}'`.

use std::sync::Arc;

use tasks::Task;
use triad_http::{aggregate_routes, model_routes};
use triad_runtime::{MemoryStore, Runtime, Store};
use triad_store_postgres::PostgresStore;

/// Mounts the routes over any store and serves them on 127.0.0.1:3000.
async fn serve<S: Store + 'static>(store: S) -> std::io::Result<()> {
    // The registry decides what is allowed: persistence, commands, events, errors.
    let runtime = Arc::new(Runtime::new(&tasks::app(), store));
    let app = aggregate_routes::<Task, S>("/tasks")
        .merge(model_routes())
        .with_state(runtime);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    println!("listening on http://127.0.0.1:3000");
    axum::serve(listener, app).await
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    match std::env::var("DATABASE_URL") {
        Ok(url) => {
            let store = PostgresStore::connect(&url)
                .await
                .map_err(std::io::Error::other)?;
            store.migrate().await.map_err(std::io::Error::other)?;
            println!("store: postgres");
            serve(store).await
        }
        Err(_) => {
            println!("store: in-memory (set DATABASE_URL for Postgres)");
            serve(MemoryStore::new()).await
        }
    }
}
