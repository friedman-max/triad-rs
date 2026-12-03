//! The committed `triad.model.json` must match the code. On mismatch the failure is a structural
//! diff, and a breaking stored-event change is called out separately. Regenerate with
//! `TRIAD_UPDATE=1 cargo test -p bank --test snapshot` (refused when the diff is breaking,
//! unless `TRIAD_ACCEPT_BREAKING=1` is set as well).

use std::path::Path;

#[test]
fn committed_model_matches_the_code() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("triad.model.json");
    triad_core::assert_model_snapshot(
        &bank::app().catalog(),
        &path,
        "cargo run -q -p bank-triad -- describe --json --no-locations > examples/bank/triad.model.json",
    );
}
