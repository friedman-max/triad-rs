//! `cargo run -p pawtrace-web`, then open http://127.0.0.1:3000.
//!
//! | Variable | What | Default |
//! |---|---|---|
//! | `DATABASE_URL` | Postgres URL. Unset: an in-memory store, lost on restart | unset |
//! | `DATABASE_PASSWORD` | A password kept out of the URL | unset |
//! | `PAWTRACE_SEED` | `0` starts empty. Otherwise an empty store is seeded with a month of history; a database that already has events is left as it is | seed |
//! | `PAWTRACE_TRUST_PROXY` | `1` trusts `x-forwarded-proto: https` for the `Secure` cookie flag. Off, that header is ignored | off |
//! | `HOST`, `PORT` | Where to listen | `127.0.0.1`, `3000` |
//!
//! The projection runner and the process driver run beside the web server and stop with it.
//! `pawtrace-web healthcheck` exits 0 when `/healthz` answers, for a container's health check.

use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use pawtrace_web::{driver, seed};
use triad_runtime::{MemoryStore, ProjectionRunner, Runtime, Store};
use triad_store_postgres::PostgresStore;
use triad_web::shutdown_signal;

fn port() -> u16 {
    std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000)
}

fn host() -> IpAddr {
    std::env::var("HOST")
        .ok()
        .and_then(|h| h.parse().ok())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return healthcheck();
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let started = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .and_then(|rt| rt.block_on(start()));
    match started {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "pawtrace stopped");
            ExitCode::FAILURE
        }
    }
}

async fn start() -> std::io::Result<()> {
    match std::env::var("DATABASE_URL") {
        Ok(url) if !url.is_empty() => {
            let password = std::env::var("DATABASE_PASSWORD")
                .ok()
                .filter(|p| !p.is_empty());
            let store = PostgresStore::connect_with_password(&url, password.as_deref())
                .await
                .map_err(std::io::Error::other)?;
            store.migrate().await.map_err(std::io::Error::other)?;
            serve(store, "postgres").await
        }
        _ => {
            serve(
                MemoryStore::new(),
                "in-memory: set DATABASE_URL to keep data",
            )
            .await
        }
    }
}

async fn serve<T: Store + 'static>(store: T, kind: &str) -> std::io::Result<()> {
    let store = Arc::new(store);
    let runtime =
        Arc::new(Runtime::new(&pawtrace::app(), Arc::clone(&store)).with_state_cache(10_000));
    if std::env::var("PAWTRACE_SEED").as_deref() != Ok("0") {
        let started = std::time::Instant::now();
        match seed::seed_if_empty(&runtime, driver::now_ms())
            .await
            .map_err(std::io::Error::other)?
        {
            seed::Seeded::Now => tracing::info!(
                elapsed_ms = started.elapsed().as_millis(),
                "seeded a month of history"
            ),
            seed::Seeded::Already(events) => {
                tracing::info!(events, "the store already has events, so it was not seeded");
            }
        }
    }
    let addr = SocketAddr::new(host(), port());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("pawtrace on http://{addr} ({kind})");
    let accounts = pawtrace_web::accounts::Accounts::shared();
    accounts.seed_demo_credentials();
    let _ = pawtrace_web::accounts::ensure_staff(&runtime).await;
    // The seed role is only a placeholder. The log's role is what a login gets, including
    // after a restart whose process checkpoint is already past `RoleChanged`.
    pawtrace_web::accounts::restore_staff_roles(accounts, &runtime)
        .await
        .map_err(std::io::Error::other)?;
    let mut roles = driver::StaffRoleWatch::default();
    driver::sync_staff_roles(&runtime, accounts, &mut roles)
        .await
        .map_err(std::io::Error::other)?;
    let web = pawtrace_web::app(Arc::clone(&runtime));
    let shutdown = web.shutdown_handle();

    let runner_stop = shutdown.clone();
    let projections = Arc::clone(&store);
    tokio::spawn(async move {
        let runner = ProjectionRunner::new(&pawtrace::app(), projections);
        let _ = runner
            .run(Box::pin(async move { runner_stop.cancelled().await }))
            .await;
    });
    tokio::spawn(driver::run(Arc::clone(&runtime), shutdown.clone()));

    axum::serve(listener, pawtrace_web::finish(web, runtime))
        .with_graceful_shutdown(shutdown_signal(shutdown))
        .await
}

/// For images without curl: exits 0 when `GET /healthz` on `PORT` answers 200.
fn healthcheck() -> ExitCode {
    let addr = SocketAddr::from(([127, 0, 0, 1], port()));
    let ok = (|| -> std::io::Result<bool> {
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream
            .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        Ok(response.starts_with("HTTP/1.1 200"))
    })()
    .unwrap_or(false);
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
