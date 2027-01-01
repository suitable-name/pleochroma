//! A change of the stone's size, as the handlers answer it.

use std::sync::Arc;

use pleochroma_cut_core::{Design, TierTarget};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::material::parse_yield_form;
use slint::{ComponentHandle, Model};

use super::super::{
    design_forms::setup_commit_specific_gravity_callback,
    design_sheet::setup_design_sheet_callbacks,
    materials_symmetry::{ExplicitChoice, apply_explicit_edits},
    preform_forms::setup_apply_preform_callback,
    viewport_material::setup_stone_tab_callbacks,
};
use crate::{
    EditorModel, EditorTierItem, SolverState,
    gui::{
        editor::{
            BUSY_EDIT_TEXT,
            activity::ActivityRegistry,
            auto_solve,
            callbacks::test_window::{TestWindow, round_brilliant},
        },
        render::material::ExplicitApply,
        solid_preview::preview_state::LastSolved,
    },
};

/// The round brilliant at width 6.5 with Pavilion Main cut to a depth of 2.8 mm, solved, with
/// the worker's findings of that solve kept, so an edit of the look builds the panel at once.
fn sized_window() -> TestWindow {
    // Findings kept for a later generation by another window would refuse the ones below.
    crate::gui::window_local::release_all();
    let mut design: Design = round_brilliant();
    design.girdle_diameter_mm = Some(6.5);
    let pavilion_main = design.tier_id_at(5).expect("row 5 exists");
    design
        .tier_targets
        .insert(pavilion_main, TierTarget::DepthMm(2.8));
    let masts = design.solve().expect("the design solves");
    let w = TestWindow::on(design.clone());
    auto_solve::init(
        &w.preview_state,
        &w.solid_last_solved,
        &w.render_ctx,
        &ActivityRegistry::new(&w.ui),
    );
    let generation = w.state.borrow().current_generation();
    crate::gui::editor::view::remember_worker_findings(generation, &[]);
    let held = LastSolved::for_design(generation, masts, Arc::new(design));
    *w.solid_last_solved.lock().expect("the cache locks") = Some(held);
    w
}

fn row(w: &TestWindow, index: usize) -> EditorTierItem {
    w.ui.global::<EditorModel>()
        .get_tiers()
        .row_data(index)
        .expect("the row exists")
}

fn solve_state(w: &TestWindow) -> SolverState {
    w.ui.global::<EditorModel>().get_solve_state()
}

fn cache_generation(w: &TestWindow) -> Option<u64> {
    w.solid_last_solved
        .lock()
        .expect("the cache locks")
        .as_ref()
        .map(|held| held.generation)
}

fn assert_only_pavilion_main_is_blank(w: &TestWindow) {
    assert_eq!(row(w, 5).mast.as_str(), "-");
    for index in [0, 1, 2, 3, 4, 6, 7] {
        let strategy = row(w, index).strategy;
        assert!(strategy.starts_with("stale ("), "row {index}: {strategy}");
    }
    assert_eq!(solve_state(w), SolverState::Stale);
    let st = w.state.borrow();
    assert_eq!(w.planned_generation(), st.current_generation());
    assert_eq!(st.history().len_undo(), 1);
}

fn apply_explicitly(w: &TestWindow, name: Option<&str>, width_mm: Option<f64>) {
    let choice = ExplicitChoice {
        name,
        width_mm,
        preform: None,
        orientation: None,
        axis_plan: None,
        variant: None,
        install: None,
    };
    let outcome = apply_explicit_edits(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
        &choice,
    );
    assert_eq!(outcome.code(), ExplicitApply::Design.code());
}

#[test]
fn every_way_to_change_the_size_clears_the_readings_it_can_move() {
    on_ui_thread(|| {
        let w = sized_window();
        setup_stone_tab_callbacks(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let editor = w.ui.global::<EditorModel>();
        assert_eq!(editor.invoke_commit_stone_width("8".into()).as_str(), "");
        assert_only_pavilion_main_is_blank(&w);

        let w = sized_window();
        apply_explicitly(&w, None, Some(8.0));
        assert_only_pavilion_main_is_blank(&w);

        let w = sized_window();
        setup_apply_preform_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let editor = w.ui.global::<EditorModel>();
        assert!(editor.invoke_commit_preform(0, "1.5".into(), "1".into(), "0.5".into(), "".into()));
        assert_only_pavilion_main_is_blank(&w);
    });
}

#[test]
fn a_material_alone_keeps_the_solve_and_a_material_with_a_width_does_not() {
    on_ui_thread(|| {
        for width_mm in [None, Some(8.0)] {
            let w = sized_window();
            let editor = w.ui.global::<EditorModel>();
            editor.set_material_suggestion_name("Ruby".into());
            editor.set_material_suggestion_text("Ruby".into());

            apply_explicitly(&w, Some("Sapphire"), width_mm);

            let generation = w.state.borrow().current_generation();
            if width_mm.is_none() {
                assert_ne!(solve_state(&w), SolverState::Stale);
                assert_ne!(row(&w, 5).mast.as_str(), "-");
                assert_eq!(cache_generation(&w), Some(generation));
            } else {
                assert_eq!(solve_state(&w), SolverState::Stale);
                assert_eq!(row(&w, 5).mast.as_str(), "-");
            }
            assert_eq!(w.planned_generation(), generation, "{width_mm:?}");
            assert_eq!(editor.get_material_suggestion_name().as_str(), "");
            assert_eq!(editor.get_material_suggestion_text().as_str(), "");
        }
    });
}

#[test]
fn an_index_offset_clears_the_readings_it_can_move_and_a_title_does_not() {
    on_ui_thread(|| {
        let w = sized_window();
        setup_design_sheet_callbacks(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let offset = w.state.borrow().design.meta.gear_index_offset;
        let editor = w.ui.global::<EditorModel>();
        let title = editor.invoke_commit_design_title("Another title".into());
        assert_eq!(title.as_str(), "");
        assert_ne!(row(&w, 5).mast.as_str(), "-", "a title moves nothing");

        let turned = slint::format!("{}", offset + 0.5);
        assert_eq!(editor.invoke_commit_index_offset(turned).as_str(), "");
        assert_eq!(row(&w, 5).mast.as_str(), "-");
        assert!(row(&w, 0).strategy.starts_with("stale ("));
        assert_eq!(w.planned_generation(), w.state.borrow().current_generation());
    });
}

#[test]
fn a_specific_gravity_keeps_the_solve() {
    on_ui_thread(|| {
        let w = sized_window();
        setup_commit_specific_gravity_callback(&w.ui, &w.state, &w.render_ctx);
        let editor = w.ui.global::<EditorModel>();

        assert_eq!(editor.invoke_commit_specific_gravity("4.0".into()).as_str(), "");

        let st = w.state.borrow();
        assert_eq!(st.design.material.specific_gravity_override, Some(4.0));
        assert_eq!(st.history().len_undo(), 1);
        assert_ne!(solve_state(&w), SolverState::Stale);
        assert_ne!(row(&w, 5).mast.as_str(), "-");
        assert_eq!(cache_generation(&w), Some(st.current_generation()));
        assert_eq!(w.planned_generation(), 0);
    });
}

#[test]
fn a_typed_width_is_stored_exactly_as_typed() {
    on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        setup_stone_tab_callbacks(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let editor = w.ui.global::<EditorModel>();
        let commit = |text: &str| {
            let answer = editor.invoke_commit_stone_width(text.into()).to_string();
            assert!(!w.ui.get_toast_visible(), "a message for '{text}'");
            answer
        };
        let width = || {
            w.state
                .borrow()
                .design
                .girdle_diameter_mm
                .map(f64::to_bits)
        };
        let steps = || w.state.borrow().history().len_undo();

        assert_eq!(commit("6.7"), "");
        assert_eq!(width(), Some(6.7_f64.to_bits()));
        assert_eq!(steps(), 1);
        assert_eq!(commit("6.7"), "");
        assert_eq!(steps(), 1);
        assert_eq!(commit("6.5+0.25"), "");
        assert_eq!(width(), Some(6.75_f64.to_bits()));
        assert_eq!(steps(), 2);

        let material = w.state.borrow().design.material.clone();
        let sentence = parse_yield_form("abc", "", &material).unwrap_err();
        assert_ne!(sentence, "");
        assert_eq!(commit("abc"), sentence);
        assert_eq!(width(), Some(6.75_f64.to_bits()));
        assert_eq!(
            commit("-1"),
            "Girdle width must be a positive, finite number."
        );
        assert_eq!(width(), Some(6.75_f64.to_bits()));
        assert_eq!(commit(""), "");
        assert_eq!(width(), None);
        assert_eq!(steps(), 3);

        {
            let held = w.state.borrow_mut();
            assert_eq!(commit("7"), BUSY_EDIT_TEXT);
            drop(held);
        }
        assert_eq!(width(), None);
    });
}
