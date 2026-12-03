//! The committed `triad.model.json` must match the code. On mismatch the failure is a structural
//! diff, and a breaking stored-event change is called out separately. Regenerate with
//! `TRIAD_UPDATE=1 cargo test -p ledger --test snapshot`.

use std::path::Path;

#[test]
fn committed_model_matches_the_code() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("triad.model.json");
    triad_core::assert_model_snapshot(
        &ledger::app().catalog(),
        &path,
        "cargo run -q -p ledger-triad -- describe --json --no-locations > examples/ledger/triad.model.json",
    );
}
