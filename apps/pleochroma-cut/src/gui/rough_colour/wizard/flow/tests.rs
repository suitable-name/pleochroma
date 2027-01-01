use super::*;
use crate::gui::rough_colour::wizard::{
    fitwork::SurfaceChoice,
    host::{STEP_RUNNING, edit_refusal, progress_allowed},
    brush::BrushMode,
    state::DragRefusal,
    steps::Step,
    test_fixtures::{cylinder_state, fitted_state, image, ready_state},
    work::{CameraChoice, build_calibration},
    zone_rows::{ShapeKind, default_shape},
};
use pleochroma_cut_core::rough_plan::{
    colour_fit::zones::ZoneParameter,
    photometry::{PixelMask, flag},
};
use std::cell::Cell;

fn lock_r_out() -> ZoneEdit {
    ZoneEdit::Lock {
        zone: 1,
        parameter: ZoneParameter::ROut,
    }
}

/// A lock change is one Undo step, and Undo takes the lock back.
#[test]
fn a_lock_change_is_undone_with_the_undo_button() {
    let mut state = cylinder_state();
    assert!(matches!(state.apply_lock_change(&lock_r_out()), Ok(true)));
    assert!(state.locks.is_locked(1, ZoneParameter::ROut));
    assert_eq!(state.zone_undo.len(), 1);
    // Locking again changes nothing and adds no step.
    assert!(matches!(state.apply_lock_change(&lock_r_out()), Ok(false)));
    assert_eq!(state.zone_undo.len(), 1);
    assert!(state.undo_zone_edit());
    assert!(!state.locks.is_locked(1, ZoneParameter::ROut));
    // A refused change leaves the list alone.
    let missing = ZoneEdit::Lock {
        zone: 9,
        parameter: ZoneParameter::ROut,
    };
    assert!(state.apply_lock_change(&missing).is_err());
    assert_eq!(
        state.zone_undo,
        [] as [super::super::state::ZoneSnapshot; 0]
    );
}

/// Refine promises Undo, so it saves the geometry it replaces.
#[test]
fn a_refinement_can_be_undone() {
    let mut state = cylinder_state();
    let before = state.geometry.clone();
    let mut refined = before.clone().unwrap();
    refined.zones.pop();
    state.adopt_refined(refined.clone());
    assert_eq!(state.geometry, Some(refined));
    assert!(state.undo_zone_edit());
    assert_eq!(state.geometry, before);
}

/// A failed or empty run clears the older suggestions.
#[test]
fn a_failed_suggestion_run_does_not_leave_old_suggestions() {
    let mut state = cylinder_state();
    let suggestion = ZoneSuggestion {
        shape: default_shape(ShapeKind::Cylinder, glam::DVec3::ZERO, 12.0),
        score: 0.5,
        views_supporting: 2,
        rms_mm: 0.1,
        boundary_points: 10,
        labels: [0, 1],
        target_label: 0,
        target_centre: [0.0; 3],
    };
    assert_eq!(
        state.replace_suggestions(Ok(vec![suggestion.clone()])),
        Ok(1)
    );
    assert_eq!(state.suggestions.len(), 1);
    assert_eq!(
        state.replace_suggestions(Err("The fit failed.".to_owned())),
        Err("The fit failed.".to_owned())
    );
    assert_eq!(state.suggestions, [] as [ZoneSuggestion; 0]);
    state.suggestions = vec![suggestion];
    assert_eq!(state.replace_suggestions(Ok(Vec::new())), Ok(0));
    assert_eq!(state.suggestions, [] as [ZoneSuggestion; 0]);
}

fn suggestion(score: f64) -> ZoneSuggestion {
    ZoneSuggestion {
        shape: default_shape(ShapeKind::Cylinder, glam::DVec3::ZERO, 12.0),
        score,
        views_supporting: 2,
        rms_mm: 0.1,
        boundary_points: 10,
        labels: [0, 1],
        target_label: 0,
        target_centre: [0.0; 3],
    }
}

/// A cylinder state with a fit and two suggestions.
fn suggested() -> State {
    let mut state = cylinder_state();
    state.fit = fitted_state().fit;
    state.suggestions = vec![suggestion(0.5), suggestion(0.4)];
    state
}

#[test]
fn suggestions_go_with_their_fit() {
    let edit = ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value: 4.0,
    };

    let mut state = suggested();
    state.forget_fit();
    assert!(state.suggestions.is_empty(), "forget_fit");

    let mut state = suggested();
    state.apply_zone_edit(&edit).expect("a radius");
    assert!(state.suggestions.is_empty(), "an edit");

    let mut state = suggested();
    state.apply_zone_edit(&edit).expect("a radius");
    state.suggestions = vec![suggestion(0.5)];
    assert!(state.undo_zone_edit());
    assert!(state.suggestions.is_empty(), "undo");

    let mut state = suggested();
    state.forget_computed();
    assert!(state.suggestions.is_empty(), "forget_computed");
}

#[test]
fn an_accepted_suggestion_leaves_the_list_and_the_others_stay() {
    let mut state = suggested();
    assert_eq!(state.accept_suggestion(0), Ok(true));
    assert_eq!(state.geometry.as_ref().map(|g| g.zones.len()), Some(2));
    assert_eq!(state.selected_zone, 2);
    let left: Vec<f64> = state.suggestions.iter().map(|s| s.score).collect();
    assert_eq!(left, [0.4]);

    assert_eq!(state.accept_suggestion(5), Ok(false));
    assert_eq!(state.geometry.as_ref().map(|g| g.zones.len()), Some(2));
    assert_eq!(state.suggestions.len(), 1);

    let mut full = suggested();
    for _ in 0..3 {
        full.add_zone(default_shape(ShapeKind::HalfSpace, glam::DVec3::ZERO, 12.0))
            .expect("room for a zone");
    }
    full.suggestions = vec![suggestion(0.5), suggestion(0.4)];
    assert!(full.accept_suggestion(1).is_err());
    assert_eq!(full.geometry.as_ref().map(|g| g.zones.len()), Some(4));
    let kept: Vec<f64> = full.suggestions.iter().map(|s| s.score).collect();
    assert_eq!(kept, [0.5, 0.4]);
}

#[test]
fn the_band_changes_only_together_with_the_masks() {
    let mut state = ready_state();
    state.fit = fitted_state().fit;
    if let Some(view) = state.prepared[0].as_mut().map(Arc::make_mut) {
        view.paint([0.5, 0.5], 0.75, BrushMode::Exclude);
    }
    assert_eq!(state.edge_band_px, 3);
    let grid = state.prepared[0].as_ref().expect("view 0").grid;
    let mut mask = PixelMask::new(grid.width, grid.height).expect("a small mask");
    mask.set(1, 1, flag::EDGE_BAND);
    let marks = state.prepared[0].as_ref().expect("view 0").masks.user().count(flag::USER);
    let other = state.prepared[1].as_ref().expect("view 1").masks.auto().clone();

    state.take_masks(8, vec![(0, mask.clone()), (99, mask)]);

    assert_eq!(state.edge_band_px, 8);
    let view = state.prepared[0].as_ref().expect("view 0");
    assert_eq!(view.masks.auto().count(flag::EDGE_BAND), 1);
    assert_eq!(view.masks.user().count(flag::USER), marks);
    assert_eq!(
        *state.prepared[1].as_ref().expect("view 1").masks.auto(),
        other
    );
    assert!(state.fit.is_none());
}

#[test]
fn a_band_is_stored_at_once_only_when_there_is_no_mask() {
    let mut state = ready_state();
    assert!(matches!(state.change_band(3), BandChange::Unchanged));
    let BandChange::Recompute { views, .. } = state.change_band(8) else {
        panic!("two original views need new masks");
    };
    let listed: Vec<(usize, &str)> = views
        .iter()
        .map(|(view, name, _)| (*view, name.as_str()))
        .collect();
    assert_eq!(listed, [(0, "view"), (1, "view")]);
    assert_eq!(state.edge_band_px, 3);

    // Without an alignment the masks cannot be made again and keep their band.
    let mut unaligned = ready_state();
    unaligned.alignment = None;
    assert!(matches!(unaligned.change_band(8), BandChange::Unchanged));
    assert_eq!(unaligned.edge_band_px, 3);

    let mut cached = fitted_state();
    assert!(matches!(cached.change_band(0), BandChange::Stored));
    assert_eq!(cached.edge_band_px, 0);
    assert!(cached.fit.is_some());
}

/// Asking for the boundaries takes nothing; only the commit after a successful run spends the
/// marks and the kept first boundary.
#[test]
fn a_failed_boundary_setup_keeps_every_mark() {
    let mut state = State::new();
    // A click outside the prepared views is ignored (`Marks::click`), and a new state has no
    // views until a rig is picked, so make room for the two views used.
    state.marks.resize(2);
    state.marks.click(0, [1.0, 2.0]);
    assert_eq!(state.boundary_marks(true), BoundaryMarks::TooFew);
    state.marks.click(1, [3.0, 4.0]);
    let BoundaryMarks::NeedSecond(first) = state.boundary_marks(true) else {
        panic!("the first boundary of a slab");
    };
    state.keep_first_boundary(first.clone());
    assert_eq!(state.marks.polylines(), [] as [ViewPolyline; 0]);
    state.marks.click(0, [5.0, 6.0]);
    state.marks.click(1, [7.0, 8.0]);
    let ready = state.boundary_marks(true);
    assert!(matches!(&ready, BoundaryMarks::Ready { first: f, .. } if *f == first));
    // The setup failed here: asking again gives the same, nothing was lost.
    assert_eq!(state.boundary_marks(true), ready);
    assert!(state.pending_first.is_some());
    assert_eq!(state.marks.polylines().len(), 2);
    state.commit_boundary();
    assert!(state.pending_first.is_none() && state.marks.polylines().is_empty());
    // A one-boundary shape needs no second set.
    state.marks.click(0, [1.0, 1.0]);
    state.marks.click(1, [2.0, 2.0]);
    assert!(matches!(
        state.boundary_marks(false),
        BoundaryMarks::Ready { second, .. } if second.is_empty()
    ));
}

/// A new prepare keeps the brush work of the same grid and writes nothing into a slot that no
/// longer exists.
#[test]
fn a_new_prepare_keeps_the_brush_and_ignores_a_removed_slot() {
    let mut state = State::new();
    let mut old = PreparedView::from_cache(0, "A", image(4, 3));
    old.paint([1.5, 1.5], 0.75, BrushMode::Exclude);
    state.prepared[0] = Some(Arc::new(old));
    let fresh = PreparedView::from_cache(0, "A", image(4, 3));
    assert!(state.install_prepared(0, fresh));
    let kept = state.prepared[0].as_ref().unwrap();
    assert!(kept.masks.user().has(1, 1, flag::USER), "the brush is kept");

    // Another grid cannot carry the marks over.
    let other = PreparedView::from_cache(0, "A", image(6, 5));
    assert!(state.install_prepared(0, other));
    assert_eq!(
        state.prepared[0]
            .as_ref()
            .unwrap()
            .masks
            .user()
            .count(flag::USER),
        0
    );
    let count = state.prepared.len();
    let stray = PreparedView::from_cache(count, "Z", image(4, 3));
    assert!(!state.install_prepared(count, stray), "no such slot");
    assert_eq!(state.prepared.len(), count);
}

/// No handle drag starts while a step runs, and its edits are refused; after the step the drag
/// works again.
#[test]
fn a_handle_drag_is_refused_while_a_step_runs() {
    let mut state = cylinder_state();
    state.job = Some(Job {
        ticket: 1,
        cancel: Arc::new(AtomicBool::new(false)),
        epoch: state.input_epoch,
    });
    state.begin_zone_drag();
    assert!(state.drag_origin.is_none());
    let edit = ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value: 4.0,
    };
    let busy = state.drag_zone(&edit);
    assert_eq!(busy, Err(DragRefusal::StepRunning));
    let text = busy.map_err(|refusal| refusal.to_string()).unwrap_err();
    assert_eq!(
        text,
        "A step is still running. Wait for it or press Cancel, then change this."
    );
    assert_eq!(text, STEP_RUNNING);
    assert_eq!(edit_refusal(&state), Some(STEP_RUNNING));

    state.job = None;
    let ended = state.drag_zone(&edit);
    assert_eq!(ended, Err(DragRefusal::NoDrag));
    assert_eq!(
        DragRefusal::NoDrag.to_string(),
        "The drag was ended by a step. Press the handle again."
    );

    let mut locked = cylinder_state();
    locked.apply_lock_change(&lock_r_out()).expect("a lock");
    locked.begin_zone_drag();
    let refused = locked.drag_zone(&edit).expect_err("a locked radius");
    assert!(matches!(
        refused,
        DragRefusal::Edit(ZoneEditError::Locked { zone: 1, .. })
    ));
    assert_eq!(refused.to_string(), "the outer radius of zone 1 is locked");

    state.begin_zone_drag();
    assert!(state.drag_zone(&edit).is_ok());
}

/// The Accept store job's phases each stop at a raised cancel flag, and the write is never
/// reached after it; a failing verify keeps the write away too.
#[test]
fn a_cancel_before_any_phase_of_the_store_job_stops_it_before_the_write() {
    let phases = Cell::new([false; 3]);
    let mark = |i: usize| {
        let mut seen = phases.get();
        seen[i] = true;
        phases.set(seen);
    };
    let run = |cancel_in: Option<usize>, verify_fails: bool| {
        phases.set([false; 3]);
        let flag = AtomicBool::new(false);
        let raise = |i: usize| {
            if cancel_in == Some(i) {
                flag.store(true, Ordering::Relaxed);
            }
        };
        staged_commit(
            &flag,
            || {
                mark(0);
                raise(0);
                Ok(())
            },
            |()| {
                mark(1);
                raise(1);
                if verify_fails {
                    Err("gone".to_owned())
                } else {
                    Ok(())
                }
            },
            |()| {
                mark(2);
                Ok(())
            },
        )
    };
    assert_eq!(run(None, false), Ok(()));
    assert_eq!(phases.get(), [true; 3]);
    assert_eq!(run(Some(0), false), Err("Cancelled.".to_owned()));
    assert_eq!(
        phases.get(),
        [true, false, false],
        "cancelled after prepare"
    );
    assert_eq!(run(Some(1), false), Err("Cancelled.".to_owned()));
    assert_eq!(phases.get(), [true, true, false], "cancelled after verify");
    assert_eq!(run(None, true), Err("gone".to_owned()));
    assert_eq!(
        phases.get(),
        [true, true, false],
        "a failed verify never writes"
    );
}

/// A job that starts during a handle drag ends the drag (one undo step) and starts against the
/// epoch of the zones it reads.
#[test]
fn a_job_starting_during_a_drag_ends_the_drag() {
    let mut state = cylinder_state();
    state.begin_zone_drag();
    let edit = ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value: 4.0,
    };
    state.drag_zone(&edit).unwrap();
    assert!(state.drag_origin.is_some());
    assert!(state.begin_job(1, Arc::new(AtomicBool::new(false))));
    assert!(state.drag_origin.is_none(), "the drag ended");
    assert_eq!(state.zone_undo.len(), 1, "as one undo step");
    assert!(state.drag_zone(&edit).is_err(), "no edit without an origin");
}

#[test]
fn a_second_job_is_refused_and_the_first_keeps_running() {
    let mut state = cylinder_state();
    let a = Arc::new(AtomicBool::new(false));
    let b = Arc::new(AtomicBool::new(false));
    assert!(state.begin_job(1, Arc::clone(&a)));
    assert!(!state.begin_job(2, Arc::clone(&b)));
    assert_eq!(
        state.job.as_ref().map(|job| (job.ticket, job.epoch)),
        Some((1, state.input_epoch))
    );
    assert!(!a.load(Ordering::Relaxed));

    state.drag_origin = Some(state.snapshot_zones());
    assert!(!state.begin_job(3, b));
    assert!(state.drag_origin.is_some());
}

#[test]
fn another_led_kind_drops_the_calibration_and_the_same_kind_does_not() {
    let calibration = || {
        build_calibration(
            &CameraChoice::Fallback,
            &BacklightChoice::Led(LedKind::B3),
            [1.0; 3],
            None,
        )
        .unwrap()
    };
    let mut state = State::new();
    state.backlight = BacklightChoice::Led(LedKind::B3);
    state.calibration = Some(calibration());
    assert!(state.begin_job(1, Arc::new(AtomicBool::new(false))));

    assert!(!state.choose_led(LedKind::B3));
    assert!(state.calibration.is_some());
    assert!(progress_allowed(&state, 1));

    assert!(state.choose_led(LedKind::B5));
    assert!(state.calibration.is_none());
    assert_eq!(state.backlight, BacklightChoice::Led(LedKind::B5));
    assert_eq!(state.led, LedKind::B5);
    assert!(!progress_allowed(&state, 1));

    let mut other = State::new();
    other.calibration = Some(calibration());
    assert!(other.choose_led(LedKind::B5));
    assert_eq!(other.led, LedKind::B5);
    assert_eq!(other.backlight, BacklightChoice::Auto);
    assert!(other.calibration.is_some());
}

/// The fit settings are captured from the setup and the state at fit start, so the report does
/// not read the fields or the planner at export time.
#[test]
fn the_setup_lines_state_the_surface_panel_and_edge_band() {
    let mut settings = FitSetupRecord {
        rough_name: "R".to_owned(),
        rig_name: "Rig".to_owned(),
        view_names: vec!["A".to_owned()],
        mask_notes: Vec::new(),
        surface: SurfaceChoice::Polished.into(),
        panel_setback_mm: 12.5,
        panel_size_mm: 60.0,
        edge_band_px: 4,
        coverage_notes: Vec::new(),
    };
    assert_eq!(
        setup_lines(&settings),
        [
            "Surface: polished",
            "Backlight panel: 60.0 mm wide, 12.5 mm behind the stone",
            "Edge band: 4 px"
        ]
    );
    for (choice, surface, line) in [
        (
            SurfaceChoice::Frosted(0.25),
            FitSurface::Frosted { alpha: 0.25 },
            "Surface: frosted, GGX alpha 0.250",
        ),
        (
            SurfaceChoice::FrostedAuto,
            FitSurface::FrostedSearched,
            "Surface: frosted, roughness searched",
        ),
    ] {
        settings.surface = choice.into();
        assert_eq!(settings.surface, surface);
        assert_eq!(setup_lines(&settings)[0], line);
    }
}

/// A raised cancel flag stops a job at its commit point.
#[test]
fn a_raised_cancel_flag_stops_at_the_commit_point() {
    let flag = AtomicBool::new(false);
    assert_eq!(commit_point(&flag), Ok(()));
    flag.store(true, Ordering::Relaxed);
    assert_eq!(commit_point(&flag), Err("Cancelled.".to_owned()));
}

/// Brush marks or zones not covered by an accepted fit are work a close would lose.
#[test]
fn unaccepted_masks_and_zones_are_reported_at_close() {
    let mut state = State::new();
    assert!(!state.unaccepted_edits());
    let mut view = PreparedView::from_cache(0, "A", image(4, 3));
    view.paint([0.5, 0.5], 0.75, BrushMode::Exclude);
    state.prepared[0] = Some(Arc::new(view));
    assert!(state.unaccepted_edits(), "a brush mark");
    let mut zoned = cylinder_state();
    assert!(zoned.unaccepted_edits(), "a zone");
    zoned.fit = fitted_state().fit;
    zoned.mark_accepted();
    assert!(!zoned.unaccepted_edits(), "an accepted fit covers the zone");
    zoned.forget_fit();
    assert!(zoned.unaccepted_edits(), "the fit is gone again");
}

#[test]
fn a_changed_file_drops_what_was_made_from_it() {
    let mut state = ready_state();
    state.fit = fitted_state().fit;
    state.step = Step::Fit;
    let epoch = state.input_epoch;
    assert!(state.change_files(0, |files| files.white.push("w.png".into())));
    assert!(state.prepared[0].is_none() && state.prepared[1].is_some());
    assert!(state.calibration.is_none() && state.fit.is_none());
    assert_eq!(state.input_epoch, epoch + 1);
    assert_eq!(state.step, Step::Import, "no complete files");

    let mut cached = fitted_state();
    assert!(cached.change_files(0, |files| files.white.push("w.png".into())));
    assert!(cached.prepared[0].is_some() && cached.fit.is_none());

    let mut state = ready_state();
    let epoch = state.input_epoch;
    let calls = Cell::new(0);
    let done = state.change_files(99, |files| {
        calls.set(calls.get() + 1);
        files.stone = None;
    });
    assert!(!done);
    assert_eq!((calls.get(), state.input_epoch), (0, epoch));
}

#[test]
fn the_same_files_again_change_nothing() {
    let mut state = ready_state();
    state.files[0].stone = Some("a.png".into());
    state.fit = fitted_state().fit;
    let epoch = state.input_epoch;
    assert!(state.change_files(0, |files| files.stone = Some("a.png".into())));
    assert!(state.change_files(1, |files| *files = ViewFiles::default()));
    assert!(state.prepared[0].is_some() && state.prepared[1].is_some());
    assert!(state.calibration.is_some() && state.fit.is_some());
    assert_eq!(state.input_epoch, epoch);
}
