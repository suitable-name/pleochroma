//! The rule `PendingOptics::poll` applies to a finished optical result (FX45, seen).

use super::require_poses;
use crate::{env::common::EvalFailure, gpu_optics::ScoredOptics};

/// FX45 (seen): a result with no evaluated pose is rejected as a non-finite score; one with a
/// pose passes unchanged.
#[test]
fn a_result_with_no_pose_is_rejected_and_one_with_a_pose_passes() {
    let none = require_poses(ScoredOptics::no_geometry());
    assert!(matches!(none, Err(EvalFailure::NonFiniteScore)));
    let mut one = ScoredOptics::no_geometry();
    one.poses = 1;
    one.components.windowing_pct = 4.0;
    let passed = require_poses(one).expect("a result with a pose passes");
    assert_eq!(passed.poses, 1);
    assert_eq!(passed.components.windowing_pct.to_bits(), 4.0_f32.to_bits());
}
