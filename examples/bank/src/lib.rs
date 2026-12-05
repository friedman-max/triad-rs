//! Bank account example for triad-rs. The domain is pure, synchronous Rust.
//!
//! Commands, events, the projection and the balance query are self-contained blocks.
//! `account()` is the aggregate; each command function in `commands` is one business rule.

mod account;
mod balance;
mod commands;
mod events;
mod money;

pub use account::{
    Account, AccountCommand, AccountError, AccountEvent, Deposit, Deposited, MAX_AMOUNT_CENTS,
    MAX_BALANCE_CENTS, Open, Opened, Status, Withdraw, Withdrawn,
};
pub use balance::{AccountBalance, balance, balance_query};
pub use money::Money;

use triad_core::App;

/// The one function an agent reads first: everything registered in this application.
pub fn app() -> App {
    App::new("bank")
        .runner("cargo run -q -p bank-triad --")
        .aggregate::<Account>(triad_core::Persistence::EventSourced)
        .projection_block(balance::account_balance())
        .query(balance::balance())
}
