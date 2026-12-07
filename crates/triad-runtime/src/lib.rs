#![doc = include_str!("../README.md")]
//!
//! `triad-runtime`: runs commands against stored aggregates.
//!
//! The domain stays pure (`triad-core`); this crate adds the boring, async part:
//! load → `decide` → check the result against the declaration → append/save atomically.
//!
//! * [`Store`] — the persistence port (event streams, state rows and an outbox).
//! * [`MemoryStore`] — an in-process implementation for tests and local runs.
//! * [`Runtime`] — executes commands for any aggregate registered in an [`App`](triad_core::App).
//!
//! Persistence (event-sourced vs state-stored) and the allowed events/errors come from the
//! registry's catalog, so a command can never write something the model does not declare
//! (fail closed with [`ExecError::UndeclaredBehaviour`]).
//!
//! # Example
//!
//! ```
//! use std::num::NonZeroU64;
//!
//! use bank::{Account, AccountCommand};
//! use triad_core::Ctx;
//! use triad_runtime::{ExecError, MemoryStore, Runtime};
//!
//! # tokio::runtime::Runtime::new().unwrap().block_on(async {
//! // Swap MemoryStore for triad_store_postgres::PostgresStore; nothing else changes.
//! let runtime = Runtime::new(&bank::app(), MemoryStore::new()).with_state_cache(10_000);
//! let id = "acc-1".to_owned();
//! let cents = |n| NonZeroU64::new(n).unwrap();
//! let ctx = Ctx::new(1_700_000_000_000).with_actor("ada");
//!
//! let open = AccountCommand::Open { owner: "ada".into(), overdraft_limit_cents: 0 };
//! runtime.execute::<Account>(&id, &open, &ctx).await?;
//! let done = runtime
//!     .execute::<Account>(&id, &AccountCommand::Deposit { amount_cents: cents(500) }, &ctx)
//!     .await?;
//! assert_eq!((done.version, done.state.balance_cents), (2, 500));
//!
//! // A domain rejection is a typed error with the declared code (and HTTP status, in triad-http).
//! let too_much = AccountCommand::Withdraw { amount_cents: cents(9_999) };
//! let error = runtime.execute::<Account>(&id, &too_much, &ctx).await.unwrap_err();
//! assert!(matches!(error, ExecError::Domain(_)));
//! assert_eq!(error.code(), "account.insufficient_funds");
//! # Ok::<(), ExecError<bank::AccountError>>(())
//! # }).unwrap();
//! ```

mod cache;
mod follow;
mod memory;
mod policy;
mod projection;
mod read;
mod runtime;
mod store;

pub use follow::{
    DriveError, FollowReport, decode_record, drive_policy, fire_due, project, reset_projection,
    schedule,
};
pub use memory::MemoryStore;
pub use policy::{Intent, Policy, PolicyContext, fold_log};
pub use projection::{
    AsideEvent, AsideStatus, PrepareOutcome, ProjectionCommit, ProjectionError, ProjectionMeta,
    ProjectionRunner, ProjectionView, QueryExecError, StepReport, TableMigrate, execute_query,
    migration_sql, older_versions,
};
pub use read::{
    LogBucket, LogFacets, LogFilter, LogHistogram, PAGE_CAP, ProjectionRowsQuery, StreamQuery,
    StreamSummary, histogram, like_contains, page_limit,
};
pub use runtime::{
    ExecError, ExecuteOptions, Executed, Loaded, RetryPolicy, Runtime, StateAt, StateAtError,
};
pub use store::{
    ApplyOutcome, CachedCommand, DueTimer, EnrichedEvent, EventMeta, EventWrite, IdempotencyWrite,
    LogRecord, NewEvent, NewTimer, OutboxMessage, Store, StoreError, StoredEvent, new_event_id,
};
