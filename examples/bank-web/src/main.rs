//! `cargo run -p bank-web`, then open http://127.0.0.1:3000.

use std::sync::Arc;

use triad_runtime::{MemoryStore, Runtime};
use triad_web::shutdown_signal;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()).with_state_cache(10_000));
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000_u16);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    tracing::info!("bank-web on http://127.0.0.1:{port} (in-memory store)");
    let web = bank_web::app(runtime);
    let shutdown = web.shutdown_handle();
    axum::serve(listener, web.build())
        .with_graceful_shutdown(shutdown_signal(shutdown))
        .await
}
