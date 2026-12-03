//! The one-line spec test plus catalog assertions an agent would rely on.

use bank::app;
use triad_core::{CheckOptions, check};

#[test]
fn every_scenario_passes_and_every_command_is_covered() {
    triad_core::assert_passes(&app());
}

#[test]
fn strict_mode_also_passes_so_every_error_and_event_is_exercised() {
    let report = check(&app(), CheckOptions::strict());
    assert!(report.passed, "{:#?}", report.violations);
    assert_eq!(report.scenarios_failed, 0);
}

#[test]
fn catalog_lists_commands_events_errors_and_invariants() {
    let catalog = app().catalog();
    assert_eq!(catalog.catalog_version, 1);
    let account = catalog.aggregate("Account").expect("Account is registered");
    let commands: Vec<_> = account.commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(commands, ["Open", "Deposit", "Withdraw"]);
    assert_eq!(account.events.len(), 3);
    assert_eq!(account.errors.len(), 5);
    assert_eq!(account.invariants.len(), 2);
    assert_eq!(catalog.coverage.commands_with_scenarios, "3/3");
    assert!(catalog.uncovered_commands().is_empty());
    let schemas = account
        .schemas
        .as_ref()
        .expect("schemas are included by default");
    assert!(
        schemas.command.get("oneOf").is_some(),
        "command schema is a oneOf"
    );
    assert!(schemas.state.is_some(), "Account opts in to a state schema");
    assert_eq!(catalog.language, "rust");
}

#[test]
fn catalog_json_round_trips_and_is_deterministic() {
    let first = app().catalog();
    let second = app().catalog();
    assert_eq!(first.model_hash, second.model_hash);
    let json = serde_json::to_string(&first).unwrap();
    let back: triad_core::Catalog = serde_json::from_str(&json).unwrap();
    assert_eq!(first, back);
}

#[test]
fn sliced_queries_answer_agent_questions() {
    let catalog = app().catalog();
    let names: Vec<_> = catalog
        .list_aggregates()
        .into_iter()
        .map(|a| a.name)
        .collect();
    assert_eq!(names, ["Account"]);
    assert_eq!(catalog.scenarios_for("Account", "Withdraw").len(), 5);
    assert!(catalog.scenarios_for("Account", "Nope").is_empty());
    let slice = catalog.slice_aggregate("Account").unwrap();
    assert_eq!(slice.aggregates.len(), 1);
}

#[test]
fn replay_checked_detects_a_corrupt_history() {
    use bank::{Account, AccountEvent};
    use std::num::NonZeroU64;
    let history = [
        AccountEvent::Opened {
            owner: "a".into(),
            overdraft_limit_cents: 0,
        },
        AccountEvent::Withdrawn {
            amount_cents: NonZeroU64::new(5).unwrap(),
        },
    ];
    let err = <Account as triad_core::Aggregate>::replay_checked(&history).unwrap_err();
    assert_eq!(err.invariant, "balance_within_overdraft");
    assert_eq!(err.after_event, Some(1));
}

#[test]
fn decide_is_total_even_for_extreme_overdraft_limits() {
    use bank::{Account, AccountCommand, AccountEvent};
    use std::num::NonZeroU64;
    use triad_core::{Aggregate, Ctx};

    let mut account = Account::initial();
    account.evolve(&AccountEvent::Opened {
        owner: "alice".into(),
        overdraft_limit_cents: u64::MAX,
    });
    account.evolve(&AccountEvent::Deposited {
        amount_cents: NonZeroU64::new(1).unwrap(),
    });
    // Must return a decision (no arithmetic overflow panic in debug, no wrap in release).
    let outcome = account.decide(
        &AccountCommand::Withdraw {
            amount_cents: NonZeroU64::new(1).unwrap(),
        },
        &Ctx::default(),
    );
    assert!(outcome.is_ok(), "{outcome:?}");
}
