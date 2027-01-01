//! Tests of the cancellable single-thread prepass.

use super::*;
use crate::geometry::cuts::StandardGemCuts;

/// Uncancelled, the cancellable single-thread prepass is the plain single-thread one,
/// bit for bit (path signature included).
#[test]
fn cancellable_single_thread_matches_plain_single_thread() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let geom = StoneGeometry::planes_only(&planes);
    let plain = generate_guide_buffers_geom_single_thread(16, 12, &camera, geom, 2.42);
    let cancellable = generate_guide_buffers_cancellable_geom_single_thread(
        16,
        12,
        &camera,
        geom,
        2.42,
        &AtomicBool::new(false),
    )
    .expect("an unset flag never cancels");
    assert_eq!(plain.depth, cancellable.depth);
    assert_eq!(plain.normal, cancellable.normal);
    assert_eq!(plain.facet_id, cancellable.facet_id);
    assert_eq!(plain.path_sig, cancellable.path_sig);
    assert!(plain.path_sig.iter().any(|&sig| sig != 0));
}

/// A flag raised before the call yields `None`.
#[test]
fn a_raised_flag_cancels_single_thread_generation() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let cancelled = generate_guide_buffers_cancellable_geom_single_thread(
        16,
        12,
        &camera,
        StoneGeometry::planes_only(&planes),
        2.42,
        &AtomicBool::new(true),
    );
    assert!(cancelled.is_none());
}
