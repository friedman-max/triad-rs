//! `bank-server` — run the HTTP service, `bank-server migrate` (apply embedded
//! migrations and exit), or `bank-server healthcheck` (for container HEALTHCHECKs
//! in images without curl: exits 0 when `GET /healthz` on `PORT` answers 200).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use bank_server::{AppState, aws_config, router, run_outbox_relay, s3_client, store_from_env};
use triad_runtime::Runtime;

fn port() -> u16 {
    std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080)
}

fn migrate() -> std::process::ExitCode {
    if std::env::var("DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty())
        .is_none()
    {
        eprintln!("migrate: set DATABASE_URL");
        return std::process::ExitCode::FAILURE;
    }
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("migrate: cannot start tokio: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match runtime.block_on(bank_server::store_from_env()) {
        Ok(_) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("migrate: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn healthcheck() -> std::process::ExitCode {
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
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { () = ctrl_c => {}, () = terminate => {} }
    tracing::info!("shutting down");
}

fn main() -> std::process::ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("healthcheck") => return healthcheck(),
        // Connect, apply embedded migrations, exit. ECS runs this as a one-off task.
        // Refuses an empty DATABASE_URL so it cannot report success against memory.
        Some("migrate") => return migrate(),
        _ => {}
    }
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("cannot start tokio: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match runtime.block_on(serve()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "fatal");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn serve() -> Result<(), String> {
    let store = store_from_env().await.map_err(|e| e.to_string())?;
    let queue = std::env::var("TRIAD_EVENTS_QUEUE_URL")
        .ok()
        .filter(|v| !v.is_empty());
    let bucket = std::env::var("TRIAD_EXPORT_BUCKET")
        .ok()
        .filter(|v| !v.is_empty());
    let aws = if queue.is_some() || bucket.is_some() {
        Some(aws_config().await)
    } else {
        None
    };
    if let (Some(config), Some(queue_url)) = (&aws, queue) {
        tracing::info!(%queue_url, "outbox relay: on");
        tokio::spawn(run_outbox_relay(
            store.clone(),
            aws_sdk_sqs::Client::new(config),
            queue_url,
        ));
    } else {
        tracing::info!("outbox relay: off (TRIAD_EVENTS_QUEUE_URL not set)");
    }
    let exports = match (&aws, bucket) {
        (Some(config), Some(bucket)) => Some((s3_client(config), bucket)),
        _ => None,
    };
    let projections = store.clone();
    tokio::spawn(async move {
        let runner =
            triad_runtime::ProjectionRunner::new(&bank::app(), projections).auto_migrate_from_env();
        loop {
            match runner.run(Box::pin(std::future::pending::<()>())).await {
                Ok(()) => break,
                Err(error) => {
                    tracing::error!(%error, "projection runner stopped; retrying in 5s");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    });
    let state = AppState {
        runtime: Arc::new(Runtime::new(&bank::app(), store)),
        exports,
    };
    let addr = SocketAddr::from(([0, 0, 0, 0], port()));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!(%addr, "listening");
    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| e.to_string())
}
