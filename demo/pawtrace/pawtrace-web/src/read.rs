//! Reading the model: a query's result, typed.

use serde::de::DeserializeOwned;
use serde_json::Value;
use triad_http::Shared;
use triad_runtime::Store;

/// A live query's value, typed; `None` when there is none or it does not fit `T`.
#[must_use]
pub fn parse<T: DeserializeOwned>(value: Option<Value>) -> Option<T> {
    value.and_then(|v| serde_json::from_value(v).ok())
}

/// Runs a query and types its result; `None` when it fails (logged) or does not fit `T`.
pub async fn query<T: DeserializeOwned, S: Store + 'static>(
    runtime: &Shared<S>,
    name: &str,
    params: Value,
) -> Option<T> {
    match runtime.query(name, &params).await {
        Ok(value) => serde_json::from_value(value)
            .map_err(|e| tracing::warn!(query = name, %e, "query result did not parse"))
            .ok(),
        Err(e) => {
            tracing::debug!(query = name, %e, "query found nothing");
            None
        }
    }
}

/// How long [`query_fresh`] waits for a projection to catch up with a write.
pub const FRESH_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

/// Like [`query`], for a page opened right after the command that wrote its row. With a
/// database the projection runner commits a moment after the command, so the row can be
/// missing. When `written` says the aggregate exists, this re-runs the query each time the
/// store reports a change, for up to [`FRESH_WITHIN`], before it gives up.
pub async fn query_fresh<T: DeserializeOwned, S: Store + 'static>(
    runtime: &Shared<S>,
    name: &str,
    params: Value,
    written: bool,
) -> Option<T> {
    if let Some(row) = query(runtime, name, params.clone()).await {
        return Some(row);
    }
    if !written {
        return None;
    }
    let deadline = tokio::time::Instant::now() + FRESH_WITHIN;
    let mut changes = runtime.store().changes();
    loop {
        let woke = match changes.as_mut() {
            Some(rx) => tokio::time::timeout_at(deadline, rx.changed())
                .await
                .is_ok_and(|r| r.is_ok()),
            None => {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                tokio::time::Instant::now() < deadline
            }
        };
        if let Some(row) = query(runtime, name, params.clone()).await {
            return Some(row);
        }
        if !woke {
            return None;
        }
    }
}
