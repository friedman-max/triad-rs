//! `cargo run -p bank-web`, then open http://127.0.0.1:3000.
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `PORT` | Port on 127.0.0.1 | `3000` |
//! | `DATABASE_URL` | Postgres URL (migrations run at start); unset = in-memory store | unset |
//! | `TRIAD_STATE_CACHE` | Aggregate states kept in memory; `0` turns the cache off | `10000` |

use std::sync::Arc;

use triad_runtime::{MemoryStore, ProjectionRunner, Runtime, Store};
use triad_store_postgres::PostgresStore;
use triad_web::shutdown_signal;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000_u16);
    let cache = std::env::var("TRIAD_STATE_CACHE")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(10_000_usize);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    match std::env::var("DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty())
    {
        Some(url) => {
            let store = PostgresStore::connect(&url)
                .await
                .map_err(std::io::Error::other)?;
            store.migrate().await.map_err(std::io::Error::other)?;
            tracing::info!("bank-web on http://127.0.0.1:{port} (Postgres, state cache {cache})");
            serve(listener, Arc::new(store), cache).await
        }
        None => {
            tracing::info!(
                "bank-web on http://127.0.0.1:{port} (in-memory store, state cache {cache})"
            );
            serve(listener, Arc::new(MemoryStore::new()), cache).await
        }
    }
}

async fn serve<S: Store + 'static>(
    listener: tokio::net::TcpListener,
    store: Arc<S>,
    cache: usize,
) -> std::io::Result<()> {
    let runtime = Arc::new(Runtime::new(&bank::app(), Arc::clone(&store)).with_state_cache(cache));
    let web = bank_web::app(runtime);
    let shutdown = web.shutdown_handle();
    let runner_stop = shutdown.clone();
    tokio::spawn(async move {
        let runner = ProjectionRunner::new(&bank::app(), store);
        // Stops on the same signal that closes live views and the live balance query.
        let _ = runner
            .run(Box::pin(async move { runner_stop.cancelled().await }))
            .await;
    });
    axum::serve(listener, web.build())
        .with_graceful_shutdown(shutdown_signal(shutdown))
        .await
}
