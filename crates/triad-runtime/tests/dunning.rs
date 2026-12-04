//! A dunning saga: policies dispatch commands, and a timer ends the trial on an injected clock.

use std::collections::BTreeSet;

use dunning::{Dunning, DunningCommand, Subscription, SubscriptionCommand, SubscriptionEvent};
use triad_core::{Aggregate, Ctx};
use triad_runtime::{
    ExecuteOptions, FollowReport, Intent, LogRecord, MemoryStore, NewTimer, Policy, PolicyContext,
    Runtime, drive_policy, fire_due, project, reset_projection, schedule,
};

struct FailuresToDunning;

impl Policy for FailuresToDunning {
    type Source = Subscription;
    fn react(event: &SubscriptionEvent, ctx: &PolicyContext<'_>) -> Vec<Intent> {
        match event {
            SubscriptionEvent::PaymentFailed { payment_id } => vec![Intent {
                aggregate: Dunning::NAME,
                id: ctx.stream_id.to_owned(),
                command: serde_json::json!({ "NoteFailure": { "payment_id": payment_id } }),
            }],
            _ => Vec::new(),
        }
    }
}

struct EscalationToSuspend;

impl Policy for EscalationToSuspend {
    type Source = Dunning;
    fn react(event: &dunning::DunningEvent, ctx: &PolicyContext<'_>) -> Vec<Intent> {
        match event {
            dunning::DunningEvent::Escalated => vec![Intent {
                aggregate: Subscription::NAME,
                id: ctx.stream_id.to_owned(),
                command: serde_json::json!("Suspend"),
            }],
            _ => Vec::new(),
        }
    }
}

async fn drain_failures(rt: &Runtime<MemoryStore>) -> FollowReport {
    let mut last = FollowReport {
        position: 0,
        head: 0,
        lag: 1,
        applied: 0,
    };
    for _ in 0..6 {
        last = drive_policy::<_, FailuresToDunning, _, _>(
            rt.store(),
            "failures",
            50,
            |intent, record| {
                let causation = record.event_id.clone();
                async move { dispatch(rt, intent, &causation).await }
            },
        )
        .await
        .unwrap();
        if last.lag == 0 {
            break;
        }
    }
    last
}

async fn drain_suspend(rt: &Runtime<MemoryStore>) -> FollowReport {
    let mut last = FollowReport {
        position: 0,
        head: 0,
        lag: 1,
        applied: 0,
    };
    for _ in 0..6 {
        last = drive_policy::<_, EscalationToSuspend, _, _>(
            rt.store(),
            "suspend",
            50,
            |intent, record| {
                let causation = record.event_id.clone();
                async move { dispatch(rt, intent, &causation).await }
            },
        )
        .await
        .unwrap();
        if last.lag == 0 {
            break;
        }
    }
    last
}

async fn dispatch(
    rt: &Runtime<MemoryStore>,
    intent: Intent,
    causation: &str,
) -> Result<(), String> {
    let ctx = Ctx::new(0).with_causation_id(causation);
    let options = ExecuteOptions::idempotent(format!("dispatch:{causation}:{}", intent.aggregate));
    match intent.aggregate {
        name if name == Dunning::NAME => {
            let command: DunningCommand =
                serde_json::from_value(intent.command).map_err(|err| err.to_string())?;
            rt.execute_with::<Dunning>(&intent.id, &command, &ctx, options)
                .await
                .map(|_| ())
                .map_err(|err| err.to_string())
        }
        name if name == Subscription::NAME => {
            let command: SubscriptionCommand =
                serde_json::from_value(intent.command).map_err(|err| err.to_string())?;
            rt.execute_with::<Subscription>(&intent.id, &command, &ctx, options)
                .await
                .map(|_| ())
                .map_err(|err| err.to_string())
        }
        other => Err(format!("unknown aggregate {other}")),
    }
}

#[tokio::test]
async fn three_failures_suspend_and_the_trial_timer_uses_the_injected_clock() {
    let rt = Runtime::new(&dunning::app(), MemoryStore::new());
    let trial = "trial".to_owned();
    rt.execute::<Subscription>(
        &trial,
        &SubscriptionCommand::StartTrial { ends_ms: 1_000 },
        &Ctx::new(0),
    )
    .await
    .unwrap();
    schedule(
        rt.store(),
        &NewTimer {
            id: "trial-end".into(),
            due_ms: 1_000,
            aggregate: Subscription::NAME.into(),
            stream_id: trial.clone(),
            command: serde_json::json!("EndTrial"),
        },
    )
    .await
    .unwrap();
    let runtime = &rt;
    let early = fire_due(rt.store(), 500, 10, 10, |timer| {
        let command: SubscriptionCommand = serde_json::from_value(timer.command).unwrap();
        let stream_id = timer.stream_id;
        let key = timer.id;
        async move {
            runtime
                .execute_with::<Subscription>(
                    &stream_id,
                    &command,
                    &Ctx::new(500),
                    ExecuteOptions::idempotent(key),
                )
                .await
                .map(|_| ())
                .map_err(|err| err.to_string())
        }
    })
    .await
    .unwrap();
    assert_eq!(early, 0, "the trial has not ended at t=500");

    let bills = "bills".to_owned();
    rt.execute::<Subscription>(
        &bills,
        &SubscriptionCommand::StartTrial { ends_ms: 9_000 },
        &Ctx::new(0),
    )
    .await
    .unwrap();
    for payment in ["pay-1", "pay-2", "pay-3"] {
        let command = SubscriptionCommand::FailPayment {
            payment_id: payment.into(),
        };
        rt.execute_with::<Subscription>(
            &bills,
            &command,
            &Ctx::new(10),
            ExecuteOptions::idempotent(payment),
        )
        .await
        .unwrap();
        rt.execute_with::<Subscription>(
            &bills,
            &command,
            &Ctx::new(11),
            ExecuteOptions::idempotent(payment),
        )
        .await
        .unwrap();
    }

    // Dispatch appends new events, so one page leaves the follower behind the head.
    // A second pass consumes those events (and dispatches nothing new) and reports zero lag.
    let failures = drain_failures(runtime).await;
    assert_eq!(failures.lag, 0);
    let suspended = drain_suspend(runtime).await;
    assert_eq!(suspended.lag, 0);

    let dunning = rt.load::<Dunning>(&bills).await.unwrap();
    assert!(format!("{dunning:?}").contains("escalated: true"));
    // The subscription accepted Suspend. A further suspend is rejected, which is how we
    // observe the phase without exporting it.
    let err = rt
        .execute::<Subscription>(&bills, &SubscriptionCommand::Suspend, &Ctx::new(12))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "subscription.not_billable");

    let ended = fire_due(rt.store(), 1_000, 10, 10, |timer| {
        let command: SubscriptionCommand = serde_json::from_value(timer.command).unwrap();
        let stream_id = timer.stream_id;
        let key = timer.id;
        async move {
            runtime
                .execute_with::<Subscription>(
                    &stream_id,
                    &command,
                    &Ctx::new(1_000),
                    ExecuteOptions::idempotent(key),
                )
                .await
                .map(|_| ())
                .map_err(|err| err.to_string())
        }
    })
    .await
    .unwrap();
    assert_eq!(ended, 1);
    // Firing again does not end the trial a second time.
    let again = fire_due(rt.store(), 2_000, 10, 10, |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(again, 0);
    let err = rt
        .execute::<Subscription>(&trial, &SubscriptionCommand::EndTrial, &Ctx::new(2_000))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "subscription.not_in_trial");
}

#[tokio::test]
async fn a_projection_checkpoints_reports_lag_and_rebuilds() {
    let rt = Runtime::new(&dunning::app(), MemoryStore::new());
    rt.execute::<Subscription>(
        &"s".to_owned(),
        &SubscriptionCommand::StartTrial { ends_ms: 5 },
        &Ctx::new(0),
    )
    .await
    .unwrap();
    let mut seen = BTreeSet::new();
    let first: FollowReport = project(rt.store(), "payments", 1, |record: &LogRecord| {
        seen.insert(record.event_id.clone());
    })
    .await
    .unwrap();
    assert_eq!(first.applied, 1);
    assert!(first.lag > 0 || first.head == first.position);
    let rest = project(rt.store(), "payments", 10, |record: &LogRecord| {
        seen.insert(record.event_id.clone());
    })
    .await
    .unwrap();
    assert_eq!(rest.lag, 0);
    let before = seen.len();
    project(rt.store(), "payments", 10, |record: &LogRecord| {
        seen.insert(record.event_id.clone());
    })
    .await
    .unwrap();
    assert_eq!(
        seen.len(),
        before,
        "a caught-up projection does not reapply"
    );
    reset_projection(rt.store(), "payments").await.unwrap();
    let mut rebuilt = 0;
    let report = project(rt.store(), "payments", 10, |_| rebuilt += 1)
        .await
        .unwrap();
    assert_eq!(rebuilt, before);
    assert_eq!(report.lag, 0);
}
