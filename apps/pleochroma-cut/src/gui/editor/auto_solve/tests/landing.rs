//! Tests of a finished, failed or stopped solve: what the worker builds and what the window
//! takes of it.

mod look;

use super::super::{
    apply::{
        BackgroundSolveResult, FrameRadius, apply_background_solve_result, hinges_for, landed_redraw,
    },
    carry_over,
    dispatch::{
        PanelInputs, SOLVE_BROKE, SolveKey, SolveRequest, panel_inputs, report_failed,
        solve_and_build_result, wants_hinges,
    },
    replan::{design_of_generation, stash_current_design, take_matching_design},
    run::{self, retire_solve},
    runtime::{
        RUNTIME, Runtime, file_solved_fields, solved_fields_of, stash_editor_state,
    },
    scheduling::{
        forget_design, frame_pending, last_solve, on_policy_change, reset_for_new_design,
    },
};
use super::window::{chips, is_running, pretend_solving, request, wired};
use crate::{
    EditorModel, SolidPreviewModel, SolverState, ViewportModel,
    bridge::{
        render_effects::surface_table,
        render_thread::{PlanesOwner, RenderContext},
    },
    gui::{
        editor::{
            callbacks::test_window::{TestWindow, round_brilliant},
            optimize_panel::Hinges,
            state::{EditorState, anchor_explainer_suppress_permanently},
            view::{
                PanelLook, SolvedFields, facet_count_from_solved, push_trace_staleness_of,
                refresh_editor_panel_stale,
            },
        },
        render::{
            camera_lighting::publish_caption_inset,
            fit_view::{framing_of, stone_radius},
            picture_stone::design_redraw,
        },
        window_local,
    },
    settings::SettingsPersister,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_solid::preview::GearWheel;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, History, PreformSpec, ScheduleMeta, design::tier_hinge_points,
    native::RiRangeChoice,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::EditorSession;
use slint::{ComponentHandle as _, Model as _};
use std::{
    cell::Cell,
    collections::BTreeSet,
    sync::{Arc, atomic::AtomicBool, atomic::AtomicU64},
    time::Instant,
};

/// The finished solve of the round brilliant.
fn result() -> BackgroundSolveResult {
    solve_and_build_result(
        &request(round_brilliant()),
        &AtomicBool::new(false),
        Instant::now(),
    )
    .expect("nothing cancels it")
}

/// One tier that meets what exists and has nothing to meet: it does not solve.
fn unsolvable() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![ConstraintTier {
            angle_deg: 30.0,
            name: "C1".to_owned(),
            indices: vec![0.0],
            constraint: MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }],
    )
}

/// Lands `result()` as the answer of the solve `seq` started at `started`.
fn land(w: &TestWindow, seq: u64, started: u64, generation: &Arc<AtomicU64>) {
    apply_background_solve_result(&w.ui, &w.render_ctx, seq, started, generation, result());
}

fn cached_generation(w: &TestWindow) -> Option<u64> {
    w.solid_last_solved
        .lock()
        .expect("locks")
        .as_ref()
        .map(|held| held.generation)
}

#[test]
fn a_result_lands_only_for_the_running_solve_of_this_design() {
    on_ui_thread(|| {
        // Retired.
        let w = wired(round_brilliant());
        let seq = pretend_solving(&w, 0);
        retire_solve(&w.ui);
        land(&w, seq, 0, &Arc::new(AtomicU64::new(0)));
        let model = w.ui.global::<EditorModel>();
        assert_eq!(model.get_solve_state(), SolverState::Solving);
        assert_eq!(model.get_status_text(), "kept");
        assert_eq!(last_solve(), None);

        // The design moved on.
        let w = wired(round_brilliant());
        let seq = pretend_solving(&w, 0);
        land(&w, seq, 0, &Arc::new(AtomicU64::new(1)));
        let model = w.ui.global::<EditorModel>();
        assert_eq!(chips(&w.ui), 0);
        assert!(!model.get_solve_running());
        assert_eq!(model.get_status_text(), "kept");
        assert!(last_solve().is_some());

        // Current.
        let w = wired(round_brilliant());
        w.state
            .borrow_mut()
            .apply(Edit::SetTierNote {
                index: 0,
                note: Some("n".to_owned()),
            })
            .expect("the note applies");
        let generation = w.state.borrow().current_generation();
        let live = Arc::clone(&w.state.borrow().generation);
        let seq = pretend_solving(&w, generation);
        land(&w, seq, generation, &live);
        let model = w.ui.global::<EditorModel>();
        assert_eq!(chips(&w.ui), 0);
        assert_eq!(model.get_solve_state(), SolverState::Solved);
        assert_eq!(model.get_tiers().row_count(), 8);
        assert!(model.get_last_solve_duration_ms() >= 0);
        assert!(last_solve().is_some());
        assert_eq!(cached_generation(&w), Some(generation));
        assert_eq!(w.planned_generation(), generation);
    });
}

/// Runs `panel_inputs` with a stop at question `stop_at` (0 never stops); answers with what it
/// gave and how often it asked.
fn asked_before_stop(
    design: &Design,
    solved: Option<&Vec<SolvedTier>>,
    stop_at: usize,
) -> (Option<PanelInputs>, usize) {
    let asked = Cell::new(0);
    let look = PanelLook {
        custom: Arc::new(Vec::new()),
        custom_sg: Arc::new(Vec::new()),
    };
    let inputs = panel_inputs(design, solved, &look, &|| {
        asked.set(asked.get() + 1);
        asked.get() == stop_at
    });
    (inputs, asked.get())
}

#[test]
fn a_stop_between_two_parts_ends_the_panel_texts() {
    let brilliant = round_brilliant();
    let masts = brilliant.solve().expect("it solves");
    let broken = unsolvable();
    for (design, solved) in [(&brilliant, Some(&masts)), (&broken, None)] {
        let (inputs, count) = asked_before_stop(design, solved, 0);
        assert!(inputs.is_some());
        // A design that solves also builds its Preform fields and its surface finish.
        assert_eq!(count, if solved.is_some() { 8 } else { 6 });
        for stop_at in 1..=count {
            let (inputs, _) = asked_before_stop(design, solved, stop_at);
            assert!(inputs.is_none(), "{stop_at}");
        }
    }
}

#[test]
fn a_cancelled_solve_gives_no_result_and_an_unsolvable_one_does() {
    let build = |design: Design, raised: bool| {
        solve_and_build_result(&request(design), &AtomicBool::new(raised), Instant::now())
    };
    assert!(build(round_brilliant(), true).is_none());
    let solved = build(round_brilliant(), false).expect("not cancelled");
    assert_eq!(solved.solved.as_ref().map(Vec::len), Some(8));
    assert!(!solved.status_is_problem());
    let failed = build(unsolvable(), false).expect("not cancelled");
    assert!(failed.solved.is_none());
    assert!(failed.status_is_problem());
    assert_ne!(failed.status_text(), "");
}

#[test]
fn a_failed_solve_is_reported_only_while_it_is_current() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let key = |seq| SolveKey {
            seq,
            started_generation: 1,
        };
        let seq = pretend_solving(&w, 1);
        retire_solve(&w.ui);
        let message = w.message();
        report_failed(&w.ui, key(seq), "nobody hears this");
        let model = w.ui.global::<EditorModel>();
        assert_eq!(model.get_status_text(), "kept");
        assert_eq!(w.message(), message);

        for sentence in ["The design could not be solved: no thread.", SOLVE_BROKE] {
            let seq = pretend_solving(&w, 1);
            let rows = model.get_tiers().row_count();
            report_failed(&w.ui, key(seq), sentence);
            assert_eq!(chips(&w.ui), 0);
            assert!(!model.get_solve_running());
            assert_eq!(model.get_solve_state(), SolverState::Failed);
            assert_eq!(model.get_status_text(), sentence);
            assert!(model.get_status_is_problem());
            assert_eq!(w.message(), (sentence.to_owned(), "error".to_owned()));
            assert_eq!(model.get_tiers().row_count(), rows);
        }
    });
}

/// Nothing runs after an edit of a design that replaced one mid-solve.
fn assert_nothing_runs(w: &TestWindow) {
    let model = w.ui.global::<EditorModel>();
    assert!(!model.get_solve_running());
    assert_eq!(model.get_busy_action(), "");
    assert_eq!(chips(&w.ui), 0);
    assert_eq!(model.get_solve_state(), SolverState::Stale);
    RUNTIME.with(|rt| assert!(rt.running.is_none() && rt.ticket.is_none()));
}

#[test]
fn an_edit_after_a_replacement_leaves_nothing_running() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let first_generation = w.state.borrow().current_generation();
        let first = pretend_solving(&w, first_generation);
        w.state
            .borrow_mut()
            .replace_wholesale(EditorState::fresh_from_session(
                EditorSession::with_history(round_brilliant(), History::new()),
            ));
        let generation = w.state.borrow().current_generation();
        reset_for_new_design(&w.ui, generation);
        let second = pretend_solving(&w, generation);

        w.state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the width applies");
        refresh_editor_panel_stale(&w.ui, &w.render_ctx, &w.state.borrow(), &BTreeSet::new());
        assert_nothing_runs(&w);

        let live = Arc::clone(&w.state.borrow().generation);
        land(&w, first, first_generation, &live);
        land(&w, second, generation, &live);
        assert_nothing_runs(&w);
    });
}

#[test]
fn switching_auto_solve_off_keeps_the_running_solve_and_drops_the_debounce() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let generation = w.state.borrow().current_generation();
        let live = Arc::clone(&w.state.borrow().generation);
        let seq = pretend_solving(&w, generation);
        on_policy_change(300);
        RUNTIME.with(|rt| assert!(rt.of_design.debounce.is_some()));
        on_policy_change(0);
        RUNTIME.with(|rt| assert!(rt.of_design.debounce.is_none()));
        assert!(is_running());
        assert_eq!(chips(&w.ui), 1);

        land(&w, seq, generation, &live);
        let model = w.ui.global::<EditorModel>();
        assert_eq!(model.get_solve_state(), SolverState::Solved);
        assert_eq!(chips(&w.ui), 0);
        assert!(!model.get_solve_running());
    });
}

/// Lands `result` as the answer of the newest solve of the window's open design; answers with
/// the generation it was started at.
fn land_live(w: &TestWindow, result: BackgroundSolveResult) -> u64 {
    let generation = w.state.borrow().current_generation();
    let live = Arc::clone(&w.state.borrow().generation);
    let seq = pretend_solving(w, generation);
    apply_background_solve_result(&w.ui, &w.render_ctx, seq, generation, &live, result);
    generation
}

/// The finished solve of `design`, asked for or not.
fn solved_for(design: Design, asked_for: bool) -> BackgroundSolveResult {
    let request = SolveRequest {
        asked_for,
        ..request(design)
    };
    solve_and_build_result(&request, &AtomicBool::new(false), Instant::now())
        .expect("nothing cancels it")
}

/// The worker, the last-solved cache and the preview share the one design of the request.
#[test]
fn one_design_travels_from_the_request_to_the_result() {
    on_ui_thread(|| {
        let design = Arc::new(round_brilliant());
        let request = SolveRequest {
            design: Arc::clone(&design),
            ..request(round_brilliant())
        };
        let result = solve_and_build_result(&request, &AtomicBool::new(false), Instant::now())
            .expect("nothing cancels it");
        assert!(Arc::ptr_eq(&result.design, &design));

        let w = wired(round_brilliant());
        let started = land_live(&w, result);
        let cached = w
            .solid_last_solved
            .lock()
            .expect("locks")
            .as_ref()
            .and_then(|held| held.design.clone())
            .expect("filed with its design");
        assert!(Arc::ptr_eq(&cached, &design));
        let stashed = design_of_generation(started).expect("planned");
        assert!(Arc::ptr_eq(&stashed, &design));
    });
}

/// The picture is drawn from what the tracer's context claimed; a library stone picked while
/// the solve ran keeps it, and no plan is asked for.
#[test]
fn a_landed_solve_draws_the_stone_the_tracer_got() {
    on_ui_thread(|| {
        let result = solved_for(round_brilliant(), false);
        let (planes, tools, placements, frosted) = (
            result.planes.clone(),
            result.tools.clone(),
            result.placements.clone(),
            result.frosted.clone(),
        );
        let w = wired(round_brilliant());
        let started = land_live(&w, result);
        {
            let ctx = RenderContext::lock(&w.render_ctx);
            assert_eq!(*ctx.active_planes, planes);
            assert_eq!(
                ctx.planes_owner,
                PlanesOwner::Editor {
                    generation: started
                }
            );
            let redraw = design_redraw(&ctx, (64, 48), 0);
            drop(ctx);
            assert_eq!(redraw.geometry.planes, planes);
            assert_eq!(redraw.geometry.tools, tools);
            assert_eq!(redraw.geometry.placements, placements);
            assert_eq!(redraw.geometry.frosted, frosted);
            assert!(redraw.echo);
        }

        let w = wired(round_brilliant());
        let started = w.state.borrow().current_generation();
        {
            let mut ctx = RenderContext::lock(&w.render_ctx);
            ctx.planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
            ctx.catalogue_over_generation = Some(started);
        }
        w.ui.global::<ViewportModel>().set_trace_stale(true);
        land_live(&w, solved_for(round_brilliant(), false));
        assert_eq!(
            RenderContext::lock(&w.render_ctx).planes_owner,
            PlanesOwner::Catalogue { entry_id: 1 }
        );
        // A refused claim leaves the mark and publishes no caption inset.
        assert!(w.ui.global::<ViewportModel>().get_trace_stale());
        assert_eq!(w.preview_state.caption_inset(), 0);
        assert!(design_of_generation(started).is_none());
    });
}

/// One tier that meets what exists, on a fresh blank: the design has no anchor.
fn without_anchor() -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: -42.0,
        name: "P1".to_owned(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.ensure_tier_ids();
    design
}

/// The card about anchors opens after a solve that was asked for of a design without one,
/// once per session, and never when the cutter has suppressed it.
#[test]
fn the_card_about_anchors_follows_a_solve_that_was_asked_for() {
    on_ui_thread(|| {
        /// The design, whether the solve was asked for and whether the card opens.
        type Row = (fn() -> Design, bool, bool);
        let rows: [Row; 3] = [
            (without_anchor, true, true),
            (without_anchor, false, false),
            (round_brilliant, true, false),
        ];
        for (row, (design, asked_for, opens)) in rows.into_iter().enumerate() {
            // A new session: the decision about the card is kept per window.
            window_local::release_all();
            let w = wired(design());
            let model = w.ui.global::<EditorModel>();
            let result = solved_for(design(), asked_for);
            assert_eq!(result.explain_anchor, opens, "row {row}");
            land_live(&w, result);
            assert_eq!(model.get_anchor_explainer_open(), opens, "row {row}");
            if opens {
                assert_eq!(model.get_solve_state(), SolverState::Failed);
                model.set_anchor_explainer_open(false);
                land_live(&w, solved_for(design(), asked_for));
                assert!(!model.get_anchor_explainer_open(), "shown before");
            }
        }

        window_local::release_all();
        let w = wired(without_anchor());
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("settings.toml");
        std::fs::write(&path, "").expect("the settings are written");
        let persister = Arc::new(SettingsPersister::load(path).expect("the settings open").0);
        SettingsPersister::install_for_this_thread(&persister);
        anchor_explainer_suppress_permanently();
        let result = solved_for(without_anchor(), true);
        assert!(result.explain_anchor);
        land_live(&w, result);
        let model = w.ui.global::<EditorModel>();
        assert!(!model.get_anchor_explainer_open());
        assert_eq!(model.get_solve_state(), SolverState::Failed);
        window_local::release_all();
    });
}

/// A landed solve tells the picture where the caption lies, hands it the whole index wheel and
/// takes the "traced picture is out of date" mark away.
#[test]
fn a_landed_solve_brings_the_caption_the_wheel_and_the_mark() {
    on_ui_thread(|| {
        let mut design = round_brilliant();
        design.meta.gear_index_offset = 0.5;
        design.meta.symmetry_order = 8;
        design.meta.mirror = true;
        let w = wired(design.clone());
        let viewport = w.ui.global::<ViewportModel>();
        viewport.set_trace_stale(true);
        w.ui.global::<SolidPreviewModel>().set_view_mode(3);
        assert_eq!(w.preview_state.caption_inset(), 0);

        let started = land_live(&w, solved_for(design.clone(), false));

        assert!(!viewport.get_trace_stale());
        // Against a newer design the same planes are out of date.
        push_trace_staleness_of(&w.ui, &w.render_ctx, started + 1);
        assert!(viewport.get_trace_stale());
        let redraw = landed_redraw(
            &RenderContext::lock(&w.render_ctx),
            &design,
            (800, 600),
            3,
        );
        assert!(!redraw.echo);
        assert_eq!(redraw.wheel, Some(GearWheel::whole(96, 0.5, 8, true)));
        let after_landing = w.preview_state.caption_inset();
        publish_caption_inset(&w.ui, &w.preview_state);
        assert_eq!(after_landing, w.preview_state.caption_inset());
        assert_ne!(after_landing, 0);
    });
}

/// The round brilliant with tier 3 meeting what exists: a free tier beside pinned ones.
fn one_free_tier() -> Design {
    let mut design = round_brilliant();
    design.tiers[3].constraint = MeetConstraint::MeetExisting;
    design
}

/// The worker hands over every field of a design that solves, the radius only when a frame
/// is due and the hinges only when they can be used; none of them for a design that does not
/// solve.
#[test]
fn the_worker_hands_over_every_field_or_none() {
    for (vary, measure) in [(false, false), (false, true), (true, false), (true, true)] {
        for design in [round_brilliant(), unsolvable(), one_free_tier()] {
            let third = design.tiers == one_free_tier().tiers;
            let request = SolveRequest {
                vary_anchored: vary,
                measure_frame: measure,
                ..request(design.clone())
            };
            let result = solve_and_build_result(&request, &AtomicBool::new(false), Instant::now())
                .expect("nothing cancels it");
            let Some(solved) = result.solved.clone() else {
                assert!(result.panel.is_none());
                assert_eq!(result.radius, FrameRadius::Unmeasured);
                assert!(result.hinges.is_none() && result.surfaces.is_empty());
                continue;
            };
            let fields = &result.panel.as_ref().expect("a solve has a panel").fields;
            assert_eq!(
                fields.facet_count,
                i32::try_from(facet_count_from_solved(&design, &solved)).expect("few facets")
            );
            assert_eq!(result.surfaces, surface_table(&design, Some(&solved)));
            assert_eq!(
                result.radius,
                if measure {
                    stone_radius(&result.planes).map_or(FrameRadius::NoSolid, FrameRadius::Measured)
                } else {
                    FrameRadius::Unmeasured
                },
            );
            if third && !vary {
                assert!(result.hinges.is_none());
            } else {
                assert_eq!(result.hinges, Some(tier_hinge_points(&design, &solved)));
            }
        }
    }
}

#[test]
fn the_hinges_are_measured_only_when_they_can_be_used() {
    let mut free = round_brilliant();
    free.tiers[3].constraint = MeetConstraint::MeetExisting;
    assert!(wants_hinges(true, &free));
    assert!(wants_hinges(false, &round_brilliant()), "all pinned");
    assert!(!wants_hinges(false, &free));
}

/// The completion takes the worker's hinges, else the masts, else nothing.
#[test]
fn the_landing_measures_the_hinges_only_when_the_worker_did_not() {
    let design = round_brilliant();
    let solved = design.solve().expect("it solves");
    let points = tier_hinge_points(&design, &solved);
    assert!(matches!(
        hinges_for(Some(&points), Some(&solved)),
        Hinges::Measured(held) if std::ptr::eq(held, &raw const points)
    ));
    assert!(matches!(
        hinges_for(None, Some(&solved)),
        Hinges::Solve(held) if std::ptr::eq(held, solved.as_slice())
    ));
    assert!(matches!(hinges_for(None, None), Hinges::Unknown));
}

/// A new design uses the finished stone's measurement when available. Unmeasured and
/// cut-back stones are measured on landing. A finished search that found no solid needs no framing.
#[test]
fn a_landing_frames_a_new_design_with_the_workers_radius() {
    on_ui_thread(|| {
        for (radius, cutoff, due) in [
            (FrameRadius::Measured(5.0), None, true),
            (FrameRadius::Unmeasured, None, true),
            (FrameRadius::Measured(5.0), Some(2), true),
            (FrameRadius::NoSolid, Some(2), true),
            (FrameRadius::NoSolid, None, true),
            (FrameRadius::Measured(5.0), None, false),
        ] {
            let w = wired(round_brilliant());
            if due {
                forget_design(0);
            }
            if let Some(cutoff) = cutoff {
                w.ui.global::<SolidPreviewModel>().set_tier_cutoff(cutoff);
            }
            let mut result = result();
            result.radius = radius;
            let before = RenderContext::lock(&w.render_ctx).distance;
            land_live(&w, result);

            let (distance, planes) = {
                let ctx = RenderContext::lock(&w.render_ctx);
                (ctx.distance, Arc::clone(&ctx.active_planes))
            };
            if due && (cutoff.is_some() || radius != FrameRadius::NoSolid) {
                let wanted = match (cutoff, radius) {
                    (None, FrameRadius::Measured(radius)) => radius,
                    _ => stone_radius(&planes).expect("the shown stone closes"),
                };
                let framed = framing_of(&w.ui, &w.render_ctx, wanted).expect("unzoomed");
                assert!(
                    (distance - framed.distance).abs() < 1e-6,
                    "{radius:?} {cutoff:?}: {distance} against {}",
                    framed.distance
                );
            } else {
                assert!((distance - before).abs() < 1e-6, "{distance} against {before}");
            }
            assert!(!frame_pending());
        }
    });
}

#[test]
fn an_open_stones_worker_measurement_lands_without_framing() {
    on_ui_thread(|| {
        let mut design = round_brilliant();
        design.tier_targets.clear();
        for tier in &mut design.tiers {
            tier.constraint = MeetConstraint::ScaleReference(0.0);
        }
        let w = wired(design.clone());
        forget_design(0);
        let request = SolveRequest {
            measure_frame: true,
            ..request(design)
        };
        let result = solve_and_build_result(&request, &AtomicBool::new(false), Instant::now())
            .expect("nothing cancels it");
        let masts = result.solved.as_ref().expect("the design solves");
        assert!(!masts.is_empty());
        assert!(masts.iter().all(|tier| tier.mast.to_bits() == 0.0_f64.to_bits()));
        assert_eq!(result.radius, FrameRadius::NoSolid);

        let distance = RenderContext::lock(&w.render_ctx).distance;
        let generation = land_live(&w, result);
        assert_eq!(RenderContext::lock(&w.render_ctx).distance.to_bits(), distance.to_bits());
        assert_eq!(cached_generation(&w), Some(generation));
        assert!(!frame_pending());
    });
}

/// A design that does not solve lands with no facets and no cutting rows.
#[test]
fn an_unsolvable_landing_shows_no_facets_and_no_rows() {
    on_ui_thread(|| {
        let w = wired(unsolvable());
        let model = w.ui.global::<EditorModel>();
        model.set_facet_count(9);
        land_live(&w, solved_for(unsolvable(), false));
        assert_eq!(model.get_facet_count(), 0);
        assert_eq!(model.get_cutting_rows().row_count(), 0);
    });
}

#[test]
fn a_kept_design_is_found_under_the_number_it_was_planned_with() {
    let state = std::rc::Rc::new(std::cell::RefCell::new(EditorState::fresh_from_session(
        EditorSession::with_history(round_brilliant(), History::new()),
    )));
    stash_editor_state(&state);
    let from = state.borrow().current_generation();
    stash_current_design(from, Arc::new(round_brilliant()));
    state
        .borrow_mut()
        .session
        .apply(Edit::SetRiRangeChoice {
            choice: RiRangeChoice::Estimate,
        })
        .expect("the choice applies");
    let to = state.borrow().current_generation();
    carry_over(from, to);
    assert!(design_of_generation(from).is_some());
    assert!(design_of_generation(to).is_some());
    assert!(take_matching_design(from).is_some());
    assert!(design_of_generation(to).is_some(), "the taken one");

    stash_current_design(to, Arc::new(round_brilliant()));
    state
        .borrow_mut()
        .nudge_angles(&[0], 0.5)
        .expect("the nudge applies");
    assert!(take_matching_design(to).is_none(), "a tier edit is not carried");

    RUNTIME.with_mut(|rt| *rt = Runtime::default());
    let design = round_brilliant();
    let solved = design.solve().expect("it solves");
    file_solved_fields(5, Arc::new(SolvedFields::of(&design, &solved, 1.54)));
    carry_over(5, 6);
    assert!(solved_fields_of(5).is_some());
    assert!(solved_fields_of(6).is_some());
    assert!(solved_fields_of(7).is_none());
}

#[test]
fn a_late_result_touches_nothing() {
    on_ui_thread(|| {
        let w = wired(round_brilliant());
        let old = pretend_solving(&w, 1);
        retire_solve(&w.ui);
        let new = pretend_solving(&w, 2);
        let rows = w.ui.global::<EditorModel>().get_tiers().row_count();
        land(&w, old, 1, &Arc::new(AtomicU64::new(1)));
        assert!(run::is_current(new));
        assert_eq!(chips(&w.ui), 1);
        let model = w.ui.global::<EditorModel>();
        assert_eq!(model.get_status_text(), "kept");
        assert_eq!(last_solve(), None);
        assert_eq!(model.get_tiers().row_count(), rows);
        retire_solve(&w.ui);
    });
}
