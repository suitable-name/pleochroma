//! What the concave form's Save answers in the wired window.

use pleochroma_cut_core::Design;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle;

use crate::{
    EditorModel, SolverState,
    gui::editor::callbacks::{setup_save_tier_callback, test_window::TestWindow},
};

#[test]
fn an_untouched_concave_form_makes_no_undo_step() {
    on_ui_thread(|| {
        let w = TestWindow::on(Design::concave_fixture());
        setup_save_tier_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let model = w.ui.global::<EditorModel>();
        model.set_solve_state(SolverState::Solved);
        model.set_tier_form_error("old".into());
        let row = i32::try_from(w.state.borrow().design.tiers.len()).expect("a row");
        let data = model.invoke_concave_form_data(row);
        let steps = || w.state.borrow().history().len_undo();

        model.invoke_save_concave_tier(row, data.clone());
        assert_eq!(steps(), 0);
        assert_eq!(model.get_tier_form_error().as_str(), "");
        assert_eq!(model.get_solve_state(), SolverState::Solved);
        assert_eq!(w.planned_generation(), 0);

        let mut wider = data.clone();
        wider.diameter_ratio = "0.31".into();
        model.invoke_save_concave_tier(row, wider);
        assert_eq!(steps(), 1);
        assert_eq!(model.get_solve_state(), SolverState::Stale);

        let mut flat = data.clone();
        flat.diameter_ratio = "0".into();
        model.invoke_save_concave_tier(row, flat);
        assert_eq!(model.get_tier_form_error_field().as_str(), "diameter");
        assert_eq!(steps(), 1);

        model.invoke_save_concave_tier(0, data);
        assert_eq!(
            model.get_tier_form_error().as_str(),
            "The selected row is not a concave tier -- use the flat tier form for it."
        );
        assert_eq!(steps(), 1);
    });
}
