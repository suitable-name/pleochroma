//! A mast list one short of the design's tiers gives the failure value of each optimizer
//! reader that takes one, never a panic.

use super::{guard::ShapeGuard, look::LookBaseline, tests::fixtures::brilliant};
use pleochroma::geometry::stone_metrics::{SolidStatus, build_solid_mesh_and_measure};

#[test]
fn the_look_of_a_short_mast_list_is_none() {
    let design = brilliant();
    let solved = design.solve().expect("the round brilliant solves");
    assert!(LookBaseline::measure_solved(&design, &solved).is_some());
    assert!(LookBaseline::measure_solved(&design, &solved[..solved.len() - 1]).is_none());
}

#[test]
fn the_shape_guard_admits_nothing_for_a_short_mast_list() {
    let design = brilliant();
    let solved = design.solve().expect("the round brilliant solves");
    let planes = design
        .planes_from_aligned(&crate::design::AlignedMasts::new(&design, &solved).expect("aligned"));
    let (SolidStatus::Closed(mesh), metrics) = build_solid_mesh_and_measure(&planes) else {
        panic!("the round brilliant closes");
    };
    let guard = ShapeGuard::measure(&design, &solved, &planes, &mesh, metrics.as_ref(), 0.5);
    assert!(guard.admits(&design, &solved, &planes, &mesh, metrics.as_ref()));
    let short = &solved[..solved.len() - 1];
    assert!(!guard.admits(&design, short, &planes, &mesh, metrics.as_ref()));
}
