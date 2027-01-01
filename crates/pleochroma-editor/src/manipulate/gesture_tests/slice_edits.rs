//! Edits to the new slice, including Escape, symmetry and wheel turns.

use super::*;
use crate::manipulate::provisional::{CUT_ROUGH, wheel_turn};
use pleochroma_cut_core::{ConstraintTier, ScheduleMeta};

/// A flat crown tier pinned by a scale reference, like the Slice tool's provisional one.
fn crown_tier() -> ConstraintTier {
    ConstraintTier {
        angle_deg: 30.0,
        name: "Slice".to_owned(),
        indices: vec![0.0],
        constraint: MeetConstraint::ScaleReference(0.4),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// The Cut slider counts cutting steps. In the concave fixture the groove (a pavilion tool) is
/// cut between the pavilion tiers and the crown tiers, so every crown tier, and one appended
/// last, is cut one step later than its stored index.
#[test]
fn a_concave_step_between_flat_steps_moves_an_appended_tiers_step() {
    let mut design = Design::concave_fixture();
    let index = design.tiers.len();
    design
        .apply_edit(Edit::AddTier {
            index,
            tier: crown_tier(),
        })
        .expect("the tier appends");
    assert_eq!(index, 5, "five stored flat tiers before the appended one");

    // Cutting order: three pavilion/girdle tiers, the groove, the crown tiers (the appended
    // one last among them), then the crown dimple.
    assert_eq!(tier_step(&design, 0), Some(0));
    assert_eq!(tier_step(&design, 2), Some(2));
    assert_eq!(tier_step(&design, 3), Some(4), "the groove is step 3");
    assert_eq!(tier_step(&design, 5), Some(6));
    assert_eq!(tier_step(&design, 9), None, "no such tier");

    assert!(cut_hides_tier(5, 6), "through step 5 ends before step 6");
    assert!(!cut_hides_tier(6, 6), "through step 6 includes it");
    assert!(!cut_hides_tier(-1, 6), "-1 shows the whole design");
    assert!(cut_hides_tier(CUT_ROUGH, 6), "the rough has no tier");
}

/// A planar design stored crown first is cut pavilion first: each tier's step is its place in
/// the cutting order, not its stored index.
#[test]
fn a_planar_design_stored_out_of_cutting_order_has_its_cutting_step() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![
            crown_tier(),
            ConstraintTier {
                angle_deg: -40.0,
                name: "Main".to_owned(),
                ..crown_tier()
            },
            ConstraintTier {
                angle_deg: 0.0,
                name: "Table".to_owned(),
                ..crown_tier()
            },
        ],
    );
    // The crown tier (stored first) is cut second, the pavilion tier first, the table last.
    assert_eq!(tier_step(&design, 0), Some(1));
    assert_eq!(tier_step(&design, 1), Some(0));
    assert_eq!(tier_step(&design, 2), Some(2));
}

#[test]
fn a_provisional_slice_appends_its_tier_and_leaves_the_committed_design_alone() {
    let committed = committed_design();
    let mut slice = build(&committed);
    assert_eq!(slice.tier_index, committed.tiers.len());
    assert_eq!(slice.design.tiers.len(), committed.tiers.len() + 1);
    assert_eq!(committed.tiers.len(), 1, "the source is untouched");
    assert_eq!(slice.base_generation, 7);
    let before = slice.tier().expect("the provisional tier").angle_deg;

    // Edits happen in place on the clone.
    let target_angle = before + 5.0;
    assert!(slice.apply_step(Step::Angle(target_angle)).is_some());
    assert_eq!(slice.tier().map(|t| t.angle_deg), Some(target_angle));
    assert_eq!(slice.snapped.angle_deg, target_angle);
    assert!(
        slice.apply_step(Step::Angle(target_angle)).is_none(),
        "no change, no edit"
    );
    assert!(slice.apply_step(Step::Mast(0.9)).is_some());
    assert!(matches!(
        slice.tier().map(|t| &t.constraint),
        Some(MeetConstraint::ScaleReference(m)) if (*m - 0.9).abs() < 1e-12
    ));
    assert!(slice.apply_step(Step::Teeth(2)).is_some());
    assert!(slice.apply_step(Step::Teeth(0)).is_none());
    // The committed tier never changed.
    assert_eq!(
        slice.design.tiers[0].angle_deg,
        committed.tiers[0].angle_deg
    );
}

#[test]
fn escape_restores_the_snapshot_a_press_took_and_flip_negates_the_normal() {
    let committed = committed_design();
    let mut slice = build(&committed);
    let snapshot = slice.snapshot().expect("a tier to snapshot");
    let angle = snapshot.tier.angle_deg;
    let inputs = slice
        .gesture_inputs(0, POINTER_DEAD_ZONE_PX)
        .expect("inputs");
    assert_eq!(inputs.start_angle_deg, angle);
    assert!(inputs.restore.is_some());
    slice.apply_step(Step::Angle(angle + 3.0)).expect("changed");
    slice.apply_step(Step::Teeth(1)).expect("changed");
    assert!(slice.restore(snapshot));
    assert_eq!(slice.tier().map(|t| t.angle_deg), Some(angle));

    let right = slice.line.normal(SliceSide::Right).expect("a plane");
    let left = slice.line.normal(SliceSide::Left).expect("a plane");
    assert!(left.abs_diff_eq(-right, 1e-6));
}

#[test]
fn symmetric_toggling_rebuilds_the_orbit_from_the_snapped_index() {
    let committed = committed_design();
    let mut slice = build(&committed);
    let orbit = slice.tier().expect("tier").indices.len();
    assert!(orbit > 1, "symmetric by default");
    assert!(slice.rebuild_indices(false));
    assert_eq!(
        slice.tier().expect("tier").indices,
        vec![slice.snapped.index]
    );
    assert!(slice.rebuild_indices(true));
    assert_eq!(slice.tier().expect("tier").indices.len(), orbit);
}

#[test]
fn a_turn_of_whole_revolutions_or_a_toothless_wheel_moves_nothing() {
    assert_eq!(wheel_turn(3, 96), Some(3));
    assert_eq!(wheel_turn(-1, 96), Some(95));
    assert_eq!(wheel_turn(96, 96), None);
    assert_eq!(wheel_turn(-192, 96), None);
    assert_eq!(
        wheel_turn(i64::MAX, 96),
        u32::try_from(i64::MAX.rem_euclid(96)).ok()
    );
    assert_eq!(wheel_turn(5, 0), None);
    let committed = committed_design();
    let mut slice = build(&committed);
    assert!(slice.apply_step(Step::Teeth(96)).is_none());
    assert!(slice.apply_step(Step::Teeth(-1)).is_some());
}
