//! Runs Pawtrace's processes: reads the event log after a checkpoint, asks every process what
//! each event should send, and executes those commands. The domain's processes are pure
//! functions; this loop is the only place they touch the store.
//!
//! Delivery is at least once (the checkpoint is written after a batch), so every command runs
//! with an idempotency key made from the process, the event id and the command's index. A
//! command sent twice runs once.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::Value;
use triad_core::blocks::{CommandIntent, Process};
use triad_core::{Aggregate, Ctx};
use triad_http::Shared;
use triad_runtime::{ExecuteOptions, LogRecord, Store};
use triad_web::Shutdown;

use crate::accounts::Accounts;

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

/// Open payment ids this process has already seen, and how far along the log that scan got.
///
/// `settle_due` updates it from new records instead of rereading the log from position 0.
#[derive(Debug, Default)]
pub struct PaymentWatch {
    after: u64,
    open: BTreeSet<String>,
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
    let mut payments = PaymentWatch::default();
    // Starts at 0 in this process. `pawtrace.processes` is already past older events after a
    // restart, and a staff role must still be read from those events.
    let mut roles = StaffRoleWatch::default();
    loop {
        if shutdown.is_triggered() {
            return;
        }
        let config = payment_config();
        let stepped = step(&runtime, &processes, &now_ms).await;
        let settled = settle_due(&runtime, &now_ms, &config, &mut payments).await;
        let synced = sync_staff_roles(&runtime, Accounts::shared(), &mut roles).await;
        match (stepped, settled, synced) {
            (Ok(n), Ok(p), Ok(r)) if n > 0 || p > 0 || r > 0 => continue,
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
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
    let mut payments = PaymentWatch::default();
    let mut roles = StaffRoleWatch::default();
    loop {
        let stepped = step(runtime, &processes, clock).await?;
        let settled = settle_due(runtime, clock, &config, &mut payments).await?;
        let synced = sync_staff_roles(runtime, Accounts::shared(), &mut roles).await?;
        if stepped == 0 && settled == 0 && synced == 0 {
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
    watch: &mut PaymentWatch,
) -> Result<usize, triad_runtime::StoreError> {
    loop {
        let records = runtime.store().read_all(watch.after, BATCH).await?;
        let Some(last) = records.last().map(|record| record.position) else {
            break;
        };
        for record in &records {
            watch.note(record);
        }
        watch.after = last;
        if records.len() < usize::try_from(BATCH).unwrap_or(usize::MAX) {
            break;
        }
    }
    let now = clock();
    let mut settled = 0;
    let open = watch.open.clone();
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

impl PaymentWatch {
    fn note(&mut self, record: &LogRecord) {
        if record.aggregate != payment::Payment::NAME {
            return;
        }
        match record.event_type.as_str() {
            "Requested" => {
                self.open.insert(record.stream_id.clone());
            }
            "Approved" | "Declined" | "TimedOut" => {
                self.open.remove(&record.stream_id);
            }
            _ => {}
        }
    }
}

/// How far this process has read staff roles. It is not [`CHECKPOINT`]: that cursor is already
/// past a `RoleChanged` from a previous process, and the credential map was just reseeded.
#[derive(Debug, Default)]
pub struct StaffRoleWatch {
    after: u64,
}

/// Applies `RoleChanged` from records after `watch`, which starts at 0 in a new process.
///
/// # Errors
/// The store could not be read.
pub async fn sync_staff_roles<S: Store + 'static>(
    runtime: &Shared<S>,
    accounts: &Accounts,
    watch: &mut StaffRoleWatch,
) -> Result<usize, triad_runtime::StoreError> {
    let mut applied = 0;
    loop {
        let records = runtime.store().read_all(watch.after, BATCH).await?;
        let Some(last) = records.last().map(|record| record.position) else {
            break;
        };
        for record in &records {
            if apply_staff_event(accounts, record) {
                applied += 1;
            }
        }
        watch.after = last;
        if records.len() < usize::try_from(BATCH).unwrap_or(usize::MAX) {
            break;
        }
    }
    Ok(applied)
}

/// A `Staff.RoleChanged` event updates the credential and every open session for that person.
/// Returns whether this record was a role change.
fn apply_staff_event(accounts: &Accounts, record: &LogRecord) -> bool {
    if record.aggregate != pawtrace::staff::Staff::NAME || record.event_type != "RoleChanged" {
        return false;
    }
    let Some(role) = record
        .payload
        .get("RoleChanged")
        .and_then(|body| body.get("role"))
        .and_then(Value::as_str)
    else {
        return false;
    };
    accounts.set_staff_role_by_id(&record.stream_id, role);
    true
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use triad_core::Ctx;
    use triad_runtime::{EventMeta, MemoryStore, Runtime};

    use super::*;
    use pawtrace::payment::{Payment, PaymentCommand, Request};

    fn config() -> PaymentConfig {
        PaymentConfig {
            delay_ms: 1_500,
            timeout_ms: 30_000,
            decline_rate_bps: 0,
        }
    }

    fn role_changed(stream_id: &str, role: &str) -> LogRecord {
        LogRecord {
            position: 1,
            event_id: "evt-role".into(),
            aggregate: pawtrace::staff::Staff::NAME.into(),
            stream_id: stream_id.into(),
            stream_version: 2,
            schema_version: 1,
            event_type: "RoleChanged".into(),
            payload: serde_json::json!({
                "RoleChanged": { "role": role, "previous": "support", "at_ms": 1 }
            }),
            meta: EventMeta::default(),
            recorded_at_ms: 1,
        }
    }

    #[test]
    fn a_role_changed_event_refreshes_that_staff_session() {
        let accounts = Accounts::new();
        accounts.seed_demo_credentials();
        let jules = accounts
            .check_staff("jules@pawtrace.demo", "demo-support")
            .expect("seeded");
        let token = accounts.open_admin(&jules);
        apply_staff_event(&accounts, &role_changed("staff_jules", "ops"));
        assert_eq!(accounts.admin(&token).expect("session").role, "ops");
    }

    #[tokio::test]
    async fn settle_due_keeps_open_payments_instead_of_rereading_the_log() {
        let store = Arc::new(MemoryStore::new());
        let runtime = Arc::new(Runtime::new(&pawtrace::app(), Arc::clone(&store)));
        let mut ctx = Ctx::new(1_000);
        ctx.actor = Some("test".into());
        let id = "pay_1".to_owned();
        runtime
            .execute::<Payment>(
                &id,
                &PaymentCommand::Request(Request {
                    amount_cents: 1_000,
                    card_last4: "4242".into(),
                }),
                &ctx,
            )
            .await
            .expect("request");
        let mut watch = PaymentWatch::default();
        let early = settle_due(&runtime, &|| 1_000, &config(), &mut watch)
            .await
            .expect("scan");
        assert_eq!(early, 0);
        assert!(watch.after > 0);
        assert!(watch.open.contains("pay_1"));
        let checkpoint = watch.after;

        watch.open.clear();
        let rescanned = settle_due(&runtime, &|| 3_000, &config(), &mut watch)
            .await
            .expect("no rescan");
        assert_eq!(
            rescanned, 0,
            "events before the checkpoint are not read again"
        );
        assert_eq!(watch.after, checkpoint);

        watch.open.insert("pay_1".into());
        let settled = settle_due(&runtime, &|| 3_000, &config(), &mut watch)
            .await
            .expect("settle");
        assert_eq!(settled, 1);
        let loaded = runtime.load::<Payment>(&id).await.expect("payment");
        assert_eq!(
            loaded.state.status,
            pawtrace::payment::PaymentStatus::Approved
        );
    }
}
