//! The "no geometry" result of the native optical scorer (FX45, seen).

use super::ScoredOptics;

/// FX45 (seen): a stone with nothing to trace scores no pose and no figure: every component is NaN,
/// not the 85/5/5 placeholder it once carried.
#[test]
fn the_no_geometry_result_has_no_pose_and_nan_components() {
    let empty = ScoredOptics::no_geometry();
    assert!(!empty.has_poses());
    assert_eq!(empty.poses, 0);
    assert!(empty.components.tilt_brilliance_pct.is_nan());
    assert!(empty.components.extinction_pct.is_nan());
    assert!(empty.components.windowing_pct.is_nan());
}
