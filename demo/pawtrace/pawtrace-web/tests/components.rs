//! Every gallery example is rendered and compared with its snapshot. A change to a component's
//! markup shows up here as a diff to review (`cargo insta review`).

#[test]
fn every_gallery_example_matches_its_snapshot() {
    let examples = pawtrace_web::components::gallery().examples();
    assert!(examples.len() > 50, "the gallery lists every component");
    for example in examples {
        insta::assert_snapshot!(example.snapshot_name(), example.pretty());
    }
}
