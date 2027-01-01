use super::*;
use crate::gui::rough_colour::{
    handles::{Drag, Handle, HandleKind, RoughReach},
    wizard::test_fixtures::{context, cylinder_state, fitted_state, image, one_zone},
};
use glam::DVec3;
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::rough_plan::{
    colour_fit::zones::{ZoneEdit, ZoneEditError, apply_with_locks},
    photometry::PixelMask,
};
use pleochroma_vault::model::zoning::ColourRevision;

mod fits;
mod paint;
mod pictures;
mod rough;
mod sentences;
mod zone_edits;

#[test]
fn marks_collect_per_view() {
    let mut marks = Marks::default();
    marks.resize(3);
    assert_eq!(marks.summary(), "No marks yet.");
    marks.click(0, [1.0, 2.0]);
    marks.click(0, [3.0, 4.0]);
    assert!(marks.summary().contains("1 view"));
    marks.click(2, [5.0, 6.0]);
    marks.click(9, [0.0, 0.0]);
    assert_eq!(marks.summary(), "3 points in 2 views.");
    let lines = marks.polylines();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].view, 2);
    marks.undo(0);
    assert_eq!(marks.views[0].len(), 1);
    marks.clear();
    assert_eq!(marks.polylines(), [] as [ViewPolyline; 0]);
}

#[test]
fn a_fresh_state_has_the_default_views_and_nothing_reachable_but_the_checklist() {
    let state = State::new();
    assert_eq!(state.view_count(), DEFAULT_VIEWS);
    assert_eq!(state.view_name(2), "View 3");
    let facts = state.facts();
    assert_eq!(facts.rig, RigState::Missing);
    assert_eq!(facts.fit, FitState::NotDone);
    assert_eq!(facts.views_total, DEFAULT_VIEWS);
    assert!(state.mean_white_rgb().is_none());
    assert!(state.active_prepared().is_none());
    assert!(!state.aligned());
}

#[test]
fn a_fit_setup_needs_two_views_from_their_photos() {
    use crate::gui::rough_colour::wizard::test_fixtures::ready_state;
    let mut state = ready_state();
    assert!(state.fit_setup(None, None).is_ok());
    state.prepared[1] = None;
    assert_eq!(
        state.fit_setup(None, None).err().as_deref(),
        Some("Prepare at least two views first.")
    );
}

/// An edit copies a view only while a job still holds it; the job keeps what it was given.
#[test]
fn an_edit_beside_a_running_job_leaves_the_job_its_view() {
    use crate::gui::rough_colour::wizard::{brush::BrushMode, test_fixtures::ready_state};
    use pleochroma_cut_core::rough_plan::photometry::flag;

    fn slot(state: &State) -> &Arc<PreparedView> {
        state.prepared[0].as_ref().expect("view 0")
    }
    let marks = |view: &PreparedView| view.masks.user().count(flag::USER);

    let mut state = ready_state();
    let held = Arc::clone(slot(&state));
    state.paint_mask(0, [2.0, 1.5], 3.0, BrushMode::Exclude);
    assert_eq!(marks(slot(&state)), 12);
    assert_eq!(marks(&held), 0);
    drop(held);

    let before = Arc::as_ptr(slot(&state));
    assert_eq!(state.clear_brush(0), 12);
    assert_eq!(state.paint_mask(0, [2.0, 1.5], 3.0, BrushMode::Exclude), 12);
    assert_eq!(Arc::as_ptr(slot(&state)), before, "edited in place");

    let held = Arc::clone(slot(&state));
    let auto = held.masks.auto().clone();
    let mut mask = PixelMask::new(held.grid.width, held.grid.height).expect("a small mask");
    mask.set(0, 0, flag::EDGE_BAND);
    state.take_masks(8, vec![(0, mask)]);
    assert_eq!(slot(&state).masks.auto().count(flag::EDGE_BAND), 1);
    assert_eq!(*held.masks.auto(), auto);
}

/// An alignment stays the wizard's when an inclusion was added to the rough, not when the
/// rough was scaled or the rig is another one.
#[test]
fn the_wizard_keeps_an_alignment_after_an_inclusion_was_added() {
    use pleochroma_cut_core::rough_plan::{
        RoughBase, import_mesh,
        mesh_io::{InclusionKind, fixtures::CUBE_OBJ, parse_obj_mesh, primitive_in_rough},
    };

    let (points, triangles) = parse_obj_mesh(CUBE_OBJ).expect("the fixture parses");
    let (first, _) = import_mesh(&points, &triangles).expect("the fixture imports");
    let sphere = primitive_in_rough(
        InclusionKind::Sphere,
        ["2", "", ""],
        [Some(10.0); 3],
        &first,
    )
    .expect("a sphere");
    let second = hull::add_inclusion_mesh(&first, &sphere, 0.3).expect("it fits");
    let scaled = first.try_scaled(1.1).expect("scales");
    let id_of = |base: RoughBase| match base {
        RoughBase::Hull { id, .. } => id,
        _ => panic!("not a mesh rough"),
    };
    let mut rig = crate::gui::rough_colour::wizard::test_fixtures::two_view_rig();
    rig.name = "Bench".to_owned();
    let mut state = State::new();
    state.rigs = vec![rig];
    state.rig_index = Some(0);
    state.context = Some(context(id_of(second), None));
    let align = |rig_name: &str, base: RoughBase| {
        Some(AlignmentSnapshot {
            rig_name: rig_name.to_owned(),
            transform: pleochroma_cut_core::rough_plan::locate::Rigid::IDENTITY,
            scan: hull::scan_of(id_of(base)),
            photos: Vec::new(),
        })
    };

    state.alignment = align("Bench", first);
    assert!(state.aligned());
    state.alignment = align("Bench", scaled);
    assert!(!state.aligned(), "another scale");
    state.alignment = align("Other", first);
    assert!(!state.aligned(), "another rig");
    state.alignment = None;
    assert!(!state.aligned(), "no alignment");
}

#[test]
fn the_empty_geometry_has_only_the_base_zone() {
    let state = State::new();
    let geometry = state.geometry_or_empty();
    assert_eq!(geometry.zones, [] as [pleochroma::optics::zoning::Zone; 0]);
    assert!(geometry.validate().is_ok());
}

fn outer_radius(state: &State) -> f64 {
    match state.geometry.as_ref().unwrap().zones[0].shape {
        ZoneShape::CoaxialCylinder { r_out, .. } => r_out,
        _ => panic!("a cylinder"),
    }
}

#[test]
fn a_handle_drag_is_one_undo_step_whatever_the_number_of_moves() {
    use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneParameter;
    let mut state = cylinder_state();
    let before = outer_radius(&state);
    state.begin_zone_drag();
    for value in [3.5, 4.0, 4.5, 5.0] {
        state
            .drag_zone(&ZoneEdit::SetParameter {
                zone: 1,
                parameter: ZoneParameter::ROut,
                value,
            })
            .unwrap();
    }
    assert!((outer_radius(&state) - 5.0).abs() < 1e-12);
    assert_eq!(
        state.zone_undo,
        [] as [ZoneSnapshot; 0],
        "nothing is remembered mid-drag"
    );
    assert!(state.end_zone_drag());
    assert_eq!(state.zone_undo.len(), 1, "one step per drag");
    assert!(state.drag_origin.is_none());
    assert!(state.undo_zone_edit());
    assert!((outer_radius(&state) - before).abs() < 1e-12);
    assert!(!state.undo_zone_edit(), "nothing left to undo");
}

#[test]
fn a_drag_that_returns_to_where_it_started_leaves_no_undo_step() {
    use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneParameter;
    let mut state = cylinder_state();
    let before = outer_radius(&state);
    state.begin_zone_drag();
    state
        .drag_zone(&ZoneEdit::SetParameter {
            zone: 1,
            parameter: ZoneParameter::ROut,
            value: before,
        })
        .unwrap();
    assert!(!state.end_zone_drag());
    assert_eq!(state.zone_undo, [] as [ZoneSnapshot; 0]);
}

#[test]
fn a_drag_edits_the_zones_as_they_were_at_the_start_and_a_locked_parameter_refuses() {
    use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneParameter;
    let mut state = cylinder_state();
    let (zoned, locks) = apply_with_locks(
        &state.geometry_or_empty(),
        &state.locks,
        &ZoneEdit::Lock {
            zone: 1,
            parameter: ZoneParameter::ROut,
        },
    )
    .unwrap();
    state.geometry = Some(zoned);
    state.locks = locks;
    let before = outer_radius(&state);
    state.begin_zone_drag();
    let refused = state.drag_zone(&ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value: 9.0,
    });
    assert!(matches!(
        refused,
        Err(DragRefusal::Edit(ZoneEditError::Locked { .. }))
    ));
    assert!((outer_radius(&state) - before).abs() < 1e-12);
    // Without a drag under way nothing is applied.
    state.end_zone_drag();
    assert!(
        state
            .drag_zone(&ZoneEdit::SetSoftness { millimetres: 1.0 })
            .is_err()
    );
}

#[test]
fn the_handles_are_offered_in_the_fit_step_for_the_selected_zone_only() {
    let mut state = cylinder_state();
    assert_ne!(state.zone_handles(), [] as [Handle; 0]);
    state.selected_zone = 0;
    assert_eq!(state.zone_handles(), [] as [Handle; 0], "no zone selected");
    state.selected_zone = 1;
    state.step = Step::Masks;
    assert_eq!(
        state.zone_handles(),
        [] as [Handle; 0],
        "not in the Fit step"
    );
    let mut running = cylinder_state();
    assert!(running.begin_job(1, Arc::new(AtomicBool::new(false))));
    assert_eq!(
        running.zone_handles(),
        [] as [Handle; 0],
        "a step runs on the zones"
    );
    running.job = None;
    assert_ne!(running.zone_handles(), [] as [Handle; 0]);
}

/// A Fit step over the cube with the half space x = 2 selected.
fn plane_state() -> State {
    let mut state = State::new();
    state.context = Some(context(7, None));
    state.step = Step::Fit;
    let (zoned, locks) = apply_with_locks(
        &state.geometry_or_empty(),
        &state.locks,
        &ZoneEdit::Add {
            zone: crate::gui::rough_colour::wizard::zone_rows::placeholder_zone(
                ZoneShape::HalfSpace {
                    normal: DVec3::X,
                    offset: 2.0,
                },
            ),
            position: None,
        },
    )
    .expect("a half space");
    state.geometry = Some(zoned);
    state.locks = locks;
    state.selected_zone = 1;
    state
}

/// The foot of the arrow of the selected plane.
fn arrow_foot(state: &State) -> DVec3 {
    let handles = state.zone_handles();
    let arrow = handles
        .iter()
        .find(|h| h.kind == HandleKind::Axis)
        .expect("an arrow");
    match arrow.drag {
        Drag::Turn { foot } => foot,
        _ => panic!("the arrow of a plane turns it"),
    }
}

fn plane_of(state: &State) -> (DVec3, f64) {
    match state.geometry.as_ref().expect("zones").zones[0].shape {
        ZoneShape::HalfSpace { normal, offset } => (normal, offset),
        _ => panic!("a half space"),
    }
}

fn turn(direction: DVec3) -> ZoneEdit {
    ZoneEdit::TurnPlane {
        zone: 1,
        direction,
        about: DVec3::new(2.0, 0.0, 0.0),
    }
}

/// A drag that turned the plane once and is still under way.
fn turning_state() -> State {
    let mut state = plane_state();
    state.begin_zone_drag();
    state
        .drag_zone(&turn(DVec3::new(1.0, 1.0, 0.0)))
        .expect("a turn");
    state
}

#[test]
fn a_plane_keeps_its_foot_during_the_drag_and_one_undo_takes_it_back() {
    let foot = DVec3::new(2.0, 0.0, 0.0);
    let near = |a: DVec3, b: DVec3| (a - b).length() < 1e-9;

    let fresh = plane_state();
    assert_eq!(
        fresh.rough_reach(),
        RoughReach {
            anchor: DVec3::ZERO,
            extent_mm: 10.0
        }
    );
    assert!(near(arrow_foot(&fresh), foot));

    let mut state = turning_state();
    assert_eq!(state.turning_about, Some(foot));
    assert!(near(arrow_foot(&state), foot), "not the middle's (1, 1, 0)");

    // The step is applied to the plane of the start.
    state
        .drag_zone(&turn(DVec3::new(1.0, 0.0, 1.0)))
        .expect("a turn");
    assert!(near(arrow_foot(&state), foot));
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    assert!(near(plane_of(&state).0, DVec3::new(diagonal, 0.0, diagonal)));

    // A refused step changes neither.
    let geometry = state.geometry.clone();
    assert_eq!(
        state.drag_zone(&turn(DVec3::ZERO)),
        Err(DragRefusal::Edit(ZoneEditError::NotFinite))
    );
    assert_eq!(state.turning_about, Some(foot));
    assert_eq!(state.geometry, geometry);

    assert!(state.end_zone_drag());
    assert_eq!(state.zone_undo.len(), 1);
    assert_eq!(state.turning_about, None);
    assert!(near(arrow_foot(&state), DVec3::new(1.0, 0.0, 1.0)));

    assert!(state.undo_zone_edit());
    assert_eq!(plane_of(&state), (DVec3::X, 2.0));

    every_other_end_of_a_drag_lets_the_foot_go();
}

/// The other ways a drag ends, and a drag step that turns nothing, for the test above.
fn every_other_end_of_a_drag_lets_the_foot_go() {
    use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneParameter;
    let near = |a: DVec3, b: DVec3| (a - b).length() < 1e-9;

    let mut forgotten = turning_state();
    forgotten.forget_zones();
    assert_eq!(forgotten.turning_about, None);

    let mut job = turning_state();
    let _ = job.begin_job(1, Arc::new(AtomicBool::new(false)));
    assert_eq!(job.turning_about, None);

    let mut undone = plane_state();
    undone.push_zone_undo();
    undone.begin_zone_drag();
    undone
        .drag_zone(&turn(DVec3::new(1.0, 1.0, 0.0)))
        .expect("a turn");
    assert!(undone.undo_zone_edit());
    assert_eq!(undone.turning_about, None);

    let mut slid = plane_state();
    slid.begin_zone_drag();
    slid.drag_zone(&ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::Offset,
        value: 3.0,
    })
    .expect("an offset");
    assert_eq!(slid.turning_about, None);
    assert!(near(arrow_foot(&slid), DVec3::new(3.0, 0.0, 0.0)));
}

#[test]
fn without_a_mesh_the_reach_is_ten_millimetres_about_the_origin() {
    let empty = State::new();
    assert_eq!(
        empty.rough_reach(),
        RoughReach {
            anchor: DVec3::ZERO,
            extent_mm: 10.0
        }
    );
    assert_eq!(empty.extent_mm(), 10.0);
    let mut loaded = State::new();
    loaded.context = Some(context(7, None));
    assert_eq!(loaded.extent_mm(), 10.0);
}

#[test]
fn the_undo_list_is_capped() {
    let mut state = State::new();
    for _ in 0..(ZONE_UNDO_DEPTH + 5) {
        state.push_zone_undo();
    }
    assert_eq!(state.zone_undo.len(), ZONE_UNDO_DEPTH);
}

#[test]
fn photo_and_mesh_painting_edit_the_same_set_of_windows() {
    let mut state = State::new();
    assert_eq!(state.paint_triangles([4, 5, 6], true), 3);
    assert_eq!(
        state.paint_triangles([6, 7], true),
        1,
        "6 was painted already"
    );
    assert_eq!(
        state.windows.iter().copied().collect::<Vec<_>>(),
        vec![4, 5, 6, 7]
    );
    assert_eq!(
        state.paint_triangles([5, 99], false),
        1,
        "99 was never painted"
    );
    assert_eq!(
        state.windows.iter().copied().collect::<Vec<_>>(),
        vec![4, 6, 7]
    );
    // The mesh brush only paints in the Surfaces step with a mode on.
    state.step = Step::Surfaces;
    assert!(state.paints_on_mesh(1) && state.paints_on_mesh(2));
    assert!(!state.paints_on_mesh(0));
    state.step = Step::Masks;
    assert!(!state.paints_on_mesh(1));
}

#[test]
fn cached_photos_come_back_as_prepared_views_and_the_zones_as_the_geometry() {
    let mut state = State::new();
    let summary = state.adopt_restored(RestoredColour {
        zoned: one_zone(),
        fit: None,
        views: vec![
            (1, image(4, 3)),
            (3, image(4, 3)),
            (40, image(4, 3)),
        ],
        problems: vec!["One report line.".to_owned()],
        revision: ColourRevision::default(),
    });
    assert_eq!(summary.views, ["View 2", "View 4"]);
    assert!(!summary.fit);
    assert_eq!(
        summary.problems.len(),
        2,
        "the view the rig lacks is reported"
    );
    assert!(summary.problems[1].contains("view 41"));
    assert!(state.prepared[1].as_ref().unwrap().is_cached());
    assert!(state.prepared[0].is_none());
    assert_eq!(state.facts().prepared_views, 2);
    assert_eq!(state.geometry.as_ref().unwrap().zones.len(), 1);
    // The window says where each view comes from.
    let sentence = summary.sentence();
    assert!(sentence.contains("View 2, View 4 come from the cached photos"));
    assert!(sentence.contains("One report line."));
    // No white frame is cached: the backlight cannot be read from these views.
    assert!(state.mean_white_rgb().is_none());
}

#[test]
fn a_view_that_is_already_prepared_is_not_replaced_by_the_cache() {
    let mut state = State::new();
    state.prepared[1] = Some(Arc::new(PreparedView::from_cache(1, "Mine", image(4, 3))));
    let summary = state.adopt_restored(RestoredColour {
        zoned: one_zone(),
        fit: None,
        views: vec![(1, image(4, 3))],
        problems: Vec::new(),
        revision: ColourRevision::default(),
    });
    assert!(summary.views.is_empty(), "the view was already prepared");
    assert_eq!(state.prepared[1].as_ref().unwrap().name, "Mine");
}

#[test]
fn restoring_never_overwrites_zones_that_are_being_worked_on() {
    let mut state = State::new();
    let mine = one_zone();
    state.geometry = Some(mine.clone());
    let mut other = one_zone();
    other.boundary_softness_mm = 3.0;
    let summary = state.adopt_restored(RestoredColour {
        zoned: other,
        fit: None,
        views: Vec::new(),
        problems: Vec::new(),
        revision: ColourRevision::default(),
    });
    assert!(!summary.fit);
    assert_eq!(state.geometry.as_ref(), Some(&mine));
    assert!(summary.sentence().contains("no cached photos"));
}

#[test]
fn a_cached_view_is_not_fitted_and_never_counts_towards_the_fit() {
    use crate::gui::rough_colour::wizard::test_fixtures::ready_state;
    let refusal = |state: &mut State| state.fit_setup(None, None).err();

    let mut unaligned = ready_state();
    unaligned.alignment = None;
    assert_eq!(
        refusal(&mut unaligned).as_deref(),
        Some("Align the mesh to the rig first.")
    );
    let mut uncalibrated = ready_state();
    uncalibrated.calibration = None;
    assert_eq!(
        refusal(&mut uncalibrated).as_deref(),
        Some("Apply the calibration first.")
    );

    let mut state = ready_state();
    state.prepared.fill(None);
    state.adopt_restored(RestoredColour {
        zoned: one_zone(),
        fit: None,
        views: vec![(0, image(4, 3)), (1, image(4, 3))],
        problems: Vec::new(),
        revision: ColourRevision::default(),
    });
    assert!(state.prepared.iter().flatten().all(|view| view.is_cached()));
    // The facts count them as prepared, but a fit needs the originals.
    assert_eq!(state.facts().prepared_views, 2);
    assert_eq!(
        refusal(&mut state).as_deref(),
        Some(
            "Prepare at least two views from their original photos first (2 views come from the saved plan's cache and cannot be fitted again)."
        )
    );

    let originals = ready_state();
    state.prepared[0].clone_from(&originals.prepared[0]);
    assert_eq!(state.facts().prepared_views, 2);
    assert_eq!(
        refusal(&mut state).as_deref(),
        Some(
            "Prepare at least two views from their original photos first (1 view comes from the saved plan's cache and cannot be fitted again)."
        )
    );

    state.prepared[1].clone_from(&originals.prepared[1]);
    assert_eq!(state.facts().prepared_views, 2);
    assert!(state.fit_setup(None, None).is_ok());
}

#[test]
fn saving_the_plan_while_the_window_is_open_gives_accept_its_plan_id() {
    let mut state = State::new();
    state.context = Some(context(7, None));
    assert_eq!(state.adopt_plan_id(&context(7, None)), PlanSync::Unchanged);
    assert_eq!(
        state.adopt_plan_id(&context(7, Some(12))),
        PlanSync::Adopted
    );
    assert_eq!(state.context.as_ref().unwrap().plan_id, Some(12));
    // Another rough is refresh_from_planner's business.
    assert_eq!(
        state.adopt_plan_id(&context(8, Some(99))),
        PlanSync::Unchanged
    );
    assert_eq!(state.context.as_ref().unwrap().plan_id, Some(12));
    // Without any context there is nothing to update.
    let mut empty = State::new();
    assert_eq!(
        empty.adopt_plan_id(&context(7, Some(1))),
        PlanSync::Unchanged
    );
}

/// A fit made for plan 7 is forgotten, with the zones, when the planner shows plan 8 or no
/// plan for the same rough: it must never be stored with plan 8. A plan saved while the window
/// was open keeps the work.
#[test]
fn another_plan_for_the_same_rough_forgets_the_fit_and_zones() {
    let worked_on = || {
        let mut state = fitted_state();
        state.context = Some(context(7, Some(7)));
        state.geometry = Some(one_zone());
        state.mark_accepted();
        state
    };
    let mut state = worked_on();
    assert_eq!(
        state.adopt_plan_id(&context(7, Some(8))),
        PlanSync::Replaced
    );
    assert!(state.geometry.is_none() && state.fit.is_none() && !state.fit_accepted());
    assert_eq!(state.context.as_ref().unwrap().plan_id, Some(8));

    let mut state = worked_on();
    assert_eq!(
        state.adopt_plan_id(&context(7, None)),
        PlanSync::Replaced,
        "no plan shown"
    );
    assert!(state.geometry.is_none() && state.fit.is_none());

    let mut saved_later = worked_on();
    saved_later.context = Some(context(7, None));
    assert_eq!(
        saved_later.adopt_plan_id(&context(7, Some(8))),
        PlanSync::Adopted
    );
    assert!(
        saved_later.geometry.is_some() && saved_later.fit.is_some(),
        "saving the plan keeps the work"
    );
}

/// The pure rule behind both the refresh and the live sync.
#[test]
fn a_binding_is_replaced_by_another_rough_or_another_plan_not_by_a_saved_plan() {
    assert!(!plan_binding_replaced(Some((1, None)), Some((1, Some(5)))));
    assert!(!plan_binding_replaced(
        Some((1, Some(5))),
        Some((1, Some(5)))
    ));
    assert!(plan_binding_replaced(
        Some((1, Some(5))),
        Some((1, Some(6)))
    ));
    assert!(plan_binding_replaced(Some((1, Some(5))), Some((1, None))));
    assert!(plan_binding_replaced(
        Some((1, Some(5))),
        Some((2, Some(5)))
    ));
    assert!(plan_binding_replaced(Some((1, Some(5))), None));
    assert!(!plan_binding_replaced(None, None));
}

/// The statistics line of view 0 as its pictures carry it.
fn figures(state: &State) -> String {
    compare_pictures(
        state.prepared[0].as_ref().expect("view 0"),
        state.fit_output().expect("a fit"),
        state.calibrated_space().as_ref(),
    )
    .expect("a view with a render")
    .stats
}

/// A view without a RAW color matrix says so in its statistics line (the compare view and,
/// through the same note, the report), naming sRGB or the calibrated camera's color space; a
/// view with its own matrix has no such note.
#[test]
fn a_view_without_a_raw_matrix_is_labelled_as_approximate() {
    let mut state = fitted_state();
    let first = figures(&state);
    assert!(first.contains("Approximate colors"), "{first}");
    assert!(first.contains("read as sRGB"), "{first}");

    let raw = pleochroma_cut_core::rough_plan::photometry::CameraColour {
        camera_to_xyz: [
            [0.70, 0.10, 0.10, 0.0],
            [0.30, 0.70, 0.05, 0.0],
            [0.02, 0.05, 0.90, 0.0],
        ],
    };
    let mut prepared = PreparedView::from_cache(0, "A", image(4, 3));
    prepared.camera_colour = Some(raw);
    assert_eq!(space_note(&prepared, None), None);
    assert!(state.install_prepared(0, prepared));
    let own = figures(&state);
    assert!(!own.contains("Approximate colors"), "{own}");

    // Without a matrix of its own the photo is read in the calibrated camera's space.
    let calibrated = state.calibrated_space();
    assert!(
        calibrated.is_some(),
        "the RAW view gives the calibrated space"
    );
    let bare = PreparedView::from_cache(0, "A", image(4, 3));
    assert!(
        space_note(&bare, calibrated.as_ref())
            .expect("a note")
            .contains("calibrated camera")
    );
}

#[test]
fn a_zone_beyond_the_palette_takes_the_last_color() {
    assert_eq!(zone_colour(0), [255, 255, 255]);
    let colours: Vec<[u8; 3]> = (0..5).map(zone_colour).collect();
    for (i, colour) in colours.iter().enumerate() {
        assert!(!colours[..i].contains(colour), "zone {i}");
    }
    assert_eq!(zone_colour(5), zone_colour(4));
    assert_eq!(zone_colour(99), zone_colour(4));
}

