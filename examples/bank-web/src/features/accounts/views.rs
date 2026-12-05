//! Account markup. Amounts are shown through `bank::Money`, never computed here.

use bank::{Account, AccountCommand, Money};
use serde_json::{Map, Value};
use triad_web::prelude::*;

/// The live part of the page: re-rendered after every change to this account.
///
/// The balance figure itself is the live `Balance` query, drawn by [`balance`] and hosted
/// from [`page`](self::page).
pub fn account(view: View<'_, Account>) -> Markup {
    let account = view.state;
    if !account.is_open() {
        return open_form(view.id);
    }
    let deposit = CommandForm::new::<Account>(view.id, AccountCommand::DEPOSIT);
    let withdraw = CommandForm::new::<Account>(view.id, AccountCommand::WITHDRAW);
    html! {
        p.muted { "Overdraft limit " (account.overdraft_limit()) " · version " (view.version) }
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

/// The projected balance. `result` is the `Balance` query's JSON, or `None` when there is no row yet.
pub fn balance(element_id: String, _params: Map<String, Value>, result: Option<Value>) -> Markup {
    let money = result
        .as_ref()
        .and_then(|value| value.get("balance_cents"))
        .and_then(Value::as_i64)
        .map(Money::from_cents);
    html! {
        div id=(element_id) class="triad-query" data-query="Balance" {
            section.balance aria-label="Balance" {
                @if let Some(money) = money {
                    p.amount.negative[money.is_negative()] { (money) }
                } @else {
                    p.amount.muted { "—" }
                }
            }
        }
    }
}

/// The page around the live view. The balance subscribes to the live query; the forms subscribe
/// to the aggregate.
pub fn page(view: View<'_, Account>, live: Markup) -> Markup {
    let params = [("id", view.id.as_str())];
    let element = triad_web::query_element_id("Balance", &params);
    let url = triad_web::live_query_path("/accounts/{id}/balance", &params);
    crate::layout::shell(html! {
        h1 { "Account " code { (view.id) } }
        (triad_web::query_host(&url, &element))
        (live)
        p.muted { "Open this page in a second window: changes show in both." }
    })
}
