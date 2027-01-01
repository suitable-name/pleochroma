//! Tests of the merge of the passes of a rule, as the parallel fit of the window joins them.

use super::{tests::HALF_PERCENT, tests_search::rule_of};
use crate::{
    crystal_axis::{CrystalOrientation, OrientationRuleKind, RuleStrength},
    rough_plan::{
        fit::{SingleFit, StonePose, merge_pass_fits, merge_rule_passes},
        piece::ASSIGNMENTS,
        tree::assignment_axes,
    },
};

/// A fit of design `entry_id` with its table on assignment `orient` and `volume_mm3`.
fn fit_of(entry_id: i64, orient: usize, volume_mm3: f64) -> SingleFit {
    SingleFit {
        entry_id,
        pose: StonePose {
            center_mm: [0.0; 3],
            axes: assignment_axes(&ASSIGNMENTS[orient]),
            mm_per_unit: 1.0,
        },
        volume_mm3,
        carat: volume_mm3,
    }
}

/// The chunks of a pass of a Preferred rule are not cut to `keep` by raw volume, so the
/// merge of the passes ranks by `volume * factor` before it cuts (the window's path).
#[test]
fn the_passes_of_a_preferred_rule_are_cut_once_after_scoring() {
    let up = CrystalOrientation::from_angles(0.0, 0.0, None);
    let preferred = rule_of(OrientationRuleKind::TableAcross, 15.0, HALF_PERCENT, up);
    let required = rule_of(
        OrientationRuleKind::TableAcross,
        15.0,
        RuleStrength::Required,
        up,
    );
    // Assignment 0 has the table on z (90 degrees off the axis, factor 0.625), assignment 2 on
    // y (in the cone, factor 1). Design 1: 100 mm^3 off the cone (value 62.5) and 40 in it.
    // Design 2: 90 mm^3 in the cone (value 90) and 30 off it. By raw volume design 1 leads in
    // both passes; by value design 2 does.
    let open = vec![fit_of(1, 0, 100.0), fit_of(2, 2, 90.0)];
    let cone = vec![fit_of(1, 2, 40.0), fit_of(2, 0, 30.0)];

    let kept_open = merge_pass_fits(Some(&preferred), open.clone(), 1);
    let kept_cone = merge_pass_fits(Some(&preferred), cone, 1);
    assert_eq!(kept_open.len(), 2, "a Preferred pass is kept whole");
    assert_eq!(kept_cone.len(), 2, "a Preferred pass is kept whole");
    let merged = merge_rule_passes(Some(&preferred), vec![kept_cone, kept_open], 1);
    assert_eq!(merged.len(), 1);
    assert_eq!(
        merged[0].entry_id, 2,
        "the best value, not the largest volume"
    );

    // A Required rule or none has no factor to wait for: a pass is cut to `keep` by volume.
    assert_eq!(merge_pass_fits(Some(&required), open.clone(), 1).len(), 1);
    let plain = merge_pass_fits(None, open, 1);
    assert_eq!(plain.len(), 1);
    assert_eq!(plain[0].entry_id, 1);
}
