//! The desktop's Slice tool runs on the editor crate's provisional session: these drive the
//! functions its callbacks call, on the session the window holds.
//!
//! No survival evidence outlives an edit of the tier.

use super::{
    super::SESSION, apply_step, end_message, end_wait_for, is_active, land_outline, note_masts,
    provisional_hint_text, restore_session, resting_hint, start_session, state::SliceState,
    take_replan, with_provisional, with_provisional_ref,
};
use crate::{
    MainWindow, ManipulateModel, SolidPreviewModel, ViewportModel, gui::editor::state::EditorState,
};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle as _;
use glam::Vec3;
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Edit, TierTarget};
use pleochroma_editor::manipulate::{
    DiscardReason, DragProgress, DragValue, DrawnFrame, ProvisionalSlice, ScreenPoint, ScreenSize,
    SliceLine, SliceSide, Step, drain_value, text,
};
use pleochroma_solid::preview::{CameraPose, FrameGeometry, numbering_of_map};
use std::sync::Arc;

#[test]
fn keep_ends_the_slice_before_it_asks_for_the_new_picture() {
    let source = pleochroma_cut_test_support::app_source::source(
        "src/gui/editor/manipulate/slice/keep.rs",
    );
    let code = source.code();
    let (_, functions) = code.split_once("fn keep(").expect("Keep handler");
    let (keep, finish) = functions.split_once("fn finish_keep(").expect("Keep cleanup");
    let end = keep.find("tear_down(").expect("end the slice");
    let replan = keep.find("submit_preview_replan(").expect("plan the kept tier");
    assert!(end < replan);
    assert!(!finish.contains("tear_down("));

    let code = slice_source().code();
    let discard = body(&code, "fn discard(");
    let end = discard.find("tear_down(").expect("end the slice");
    let replan = discard
        .find("replan_committed(")
        .expect("plan the committed design");
    assert!(end < replan);
}

#[test]
fn ending_a_slice_retires_its_picture() {
    let source = slice_source();
    let code = source.code();
    let tear_down = body(&code, "fn tear_down(");
    assert!(tear_down.contains("retire_picture()"));
    assert!(tear_down.contains("set_planes_override(None)"));

    // The module doc is the run of comment lines the file starts with.
    let doc = source
        .comments()
        .into_iter()
        .enumerate()
        .take_while(|(index, comment)| comment.line == index + 1)
        .map(|(_, comment)| comment.text)
        .collect::<Vec<_>>()
        .join(" ");
    let (_, section) = doc
        .split_once("# Keeping the provisional picture on screen")
        .expect("the section on the provisional picture");
    assert!(section.contains("retire_picture"), "{section}");
}

fn slice_source() -> pleochroma_rules::SourceText {
    pleochroma_cut_test_support::app_source::source("src/gui/editor/manipulate/slice/mod.rs")
}

/// The text of the top-level function that starts with `head`, up to its closing brace.
fn body<'a>(code: &'a str, head: &str) -> &'a str {
    let (_, rest) = code.split_once(head).expect("the function");
    rest.split_once("\n}").expect("its closing brace").0
}

/// A slice line across the middle of an 800x600 frame, seen from a fixed camera.
fn line() -> SliceLine {
    SliceLine {
        a: ScreenPoint::new(200.0, 300.0),
        b: ScreenPoint::new(600.0, 320.0),
        size: ScreenSize::new(800.0, 600.0),
        pose: CameraPose {
            yaw: 0.5,
            pitch: 0.3,
            roll: 0.0,
            distance: 4.0,
            pan: [0.0, 0.0],
        },
    }
}

/// The eight corners of a cube: a stand-in for the committed stone.
fn corners() -> Arc<Vec<Vec3>> {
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

/// An editor whose design has one pavilion tier, on a 96 wheel, 8-fold without a mirror.
fn editor() -> EditorState {
    let mut state = EditorState::fresh();
    state
        .apply(Edit::AddTier {
            index: 0,
            tier: ConstraintTier {
                angle_deg: -41.0,
                name: "Pavilion Main".to_owned(),
                indices: vec![0.0, 24.0, 48.0, 72.0],
                constraint: MeetConstraint::ScaleReference(0.7),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
        })
        .expect("add must apply");
    state.design.meta.gear_teeth = 96;
    state.design.meta.symmetry_order = 8;
    state.design.meta.mirror = false;
    state
}

/// Holds a fresh symmetric slice of [`editor`] whose anchor is tooth 6; the sign of its
/// angle.
fn hold_slice(state: &EditorState) -> f64 {
    release();
    start_session(state, line(), SliceSide::Right, corners(), true, false).expect("a plane");
    with_provisional(|p| {
        p.snapped.index = 6.0;
        assert!(p.rebuild_indices(true));
        p.tier().expect("the tier").angle_deg.signum()
    })
    .expect("the session")
}

fn release() {
    SESSION.with_mut(|cell| drop(cell.slice.end()));
}

fn held<R>(f: impl FnOnce(&ProvisionalSlice) -> R) -> R {
    with_provisional_ref(f).expect("the session")
}

fn indices() -> Vec<f64> {
    held(|p| p.tier().expect("the tier").indices.clone())
}

fn angle() -> f64 {
    held(|p| p.tier().expect("the tier").angle_deg)
}

/// What the drag does with one pointer value.
fn drag(progress: &mut DragProgress, value: DragValue) -> bool {
    drain_value(progress, value, apply_step)
}

/// Solved rows for [`editor`] plus the provisional tier at `mast`.
fn rows(mast: f64) -> Vec<SolvedTier> {
    vec![SolvedTier::given(0.7), SolvedTier::given(mast)]
}

/// Lands a provisional frame that shows every facet, the new tier solved at `mast`; what
/// the window would outline and whether it raises the depth-cut event.
fn land(mast: f64) -> (bool, Vec<u32>, bool) {
    let generation = held(ProvisionalSlice::generation);
    note_masts(generation, rows(mast));
    end_wait_for(generation, true);
    let map = with_provisional(ProvisionalSlice::facet_map)
        .flatten()
        .expect("the masts describe the design");
    let points = corners();
    let geometry = FrameGeometry {
        corner_facets: Arc::new(vec![Vec::new(); points.len()]),
        corner_points: points,
        facet_centroids: Arc::new(vec![Some(Vec3::ZERO); map.facet_count()]),
        bounding_radius: 1.5,
        camera: line().pose,
        size: (800, 600),
        diagram: None,
        visible_tiers: None,
    };
    let drawn = DrawnFrame {
        numbering: numbering_of_map(&map),
        held_over: false,
    };
    land_outline(Some((&geometry, drawn))).expect("new masts")
}

/// Fails when the text of the Slice tool or of a facet that is not kept is written where the
/// picture does not offer the tool.
#[test]
fn the_resting_hint_waits_with_its_tool() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = editor();
        let model = ui.global::<ManipulateModel>();
        model.set_slice_symmetric(true);
        ui.global::<ViewportModel>().set_view_owner(1);
        let tool = || text::slice_mode_hint(true, text::InputStyle::Pointer);
        let written = |slice_mode: bool, mode: i32| {
            model.set_slice_mode(slice_mode);
            ui.global::<SolidPreviewModel>().set_view_mode(mode);
            model.set_hint_text("before".into());
            resting_hint(&ui);
            model.get_hint_text().to_string()
        };
        release();
        assert_eq!(written(true, 0), tool());
        assert_eq!(written(true, 1), "");
        assert_eq!(written(true, 3), "");
        assert_eq!(written(false, 0), "");

        hold_slice(&state);
        let kept = || provisional_hint_text().expect("the session");
        assert_eq!(written(true, 0), kept());
        assert_eq!(written(true, 4), "");
        assert!(is_active(), "the facet waits");
        assert_eq!(written(true, 5), kept());
        release();
    });
}

/// A facet whose angle handle is dragged to 0 is one table or culet facet: no index
/// positions, nothing to turn, and the orbit comes back when it leaves 0.
#[test]
fn a_slice_dragged_to_angle_zero_keeps_one_facet_without_index_positions() {
    let state = editor();
    let sign = hold_slice(&state);
    let orbit = vec![6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];
    assert_eq!(indices(), orbit);
    let mut progress = DragProgress::default();

    // Control: a normal angle keeps the orbit, and a turn moves it.
    assert!(drag(&mut progress, DragValue::AngleDeg(35.0 * sign)));
    assert_eq!(indices(), orbit);

    assert!(drag(&mut progress, DragValue::AngleDeg(0.0)));
    assert!(
        indices().is_empty(),
        "a table or culet has no index positions"
    );
    let hint = provisional_hint_text().expect("the session");
    assert!(
        hint.contains("1 facet at 0.0 deg.") && !hint.contains("index "),
        "{hint}"
    );
    let design = held(|p| Arc::clone(&p.design));
    assert!(!drag(&mut progress, DragValue::IndexTeeth(1)));
    assert!(held(|p| Arc::ptr_eq(&p.design, &design)), "nothing changed");
    // The Symmetric pill gives no orbit at 0 either.
    with_provisional(|p| p.rebuild_indices(true));
    assert_eq!(indices().len(), 0);

    assert!(drag(&mut progress, DragValue::AngleDeg(30.0 * sign)));
    assert_eq!(indices(), orbit);
    assert!(apply_step(Step::Teeth(1)).is_some());
    assert_eq!(
        indices(),
        vec![7.0, 19.0, 31.0, 43.0, 55.0, 67.0, 79.0, 91.0]
    );
    release();
}

#[test]
fn an_angle_drag_stops_at_ninety_degrees() {
    let state = editor();
    let sign = hold_slice(&state);
    assert!(apply_step(Step::Angle(120.0 * sign)).is_some());
    assert_eq!(angle().to_bits(), (90.0 * sign).to_bits());
    release();
}

/// A depth pin replaces a target on the tier, says so, and Escape brings the target back.
#[test]
fn a_depth_drag_replaces_the_tiers_rule_and_escape_restores_it() {
    let state = editor();
    hold_slice(&state);
    with_provisional(|p| {
        let index = p.tier_index;
        Arc::make_mut(&mut p.design)
            .apply_edit(Edit::SetTierTarget {
                index,
                target: Some(TierTarget::DepthMm(1.0)),
            })
            .expect("the tier takes a target");
    });
    let snapshot = held(|p| p.gesture_inputs(0, 0.0))
        .and_then(|inputs| inputs.restore)
        .expect("a snapshot");
    let replaced = apply_step(Step::Mast(0.6)).expect("pinned").replaced;
    assert!(replaced.is_some(), "the drag reports what it replaced");
    assert_eq!(held(|p| p.design.tier_target(p.tier_index)), None);
    assert!(restore_session(snapshot));
    assert_eq!(
        held(|p| p.design.tier_target(p.tier_index)),
        Some(TierTarget::DepthMm(1.0))
    );
    release();
}

/// The depth-cut lesson event: once, for the frame that answers a depth edit.
#[test]
fn the_frame_that_answers_a_depth_drag_raises_the_cut_event_once() {
    let state = editor();
    hold_slice(&state);
    assert!(!land(0.6).2, "nothing was dragged yet");
    assert!(apply_step(Step::Mast(0.55)).is_some());
    assert!(land(0.55).2);
    let generation = held(ProvisionalSlice::generation);
    note_masts(generation, rows(0.55));
    assert_eq!(
        with_provisional(ProvisionalSlice::take_depth_cut),
        Some(false)
    );
    release();
}

#[test]
fn a_frame_with_a_failed_solve_is_no_picture_of_the_slice() {
    let state = editor();
    hold_slice(&state);
    land(0.6);
    assert!(held(ProvisionalSlice::may_keep));
    let mut failed = rows(0.6);
    failed[0].strategy = SolveStrategy::Failed;
    note_masts(held(ProvisionalSlice::generation), failed);
    assert!(held(|p| p.masts.is_none() && !p.may_keep()));
    release();
}

#[test]
fn the_first_replan_chains_from_the_committed_masts() {
    let state = editor();
    hold_slice(&state);
    let plan = take_replan(Some(&[SolvedTier::given(0.7)])).expect("the session");
    assert_eq!(plan.dirty.into_iter().collect::<Vec<_>>(), [1]);
    assert_eq!(plan.last_solved.map(|rows| rows.len()), Some(2));
    assert_eq!(plan.generation, held(ProvisionalSlice::generation));
    // Control: without them it is a full solve.
    let plan = take_replan(None).expect("the session");
    assert!(plan.last_solved.is_none() && plan.dirty.is_empty());
    release();
}

#[test]
fn an_edit_of_the_provisional_tier_disables_keep_at_once() {
    let edits = [Step::Angle(35.0), Step::Mast(0.8), Step::Teeth(1)];
    let state = editor();
    for step in edits {
        let sign = hold_slice(&state);
        land(0.6);
        assert!(held(ProvisionalSlice::may_keep), "{step:?}: a landed frame");
        let step = match step {
            Step::Angle(deg) => Step::Angle(deg * sign),
            other => other,
        };
        assert!(apply_step(step).is_some(), "{step:?} changes the tier");
        assert!(!held(ProvisionalSlice::may_keep), "{step:?}");
    }
    hold_slice(&state);
    land(0.6);
    assert_eq!(with_provisional(|p| p.rebuild_indices(false)), Some(true));
    assert!(!held(ProvisionalSlice::may_keep), "the Symmetric pill");
    release();
}

#[test]
fn a_frame_in_flight_when_an_edit_lands_does_not_land_for_the_new_design() {
    let state = editor();
    let sign = hold_slice(&state);
    take_replan(None);
    let in_flight = held(ProvisionalSlice::generation);
    assert!(apply_step(Step::Angle(35.0 * sign)).is_some());
    take_replan(None);

    end_wait_for(in_flight, true);
    note_masts(in_flight, rows(0.6));
    assert!(held(|p| p.is_awaiting() && p.masts.is_none()));
    assert_eq!(
        held(ProvisionalSlice::keep_refusal),
        Some("The picture is still updating: press Keep again in a moment.")
    );
    let current = held(ProvisionalSlice::generation);
    // A camera-follow frame (not planned) of the current revision answers no replan.
    end_wait_for(current, false);
    assert!(held(ProvisionalSlice::is_awaiting));
    end_wait_for(current, true);
    note_masts(current, rows(0.6));
    assert!(held(|p| !p.is_awaiting() && p.masts.is_some()));
    release();
}

/// Flip keeps the depth dragged in, at a later revision than the session it replaces.
#[test]
fn flip_keeps_the_dragged_depth() {
    let state = editor();
    hold_slice(&state);
    let (tangent, revision) = held(|p| (p.tangent_mast, p.revision));
    assert!(apply_step(Step::Mast(tangent - 0.2)).is_some());
    start_session(&state, line(), SliceSide::Left, corners(), true, true).expect("a plane");
    let (other, mast, later) = held(|p| {
        let MeetConstraint::ScaleReference(mast) = p.tier().expect("the tier").constraint else {
            panic!("a slice is pinned by its scale reference");
        };
        (p.tangent_mast, mast, p.revision)
    });
    assert!((other - mast - 0.2).abs() < 1e-9, "{mast} against {other}");
    assert!(later > revision);
    release();
}

/// The new tier takes the code the tables show for it: the second pavilion tier is P2.
#[test]
fn a_new_slice_is_named_by_its_shown_code() {
    let state = editor();
    release();
    let label = start_session(&state, line(), SliceSide::Right, corners(), true, false);
    assert_eq!(label.as_deref(), Some("P2"));
    assert_eq!(
        held(|p| end_message(p, DiscardReason::DesignChanged)),
        "Slice discarded: the design changed."
    );
    assert_eq!(
        held(|p| end_message(p, DiscardReason::SelectionChanged)),
        "Slice discarded: another tier was selected."
    );
    release();
}

/// A later session (a second line, Flip, one after a discard) never reuses a revision of an
/// earlier one, so its frames cannot be taken for the earlier session's.
#[test]
fn a_new_session_starts_past_the_revisions_of_the_one_before() {
    let state = editor();
    let fresh = || {
        ProvisionalSlice::build(
            line(),
            SliceSide::Right,
            corners(),
            &state.design,
            state.current_generation(),
            true,
        )
        .expect("a plane")
    };
    let mut tool = SliceState::new();
    tool.begin(fresh());
    let first = tool.provisional.as_mut().expect("first");
    assert!(first.apply_step(Step::Mast(0.6)).is_some());
    let last = first.revision;
    tool.begin(fresh());
    let second = tool.provisional.as_ref().expect("second").revision;
    assert!(second > last, "a replaced session: {second} after {last}");
    assert!(tool.end().is_some());
    tool.begin(fresh());
    let third = tool.provisional.as_ref().expect("third").revision;
    assert!(third > second, "after a discard: {third} after {second}");
}

/// Keep availability: the hint bar's
/// Keep button binds `enabled` to
/// `ManipulateModel.provisional_keep_enabled`, so the control is disabled exactly while
/// Rust's `may_keep` says Keep may not commit. Without the binding the button
/// stays enabled after an edit and while a picture is awaited.
#[test]
fn the_keep_button_is_bound_to_the_keep_enabled_property() {
    let bar = include_str!("../../../../../ui/components/solid_viewport/hint_bar.slint")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let label = bar
        .find("text: ManipulateModel.provisional_label == \"\"")
        .expect("the Keep button");
    let end = bar[label..]
        .find("clicked =>")
        .map(|offset| label + offset)
        .expect("the Keep button's click");
    let keep = &bar[label..end];
    assert!(
        keep.contains("enabled: ManipulateModel.provisional_keep_enabled;"),
        "the Keep button must bind its `enabled` to the model property: {keep}"
    );
    // The pill is a custom component: it declares `enabled` itself and passes it to its
    // focus and touch areas, so a disabled Keep takes no pointer, keyboard or
    // accessibility input.
    assert!(bar.contains("in property <bool> enabled: true;"));
    assert!(bar.contains("hint_focus := FocusScope { enabled: root.enabled;"));
    assert!(bar.contains("hint_touch := TouchArea { enabled: root.enabled;"));
    let model = include_str!("../../../../../ui/models/manipulate.slint");
    assert!(
        model.contains("in property <bool> provisional_keep_enabled: false;"),
        "ManipulateModel carries the property Rust writes"
    );
}
