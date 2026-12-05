//! Runs Pawtrace's processes: reads the event log after a checkpoint, asks every process what
//! each event should send, and executes those commands. The domain's processes are pure
//! functions; this loop is the only place they touch the store.
//!
//! Delivery is at least once (the checkpoint is written after a batch), so every command runs
//! with an idempotency key made from the process, the event id and the command's index. A
//! command sent twice runs once.

use std::time::Duration;

use serde_json::Value;
use triad_core::blocks::{CommandIntent, Process};
use triad_core::{Aggregate, Ctx};
use triad_http::Shared;
use triad_runtime::{ExecuteOptions, LogRecord, Store};
use triad_web::Shutdown;

use pawtrace::{cart, customer, follow_up, order, payment, product, purchase_order, supplier};

/// The checkpoint name in the store.
pub const CHECKPOINT: &str = "pawtrace.processes";

/// Records read per pass.
const BATCH: u32 = 200;

/// How long to sleep when the store cannot notify.
const POLL_EVERY: Duration = Duration::from_millis(250);

/// Runs until `shutdown` fires.
pub async fn run<S: Store + 'static>(runtime: Shared<S>, shutdown: Shutdown) {
    let processes = pawtrace::processes::all();
    let mut changes = runtime.store().changes();
    loop {
        if shutdown.is_triggered() {
            return;
        }
        match step(&runtime, &processes, &now_ms).await {
            Ok(n) if n > 0 => continue,
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "process driver could not read the log; retrying"),
        }
        let wait = async {
            match changes.as_mut() {
                Some(rx) => {
                    let _ = tokio::time::timeout(Duration::from_secs(5), rx.changed()).await;
                }
                None => tokio::time::sleep(POLL_EVERY).await,
            }
        };
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = wait => {}
        }
    }
}

/// One pass: reacts to up to [`BATCH`] new records and moves the checkpoint. Returns how many
/// records it read.
///
/// # Errors
/// The store could not be read or the checkpoint could not be written.
pub async fn step<S: Store + 'static>(
    runtime: &Shared<S>,
    processes: &[Process],
    clock: &(dyn Fn() -> i64 + Send + Sync),
) -> Result<usize, triad_runtime::StoreError> {
    let store = runtime.store();
    let after = store.read_checkpoint(CHECKPOINT).await?;
    let records = store.read_all(after, BATCH).await?;
    let Some(last) = records.last().map(|r| r.position) else {
        return Ok(0);
    };
    // region: tour-driver
    for record in &records {
        for process in processes {
            let intents = process.react(&record.aggregate, &record.stream_id, &record.payload);
            for (index, intent) in intents.into_iter().enumerate() {
                let key = format!("{}:{}:{index}", process.name(), record.event_id);
                dispatch(runtime, process.name(), record, intent, key, clock()).await;
            }
        }
    }
    // endregion
    store.write_checkpoint(CHECKPOINT, last).await?;
    Ok(records.len())
}

/// Runs every pending process step until the log is quiet, with commands stamped by `clock`.
/// For seeding (a fixed clock) and tests ([`now_ms`]).
///
/// # Errors
/// As [`step`].
pub async fn settle<S: Store + 'static>(
    runtime: &Shared<S>,
    clock: &(dyn Fn() -> i64 + Send + Sync),
) -> Result<(), triad_runtime::StoreError> {
    let processes = pawtrace::processes::all();
    while step(runtime, &processes, clock).await? > 0 {}
    Ok(())
}

/// Milliseconds since the Unix epoch.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

async fn dispatch<S: Store + 'static>(
    runtime: &Shared<S>,
    process: &str,
    cause: &LogRecord,
    intent: CommandIntent,
    key: String,
    at_ms: i64,
) {
    let mut ctx = Ctx::new(at_ms);
    ctx.actor = Some(format!("process:{process}"));
    ctx.correlation_id.clone_from(&cause.meta.correlation_id);
    ctx.causation_id = Some(cause.event_id.clone());
    ctx.aggregate_id = Some(intent.id.clone());
    let result = match intent.aggregate {
        product::Product::NAME => exec::<product::Product, S>(runtime, &intent, &ctx, key).await,
        cart::Cart::NAME => exec::<cart::Cart, S>(runtime, &intent, &ctx, key).await,
        order::Order::NAME => exec::<order::Order, S>(runtime, &intent, &ctx, key).await,
        payment::Payment::NAME => exec::<payment::Payment, S>(runtime, &intent, &ctx, key).await,
        customer::Customer::NAME => {
            exec::<customer::Customer, S>(runtime, &intent, &ctx, key).await
        }
        follow_up::FollowUp::NAME => {
            exec::<follow_up::FollowUp, S>(runtime, &intent, &ctx, key).await
        }
        supplier::Supplier::NAME => {
            exec::<supplier::Supplier, S>(runtime, &intent, &ctx, key).await
        }
        purchase_order::PurchaseOrder::NAME => {
            exec::<purchase_order::PurchaseOrder, S>(runtime, &intent, &ctx, key).await
        }
        other => Err(format!("unknown aggregate {other}")),
    };
    if let Err(error) = result {
        // A refused command is an answer, not a failure: the process sent it, the aggregate
        // said no. Log it and move on.
        tracing::info!(process, aggregate = intent.aggregate, id = %intent.id, command = %intent.command_name(), %error, "process command refused");
    }
}

async fn exec<A, S>(
    runtime: &Shared<S>,
    intent: &CommandIntent,
    ctx: &Ctx,
    key: String,
) -> Result<(), String>
where
    A: Aggregate<Id = String>,
    S: Store + 'static,
{
    let command: A::Command = serde_json::from_value::<A::Command>(intent.command.clone())
        .map_err(|error| format!("{}: {error}", intent.command_name()))?;
    runtime
        .execute_with::<A>(&intent.id, &command, ctx, ExecuteOptions::idempotent(key))
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The command intents for one stored payload, for tests.
#[must_use]
pub fn intents_for(aggregate: &str, stream_id: &str, payload: &Value) -> Vec<CommandIntent> {
    pawtrace::processes::all()
        .iter()
        .flat_map(|p| p.react(aggregate, stream_id, payload))
        .collect()
}
