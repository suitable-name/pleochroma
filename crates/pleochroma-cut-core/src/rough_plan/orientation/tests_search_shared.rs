//! What the search tests of the orientation rules share with the other planner tests: the box
//! outlines of the design hulls.

use crate::rough_plan::shape::mesh_fixture::box_hull;

/// `tests_search.rs` takes its box outlines from
/// `shape::mesh_fixture::box_hull` and builds none of its own: the fixture's box is centred on
/// the origin with the eight corners and the volume of `width x height x length`, and the file
/// holds no second builder.
#[test]
fn the_search_tests_take_their_box_outlines_from_the_shared_fixture() {
    let hull = box_hull(7, 1.0, 2.0, 3.0);
    assert_eq!(hull.entry_id, 7);
    assert_eq!(hull.vertices.len(), 8);
    assert!((hull.volume - 6.0).abs() < 1e-12);
    assert!((hull.width - 1.0).abs() < 1e-12);
    for (axis, reach) in [0.5, 1.0, 1.5].into_iter().enumerate() {
        assert!(
            hull.vertices
                .iter()
                .all(|v| (v[axis].abs() - reach).abs() < 1e-12)
        );
    }
    let search = include_str!("tests_search.rs");
    assert!(
        !search.contains(concat!("fn box_", "hull")),
        "the file builds its own box outline again"
    );
    assert!(
        search.contains("mesh_fixture::box_hull"),
        "the file does not use the shared box outline"
    );
}
