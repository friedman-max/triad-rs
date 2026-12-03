//! Stateless policies, and folding the global log into a projection.
//!
//! A process manager that must remember something (a dunning cycle, a saga step) is an aggregate:
//! its `decide` is idempotent, and something outside the aggregate reads [`LogRecord`]s and
//! sends it commands. A stateless reaction is a [`Policy`]: one event in, zero or more
//! [`Intent`]s the caller executes. Neither kind runs inside [`Runtime::execute`](crate::Runtime::execute);
//! the caller owns the loop, which keeps the domain free of hidden dispatch.
//!
//! Idempotency that has to be exactly-once with the command belongs in `decide` (the command
//! carries the key, the state remembers it). An HTTP `Idempotency-Key` checked in a side table
//! is not transactional with the event write; there is no store hook for that yet.

use serde_json::Value;
use triad_core::Aggregate;

use crate::store::{EventMeta, LogRecord, Store, StoreError};

/// A command a policy wants the caller to run against some aggregate.
#[derive(Clone, Debug, PartialEq)]
pub struct Intent {
    /// Aggregate name (`Account`, not a type).
    pub aggregate: &'static str,
    /// Target instance id.
    pub id: String,
    /// Command JSON in serde's external tagging, ready for the caller to deserialize.
    pub command: Value,
}

/// A pure reaction from one aggregate's events to commands.
///
/// The caller deserializes each [`LogRecord`], calls `react`, and executes the intents.
/// Keeping that loop outside the runtime means a policy cannot hide a write inside `decide`.
pub trait Policy {
    /// Aggregate whose events this policy handles.
    type Source: Aggregate;

    /// Commands to run because `event` happened. Empty when the event is irrelevant.
    fn react(event: &<Self::Source as Aggregate>::Event, meta: &EventMeta) -> Vec<Intent>;
}

/// Reads one page of the global log and folds it into `apply`.
///
/// Returns the position to pass as `after` on the next call (unchanged when the page is empty).
///
/// # Errors
/// Store failures, including a store that does not implement [`Store::read_all`].
pub async fn fold_log<S, F>(
    store: &S,
    after_position: u64,
    limit: u32,
    mut apply: F,
) -> Result<u64, StoreError>
where
    S: Store,
    F: FnMut(&LogRecord),
{
    let records = store.read_all(after_position, limit).await?;
    let mut position = after_position;
    for record in &records {
        apply(record);
        position = record.position;
    }
    Ok(position)
}
