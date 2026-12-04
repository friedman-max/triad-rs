//! Account markup. Amounts are shown through `bank::Money`, never computed here.

use bank::{Account, AccountCommand};
use triad_web::prelude::*;

/// The live part of the page: re-rendered after every change to this account.
pub fn account(view: View<'_, Account>) -> Markup {
    let account = view.state;
    if !account.is_open() {
        return open_form(view.id);
    }
    let deposit = CommandForm::new::<Account>(view.id, AccountCommand::DEPOSIT);
    let withdraw = CommandForm::new::<Account>(view.id, AccountCommand::WITHDRAW);
    html! {
        section.balance aria-label="Balance" {
            p.amount.negative[account.balance().is_negative()] { (account.balance()) }
            p.muted { "Overdraft limit " (account.overdraft_limit()) " · version " (view.version) }
        }
        div.actions {
            (deposit.render(html! {
                label { "Deposit (cents)"
                    input name="amount_cents" type="number" min="1" step="1" required;
                }
                button data-attr:disabled=(busy(&deposit)) { "Deposit" }
            }))
            (withdraw.render(html! {
                label { "Withdraw (cents)"
                    input name="amount_cents" type="number" min="1" step="1" required;
                }
                button data-attr:disabled=(busy(&withdraw)) { "Withdraw" }
            }))
        }
    }
}

fn open_form(id: &String) -> Markup {
    let open = CommandForm::new::<Account>(id, AccountCommand::OPEN);
    html! {
        p { "This account is not open yet." }
        (open.render(html! {
            label { "Owner" input name="owner" required autocomplete="name"; }
            label { "Overdraft limit (cents)"
                input name="overdraft_limit_cents" type="number" min="0" step="1" value="0" required;
            }
            button data-attr:disabled=(busy(&open)) { "Open account" }
        }))
    }
}

/// The page around the live view.
pub fn page(view: View<'_, Account>, live: Markup) -> Markup {
    crate::layout::shell(html! {
        h1 { "Account " code { (view.id) } }
        (live)
        p.muted { "Open this page in a second window: changes show in both." }
    })
}
