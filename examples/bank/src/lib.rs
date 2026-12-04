//! Bank account example for triad-rs. The domain is pure, synchronous Rust.

mod account;
mod balance;
mod money;

pub use account::{Account, AccountCommand, AccountError, AccountEvent, Status};
pub use balance::{AccountBalance, balance_query};
pub use money::Money;

use triad_core::{App, Lifecycle, Persistence};

/// The one function an agent reads first: everything registered in this application.
pub fn app() -> App {
    App::new("bank")
        .runner("cargo run -q -p bank-triad --")
        .aggregate::<Account>(Persistence::EventSourced)
        .projection::<AccountBalance>(Lifecycle::Background)
}
