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

use pawtrace::{
    cart, customer, follow_up, order, payment, product, purchase_order, staff, supplier,
};

/// The checkpoint name in the store.
pub const CHECKPOINT: &str = "pawtrace.processes";

/// Records read per pass.
const BATCH: u32 = 200;

/// How long to sleep when the store cannot notify.
const POLL_EVERY: Duration = Duration::from_millis(250);

/// Delay, timeout and decline rate for the fake card provider.
///
/// `PAWTRACE_PAYMENT_DELAY_MS` (default 1500), `PAWTRACE_PAYMENT_TIMEOUT_MS` (default 20000)
/// and `PAWTRACE_PAYMENT_DECLINE_BPS` (default 0, so only the 0002 card declines).
#[derive(Clone, Copy, Debug)]
pub struct PaymentConfig {
    /// Milliseconds after the request before a normal card is decided.
    pub delay_ms: u64,
    /// Milliseconds after the request before an unanswered charge times out.
    pub timeout_ms: u64,
    /// Decline rate for cards other than 4242, 0002 and 0003, in basis points.
    pub decline_rate_bps: u32,
}

/// The provider settings from the environment.
#[must_use]
pub fn payment_config() -> PaymentConfig {
    PaymentConfig {
        delay_ms: env_u64("PAWTRACE_PAYMENT_DELAY_MS", 1_500),
        timeout_ms: env_u64("PAWTRACE_PAYMENT_TIMEOUT_MS", 20_000),
        decline_rate_bps: u32::try_from(env_u64("PAWTRACE_PAYMENT_DECLINE_BPS", 0)).unwrap_or(0),
    }
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// Runs until `shutdown` fires.
pub async fn run<S: Store + 'static>(runtime: Shared<S>, shutdown: Shutdown) {
    let processes = pawtrace::processes::all();
    let mut changes = runtime.store().changes();
    loop {
        if shutdown.is_triggered() {
            return;
        }
        let config = payment_config();
        let stepped = step(&runtime, &processes, &now_ms).await;
        let settled = settle_due(&runtime, &now_ms, &config).await;
        match (stepped, settled) {
            (Ok(n), Ok(p)) if n > 0 || p > 0 => continue,
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(%error, "process driver could not read the log; retrying")
            }
            _ => {}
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
    let config = payment_config();
    loop {
        let stepped = step(runtime, &processes, clock).await?;
        let settled = settle_due(runtime, clock, &config).await?;
        if stepped == 0 && settled == 0 {
            break;
        }
    }
    Ok(())
}

/// Sends `Settle` for every payment whose delay or timeout has elapsed at `clock`.
///
/// The decision is the domain's [`pawtrace::payment::settlement`]; this loop only chooses when
/// to ask. Tests pass a fixed clock, so nothing sleeps.
///
/// # Errors
/// The store could not be read.
pub async fn settle_due<S: Store + 'static>(
    runtime: &Shared<S>,
    clock: &(dyn Fn() -> i64 + Send + Sync),
    config: &PaymentConfig,
) -> Result<usize, triad_runtime::StoreError> {
    let mut open = std::collections::BTreeSet::new();
    let mut after = 0;
    loop {
        let records = runtime.store().read_all(after, BATCH).await?;
        let Some(last) = records.last().map(|record| record.position) else {
            break;
        };
        for record in &records {
            if record.aggregate != payment::Payment::NAME {
                continue;
            }
            match record.event_type.as_str() {
                "Requested" => {
                    open.insert(record.stream_id.clone());
                }
                "Approved" | "Declined" | "TimedOut" => {
                    open.remove(&record.stream_id);
                }
                _ => {}
            }
        }
        after = last;
        if records.len() < usize::try_from(BATCH).unwrap_or(usize::MAX) {
            break;
        }
    }
    let now = clock();
    let mut settled = 0;
    for id in open {
        let Ok(loaded) = runtime.load::<payment::Payment>(&id).await else {
            continue;
        };
        if loaded.state.status != payment::PaymentStatus::Requested {
            continue;
        }
        if matches!(
            payment::settlement(
                &loaded.state.card_last4,
                loaded.state.requested_at,
                now,
                config.delay_ms,
                config.timeout_ms,
                config.decline_rate_bps,
            ),
            payment::Settlement::NotReady
        ) {
            continue;
        }
        let command = payment::PaymentCommand::Settle(payment::Settle {
            delay_ms: config.delay_ms,
            timeout_ms: config.timeout_ms,
            decline_rate_bps: config.decline_rate_bps,
        });
        let mut ctx = Ctx::new(now);
        ctx.actor = Some("process:payment".into());
        ctx.tenant = Some("process".into());
        let key = format!("payment:{id}:{}", loaded.state.requested_at);
        if runtime
            .execute_with::<payment::Payment>(
                &id,
                &command,
                &ctx,
                triad_runtime::ExecuteOptions::idempotent(key),
            )
            .await
            .is_ok()
        {
            settled += 1;
        }
    }
    Ok(settled)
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
    ctx.tenant = Some("process".into());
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
        staff::Staff::NAME => exec::<staff::Staff, S>(runtime, &intent, &ctx, key).await,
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
