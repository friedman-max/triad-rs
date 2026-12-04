//! How long loading an event-sourced aggregate takes as its stream grows, with and without the
//! state cache. In-memory store, so this measures the runtime, not a database.
//!
//! ```sh
//! cargo run --release -p triad-rs-runtime --example load_bench
//! ```

use std::num::NonZeroU64;
use std::time::Instant;

use bank::{Account, AccountCommand};
use triad_core::Ctx;
use triad_runtime::{MemoryStore, Runtime};

async fn fill(rt: &Runtime<MemoryStore>, id: &str, events: u64) {
    let ctx = Ctx::new(1);
    let open = AccountCommand::Open {
        owner: "o".into(),
        overdraft_limit_cents: 0,
    };
    let deposit = AccountCommand::Deposit {
        amount_cents: NonZeroU64::new(1).unwrap(),
    };
    rt.execute::<Account>(&id.to_owned(), &open, &ctx)
        .await
        .unwrap();
    for _ in 1..events {
        rt.execute::<Account>(&id.to_owned(), &deposit, &ctx)
            .await
            .unwrap();
    }
}

async fn per_load_us(rt: &Runtime<MemoryStore>, id: &str) -> f64 {
    let iterations = 200u32;
    let id = id.to_owned();
    let started = Instant::now();
    for _ in 0..iterations {
        std::hint::black_box(rt.load::<Account>(&id).await.unwrap());
    }
    started.elapsed().as_secs_f64() * 1e6 / f64::from(iterations)
}

#[tokio::main]
async fn main() {
    let plain = Runtime::new(&bank::app(), MemoryStore::new());
    let cached = Runtime::new(&bank::app(), MemoryStore::new()).with_state_cache(1_024);
    println!("| events in stream | load, no cache | load, state cache |");
    println!("|---:|---:|---:|");
    for size in [1u64, 10, 100, 1_000, 10_000] {
        let id = format!("acc-{size}");
        fill(&plain, &id, size).await;
        fill(&cached, &id, size).await;
        let a = per_load_us(&plain, &id).await;
        let b = per_load_us(&cached, &id).await;
        println!("| {size} | {a:.1} µs | {b:.1} µs |");
    }
}
