//! Tests of a result or a panel that is right in its masts and not in its look: the masts go
//! back to the worker, which builds the panel of now.

use super::super::super::{
    apply::apply_background_solve_result,
    dispatch::{SolveRequest, last_known_masts, solve_and_build_result},
    replan::stash_current_design,
    run::retire_solve,
    runtime::RUNTIME,
    scheduling::last_solve,
};
use super::super::window::{is_running, pretend_solving, request, wired};
use crate::{
    EditorModel, SolverState,
    bridge::render_thread::RenderContext,
    gui::editor::{
        apply_matching_preview_frame,
        callbacks::test_window::{TestWindow, round_brilliant},
        state::tier_items_from_solved,
        view::{PanelLook, SolvedPanel, ToolCheck, refresh_editor_panel_finish_only},
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::material_pick::{material_pick_edit, named_material};
use slint::{ComponentHandle as _, Model as _};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

fn built(request: &SolveRequest) -> super::BackgroundSolveResult {
    solve_and_build_result(request, &AtomicBool::new(false), Instant::now())
        .expect("nothing cancels it")
}

fn in_sapphire(mut design: Design) -> Design {
    design.material = named_material(
        &design.material,
        design.meta.refractive_index,
        "Sapphire",
    );
    design
}

/// The number of the running solve and the generation it was started at.
fn running() -> Option<(u64, u64)> {
    RUNTIME.with(|rt| {
        rt.running
            .as_ref()
            .map(|run| (run.seq, run.started_generation))
    })
}

#[test]
fn known_masts_are_not_solved_again() {
    let mut masts = round_brilliant().solve().expect("it solves");
    masts[0].mast += 0.01;
    let design = in_sapphire(round_brilliant());
    let n_d = design.effective_refractive_index_with(&[]);
    let known = SolveRequest {
        known_masts: Some(masts.clone()),
        ..request(design.clone())
    };

    let result = built(&known);
    assert_eq!(result.solved, Some(masts));
    assert_eq!(result.elapsed, None);
    assert_eq!(result.n_d.to_bits(), n_d.to_bits());
    assert_eq!(result.panel.as_ref().map(|panel| panel.tiers.len()), Some(8));

    let solved = built(&request(design.clone()));
    assert_eq!(solved.solved, design.solve().ok());
    assert!(solved.elapsed.is_some());

    assert!(solve_and_build_result(&known, &AtomicBool::new(true), Instant::now()).is_none());
}

/// The masts column of the tier table.
fn mast_column(w: &TestWindow) -> Vec<String> {
    w.ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .map(|row| row.mast.to_string())
        .collect()
}

/// A solve of the design as it opened, landing after another material was picked: with the
/// state free or `held`, with masts or (`solves` false) without.
fn land_after_a_material_pick(held: bool, solves: bool) {
    let w = wired(round_brilliant());
    let started = w.state.borrow().current_generation();
    let generation = Arc::clone(&w.state.borrow().generation);
    let seq = pretend_solving(&w, started);
    let mut first = built(&request(round_brilliant()));
    let masts: Vec<SolvedTier> = first.solved.clone().expect("it solves");
    if !solves {
        first.solved = None;
    }
    let pick = {
        let state = w.state.borrow();
        let material = named_material(
            &state.design.material,
            state.design.meta.refractive_index,
            "Sapphire",
        );
        material_pick_edit(&state.design, material)
    };
    w.state.borrow_mut().apply(pick).expect("the material applies");
    refresh_editor_panel_finish_only(&w.ui, &w.render_ctx, &mut w.state.borrow_mut());
    let column = mast_column(&w);
    assert!(column.iter().all(|mast| mast == "-"), "{column:?}");

    let model = w.ui.global::<EditorModel>();
    let guard = held.then(|| w.state.borrow_mut());
    apply_background_solve_result(&w.ui, &w.render_ctx, seq, started, &generation, first);
    drop(guard);
    assert!(last_solve().is_some());
    assert!(model.get_last_solve_duration_ms() >= 0);
    if held {
        assert!(!is_running());
        assert_eq!(model.get_solve_state(), SolverState::Stale);
        assert!(model.get_status_text().starts_with("Not solved --"));
        return;
    }
    let live = w.state.borrow().current_generation();
    let (next, next_started) = running().expect("the panel is being built");
    assert_eq!(next_started, live);
    assert_eq!(model.get_solve_state(), SolverState::Solving);
    assert_eq!(mast_column(&w), column, "the old rows were not pushed");
    assert_eq!(last_known_masts(), solves.then(|| masts.clone()));
    if !solves {
        retire_solve(&w.ui);
        return;
    }

    // What the worker builds for that request.
    let design = w.state.borrow().design.clone();
    let second = built(&SolveRequest {
        known_masts: Some(masts.clone()),
        look: PanelLook::of(&RenderContext::lock(&w.render_ctx)),
        ..request(design.clone())
    });
    let measured = (last_solve(), model.get_last_solve_duration_ms());
    apply_background_solve_result(&w.ui, &w.render_ctx, next, live, &generation, second);
    assert_eq!(model.get_solve_state(), SolverState::Solved);
    assert_eq!((last_solve(), model.get_last_solve_duration_ms()), measured);
    let cached = w
        .solid_last_solved
        .lock()
        .expect("locks")
        .as_ref()
        .map(|held| (held.generation, held.masts.clone()));
    assert_eq!(cached, Some((live, masts.clone())));
    let n_d = design.effective_refractive_index_with(&[]);
    assert_ne!(
        n_d.to_bits(),
        round_brilliant()
            .effective_refractive_index_with(&[])
            .to_bits()
    );
    let expected: Vec<String> = tier_items_from_solved(&design, &masts, n_d)
        .iter()
        .map(|row| row.mast.to_string())
        .collect();
    assert_eq!(mast_column(&w), expected);
}

#[test]
fn the_masts_of_the_old_look_come_back_with_the_new_one() {
    on_ui_thread(|| {
        land_after_a_material_pick(false, true);
        land_after_a_material_pick(true, true);
        land_after_a_material_pick(false, false);
    });
}

#[test]
fn a_panel_of_another_look_is_built_again() {
    on_ui_thread(|| {
        for held in [false, true] {
            let w = wired(round_brilliant());
            w.ui.global::<EditorModel>().set_auto_solve_budget_ms(60_000);
            let started = w.state.borrow().current_generation();
            let design = w.state.borrow().design.clone();
            let solved = design.solve().expect("it solves");
            stash_current_design(started, Arc::new(design.clone()));
            let look = PanelLook::of(&RenderContext::lock(&w.render_ctx));
            let panel = SolvedPanel::of(&design, &solved, &look, ToolCheck::Now, &|| false)
                .expect("nothing stops it");
            // Another list with the same content.
            RenderContext::lock(&w.render_ctx).custom_materials = Arc::new(Vec::new());
            let rows = w.ui.global::<EditorModel>().get_tiers().row_count();

            let guard = held.then(|| w.state.borrow_mut());
            let shown = apply_matching_preview_frame(
                &w.ui,
                &w.render_ctx,
                started,
                &solved,
                Some(panel),
            );
            drop(guard);

            assert!(!shown);
            assert_eq!(w.ui.global::<EditorModel>().get_tiers().row_count(), rows);
            if held {
                assert!(!is_running());
                assert_eq!(w.ui.global::<EditorModel>().get_solve_state(), SolverState::Stale);
            } else {
                assert_eq!(running().map(|(_, at)| at), Some(started));
                assert_eq!(last_known_masts(), Some(solved));
                retire_solve(&w.ui);
            }
        }
    });
}
