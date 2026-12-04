//! The committed `triad.model.json` must match the code.

use std::path::Path;

#[test]
fn committed_model_matches_the_code() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("triad.model.json");
    triad_core::assert_model_snapshot(
        &dunning::app().catalog(),
        &path,
        "cargo run -q -p dunning-triad -- describe --json --no-locations > examples/dunning/triad.model.json",
    );
}
