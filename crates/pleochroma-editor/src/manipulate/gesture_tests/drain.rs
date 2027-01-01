//! Which pointer values reach the design, and the small rules around them.

use super::*;
use crate::manipulate::{DragProgress, SnapMode};

/// Runs `values` through [`drain_value`] with a hook that counts applications and records
/// the steps it was handed.
fn drain_all(values: &[DragValue]) -> (DragProgress, Vec<Step>) {
    let mut progress = DragProgress::default();
    let mut steps = Vec::new();
    for &value in values {
        drain_value(&mut progress, value, |step| {
            steps.push(step);
            Some(applied_at(steps.len() as u64))
        });
    }
    (progress, steps)
}

#[test]
fn the_drain_skips_a_value_equal_to_the_last_one() {
    let (progress, steps) = drain_all(&[
        DragValue::AngleDeg(41.3),
        DragValue::AngleDeg(41.3),
        DragValue::AngleDeg(41.3),
        DragValue::AngleDeg(41.4),
        DragValue::AngleDeg(41.4),
    ]);
    assert_eq!(steps, vec![Step::Angle(41.3), Step::Angle(41.4)]);
    assert!(progress.applied_any);
    assert_eq!(progress.applied_generation, Some(2));
}

#[test]
fn the_drain_calls_the_apply_hook_once_per_changed_value() {
    let mut progress = DragProgress::default();
    let mut calls = 0_u32;
    for value in [1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 2.0] {
        drain_value(&mut progress, DragValue::Mast(value), |_| {
            calls += 1;
            Some(applied_at(u64::from(calls)))
        });
    }
    // 1, 2, 3, 2: the repeated values never reach the hook.
    assert_eq!(calls, 4);
}

#[test]
fn the_drain_turns_index_running_totals_into_relative_steps() {
    let (progress, steps) = drain_all(&[
        DragValue::IndexTeeth(2),
        DragValue::IndexTeeth(3),
        DragValue::IndexTeeth(1),
        DragValue::IndexTeeth(1),
        DragValue::IndexTeeth(0),
    ]);
    // Totals 2, 3, 1, (1 again: skipped), 0 -> turns of +2, +1, -2, -1.
    assert_eq!(
        steps,
        vec![
            Step::Teeth(2),
            Step::Teeth(1),
            Step::Teeth(-2),
            Step::Teeth(-1)
        ]
    );
    assert_eq!(progress.teeth_applied, 0);
    assert!(progress.applied_any);
}

#[test]
fn an_index_total_of_zero_at_the_start_asks_for_no_turn() {
    let (progress, steps) = drain_all(&[DragValue::IndexTeeth(0)]);
    assert_eq!(steps, Vec::<Step>::new());
    assert!(!progress.applied_any);
}

#[test]
fn a_hook_that_applies_nothing_leaves_the_gesture_unapplied() {
    let mut progress = DragProgress::default();
    let applied_now = drain_value(&mut progress, DragValue::AngleDeg(41.0), |_| None);
    assert!(!applied_now);
    assert!(!progress.applied_any);
    assert_eq!(progress.applied_generation, None);
    // The value was still consumed: asking for it again does not re-run the hook.
    let mut calls = 0;
    drain_value(&mut progress, DragValue::AngleDeg(41.0), |_| {
        calls += 1;
        None
    });
    assert_eq!(calls, 0);
}

#[test]
fn the_toast_keeps_the_first_meet_a_depth_pin_replaced() {
    let rule = DepthRule::Meet(MeetConstraint::MeetNamed(vec!["P2".to_string()]));
    let mut progress = DragProgress::default();
    drain_value(&mut progress, DragValue::Mast(0.60), |_| {
        Some(AppliedEdit {
            generation: 1,
            replaced: Some(rule.clone()),
        })
    });
    // Later pins of the same gesture find the tier already pinned: nothing replaced.
    drain_value(&mut progress, DragValue::Mast(0.62), |_| {
        Some(applied_at(2))
    });
    assert_eq!(progress.replaced, Some(rule.clone()));
    assert_eq!(progress.applied_generation, Some(2));
}

#[test]
fn unknown_handle_ints_snapping_off_and_a_named_tier_label() {
    assert_eq!(kind_from_int(3), None);
    assert_eq!(snap_mode(false, true), SnapMode::Off);
    let named_tier = tier("P1", 41.0, &[0.0, 12.0], MeetConstraint::MeetExisting);
    assert_eq!(tier_label(&named_tier, 0), "P1");
}

#[test]
fn a_handle_starts_at_the_value_it_already_has() {
    let mut start = inputs(Some(vec![solved(0.4), solved(0.7)]));
    start.start_angle_deg = 41.0;
    for (kind, value) in [
        (HandleKind::Angle, DragValue::AngleDeg(41.0)),
        (HandleKind::Depth, DragValue::Mast(0.7)),
        (HandleKind::Index, DragValue::IndexTeeth(0)),
    ] {
        let drag = ActiveDrag::begin(
            kind,
            &target(),
            start.clone(),
            ScreenPoint::default(),
            Duration::ZERO,
        )
        .expect("begins");
        assert_eq!(drag.start.untouched(), value, "{kind:?}");
    }
}
