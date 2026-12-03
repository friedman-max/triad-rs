//! The state-stored ledger passes the same gate as the event-sourced bank.

use triad_core::{CheckOptions, Persistence, check};

#[test]
fn state_stored_aggregate_passes_the_same_gate_strictly() {
    let report = check(&ledger::app(), CheckOptions { strict: true });
    assert!(report.passed, "{:#?}", report.violations);
    let catalog = ledger::app().catalog();
    assert_eq!(catalog.aggregates[0].persistence, Persistence::StateStored);
    assert_eq!(catalog.coverage.commands_with_scenarios, "1/1");
}
