//! Latency of the Postgres write path: appending 1 and 10 events per command, and saving a
//! state row with one event. Needs a database:
//!
//! ```sh
//! DATABASE_URL=postgres://triad@localhost:5432/triad \
//!   cargo run --release -p triad-rs-store-postgres --example write_bench
//! ```

use std::time::Instant;

use triad_runtime::{NewEvent, Store};
use triad_store_postgres::PostgresStore;

fn events(count: u64) -> Vec<NewEvent> {
    (0..count)
        .map(|n| NewEvent {
            event_type: "Deposited".into(),
            payload: serde_json::json!({ "Deposited": { "amount_cents": n + 1 } }),
        })
        .collect()
}

#[tokio::main]
async fn main() {
    let url = std::env::var("DATABASE_URL").expect("set DATABASE_URL");
    let store = PostgresStore::connect(&url).await.expect("connect");
    store.migrate().await.expect("migrate");
    let run = std::process::id();
    let commands = 500u32;
    println!("| write | per command |");
    println!("|---|---:|");
    for batch in [1u64, 10] {
        let batch_events = events(batch);
        let started = Instant::now();
        for n in 0..commands {
            let stream = format!("bench-{run}-{batch}-{n}");
            store
                .append_events("Account", &stream, 0, &batch_events)
                .await
                .expect("append");
        }
        let per = started.elapsed().as_secs_f64() * 1e3 / f64::from(commands);
        println!("| append {batch} event(s) | {per:.2} ms |");
    }
    let one = events(1);
    let started = Instant::now();
    for n in 0..commands {
        let stream = format!("bench-{run}-state-{n}");
        store
            .save_state("Ledger", &stream, 0, &serde_json::json!({ "n": n }), &one)
            .await
            .expect("save");
    }
    let per = started.elapsed().as_secs_f64() * 1e3 / f64::from(commands);
    println!("| save state + 1 event | {per:.2} ms |");
}
