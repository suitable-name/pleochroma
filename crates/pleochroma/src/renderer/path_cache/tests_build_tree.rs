//! Tests of the branch tree's own bookkeeping (no stone needed).

use glam::Vec3;

use super::{
    build::{Leaf, Tree},
    record::{COMB_LEN, DEPTH_LEN},
};

#[test]
fn dominant_signature_skips_a_leaf_with_a_nan_weight() {
    let leaf = |sig: u64, weight: [f32; COMB_LEN]| Leaf {
        node: 0,
        sig,
        branch: [0, 0],
        dir: Vec3::Z,
        weight,
        smooth: weight,
        depth: [0.0; DEPTH_LEN],
        flags: 0,
    };
    let mut tree = Tree::default();
    assert_eq!(tree.dominant_signature(), 0);
    // `total_cmp` ranks a positive NaN above every number: it must not win.
    tree.leaves = vec![
        leaf(11, [0.2; COMB_LEN]),
        leaf(22, [f32::NAN; COMB_LEN]),
        leaf(33, [0.5; COMB_LEN]),
    ];
    assert_eq!(tree.dominant_signature(), 33);

    tree.leaves = vec![leaf(22, [f32::NAN; COMB_LEN])];
    assert_eq!(tree.dominant_signature(), 0);
    assert_eq!(tree.non_finite_dropped, 0);
}
