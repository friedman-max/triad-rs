//! The committed `triad.model.json` must match the code. On mismatch, regenerate it with
//! `TRIAD_UPDATE=1 cargo test -p ledger --test snapshot` (or the `describe` command printed below).

use std::path::Path;

#[test]
fn committed_model_matches_the_code() {
    let catalog = ledger::app()
        .catalog()
        .without_schemas()
        .without_locations();
    let mut actual = serde_json::to_string_pretty(&catalog).unwrap();
    actual.push('\n');
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("triad.model.json");
    if std::env::var_os("TRIAD_UPDATE").is_some() {
        assert!(
            std::env::var_os("CI").is_none(),
            "TRIAD_UPDATE rewrites the snapshot and must not be set in CI"
        );
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        expected == actual,
        "examples/ledger/triad.model.json is out of date.\n\
         Regenerate: cargo run -q -p ledger-triad -- describe --json --no-schemas --no-locations \
         > examples/ledger/triad.model.json\n\
         (or TRIAD_UPDATE=1 cargo test -p ledger --test snapshot)"
    );
}
