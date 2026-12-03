//! The runtime against the in-memory store, with the bank (event-sourced) and ledger
//! (state-stored) examples.

use std::num::NonZeroU64;

use bank::{Account, AccountCommand, AccountEvent};
use ledger::{Ledger, LedgerCommand};
use triad_core::{App, Ctx};
use triad_runtime::{ExecError, MemoryStore, Runtime, Store};

fn nz(v: u64) -> NonZeroU64 {
    NonZeroU64::new(v).unwrap()
}

fn open() -> AccountCommand {
    AccountCommand::Open {
        owner: "alice".into(),
        overdraft_limit_cents: 0,
    }
}

#[tokio::test]
async fn event_sourced_commands_append_events_and_reload() {
    let rt = Runtime::new(&bank::app(), MemoryStore::new());
    let id = "acc-1".to_owned();
    let ctx = Ctx::default();
    let opened = rt.execute::<Account>(&id, &open(), &ctx).await.unwrap();
    assert_eq!(opened.version, 1);
    let deposit = AccountCommand::Deposit {
        amount_cents: nz(500),
    };
    let done = rt.execute::<Account>(&id, &deposit, &ctx).await.unwrap();
    assert_eq!(done.version, 2);
    assert_eq!(
        done.events,
        [AccountEvent::Deposited {
            amount_cents: nz(500)
        }]
    );
    let loaded = rt.load::<Account>(&id).await.unwrap();
    assert_eq!((loaded.version, loaded.state.balance_cents), (2, 500));
    // Every appended event is also in the outbox.
    assert_eq!(rt.store().pending_outbox(10).await.unwrap().len(), 2);
}

#[tokio::test]
async fn domain_errors_carry_their_code_and_save_nothing() {
    let rt = Runtime::new(&bank::app(), MemoryStore::new());
    let id = "acc-2".to_owned();
    let withdraw = AccountCommand::Withdraw {
        amount_cents: nz(1),
    };
    let err = rt
        .execute::<Account>(&id, &withdraw, &Ctx::default())
        .await
        .unwrap_err();
    assert!(matches!(err, ExecError::Domain(_)));
    assert_eq!(err.code(), "account.not_open");
    assert_eq!(rt.load::<Account>(&id).await.unwrap().version, 0);
}

#[tokio::test]
async fn stale_writers_get_a_conflict() {
    let store = MemoryStore::new();
    store
        .append_events("Account", "acc-3", 0, &[])
        .await
        .unwrap();
    let err = store
        .append_events("Account", "acc-3", 5, &[])
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        triad_runtime::StoreError::Conflict { expected: 5 }
    ));
}

#[tokio::test]
async fn unregistered_aggregates_are_refused() {
    let rt = Runtime::new(&App::new("empty"), MemoryStore::new());
    let err = rt
        .execute::<Account>(&"x".to_owned(), &open(), &Ctx::default())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "triad.unregistered");
}

#[tokio::test]
async fn state_stored_commands_save_the_row() {
    let rt = Runtime::new(&ledger::app(), MemoryStore::new());
    let id = "l-1".to_owned();
    let record = LedgerCommand::Record {
        memo: "coffee".into(),
        amount_cents: 7,
    };
    let first = rt
        .execute::<Ledger>(&id, &record, &Ctx::default())
        .await
        .unwrap();
    let second = rt
        .execute::<Ledger>(&id, &record, &Ctx::default())
        .await
        .unwrap();
    assert_eq!((first.version, second.version), (1, 2));
    let loaded = rt.load::<Ledger>(&id).await.unwrap();
    assert_eq!(loaded.state.total_cents, 14);
    assert_eq!(rt.store().pending_outbox(10).await.unwrap().len(), 2);
}
