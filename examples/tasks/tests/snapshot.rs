//! The committed `triad.model.json` must match the code.
//! Regenerate with `TRIAD_UPDATE=1 cargo test -p tasks --test snapshot`.

use std::path::Path;

#[test]
fn committed_model_matches_the_code() {
    let catalog = tasks::app().catalog().without_locations();
    let mut actual = serde_json::to_string_pretty(&catalog).unwrap();
    actual.push('\n');
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("triad.model.json");
    if std::env::var_os("TRIAD_UPDATE").is_some() {
        assert!(
            std::env::var_os("CI").is_none(),
            "TRIAD_UPDATE must not be set in CI"
        );
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        expected, actual,
        "examples/tasks/triad.model.json is out of date; regenerate with \
         TRIAD_UPDATE=1 cargo test -p tasks --test snapshot"
    );
}
