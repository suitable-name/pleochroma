//! Tests for the pieces both apps share around a handle drag and the Slice tool.
//!
//! They cover the gesture's decisions, the provisional slice's in-place edits, and the pointer <->
//! pick-frame mapping the web's letterboxed Solid view relies on.

use super::{
    ActiveDrag, AppliedEdit, DiscardReason, DragValue, FacetFrame, GestureAnchor, GestureInputs,
    HANDLE_HIT_RADIUS_PX, HandleKind, HandleTarget, POINTER_DEAD_ZONE_PX, ProvisionalSlice,
    ScreenPoint, ScreenSize, SliceLine, SliceSide, Step, drain_value, flipped_mast,
    gesture::{apply_step, kind_from_int, kind_to_int, snap_mode, tier_label},
    handle_layout, hit_test,
    provisional::{
        cut_hides_tier, frame_updates_mast_cache, keep_allowed, resting_hint, session_outlives,
        surviving_facets, tier_step,
    },
    target::{DrawnFrame, camera_for_pose},
    test_support::{solved, tier},
    text,
};
use crate::{
    session::{DepthRule, EditorSession},
    test_support::{brilliant_session, girdle_main_corner, named, with_target},
};
use glam::Vec3;
use pleochroma::{
    geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier},
    optics::raytracer::Camera,
};
use pleochroma_cut_core::{Design, Edit, PreformSpec, TierTarget};
use pleochroma_solid::{
    facet_map::FacetMap,
    preview::{numbering_of_map, view::contain_fit},
};
use std::{sync::Arc, time::Duration};

mod anchor;
mod drags;
mod drain;
mod gesture_samples;
mod provisional;
mod slice_edits;
mod slice_lifecycle;

/// The frame whose facets `map` numbers, current (not held over).
fn drawn_as(map: &FacetMap) -> DrawnFrame {
    DrawnFrame {
        numbering: numbering_of_map(map),
        held_over: false,
    }
}

/// A vertical facet turned 45 degrees toward the camera, with its three handles on an
/// 800x600 pick frame; index 12 of 96 keeps the index tangent usable on screen.
fn target() -> HandleTarget {
    let t = tier("G1", 90.0, &[12.0], MeetConstraint::ScaleReference(0.5));
    let frame = FacetFrame::from_tier(&t, 12.0, 96, Vec3::new(0.5, 0.0, 0.0));
    let camera = Camera::new(0.0, 0.0, 4.0, 42.0).expect("a fixed pose is a valid camera");
    let size = ScreenSize::new(800.0, 600.0);
    let layout = handle_layout(&frame, &camera, size, 0.3).expect("in view");
    HandleTarget {
        tier: 1,
        frame,
        layout,
        label: "G1".to_string(),
        provisional: false,
        facet: None,
        driven_by: None,
    }
}

fn inputs(masts: Option<Vec<SolvedTier>>) -> GestureInputs {
    GestureInputs {
        start_angle_deg: 90.0,
        masts,
        anchor: GestureAnchor::default(),
        restore: None,
        dead_zone_px: POINTER_DEAD_ZONE_PX,
    }
}

// --- pointer <-> pick frame in a letterboxed view ----------------------------------

#[test]
fn a_handle_marker_drawn_in_a_letterboxed_view_is_grabbed_by_a_pointer_on_it() {
    // An 800x600 raster shown in a 1000x500 logical view: scale 5/6, bars left and right.
    let t = target();
    let fit = contain_fit(1000.0, 500.0, 800, 600).expect("a real view");
    assert!(fit.offset_x > 100.0 && fit.offset_y.abs() < 1e-3);
    // The grab radius keeps its on-screen size: 12 logical px are 14.4 raster px here.
    let radius = fit.length_to_image(HANDLE_HIT_RADIUS_PX);
    assert!((radius - 14.4).abs() < 1e-3);
    for kind in [HandleKind::Angle, HandleKind::Depth, HandleKind::Index] {
        let tip = t.layout.tip(kind);
        // Where the overlay draws the marker, and a click exactly there.
        let (logical_x, logical_y) = fit.to_view(tip.x, tip.y);
        let (px, py) = fit.to_image(logical_x, logical_y);
        assert!(
            (px - tip.x).abs() < 1e-3 && (py - tip.y).abs() < 1e-3,
            "{kind:?}: tip {tip:?} came back as ({px}, {py})"
        );
        let click = ScreenPoint::new(px, py);
        assert_eq!(hit_test(&t.layout, click, radius), Some(kind));
        assert_eq!(t.hit(click, radius), Some(kind));
        // Ten logical px beside the marker still grabs; twenty do not.
        let near = fit.to_image(logical_x + 10.0, logical_y);
        let far = fit.to_image(logical_x + 20.0, logical_y);
        assert_eq!(
            t.hit(ScreenPoint::new(near.0, near.1), radius),
            Some(kind),
            "{kind:?} 10 px away"
        );
        assert_ne!(
            t.hit(ScreenPoint::new(far.0, far.1), radius),
            Some(kind),
            "{kind:?} 20 px away"
        );
    }
}

// --- the gesture ---------------------------------------------------------------------

#[test]
fn a_depth_drag_needs_solved_masts_but_the_other_handles_do_not() {
    let t = target();
    let pointer = ScreenPoint::new(300.0, 200.0);
    let now = Duration::from_secs(3);
    assert!(ActiveDrag::begin(HandleKind::Depth, &t, inputs(None), pointer, now).is_none());
    for kind in [HandleKind::Angle, HandleKind::Index] {
        let drag =
            ActiveDrag::begin(kind, &t, inputs(None), pointer, now).expect("no masts needed");
        assert_eq!(drag.start.start_mast, 0.0);
        assert_eq!(drag.start.pointer, pointer);
        assert_eq!(drag.gesture_now, now);
    }
    let masts = vec![solved(0.4), solved(0.62)];
    let drag = ActiveDrag::begin(HandleKind::Depth, &t, inputs(Some(masts)), pointer, now)
        .expect("solved masts");
    assert_eq!(drag.start.start_mast, 0.62, "the dragged tier's own mast");
    assert_eq!(drag.opening_hint(None), "G1 -> mast 0.62");
}

/// What `drain_value`'s apply hook returns for a value that reached the design.
const fn applied_at(generation: u64) -> AppliedEdit {
    AppliedEdit {
        generation,
        replaced: None,
    }
}

#[test]
fn live_feedback_counts_the_tiers_whose_mast_followed_the_drag() {
    let t = target();
    let masts = vec![solved(0.4), solved(0.62), solved(0.8)];
    let mut drag = ActiveDrag::begin(
        HandleKind::Angle,
        &t,
        inputs(Some(masts)),
        ScreenPoint::default(),
        Duration::ZERO,
    )
    .expect("begins");
    let value = DragValue::AngleDeg(41.3);
    assert!(drain_value(&mut drag.progress, value, |_| Some(
        applied_at(1)
    )));
    let now = [solved(0.5), solved(0.7), solved(0.9)];
    let (hint, moved) = drag.live_feedback(Some(&now));
    assert_eq!(moved, vec![0, 2], "tier 1 is the dragged one");
    assert_eq!(hint, "G1 -> 41.3 deg, 2 other tiers follow");
    let (hint, moved) = drag.live_feedback(None);
    assert_eq!(moved, Vec::<usize>::new());
    assert_eq!(hint, "G1 -> 41.3 deg");
}

#[test]
fn only_a_committed_gesture_that_changed_something_toasts() {
    let t = target();
    let mut drag = ActiveDrag::begin(
        HandleKind::Angle,
        &t,
        inputs(None),
        ScreenPoint::default(),
        Duration::ZERO,
    )
    .expect("begins");
    assert_eq!(drag.done_toast(), None, "nothing applied yet");
    let value = DragValue::AngleDeg(41.3);
    assert!(drain_value(&mut drag.progress, value, |_| Some(
        applied_at(1)
    )));
    let toast = drag.done_toast().expect("a committed drag toasts");
    assert!(toast.contains("41.3") && toast.contains("Undo"), "{toast}");
    drag.provisional = true;
    assert_eq!(
        drag.done_toast(),
        None,
        "a provisional drag has no history entry"
    );
}

#[test]
fn one_gesture_of_session_edits_is_one_undo_step() {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("P1", 41.0, &[0.0, 12.0], MeetConstraint::MeetExisting),
        })
        .expect("add applies");
    session.history.end_coalesce_run();
    let now = Duration::from_secs(10);
    // The pointer sweeps through several values; every one is stamped with the
    // gesture's clock, so a pause longer than the coalescing window cannot split it.
    for deg in [41.3, 41.7, 42.4] {
        let applied = apply_step(&mut session, 0, Step::Angle(deg), now).expect("no error");
        assert!(applied.is_some());
    }
    assert_eq!(session.design.tiers[0].angle_deg, 42.4);
    session.history.end_coalesce_run();
    session
        .undo()
        .expect("undo applies")
        .expect("something to undo");
    assert_eq!(
        session.design.tiers[0].angle_deg, 41.0,
        "the whole sweep is one step"
    );
    assert_eq!(
        session.design.tiers.len(),
        1,
        "the earlier AddTier is still there"
    );
}

#[test]
fn a_depth_pin_reports_the_meet_it_replaced_only_once() {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("P1", 41.0, &[0.0], MeetConstraint::ScaleReference(0.5)),
        })
        .expect("add applies");
    session
        .apply(Edit::AddTier {
            index: 1,
            tier: tier(
                "P2",
                43.0,
                &[0.0],
                MeetConstraint::MeetNamed(vec!["P1".to_string()]),
            ),
        })
        .expect("add applies");
    session.history.end_coalesce_run();
    let now = Duration::from_secs(1);
    let first = apply_step(&mut session, 1, Step::Mast(0.6), now)
        .expect("no error")
        .expect("applied");
    assert_eq!(
        first.replaced,
        Some(DepthRule::Meet(MeetConstraint::MeetNamed(vec![
            "P1".to_string()
        ])))
    );
    let second = apply_step(&mut session, 1, Step::Mast(0.62), now)
        .expect("no error")
        .expect("applied");
    assert_eq!(second.replaced, None, "the tier is already pinned");
}

#[test]
fn the_handle_ints_the_ui_uses_round_trip_and_snap_follows_shift_and_the_pill() {
    for kind in [HandleKind::Angle, HandleKind::Depth, HandleKind::Index] {
        assert_eq!(kind_from_int(kind_to_int(kind)), Some(kind));
    }
    assert_eq!(kind_from_int(-1), None);
    assert_eq!(snap_mode(false, false), super::SnapMode::Coarse);
    assert_eq!(snap_mode(true, false), super::SnapMode::Fine);
    assert_eq!(snap_mode(true, true), super::SnapMode::Off);
    assert_eq!(
        tier_label(&tier("", 1.0, &[], MeetConstraint::MeetExisting), 4),
        "tier 5"
    );
}

// --- the provisional slice -----------------------------------------------------------

pub(super) fn committed_design() -> Design {
    let mut design = Design::fresh(PreformSpec::cylinder(96, 1.5, 1.0, 1.5), 96, 8, 1.54);
    design.tiers = vec![tier(
        "P1",
        -41.0,
        &[0.0, 12.0, 24.0, 36.0],
        MeetConstraint::ScaleReference(0.7),
    )];
    design
}

pub(super) fn slice_line() -> SliceLine {
    SliceLine {
        a: ScreenPoint::new(200.0, 300.0),
        b: ScreenPoint::new(600.0, 320.0),
        size: ScreenSize::new(800.0, 600.0),
        pose: pleochroma_solid::preview::CameraPose {
            yaw: 0.5,
            pitch: 0.3,
            roll: 0.0,
            distance: 4.0,
            pan: [0.0, 0.0],
        },
    }
}

pub(super) fn corners() -> Arc<Vec<Vec3>> {
    let mut points = Vec::new();
    for x in [-1.0_f32, 1.0] {
        for y in [-1.0_f32, 1.0] {
            for z in [-1.0_f32, 1.0] {
                points.push(Vec3::new(x, y, z));
            }
        }
    }
    Arc::new(points)
}

pub(super) fn build(design: &Design) -> ProvisionalSlice {
    ProvisionalSlice::build(slice_line(), SliceSide::Right, corners(), design, 7, true)
        .expect("a long line has a plane")
}

#[test]
fn landed_masts_become_a_one_shot_outline_of_the_provisional_facets() {
    let committed = committed_design();
    let mut slice = build(&committed);
    assert!(slice.take_outline_update(None).is_none(), "no masts yet");
    assert!(
        slice
            .place(
                &frame_geometry(),
                DrawnFrame {
                    numbering: 0,
                    held_over: false
                }
            )
            .is_none(),
        "no masts, no handles"
    );
    // Masts that do not describe the design are ignored.
    slice.note_masts(vec![solved(0.7)]);
    assert!(slice.take_outline_update(None).is_none());
    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    let (changed, ids) = slice.take_outline_update(None).expect("new masts");
    assert!(changed && !ids.is_empty());
    assert_eq!(slice.facet_count(), ids.len());
    assert!(
        slice.take_outline_update(None).is_none(),
        "nothing new the second time"
    );
    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    let (changed, again) = slice.take_outline_update(None).expect("new masts again");
    assert!(
        !changed && again == ids,
        "the same facets: nothing to redraw"
    );
    assert!(
        slice
            .hint(text::InputStyle::Pointer)
            .starts_with("New tier "),
        "{}",
        slice.hint(text::InputStyle::Pointer)
    );
}

#[test]
fn a_slice_that_touches_no_facet_of_the_stone_cannot_be_kept() {
    let committed = committed_design();
    let mut slice = build(&committed);
    assert!(!slice.may_keep(), "no frame has landed yet");
    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    let map = slice.facet_map().expect("the masts describe the design");
    let (map_facets, ids) = (map.facet_count(), map.facets_of_tier(1).to_vec());
    assert!(ids.len() >= 2, "a symmetric orbit has several facets");

    // A frame whose geometry has no centroid for any of the tier's ids: nothing
    // survives on the stone, so the facet has no area -- Keep is refused and the hint
    // says what to do.
    let mut geometry = frame_geometry();
    geometry.facet_centroids = Arc::new(vec![None; map_facets]);
    slice
        .take_outline_update(Some((&geometry, drawn_as(&map))))
        .expect("new masts");
    assert!(!slice.may_keep());
    assert_eq!(slice.facet_count(), 0);
    assert!(
        slice
            .hint(text::InputStyle::Pointer)
            .contains("depth handle inward"),
        "{}",
        slice.hint(text::InputStyle::Pointer)
    );

    // Centroids for two of the ids: those survive, and Keep is allowed.
    let mut centroids = vec![None; map_facets];
    centroids[ids[0] as usize] = Some(Vec3::ZERO);
    centroids[ids[1] as usize] = Some(Vec3::X);
    geometry.facet_centroids = Arc::new(centroids.clone());
    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    slice
        .take_outline_update(Some((&geometry, drawn_as(&map))))
        .expect("new masts");
    assert!(slice.may_keep());
    assert_eq!(slice.facet_count(), 2);
    let drawn = drawn_as(&map);
    assert_eq!(surviving_facets(&ids, &centroids, &map, drawn), Some(2));
    // A frame numbered another way says nothing, and neither does a held-over one.
    let renumbered = DrawnFrame {
        numbering: drawn.numbering ^ 1,
        ..drawn
    };
    assert_eq!(surviving_facets(&ids, &centroids, &map, renumbered), None);
    let held_over = DrawnFrame {
        held_over: true,
        ..drawn
    };
    assert_eq!(surviving_facets(&ids, &centroids, &map, held_over), None);
    assert!(keep_allowed(Some(1)) && !keep_allowed(Some(0)) && !keep_allowed(None));
}

#[test]
fn the_resting_hint_prefers_the_cut_slider_warning_then_the_tier_then_the_mode() {
    let committed = committed_design();
    let slice = build(&committed);
    assert_eq!(
        resting_hint(None, -1, false, true, text::InputStyle::Pointer),
        ""
    );
    assert_eq!(
        resting_hint(None, -1, true, true, text::InputStyle::Pointer),
        text::slice_mode_hint(true, text::InputStyle::Pointer)
    );
    assert_eq!(
        resting_hint(None, -1, true, false, text::InputStyle::Pointer),
        text::slice_mode_hint(false, text::InputStyle::Pointer)
    );
    assert_eq!(
        resting_hint(Some(&slice), -1, true, true, text::InputStyle::Pointer),
        slice.hint(text::InputStyle::Pointer)
    );
    assert_eq!(
        resting_hint(Some(&slice), -1, true, true, text::InputStyle::Touch),
        slice.hint(text::InputStyle::Touch)
    );
    assert_eq!(
        resting_hint(Some(&slice), 0, true, true, text::InputStyle::Pointer),
        text::SLICE_CUT_SLIDER_HINT,
        "the slider stops before the new tier"
    );
    assert!(cut_hides_tier(0, 1) && !cut_hides_tier(1, 1) && !cut_hides_tier(-1, 1));
    // The rough (`-2`) has no tier cut at all, so every tier is hidden, tier 0 too.
    assert!(cut_hides_tier(-2, 0) && cut_hides_tier(-2, 7));
    assert!(
        frame_updates_mast_cache(0)
            && !frame_updates_mast_cache(pleochroma_solid::preview::provisional_generation(3))
    );
}

/// One named edit of the provisional slice. It reports whether the design changed.
type SliceEdit<'a> = (&'a str, &'a dyn Fn(&mut ProvisionalSlice) -> bool);

/// Every edit of the provisional design (angle, depth, turn, Symmetric, Escape) takes
/// a new revision.
///
/// So the tag of a frame in flight when it landed no longer answers the session, while
/// the tag of the next replan does; a later session starts past it.
#[test]
fn an_edit_of_the_provisional_design_moves_the_revision_its_frames_must_carry() {
    let committed = committed_design();
    let mut slice = build(&committed);
    let snapshot = slice.snapshot().expect("a tier to snapshot");
    let angle = snapshot.tier.angle_deg;
    let mut in_flight = slice.generation();
    assert!(slice.answers(in_flight));
    assert!(!slice.answers(7), "a committed generation answers nothing");
    let edits: [SliceEdit<'_>; 4] = [
        ("angle", &|s| {
            s.apply_step(Step::Angle(angle + 3.0)).is_some()
        }),
        ("depth", &|s| s.apply_step(Step::Mast(0.9)).is_some()),
        ("turn", &|s| s.apply_step(Step::Teeth(1)).is_some()),
        ("symmetric", &|s| s.rebuild_indices(false)),
    ];
    for (name, edit) in edits {
        assert!(edit(&mut slice), "{name} changes the design");
        assert!(!slice.answers(in_flight), "{name}: the old frame is stale");
        assert!(slice.answers(slice.generation()), "{name}");
        in_flight = slice.generation();
    }
    assert!(slice.restore(snapshot));
    assert!(!slice.answers(in_flight), "Escape is an edit too");
    let next = ProvisionalSlice::next_revision(Some(&slice), 0);
    assert!(next > slice.revision);
    assert_eq!(ProvisionalSlice::next_revision(None, 9), 9);
    assert_eq!(build(&committed).with_revision(next).revision, next);
}

/// The Cut slider counts cutting steps, and a provisional tier's step is its position in the
/// cutting order, not its stored index: the hint must follow the step, or it appears one step
/// too late (or too early).
#[test]
fn the_resting_hint_follows_the_cutting_step_not_the_stored_index() {
    let committed = Design::concave_fixture();
    let slice = build(&committed);
    let step = tier_step(&slice.design, slice.tier_index).expect("the tier is a step");
    assert_ne!(
        step, slice.tier_index,
        "a concave step moves the tier in the cutting order"
    );
    let cutoff = |through: usize| i32::try_from(through).expect("a small step");
    // Stopping just short of its own step hides the tier; reaching it shows it.
    let hidden_through = step.checked_sub(1).map(cutoff).expect("not the first step");
    assert_eq!(
        resting_hint(
            Some(&slice),
            hidden_through,
            true,
            true,
            text::InputStyle::Pointer
        ),
        text::SLICE_CUT_SLIDER_HINT
    );
    assert_eq!(
        resting_hint(
            Some(&slice),
            cutoff(step),
            true,
            true,
            text::InputStyle::Pointer
        ),
        slice.hint(text::InputStyle::Pointer)
    );
    // Without concave tiers the rule is the same: the provisional tier is stored last (index
    // 5, after the two crown tiers) but is pavilion-side, so the cutting order puts it right
    // after the three pavilion and girdle tiers -- step 3, not 5.
    let mut flat = committed;
    flat.concave_tiers.clear();
    flat.concave_tier_ids.clear();
    let slice = build(&flat);
    assert_eq!(slice.tier_index, 5);
    assert_eq!(tier_step(&slice.design, slice.tier_index), Some(3));
}

/// A frame geometry with no centroids: enough to prove `place` needs masts first.
fn frame_geometry() -> pleochroma_solid::preview::FrameGeometry {
    let corner_points = corners();
    pleochroma_solid::preview::FrameGeometry {
        corner_facets: Arc::new(vec![Vec::new(); corner_points.len()]),
        corner_points,
        facet_centroids: Arc::new(Vec::new()),
        bounding_radius: 1.5,
        camera: pleochroma_solid::preview::CameraPose {
            roll: 0.0,
            pan: [0.0, 0.0],
            yaw: 0.5,
            pitch: 0.3,
            distance: 4.0,
        },
        size: (800, 600),
        diagram: None,
        visible_tiers: None,
    }
}

#[test]
fn a_discard_says_why_and_only_a_selection_change_skips_the_replan() {
    assert!(DiscardReason::User.replans());
    assert!(DiscardReason::DesignChanged.replans());
    assert!(!DiscardReason::SelectionChanged.replans());
    assert_eq!(
        DiscardReason::User.toast("C3"),
        text::slice_discarded_toast("C3")
    );
    assert!(
        DiscardReason::DesignChanged
            .toast("C3")
            .contains("design changed")
    );
    assert!(
        DiscardReason::SelectionChanged
            .toast("C3")
            .contains("another tier")
    );
    assert!(session_outlives(3, 3) && !session_outlives(3, 4));
    assert!(!session_outlives(4, 3), "an undo went back");
}

#[test]
fn a_preview_ends_a_slice_with_its_own_words() {
    assert!(DiscardReason::PreviewStarted.replans());
    assert_eq!(
        DiscardReason::PreviewStarted.toast("C3"),
        "Slice discarded: a preview was started."
    );
}

#[test]
fn a_depth_drag_keeps_the_first_replacement_and_undo_restores_the_whole_rule() {
    for (rule, expected) in [
        (
            DepthRule::Target(TierTarget::DepthMm(1.0)),
            "Pinned P2 at mast 0.81. Undo restores the old depth. The previous rule was cut to depth 1.00 mm.",
        ),
        (
            DepthRule::Pick,
            "Pinned P2 at mast 0.81. Undo restores the old depth. It met a picked corner before.",
        ),
        (
            DepthRule::Meet(named(&["Girdle", "Pavilion Main"])),
            "Pinned P2 at mast 0.81. Undo restores the old depth. It met Girdle, Pavilion Main before; Undo restores that.",
        ),
    ] {
        let mut session = brilliant_session();
        match &rule {
            DepthRule::Target(value) => with_target(&mut session, 6, *value),
            DepthRule::Pick => {
                let corner = girdle_main_corner(&session);
                assert!(session.pick_meet_corner(6, &corner).unwrap().is_some());
            }
            DepthRule::Meet(meet) => session.design.tiers[6].constraint = meet.clone(),
        }
        let mut handle = target();
        handle.tier = 6;
        handle.label = "P2".to_string();
        let original = session.design.tiers[6].constraint.clone();
        let previous_target = session.design.tier_target(6);
        let previous_pick = session.design.tier_meet_pick(6).copied();
        let mut drag = ActiveDrag::begin(
            HandleKind::Depth,
            &handle,
            inputs(Some(session.design.solve().unwrap())),
            ScreenPoint::default(),
            Duration::from_secs(2),
        )
        .unwrap();
        for (tick, mast) in [0.0, 0.77, 0.81].into_iter().enumerate() {
            let step = drag.progress.plan(DragValue::Mast(mast)).unwrap();
            let applied = apply_step(&mut session, 6, step, drag.gesture_now)
                .unwrap()
                .unwrap();
            assert_eq!(applied.replaced.as_ref(), (tick == 0).then_some(&rule));
            drag.progress.record(step, applied);
            assert_eq!(drag.progress.replaced.as_ref(), Some(&rule));
            assert_eq!(session.design.tier_target(6), None);
            assert_eq!(session.design.tier_meet_pick(6), None);
            assert_eq!(
                session.design.tiers[6].constraint,
                MeetConstraint::ScaleReference(mast)
            );
        }
        assert_eq!(drag.done_toast().as_deref(), Some(expected));
        assert!((session.design.solve().unwrap()[6].mast - 0.81).abs() < 1e-9);
        assert!(session.undo().unwrap().is_some());
        assert_eq!(session.design.tiers[6].constraint, original);
        assert_eq!(session.design.tier_target(6), previous_target);
        assert_eq!(session.design.tier_meet_pick(6), previous_pick.as_ref());
        assert!(session.redo().unwrap().is_some());
        assert_eq!(session.design.tier_target(6), None);
        assert_eq!(session.design.tier_meet_pick(6), None);
        assert_eq!(
            session.design.tiers[6].constraint,
            MeetConstraint::ScaleReference(0.81)
        );
    }
}

#[test]
fn the_pin_message_uses_the_shown_name_and_names_the_displaced_rule() {
    let mut session = brilliant_session();
    session.design.tiers[6].name = "P2".to_string();
    let pin = |rule| text::pin_toast(&session.design, 6, 0.81, Some(&rule));
    assert_eq!(
        pin(DepthRule::Pick),
        "Pinned P2 at 0.8100 (was: picked corner)"
    );
    assert_eq!(
        pin(DepthRule::Meet(named(&["Girdle", "Pavilion Main"]))),
        "Pinned P2 at 0.8100 (was: meets Girdle, Pavilion Main)"
    );
    assert_eq!(
        pin(DepthRule::Meet(MeetConstraint::MeetExisting)),
        "Pinned P2 at 0.8100 (was: unspecified vertex)"
    );
    session.design.tiers[0].name.clear();
    assert_eq!(
        text::pin_toast(&session.design, 0, 0.81, None),
        "Pinned T at 0.8100"
    );
}

#[test]
fn a_new_slice_starts_at_a_real_scale_and_a_provisional_pin_replaces_only_its_own_rule() {
    let mut session = brilliant_session();
    with_target(&mut session, 6, TierTarget::DepthMm(1.0));
    let mut slice = build(&session.design);
    let at = slice.tier_index;
    assert!(matches!(
        slice.tier().unwrap().constraint,
        MeetConstraint::ScaleReference(_)
    ));
    assert_eq!(slice.design.tier_target(at), None);
    assert_eq!(slice.design.tier_meet_pick(at), None);
    let mut snapshot = slice.snapshot().unwrap();
    snapshot.tier.constraint = named(&["Girdle"]);
    assert!(slice.restore(snapshot));
    assert_eq!(
        slice.apply_step(Step::Mast(0.0)).unwrap().replaced,
        Some(DepthRule::Meet(named(&["Girdle"])))
    );
    let id = slice.design.tier_id_at(at).unwrap();
    Arc::make_mut(&mut slice.design)
        .tier_targets
        .insert(id, TierTarget::DepthMm(2.0));
    let committed = session.design.solve().unwrap();
    let (seed, dirty) = slice.replan_chain(Some(&committed));
    assert!(seed.is_none() && dirty.is_empty());
    assert_eq!(
        slice.apply_step(Step::Mast(0.0)).unwrap().replaced,
        Some(DepthRule::Target(TierTarget::DepthMm(2.0)))
    );
    assert_eq!(slice.design.tier_target(at), None);
    assert_eq!(slice.apply_step(Step::Mast(0.8)).unwrap().replaced, None);
    assert_eq!(slice.design.tier_target(6), Some(TierTarget::DepthMm(1.0)));
}
