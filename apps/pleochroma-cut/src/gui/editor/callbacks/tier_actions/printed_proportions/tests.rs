//! Tests of the printed-proportion callbacks and of the function that stores them.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::{ObjectiveComponents, OptimizeOutcome};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{ResultBasis, printed_proportions::PrintedFigure};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::{BUSY_EDIT_TEXT, setup_printed_proportions_callback, store_printed};
use crate::{
    DeepSolveTierRow, EditorModel, MainWindow, bridge::render_thread::RenderContext,
    gui::editor::state::EditorState,
};

fn start() -> ExternalProportions {
    ExternalProportions {
        vol_w3: Some(1.3),
        lw: Some(1.05),
        cw: Some(0.1),
        pw: Some(1.333_333_333_333_333_3),
        hw: Some(0.6),
    }
}

fn bits(printed: ExternalProportions, figure: PrintedFigure) -> Option<u64> {
    figure.of(&printed).map(f64::to_bits)
}

#[test]
fn one_figure_is_stored_and_the_others_stay() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<EditorModel>().set_auto_solve_budget_ms(0);
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup_printed_proportions_callback(&ui, &state, &ctx);
        state
            .borrow_mut()
            .session
            .seed_printed_proportions(Some(start()));
        let editor = ui.global::<EditorModel>();
        let steps = || state.borrow().history_position();
        let held = || state.borrow().session.printed_proportions();
        let commit = |key: &str, text: &str| {
            editor
                .invoke_commit_printed_proportion(key.into(), text.into())
                .to_string()
        };

        assert_eq!(commit("lw", "abc"), "L/W 'abc' is not a number.");
        assert_eq!(steps(), 0);
        assert_eq!(commit("lw", "3 / 2"), "");
        let now = held().expect("figures");
        assert_eq!(now.lw.map(f64::to_bits), Some(1.5_f64.to_bits()));
        for figure in PrintedFigure::ALL {
            if figure != PrintedFigure::Lw {
                assert_eq!(bits(now, figure), bits(start(), figure), "{figure:?}");
            }
        }
        assert_eq!(steps(), 1);
        assert_eq!(commit("lw", "1.5"), "");
        assert_eq!(steps(), 1);
        assert_eq!(commit("lw", ""), "");
        assert_eq!(held().and_then(|p| p.lw), None);
        assert_eq!(steps(), 2);
        assert_eq!(commit("nobody", "1"), "This proportion does not exist.");
        assert_eq!(steps(), 2);

        let lock = state.borrow_mut();
        assert_eq!(commit("lw", "2"), BUSY_EDIT_TEXT);
        drop(lock);
        assert_eq!(steps(), 2);

        editor.on_flush_pending_nudges(|| true);
        assert_eq!(commit("lw", "2"), BUSY_EDIT_TEXT);
        assert_eq!(steps(), 2);
        editor.on_flush_pending_nudges(|| false);
        assert!(!ui.get_toast_visible(), "the field shows the sentence");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_typed_figure_keeps_the_pending_optimize_result() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<EditorModel>().set_auto_solve_budget_ms(0);
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut state = EditorState::fresh();
        let components = ObjectiveComponents {
            windowing_pct: 10.0,
            extinction_pct: 10.0,
            tilt_brilliance_pct: 80.0,
        };
        let outcome = OptimizeOutcome {
            provenance: None,
            before: components,
            before_score: 10.0,
            before_yield_loss_pct: 5.0,
            after: components,
            after_score: 9.0,
            after_yield_loss_pct: 5.0,
            evaluations: 30,
            changes: Vec::new(),
            cancelled: false,
            polish_evaluations: 0,
            polish_improvement: 0.0,
        };
        let basis = ResultBasis::of(&state.session);
        *state.pending_optimize.lock().expect("unpoisoned") = Some((outcome, basis.clone()));
        state.deep_solve_result_basis = Some(basis);
        let editor = ui.global::<EditorModel>();
        editor.set_deep_solve_tier_rows(ModelRc::new(VecModel::from(vec![
            DeepSolveTierRow::default(),
        ])));

        let printed = Some(ExternalProportions {
            lw: Some(1.3),
            ..ExternalProportions::default()
        });
        assert_eq!(store_printed(&ui, &ctx, &mut state, printed), Ok(true));
        assert!(!editor.get_optimize_stale());
        assert!(editor.get_optimize_can_apply(), "the result is carried");
        assert!(editor.get_deep_solve_stale());

        assert_eq!(store_printed(&ui, &ctx, &mut state, printed), Ok(false));
        assert!(!editor.get_optimize_stale());
        assert!(editor.get_optimize_can_apply());
        assert!(editor.get_deep_solve_stale());
        crate::gui::window_local::release_all();
    });
}
