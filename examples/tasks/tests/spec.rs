//! The one test that runs every scenario and the coverage gate (strict).

#[test]
fn spec() {
    triad_core::assert_passes(&tasks::app());
}
