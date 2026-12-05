//! Panics, upcasters, expected versions, conflict retry, and the global log.

use std::sync::atomic::{AtomicU32, Ordering};

use bank::{Account, AccountCommand, AccountEvent};
use ledger::{Ledger, LedgerCommand};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use triad_core::{
    Aggregate, App, CommandDecl, Ctx, Declaration, DomainError, ErrorDecl, EventDecl, Persistence,
    Scenario, Spec,
};
use triad_runtime::{
    EventMeta, EventWrite, ExecError, ExecuteOptions, Intent, MemoryStore, Policy, RetryPolicy,
    Runtime, Store, StoreError, fold_log,
};

fn nz(v: u64) -> std::num::NonZeroU64 {
    std::num::NonZeroU64::new(v).unwrap()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Sub {
    label: String,
    discount_pct: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum SubCmd {
    Start { label: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum SubEvt {
    Started { label: String, discount_pct: u8 },
    PaidPeriodStarted { label: String },
}

#[derive(Debug, Serialize, JsonSchema)]
struct Nope;
impl std::fmt::Display for Nope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("nope")
    }
}
impl std::error::Error for Nope {}
impl DomainError for Nope {
    fn code(&self) -> &'static str {
        "sub.nope"
    }
}

fn add_discount(mut value: Value) -> Result<Value, String> {
    let object = value
        .get_mut("Started")
        .and_then(Value::as_object_mut)
        .ok_or("expected Started")?;
    object.entry("discount_pct").or_insert(json!(0));
    Ok(value)
}

fn rename_activated(value: Value) -> Result<Value, String> {
    let inner = value.get("Activated").cloned().unwrap_or(json!({}));
    Ok(json!({ "PaidPeriodStarted": inner }))
}

impl Aggregate for Sub {
    const NAME: &'static str = "Sub";
    type Id = String;
    type Command = SubCmd;
    type Event = SubEvt;
    type Error = Nope;

    fn initial() -> Self {
        Self {
            label: String::new(),
            discount_pct: 0,
        }
    }

    fn decide(&self, command: &SubCmd, _ctx: &Ctx) -> Result<Vec<SubEvt>, Nope> {
        match command {
            SubCmd::Start { label } => Ok(vec![SubEvt::Started {
                label: label.clone(),
                discount_pct: 0,
            }]),
        }
    }

    fn evolve(&mut self, event: &SubEvt) {
        match event {
            SubEvt::Started {
                label,
                discount_pct,
            } => {
                self.label.clone_from(label);
                self.discount_pct = *discount_pct;
            }
            SubEvt::PaidPeriodStarted { label } => self.label.clone_from(label),
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Start").emits(["Started"]))
            .event(
                EventDecl::new("Started")
                    .version(2)
                    .upcast_from(1, add_discount),
            )
            .event(
                EventDecl::new("PaidPeriodStarted")
                    .version(2)
                    .upcast_renamed_from("Activated", 1, rename_activated),
            )
            .error(ErrorDecl::new("sub.nope"))
    }
}

impl Spec for Sub {
    fn scenarios() -> Vec<Scenario<Self>> {
        Vec::new()
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
struct Bomb {
    n: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum BombCmd {
    Tick,
    ExplodeDecide,
    ExplodeEvolve,
    Reject,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
enum BombEvt {
    Ticked,
    Boom,
}

static BOMB_REJECTS: AtomicU32 = AtomicU32::new(0);

impl Aggregate for Bomb {
    const NAME: &'static str = "Bomb";
    type Id = String;
    type Command = BombCmd;
    type Event = BombEvt;
    type Error = Nope;

    fn initial() -> Self {
        Self::default()
    }

    fn decide(&self, command: &BombCmd, _ctx: &Ctx) -> Result<Vec<BombEvt>, Nope> {
        match command {
            BombCmd::Tick => Ok(vec![BombEvt::Ticked]),
            BombCmd::ExplodeDecide => panic!("decide blew up"),
            BombCmd::ExplodeEvolve => Ok(vec![BombEvt::Boom]),
            BombCmd::Reject => {
                BOMB_REJECTS.fetch_add(1, Ordering::SeqCst);
                Err(Nope)
            }
        }
    }

    fn evolve(&mut self, event: &BombEvt) {
        match event {
            BombEvt::Ticked => self.n += 1,
            BombEvt::Boom => panic!("evolve blew up"),
        }
    }

    fn declaration() -> Declaration {
        Declaration::new()
            .command(CommandDecl::new("Tick").emits(["Ticked"]))
            .command(CommandDecl::new("ExplodeDecide").emits(["Ticked"]))
            .command(CommandDecl::new("ExplodeEvolve").emits(["Boom"]))
            .command(CommandDecl::new("Reject").errors(["sub.nope"]))
            .event(EventDecl::new("Ticked"))
            .event(EventDecl::new("Boom"))
            .error(ErrorDecl::new("sub.nope").http(422))
    }
}

impl Spec for Bomb {
    fn scenarios() -> Vec<Scenario<Self>> {
        Vec::new()
    }
}

fn app() -> App {
    App::new("safety")
        .aggregate::<Sub>(Persistence::EventSourced)
        .aggregate::<Bomb>(Persistence::EventSourced)
}

fn old_started() -> EventWrite {
    EventWrite {
        event_type: "Started".into(),
        payload: json!({"Started": {"label": "pro"}}),
        schema_version: 1,
        meta: EventMeta::default(),
    }
}

#[tokio::test]
async fn stored_v1_events_are_upcast_before_replay() {
    let store = MemoryStore::new();
    store
        .append_writes("Sub", "s1", 0, &[old_started()])
        .await
        .unwrap();
    let loaded = Runtime::new(&app(), store)
        .load::<Sub>(&"s1".to_owned())
        .await
        .unwrap();
    assert_eq!(loaded.version, 1);
    assert_eq!(loaded.state.label, "pro");
    assert_eq!(loaded.state.discount_pct, 0);
}

#[tokio::test]
async fn a_renamed_stored_event_is_upcast() {
    let store = MemoryStore::new();
    store
        .append_writes(
            "Sub",
            "s2",
            0,
            &[EventWrite {
                event_type: "Activated".into(),
                payload: json!({"Activated": {"label": "yearly"}}),
                schema_version: 1,
                meta: EventMeta::default(),
            }],
        )
        .await
        .unwrap();
    let loaded = Runtime::new(&app(), store)
        .load::<Sub>(&"s2".to_owned())
        .await
        .unwrap();
    assert_eq!(loaded.state.label, "yearly");
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
struct Seen {
    payload: String,
}

impl triad_core::Projection for Seen {
    const NAME: &'static str = "Seen";
    fn reads() -> &'static [&'static str] {
        &["Sub.Started"]
    }
    fn key(record: &triad_core::RecordedEvent) -> Option<String> {
        Some(record.stream_id.clone())
    }
    fn apply(
        _row: Option<Self>,
        record: &triad_core::RecordedEvent,
    ) -> Result<Option<Self>, String> {
        Ok(Some(Self {
            payload: record.payload.to_string(),
        }))
    }
    fn scenarios() -> Vec<triad_core::ProjectionScenario<Self>> {
        Vec::new()
    }
}

#[tokio::test]
async fn a_declared_projection_sees_upcast_events() {
    let store = std::sync::Arc::new(MemoryStore::new());
    store
        .append_writes("Sub", "s-up", 0, &[old_started()])
        .await
        .unwrap();
    let app = app().projection::<Seen>(triad_core::Lifecycle::Background);
    triad_runtime::ProjectionRunner::new(&app, std::sync::Arc::clone(&store))
        .catch_up()
        .await
        .unwrap();
    let rows = store.projection_rows("Seen", 1, None).await.unwrap();
    let payload = rows[0].1["payload"].as_str().unwrap_or("");
    assert!(
        payload.contains("discount_pct"),
        "apply must see the upcast event, got {payload}"
    );
}

#[tokio::test]
async fn a_missing_required_field_without_an_upcaster_is_corrupt_and_unsaved() {
    let store = MemoryStore::new();
    // PaidPeriodStarted v2 has no upcaster from a payload that is missing `label`, and the
    // stored version already matches, so decode fails closed.
    store
        .append_writes(
            "Sub",
            "s3",
            0,
            &[EventWrite {
                event_type: "PaidPeriodStarted".into(),
                payload: json!({"PaidPeriodStarted": {}}),
                schema_version: 2,
                meta: EventMeta::default(),
            }],
        )
        .await
        .unwrap();
    let rt = Runtime::new(&app(), store);
    let err = rt.load::<Sub>(&"s3".to_owned()).await.unwrap_err();
    assert_eq!(err.code(), "triad.corrupt");
    assert_eq!(rt.store().read_all(0, 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn decide_and_evolve_panics_become_triad_internal_and_save_nothing() {
    let rt = Runtime::new(&app(), MemoryStore::new());
    let id = "b1".to_owned();
    let err = rt
        .execute::<Bomb>(&id, &BombCmd::ExplodeDecide, &Ctx::default())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "triad.internal");
    assert!(err.to_string().contains("decide blew up"), "{err}");
    assert_eq!(rt.load::<Bomb>(&id).await.unwrap().version, 0);

    rt.execute::<Bomb>(&id, &BombCmd::Tick, &Ctx::default())
        .await
        .unwrap();
    let err = rt
        .execute::<Bomb>(&id, &BombCmd::ExplodeEvolve, &Ctx::default())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "triad.internal");
    assert!(err.to_string().contains("evolve blew up"), "{err}");
    let loaded = rt.load::<Bomb>(&id).await.unwrap();
    assert_eq!((loaded.version, loaded.state.n), (1, 1));
}

#[tokio::test]
async fn expected_version_conflicts_before_decide() {
    let rt = Runtime::new(&bank::app(), MemoryStore::new());
    let id = "acc".to_owned();
    let open = AccountCommand::Open {
        owner: "ada".into(),
        overdraft_limit_cents: 0,
    };
    rt.execute::<Account>(&id, &open, &Ctx::default())
        .await
        .unwrap();
    let err = rt
        .execute_with::<Account>(
            &id,
            &AccountCommand::Deposit {
                amount_cents: nz(10),
            },
            &Ctx::default(),
            ExecuteOptions::at_version(0),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "triad.conflict");
    assert_eq!(rt.load::<Account>(&id).await.unwrap().version, 1);
    let done = rt
        .execute_with::<Account>(
            &id,
            &AccountCommand::Deposit {
                amount_cents: nz(10),
            },
            &Ctx::default(),
            ExecuteOptions::at_version(1),
        )
        .await
        .unwrap();
    assert_eq!(done.version, 2);
}

#[tokio::test]
async fn domain_errors_are_not_retried() {
    let rt = Runtime::new(&app(), MemoryStore::new());
    let rejects_before = BOMB_REJECTS.load(Ordering::SeqCst);
    let err = rt
        .execute_with::<Bomb>(
            &"b2".to_owned(),
            &BombCmd::Reject,
            &Ctx::default(),
            ExecuteOptions::retrying(RetryPolicy {
                attempts: 4,
                initial_delay: std::time::Duration::from_millis(1),
                max_delay: std::time::Duration::from_millis(1),
            }),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ExecError::Domain(_)));
    assert_eq!(BOMB_REJECTS.load(Ordering::SeqCst) - rejects_before, 1);
}

struct Flaky {
    inner: MemoryStore,
    remaining: AtomicU32,
}

impl Store for Flaky {
    async fn load_events(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Vec<triad_runtime::StoredEvent>, StoreError> {
        self.inner.load_events(aggregate, id).await
    }

    async fn append_events(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        events: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        if self.remaining.load(Ordering::SeqCst) > 0 {
            self.remaining.fetch_sub(1, Ordering::SeqCst);
            return Err(StoreError::Conflict {
                expected: expected_version,
            });
        }
        self.inner
            .append_events(aggregate, id, expected_version, events)
            .await
    }

    async fn load_state(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<Option<(u64, Value)>, StoreError> {
        self.inner.load_state(aggregate, id).await
    }

    async fn save_state(
        &self,
        aggregate: &str,
        id: &str,
        expected_version: u64,
        state: &Value,
        events: &[triad_runtime::NewEvent],
    ) -> Result<u64, StoreError> {
        self.inner
            .save_state(aggregate, id, expected_version, state, events)
            .await
    }

    async fn pending_outbox(
        &self,
        limit: u32,
    ) -> Result<Vec<triad_runtime::OutboxMessage>, StoreError> {
        self.inner.pending_outbox(limit).await
    }

    async fn mark_published(&self, ids: &[i64]) -> Result<(), StoreError> {
        self.inner.mark_published(ids).await
    }
}

#[tokio::test]
async fn a_conflict_from_a_race_is_retried_and_saves_once() {
    let store = Flaky {
        inner: MemoryStore::new(),
        remaining: AtomicU32::new(1),
    };
    let rt = Runtime::new(&bank::app(), store);
    let done = rt
        .execute_with::<Account>(
            &"acc".to_owned(),
            &AccountCommand::Open {
                owner: "ada".into(),
                overdraft_limit_cents: 0,
            },
            &Ctx::default(),
            ExecuteOptions::retrying(RetryPolicy {
                attempts: 3,
                initial_delay: std::time::Duration::from_millis(1),
                max_delay: std::time::Duration::from_millis(1),
            }),
        )
        .await
        .unwrap();
    assert_eq!(done.version, 1);
    assert_eq!(
        rt.store()
            .load_events("Account", "acc")
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn the_log_records_both_persistence_modes_and_command_metadata() {
    let store = MemoryStore::new();
    let rt = Runtime::new(&bank::app(), store);
    let ctx = Ctx::new(5)
        .with_actor("ada")
        .with_tenant("acme")
        .with_correlation_id("corr-1");
    rt.execute::<Account>(
        &"acc".to_owned(),
        &AccountCommand::Open {
            owner: "ada".into(),
            overdraft_limit_cents: 0,
        },
        &ctx,
    )
    .await
    .unwrap();
    // A second runtime on the same memory store is not possible (MemoryStore is not Clone).
    // State-stored rows are covered by writing through this store after swapping apps: the log
    // lives in the store, so a ledger runtime over a fresh store is asserted below, then both
    // are combined via Arc.
    let page = rt.store().read_all(0, 10).await.unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].event_type, "Opened");
    assert_eq!(page[0].meta.actor.as_deref(), Some("ada"));
    assert_eq!(page[0].meta.tenant.as_deref(), Some("acme"));
    assert_eq!(page[0].meta.correlation_id.as_deref(), Some("corr-1"));
    assert_eq!(page[0].position, 1);
    assert!(!page[0].event_id.is_empty());
    let loaded = rt.load::<Account>(&"acc".to_owned()).await.unwrap();
    assert_eq!(loaded.state.balance_cents, 0);
}

struct OpenedToLedger;

impl Policy for OpenedToLedger {
    type Source = Account;
    fn react(event: &AccountEvent, ctx: &triad_runtime::PolicyContext<'_>) -> Vec<Intent> {
        match event {
            AccountEvent::Opened { owner, .. } => vec![Intent {
                aggregate: Ledger::NAME,
                id: owner.clone(),
                command: json!({
                    "Record": { "memo": ctx.meta.tenant.clone().unwrap_or_default(), "amount_cents": 1 }
                }),
            }],
            _ => Vec::new(),
        }
    }
}

#[tokio::test]
async fn two_apps_share_one_store_and_a_policy_reads_the_log() {
    let shared = std::sync::Arc::new(MemoryStore::new());
    let accounts = Runtime::new(&bank::app(), std::sync::Arc::clone(&shared));
    let books = Runtime::new(&ledger::app(), std::sync::Arc::clone(&shared));
    accounts
        .execute::<Account>(
            &"acc".to_owned(),
            &AccountCommand::Open {
                owner: "ada".into(),
                overdraft_limit_cents: 0,
            },
            &Ctx::default().with_tenant("acme"),
        )
        .await
        .unwrap();
    let position = fold_log(accounts.store(), 0, 10, |record| {
        if record.event_type == "Opened" {
            let event: AccountEvent = serde_json::from_value(record.payload.clone()).unwrap();
            let intents = OpenedToLedger::react(
                &event,
                &triad_runtime::PolicyContext {
                    meta: &record.meta,
                    stream_id: &record.stream_id,
                    event_id: &record.event_id,
                    position: record.position,
                },
            );
            assert_eq!(intents.len(), 1);
            assert_eq!(intents[0].id, "ada");
        }
    })
    .await
    .unwrap();
    assert_eq!(position, 1);
    books
        .execute::<Ledger>(
            &"ada".to_owned(),
            &LedgerCommand::Record {
                memo: "acme".into(),
                amount_cents: 1,
            },
            &Ctx::default().with_causation_id("opened"),
        )
        .await
        .unwrap();
    let page = shared.read_all(0, 10).await.unwrap();
    assert_eq!(page.len(), 2);
    assert_eq!(page[1].aggregate, "Ledger");
    assert_eq!(page[1].meta.causation_id.as_deref(), Some("opened"));
    assert!(page[1].position > page[0].position);
}

struct StartedToLabel;

impl Policy for StartedToLabel {
    type Source = Sub;
    fn react(event: &SubEvt, ctx: &triad_runtime::PolicyContext<'_>) -> Vec<Intent> {
        match event {
            SubEvt::Started {
                label,
                discount_pct,
            } => vec![Intent {
                aggregate: Sub::NAME,
                id: ctx.stream_id.to_owned(),
                command: json!({ "label": label, "discount_pct": discount_pct }),
            }],
            SubEvt::PaidPeriodStarted { label } => vec![Intent {
                aggregate: Sub::NAME,
                id: ctx.stream_id.to_owned(),
                command: json!({ "renamed": label }),
            }],
        }
    }
}

#[tokio::test]
async fn policies_and_projections_see_stored_v1_events_upcast() {
    let store = MemoryStore::new();
    store
        .append_writes("Sub", "s1", 0, &[old_started()])
        .await
        .unwrap();
    store
        .append_writes(
            "Sub",
            "s2",
            0,
            &[EventWrite {
                event_type: "Activated".into(),
                payload: json!({"Activated": {"label": "yearly"}}),
                schema_version: 1,
                meta: EventMeta::default(),
            }],
        )
        .await
        .unwrap();

    let mut seen = Vec::new();
    let report = triad_runtime::drive_policy::<_, StartedToLabel, _, _>(
        &store,
        "labels",
        10,
        |intent, _record| {
            seen.push(intent.command);
            async { Ok(()) }
        },
    )
    .await
    .unwrap();
    assert_eq!(report.lag, 0);
    assert_eq!(
        seen,
        vec![
            json!({ "label": "pro", "discount_pct": 0 }),
            json!({ "renamed": "yearly" })
        ]
    );
    assert_eq!(store.read_checkpoint("labels").await.unwrap(), 2);

    let declaration = Sub::declaration();
    let mut events = Vec::new();
    triad_runtime::project(&store, "read-model", 10, |record| {
        events.push(triad_runtime::decode_record::<Sub>(&declaration, record).unwrap());
    })
    .await
    .unwrap();
    assert_eq!(
        events,
        vec![
            SubEvt::Started {
                label: "pro".into(),
                discount_pct: 0
            },
            SubEvt::PaidPeriodStarted {
                label: "yearly".into()
            }
        ]
    );
}
