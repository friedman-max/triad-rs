//! The bank example as a deployable HTTP service.
//!
//! Same binary locally (in-memory or Docker Postgres + Ministack) and on AWS (RDS + SQS + S3):
//! only environment variables change. See `examples/bank-server/README.md`.
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `PORT` | Listen port | `8080` |
//! | `DATABASE_URL` | Postgres URL; unset = in-memory store (not durable) | unset |
//! | `DATABASE_PASSWORD` | Password, if not in the URL (ECS injects it from Secrets Manager) | unset |
//! | `TRIAD_EVENTS_QUEUE_URL` | SQS queue for the outbox relay; unset = relay off | unset |
//! | `TRIAD_EXPORT_BUCKET` | S3 bucket for `POST /accounts/{id}/export`; unset = 501 | unset |
//! | `TRIAD_S3_FORCE_PATH_STYLE` | `true` for Ministack/LocalStack-style endpoints | `false` |
//! | `AWS_ENDPOINT_URL`, `AWS_REGION`, credentials | Standard AWS SDK settings | SDK chain |
//! | `RUST_LOG` | Log filter (JSON logs on stdout) | `info` |

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use bank::Account;
use serde_json::{Value, json};
use triad_core::Aggregate as _;
use triad_http::{Api, Problem};
use triad_runtime::{
    MemoryStore, NewEvent, OutboxMessage, Runtime, Store, StoreError, StoredEvent,
};
use triad_store_postgres::PostgresStore;

/// Either store, chosen at startup from `DATABASE_URL`.
#[derive(Clone)]
pub enum AnyStore {
    /// In-process, lost on restart.
    Memory(Arc<MemoryStore>),
    /// PostgreSQL (local Docker or RDS).
    Postgres(PostgresStore),
}

impl Store for AnyStore {
    fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        match self {
            Self::Memory(s) => s.changes(),
            Self::Postgres(s) => s.changes(),
        }
    }
    async fn load_events(&self, aggregate: &str, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        match self {
            Self::Memory(s) => s.load_events(aggregate, id).await,
            Self::Postgres(s) => s.load_events(aggregate, id).await,
        }
    }
    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        match self {
            Self::Memory(s) => {
                s.append_events(aggregate, id, expected_version, events)
                    .await
            }
            Self::Postgres(s) => {
                s.append_events(aggregate, id, expected_version, events)
                    .await
            }
        }
    }
    async fn load_state(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Option<(u64, Value)>, StoreError> {
        match self {
            Self::Memory(s) => s.load_state(aggregate, id).await,
            Self::Postgres(s) => s.load_state(aggregate, id).await,
        }
    }
    async fn save_state(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[NewEvent],
    ) -> Result<u64, StoreError> {
        match self {
            Self::Memory(s) => {
                s.save_state(aggregate, id, expected_version, state, events)
                    .await
            }
            Self::Postgres(s) => {
                s.save_state(aggregate, id, expected_version, state, events)
                    .await
            }
        }
    }
    async fn pending_outbox(&self, limit: u32) -> Result<Vec<OutboxMessage>, StoreError> {
        match self {
            Self::Memory(s) => s.pending_outbox(limit).await,
            Self::Postgres(s) => s.pending_outbox(limit).await,
        }
    }
    async fn mark_published(&self, ids: &[i64]) -> Result<(), StoreError> {
        match self {
            Self::Memory(s) => s.mark_published(ids).await,
            Self::Postgres(s) => s.mark_published(ids).await,
        }
    }
    async fn read_all(
        &self,
        after_position: u64,
        limit: u32,
    ) -> Result<Vec<triad_runtime::LogRecord>, StoreError> {
        match self {
            Self::Memory(s) => s.read_all(after_position, limit).await,
            Self::Postgres(s) => s.read_all(after_position, limit).await,
        }
    }
    async fn log_head(&self) -> Result<u64, StoreError> {
        match self {
            Self::Memory(s) => s.log_head().await,
            Self::Postgres(s) => s.log_head().await,
        }
    }
    fn projections_enabled(&self) -> bool {
        true
    }
    async fn projection_try_lock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<bool, StoreError> {
        match self {
            Self::Memory(s) => s.projection_try_lock(name, version, holder).await,
            Self::Postgres(s) => s.projection_try_lock(name, version, holder).await,
        }
    }
    async fn projection_unlock(
        &self,
        name: &str,
        version: u32,
        holder: &str,
    ) -> Result<(), StoreError> {
        match self {
            Self::Memory(s) => s.projection_unlock(name, version, holder).await,
            Self::Postgres(s) => s.projection_unlock(name, version, holder).await,
        }
    }
    async fn projection_metas(
        &self,
        name: &str,
    ) -> Result<Vec<triad_runtime::ProjectionMeta>, StoreError> {
        match self {
            Self::Memory(s) => s.projection_metas(name).await,
            Self::Postgres(s) => s.projection_metas(name).await,
        }
    }
    async fn projection_statuses(&self) -> Result<Vec<triad_runtime::ProjectionMeta>, StoreError> {
        match self {
            Self::Memory(s) => s.projection_statuses().await,
            Self::Postgres(s) => s.projection_statuses().await,
        }
    }
    async fn projection_upsert_meta(
        &self,
        meta: &triad_runtime::ProjectionMeta,
    ) -> Result<(), StoreError> {
        match self {
            Self::Memory(s) => s.projection_upsert_meta(meta).await,
            Self::Postgres(s) => s.projection_upsert_meta(meta).await,
        }
    }
    async fn projection_commit(
        &self,
        commit: &triad_runtime::ProjectionCommit,
    ) -> Result<bool, StoreError> {
        match self {
            Self::Memory(s) => s.projection_commit(commit).await,
            Self::Postgres(s) => s.projection_commit(commit).await,
        }
    }
    async fn projection_row(
        &self,
        name: &str,
        version: u32,
        key: &str,
        table: Option<&str>,
    ) -> Result<Option<Value>, StoreError> {
        match self {
            Self::Memory(s) => s.projection_row(name, version, key, table).await,
            Self::Postgres(s) => s.projection_row(name, version, key, table).await,
        }
    }
    async fn projection_rows(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
    ) -> Result<Vec<(String, Value)>, StoreError> {
        match self {
            Self::Memory(s) => s.projection_rows(name, version, table).await,
            Self::Postgres(s) => s.projection_rows(name, version, table).await,
        }
    }
    async fn projection_aside(
        &self,
        name: &str,
        version: u32,
    ) -> Result<Vec<triad_runtime::AsideEvent>, StoreError> {
        match self {
            Self::Memory(s) => s.projection_aside(name, version).await,
            Self::Postgres(s) => s.projection_aside(name, version).await,
        }
    }
    async fn projection_prepare_table(
        &self,
        table: &str,
        columns: &[triad_core::ColumnDef],
        mode: triad_runtime::TableMigrate,
    ) -> Result<triad_runtime::PrepareOutcome, StoreError> {
        match self {
            Self::Memory(s) => s.projection_prepare_table(table, columns, mode).await,
            Self::Postgres(s) => s.projection_prepare_table(table, columns, mode).await,
        }
    }
    async fn projection_reset(
        &self,
        name: &str,
        version: u32,
        table: Option<&str>,
        schema_hash: &str,
    ) -> Result<(), StoreError> {
        match self {
            Self::Memory(s) => s.projection_reset(name, version, table, schema_hash).await,
            Self::Postgres(s) => s.projection_reset(name, version, table, schema_hash).await,
        }
    }
}

/// Everything the routes need.
#[derive(Clone)]
pub struct AppState {
    /// Runtime over the chosen store.
    pub runtime: Arc<Runtime<AnyStore>>,
    /// S3 client and bucket for exports, when configured.
    pub exports: Option<(aws_sdk_s3::Client, String)>,
}

impl axum::extract::FromRef<AppState> for Arc<Runtime<AnyStore>> {
    fn from_ref(state: &AppState) -> Self {
        state.runtime.clone()
    }
}

/// Builds the store from `DATABASE_URL` (+ optional `DATABASE_PASSWORD`; runs migrations) or falls back to memory.
///
/// # Errors
/// Connection or migration failures.
pub async fn store_from_env() -> Result<AnyStore, StoreError> {
    match std::env::var("DATABASE_URL") {
        Ok(url) if !url.is_empty() => {
            let password = std::env::var("DATABASE_PASSWORD")
                .ok()
                .filter(|p| !p.is_empty());
            let store = PostgresStore::connect_with_password(&url, password.as_deref()).await?;
            store.migrate().await?;
            tracing::info!("store: postgres (migrations applied)");
            Ok(AnyStore::Postgres(store))
        }
        _ => {
            tracing::warn!("store: in-memory (DATABASE_URL not set; data is lost on restart)");
            Ok(AnyStore::Memory(Arc::new(MemoryStore::new())))
        }
    }
}

/// Loads the AWS SDK config (honours `AWS_ENDPOINT_URL` for Ministack).
pub async fn aws_config() -> aws_config::SdkConfig {
    aws_config::load_from_env().await
}

/// S3 client; path-style addressing when `TRIAD_S3_FORCE_PATH_STYLE=true` (emulators).
pub fn s3_client(config: &aws_config::SdkConfig) -> aws_sdk_s3::Client {
    let force = std::env::var("TRIAD_S3_FORCE_PATH_STYLE").is_ok_and(|v| v == "true");
    let s3 = aws_sdk_s3::config::Builder::from(config)
        .force_path_style(force)
        .build();
    aws_sdk_s3::Client::from_conf(s3)
}

fn healthz() -> triad_http::Endpoint {
    triad_http::endpoint::<()>("healthz")
        .get("/healthz")
        .summary("Liveness check")
        .handler(|ctx| async move { ctx.respond::<200>().json(json!({ "status": "ok" })) })
        .behaviors(|scenario| {
            vec![
                scenario("The service answers")
                    .then("response status is 200")
                    .and(r#"response body has status "ok""#),
            ]
        })
}

async fn readyz(State(state): State<AppState>) -> Result<Json<Value>, Problem> {
    if let AnyStore::Postgres(pg) = state.runtime.store() {
        // Pings over a pooled (already authenticated) connection: it does not notice a rotated
        // database password until the pool opens a new connection. See the AWS README.
        // `PostgresStore::connect` waits at most 2 seconds for a connection, so a down database
        // fails this probe quickly. Load balancers that kill tasks should use `/healthz`.
        pg.ping().await.map_err(|e| {
            tracing::error!(error = %e, "readiness check failed");
            Problem::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "triad.store_unavailable",
                "database unavailable; see the server log",
            )
        })?;
    }
    Ok(Json(json!({ "status": "ready" })))
}

/// `POST /accounts/{id}/export`: writes the account's event stream to
/// `s3://$TRIAD_EXPORT_BUCKET/exports/Account/{id}.json`.
async fn export(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Problem> {
    let Some((s3, bucket)) = &state.exports else {
        return Err(Problem::new(
            StatusCode::NOT_IMPLEMENTED,
            "triad.not_configured",
            "exports are disabled",
        )
        .with_hint("Set TRIAD_EXPORT_BUCKET to enable exports."));
    };
    // Log the backend error; clients get a generic detail.
    let unavailable = |detail: String| {
        tracing::error!(error = %detail, "export failed");
        Problem::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            "export backend unavailable; see the server log",
        )
    };
    // Export reads the raw event stream, so it only makes sense for an event-sourced Account.
    // Fail loudly instead of returning 404 for every id if the registration changes.
    let persistence = state
        .runtime
        .catalog()
        .aggregate(Account::NAME)
        .map(|a| a.persistence);
    if persistence != Some(triad_core::Persistence::EventSourced) {
        return Err(Problem::new(
            StatusCode::NOT_IMPLEMENTED,
            "triad.not_configured",
            "export needs Account to be registered as event-sourced",
        ));
    }
    let events = state
        .runtime
        .store()
        .load_events(Account::NAME, &id)
        .await
        .map_err(|e| unavailable(e.to_string()))?;
    if events.is_empty() {
        return Err(Problem::new(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("Account `{id}` has never been written"),
        ));
    }
    let body = json!({
        "aggregate": "Account",
        "id": id,
        "events": events.iter().map(|e| json!({"version": e.version, "type": e.event_type, "payload": e.payload})).collect::<Vec<_>>(),
    });
    let key = format!("exports/Account/{id}.json");
    s3.put_object()
        .bucket(bucket)
        .key(&key)
        .content_type("application/json")
        .body(body.to_string().into_bytes().into())
        .send()
        .await
        .map_err(|e| {
            unavailable(format!(
                "s3 put_object: {}",
                aws_sdk_s3::error::DisplayErrorContext(e)
            ))
        })?;
    Ok(Json(
        json!({ "bucket": bucket, "key": key, "events": events.len() }),
    ))
}

/// The full HTTP surface.
pub fn router(state: AppState) -> Router {
    // `/accounts/{id}/commands`, `/accounts/{id}`, `/model` and `/openapi.json`. The dev
    // dashboard is only mounted when `TRIAD_DEV_DASHBOARD=1`, which no deployment sets.
    let api = Api::new(state.runtime.clone())
        .aggregate::<Account>()
        .query("Balance");
    let api = if std::env::var("TRIAD_DEV_DASHBOARD").is_ok_and(|v| v == "1") {
        api.dev_dashboard()
    } else {
        api
    };
    Router::new()
        .merge(healthz().router::<AppState>())
        .route("/readyz", get(readyz))
        .route("/accounts/{id}/export", post(export))
        .with_state(state)
        .merge(api.build())
}

/// Publishes pending outbox rows to SQS forever (at-least-once: a crash between send and mark
/// re-sends; consumers must dedupe on `outbox_id`, which is stable across re-sends).
pub async fn run_outbox_relay(store: AnyStore, sqs: aws_sdk_sqs::Client, queue_url: String) {
    loop {
        match relay_once(&store, &sqs, &queue_url).await {
            Ok(0) => tokio::time::sleep(Duration::from_secs(1)).await,
            Ok(n) => tracing::info!(published = n, "outbox relay"),
            Err(e) => {
                tracing::error!(error = %e, "outbox relay failed; retrying in 5s");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

/// One relay pass; returns how many messages were published.
///
/// # Errors
/// Store or SQS failures (nothing is marked published for the failed message).
pub async fn relay_once(
    store: &AnyStore,
    sqs: &aws_sdk_sqs::Client,
    queue_url: &str,
) -> Result<usize, String> {
    let pending = store.pending_outbox(100).await.map_err(|e| e.to_string())?;
    let mut published = Vec::with_capacity(pending.len());
    for message in &pending {
        let body = json!({
            "outbox_id": message.id,
            "aggregate": message.aggregate,
            "stream_id": message.stream_id,
            "version": message.version,
            "event_type": message.event_type,
            "payload": message.payload,
        });
        sqs.send_message()
            .queue_url(queue_url)
            .message_body(body.to_string())
            .send()
            .await
            .map_err(|e| {
                format!(
                    "sqs send_message: {}",
                    aws_sdk_sqs::error::DisplayErrorContext(e)
                )
            })?;
        published.push(message.id);
        store
            .mark_published(&[message.id])
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(published.len())
}
