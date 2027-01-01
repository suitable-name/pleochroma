//! What landed frames mean for the provisional slice: resubmitting, waiting, the depth
//! edit they answer, the planes they may draw, and the line the tier came from.

use super::*;
use crate::manipulate::{
    provisional::{LandedAction, expected_plane_count, wheel_turn},
    test_support::pinned,
};
use pleochroma_cut_core::ScheduleMeta;
use pleochroma_solid::preview::{CameraPose, provisional_generation};

/// Lands the picture of the two-tier session with every facet on the stone, the new tier
/// solved at `mast`.
fn land(slice: &mut ProvisionalSlice, mast: f64) -> (bool, Vec<u32>) {
    slice.note_masts(vec![solved(0.7), solved(mast)]);
    let map = slice.facet_map().expect("the masts describe the design");
    let mut geometry = frame_geometry();
    geometry.facet_centroids = Arc::new(vec![Some(Vec3::ZERO); map.facet_count()]);
    slice
        .take_outline_update(Some((&geometry, drawn_as(&map))))
        .expect("new masts")
}

#[test]
fn a_committed_frame_over_a_live_session_resubmits_and_a_provisional_one_never() {
    let mut slice = build(&committed_design());
    let base = slice.base_generation;
    let provisional = slice.generation();
    assert_eq!(slice.landed_action(base, base), LandedAction::Resubmit);
    // An older committed frame (a reproject can carry one): render again, do not discard.
    assert_eq!(slice.landed_action(base, base - 1), LandedAction::Resubmit);
    assert_eq!(
        slice.landed_action(base + 1, base + 1),
        LandedAction::Discard
    );
    assert_eq!(
        slice.landed_action(base + 1, provisional),
        LandedAction::Discard
    );
    assert_eq!(slice.landed_action(base, provisional), LandedAction::Ignore);
    slice.await_frame();
    assert_eq!(slice.landed_action(base, base), LandedAction::Ignore);
    assert_eq!(slice.landed_action(base, provisional), LandedAction::Ignore);
}

#[test]
fn keep_waits_for_the_planned_frame_of_the_current_revision() {
    let mut slice = build(&committed_design());
    land(&mut slice, 0.5);
    assert!(slice.may_keep());
    assert_eq!(slice.keep_refusal(), None);
    let stale = slice.generation();
    assert!(slice.apply_step(Step::Mast(0.6)).is_some());
    slice.await_frame();
    land(&mut slice, 0.6);
    assert!(!slice.may_keep(), "survivors do not end the wait");
    assert_eq!(
        slice.keep_refusal(),
        Some("The picture is still updating: press Keep again in a moment.")
    );
    slice.frame_arrived(stale, true);
    assert!(slice.is_awaiting(), "a frame of the old revision");
    slice.frame_arrived(slice.generation(), false);
    assert!(slice.is_awaiting(), "a camera frame answers no replan");
    slice.frame_arrived(slice.generation(), true);
    assert!(!slice.is_awaiting() && slice.may_keep());
    slice.await_frame();
    slice.stop_awaiting();
    assert!(slice.may_keep(), "a replaced replan is not waited for");
}

#[test]
fn the_frame_that_shows_a_pinned_depth_answers_it_once() {
    let mut slice = build(&committed_design());
    land(&mut slice, 0.5);
    assert!(!slice.take_depth_cut(), "nothing was pinned by hand");
    assert!(slice.apply_step(Step::Mast(0.6)).is_some());
    assert!(!slice.take_depth_cut(), "no frame yet");
    land(&mut slice, 0.6);
    assert!(slice.take_depth_cut());
    assert!(!slice.take_depth_cut(), "once per edit");

    // An edit after the pin makes the frame of the old depth moot.
    assert!(slice.apply_step(Step::Mast(0.55)).is_some());
    assert!(slice.apply_step(Step::Teeth(1)).is_some());
    land(&mut slice, 0.55);
    assert!(!slice.take_depth_cut());

    // So does Escape.
    let snapshot = slice.snapshot().expect("a tier to snapshot");
    assert!(slice.apply_step(Step::Mast(0.5)).is_some());
    assert!(slice.restore(snapshot));
    land(&mut slice, 0.55);
    assert!(!slice.take_depth_cut());
}

#[test]
fn a_frame_numbered_another_way_outlines_nothing() {
    let mut slice = build(&committed_design());
    let (_, ids) = land(&mut slice, 0.5);
    assert_ne!(ids.len(), 0);
    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    let map = slice.facet_map().expect("the masts describe the design");
    let mut geometry = frame_geometry();
    geometry.facet_centroids = Arc::new(vec![Some(Vec3::ZERO); map.facet_count()]);
    let held_over = DrawnFrame {
        held_over: true,
        ..drawn_as(&map)
    };
    assert_eq!(
        slice.take_outline_update(Some((&geometry, held_over))),
        Some((true, Vec::new()))
    );
    assert!(!slice.may_keep());
}

#[test]
fn planes_are_taken_only_from_the_current_picture_at_its_cut() {
    let mut slice = build(&committed_design());
    let stale = slice.generation();
    assert!(slice.apply_step(Step::Mast(0.6)).is_some());
    land(&mut slice, 0.6);
    let masts = [solved(0.7), solved(0.6)];
    let finished = expected_plane_count(&slice.design, &masts, None);
    let current = slice.generation();
    assert!(slice.accepts_planes(current, finished));
    assert!(!slice.accepts_planes(stale, finished), "an old revision");
    assert!(!slice.accepts_planes(current, finished - 1));
    assert!(slice.set_cut_steps(Some(0)), "cut back to the rough");
    let preform = slice.design.preform.planes().len();
    assert!(slice.accepts_planes(current, preform));
    assert!(!slice.accepts_planes(current, finished));
}

#[test]
fn only_a_moved_cut_slider_is_reported() {
    let mut slice = build(&committed_design());
    assert!(!slice.set_cut_steps(None), "the finished stone stays");
    assert!(slice.set_cut_steps(Some(3)), "cut back");
    assert!(!slice.set_cut_steps(Some(3)), "the same step");
    assert!(slice.set_cut_steps(Some(4)));
    assert!(slice.set_cut_steps(Some(0)));
    assert!(slice.set_cut_steps(None), "back to the finished stone");
}

#[test]
fn the_expected_plane_count_follows_the_cut_the_slider_has() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: false,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            pinned("C1", 30.0, &[0.0], 0.6),
            pinned("C2", 40.0, &[0.0], 0.7),
            pinned("P1", -40.0, &[0.0], 0.6),
        ],
    );
    let masts = design.solve().expect("every tier is pinned");
    let preform = design.preform.planes().len();
    let count = |steps| expected_plane_count(&design, &masts, steps);

    assert_eq!(count(None), preform + 3);
    assert_eq!(count(Some(0)), preform, "the rough has no tier");
    assert_eq!(count(Some(1)), preform + 1);
    assert_eq!(count(Some(2)), preform + 2);
    assert_eq!(count(Some(3)), preform + 3, "the last step");
    assert_eq!(count(Some(40)), preform + 3, "past the last step too");
}

#[test]
fn the_expected_plane_count_of_a_concave_design_never_exceeds_the_finished_stone() {
    // With concave tiers the slider walks the cutting order, so the shown flat tiers are
    // not a prefix of the stored ones; the count still has to be the drawn planes'.
    let design = Design::concave_fixture();
    let masts = design.solve().expect("the fixture solves");
    let finished = expected_plane_count(&design, &masts, None);
    assert_eq!(finished, design.planes_from_solved(&masts).len());
    let preform = design.preform.planes().len();
    assert_eq!(expected_plane_count(&design, &masts, Some(0)), preform);

    let steps = design.preview_step_count();
    let mut previous = preform;
    for cut in 1..steps {
        let count = expected_plane_count(&design, &masts, Some(cut));
        assert!(
            count >= previous && count <= finished,
            "step {cut}: {count} planes after {previous}, {finished} when finished"
        );
        previous = count;
    }
    assert_eq!(expected_plane_count(&design, &masts, Some(steps)), finished);
}

#[test]
fn a_turn_never_falls_back_to_no_turn_however_large_it_is() {
    assert_eq!(wheel_turn(0, 96), None);
    assert_eq!(wheel_turn(1, 96), Some(1));
    assert_eq!(wheel_turn(97, 96), Some(1));
    // Beyond an i32: reduced modulo the wheel instead of dropped.
    assert_eq!(wheel_turn(2_147_483_652, 96), Some(36));
    assert_eq!(wheel_turn(i64::MAX, 96), Some(31));
    assert_eq!(wheel_turn(i64::MIN, 96), Some(64));
}

#[test]
fn a_pan_keeps_the_plane_of_a_line_drawn_on_the_same_pixels() {
    // A pan moves the eye parallel to the picture, not the ray directions through its
    // pixels, so a line drawn on the same pixels of a panned frame cuts with the same
    // normal.
    let line = slice_line();
    let panned = SliceLine {
        pose: CameraPose {
            pan: [0.4, -0.3],
            ..line.pose
        },
        ..line
    };
    for side in [SliceSide::Right, SliceSide::Left] {
        let centred = line.normal(side).expect("a long line has a plane");
        let moved = panned.normal(side).expect("a long line has a plane");
        assert!(
            moved.abs_diff_eq(centred, 1e-6),
            "{side:?}: {moved:?} vs {centred:?}"
        );
    }
    let mut short = line;
    short.b = ScreenPoint::new(201.0, 300.5);
    assert_eq!(short.normal(SliceSide::Right), None);
}

#[test]
fn flipping_a_plan_keeps_the_angle_and_swaps_crown_for_pavilion() {
    let design = committed_design();
    let plan = |side| {
        plan_slice(&slice_line(), side, &corners(), &design, true).expect("a long line has a plane")
    };
    let right = plan(SliceSide::Right);
    let left = plan(SliceSide::Left);
    assert!((right.snapped.angle_deg.abs() - left.snapped.angle_deg.abs()).abs() < 1e-9);
    assert_ne!(
        right.snapped.angle_deg.is_sign_positive(),
        left.snapped.angle_deg.is_sign_positive()
    );
    // A tangency mast: the plane just touches the cube, so it is positive.
    assert!(matches!(
        right.tier.constraint,
        MeetConstraint::ScaleReference(mast) if mast > 0.0
    ));
    assert_ne!(right.tier.indices.len(), 0);
}

/// A provisional tag is above any generation the editor can reach and is not the "no
/// generation" value.
#[test]
fn the_provisional_generation_is_above_any_reachable_generation() {
    let generation = std::hint::black_box(provisional_generation(0));
    assert!(generation > 1 << 62);
    assert_ne!(generation, u64::MAX);
}
