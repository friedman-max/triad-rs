//! The dunning scenarios are the test suite.

use triad_core::assert_passes;

#[test]
fn scenarios_pass_strictly() {
    assert_passes(&dunning::app());
}
