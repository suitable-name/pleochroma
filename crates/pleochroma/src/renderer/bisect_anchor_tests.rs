//! Every diagnostic substitution has an anchor in the shipped megakernel.

use crate::shader_fixtures::{BISECT_PATCHES, Operations, shader_test_source};

/// Check the ordinary build so an anchor cannot drift unnoticed.
#[test]
fn every_bisect_anchor_occurs_in_the_shipped_megakernel() {
    let source = shader_test_source!("spectral_transport.generated.wgsl");
    for (key, anchor, replacement) in BISECT_PATCHES {
        assert!(
            source.contains(anchor),
            "bisect key {key}: its anchor is not in the shipped megakernel: {anchor:?}"
        );
        assert_ne!(anchor, replacement, "bisect key {key} reverts nothing");
    }
    let mut operations = Operations::parse("all").expect("all selects the patch table");
    let patched = operations.apply(source.to_owned());
    assert_ne!(patched, source, "the reverts change the unit");
    let applied = operations.applied().expect("every revert matched");
    assert_eq!(applied.len(), BISECT_PATCHES.len());
    assert!(
        applied.iter().all(|&(_, count)| count > 0),
        "hits: {applied:?}"
    );
}
