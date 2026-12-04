//! `Store::changes`: a wake-up after writes, always followed by `read_all` from a cursor.

use std::num::NonZeroU64;

use bank::{Account, AccountCommand};
use ledger::{Ledger, LedgerCommand};
use triad_core::Ctx;
use triad_runtime::{MemoryStore, Runtime, Store};

fn open() -> AccountCommand {
    AccountCommand::Open {
        owner: "ada".into(),
        overdraft_limit_cents: 0,
    }
}

#[tokio::test]
async fn memory_store_wakes_readers_after_each_write() {
    let rt = Runtime::new(&bank::app(), MemoryStore::new());
    let mut changes = rt.store().changes().expect("MemoryStore signals changes");
    assert_eq!(*changes.borrow_and_update(), 0);

    rt.execute::<Account>(&"a1".to_owned(), &open(), &Ctx::new(0))
        .await
        .unwrap();
    changes.changed().await.unwrap();
    assert_eq!(*changes.borrow_and_update(), 1);

    let deposit = AccountCommand::Deposit {
        amount_cents: NonZeroU64::new(5).unwrap(),
    };
    rt.execute::<Account>(&"a1".to_owned(), &deposit, &Ctx::new(0))
        .await
        .unwrap();
    rt.execute::<Account>(&"a1".to_owned(), &deposit, &Ctx::new(0))
        .await
        .unwrap();
    // Two writes may arrive as one wake-up; the reader catches up through read_all.
    changes.changed().await.unwrap();
    let head = *changes.borrow_and_update();
    assert_eq!(head, 3);
    let records = rt.store().read_all(1, 100).await.unwrap();
    assert_eq!(
        records.iter().map(|r| r.position).collect::<Vec<_>>(),
        [2, 3]
    );
}

#[tokio::test]
async fn a_rejected_command_does_not_wake_anyone() {
    let rt = Runtime::new(&bank::app(), MemoryStore::new());
    let changes = rt.store().changes().unwrap();
    let deposit = AccountCommand::Deposit {
        amount_cents: NonZeroU64::new(5).unwrap(),
    };
    assert!(
        rt.execute::<Account>(&"nope".to_owned(), &deposit, &Ctx::new(0))
            .await
            .is_err()
    );
    assert!(!changes.has_changed().unwrap());
}

#[tokio::test]
async fn state_stored_writes_wake_readers_too() {
    let rt = Runtime::new(&ledger::app(), MemoryStore::new());
    let mut changes = rt.store().changes().unwrap();
    let record = LedgerCommand::Record {
        memo: "coffee".into(),
        amount_cents: -450,
    };
    rt.execute::<Ledger>(&"l1".to_owned(), &record, &Ctx::new(0))
        .await
        .unwrap();
    assert!(changes.has_changed().unwrap());
    assert_eq!(*changes.borrow_and_update(), 1);
}
