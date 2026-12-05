//! Accounts: open an account, deposit, withdraw, and watch the balance change live.

mod views;

pub use views::balance;

use bank::{Account, Status};
use triad_runtime::Store;
use triad_web::Feature;

/// `/accounts/{id}`: the account page. The examples are the states the form check renders.
pub fn feature<S: Store + 'static>() -> Feature<Account, S> {
    Feature::new(views::account)
        .page(views::page)
        .example("new", Account::default())
        .example(
            "open",
            Account {
                status: Status::Open,
                balance_cents: 12_34,
                overdraft_limit_cents: 500,
            },
        )
}
