//! What the per-facet controls answer for a facet that is there and for one that is gone.

use std::{cell::Cell, rc::Rc};

use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::surface_finish::FACET_POSITION_GONE;
use slint::ComponentHandle;

use super::super::{
    facet_editing::{setup_facet_remove_callback, setup_facet_toggle_detach_callback},
    frosting::setup_toggle_facet_frosted_callback,
    surface::setup_surface_callbacks,
};
use crate::{
    EditorModel, SurfaceModel,
    gui::{
        editor::{
            BUSY_EDIT_TEXT,
            callbacks::test_window::{TestWindow, round_brilliant},
        },
        messages::dismiss_test_window,
    },
};

const NOT_A_FINISH: &str = "Choose a finish from the facet's finish list.";

/// The round brilliant with the Surface Finish callbacks, row 5 selected.
fn surfaces() -> TestWindow {
    let w = TestWindow::on(round_brilliant());
    setup_surface_callbacks(&w.ui, &w.state, &w.render_ctx, &w.solid_last_solved);
    w.ui.global::<EditorModel>().set_selected_tier_index(5);
    w
}

fn error(text: &str) -> (String, String) {
    (text.to_owned(), "error".to_owned())
}

#[test]
fn a_refused_facet_finish_puts_the_box_back_and_says_why() {
    on_ui_thread(|| {
        let w = surfaces();
        let model = w.ui.global::<SurfaceModel>();
        model.invoke_facet_option_chosen(5, 12.0, 5);
        model.invoke_facet_picked(5, 1);
        assert_eq!(model.get_facet_option(), 5);
        let steps = || w.state.borrow().history().len_undo();
        let kept = w.state.borrow().design.clone();
        let before = steps();
        let choose = |tier: i32, position: f32, option: i32| {
            dismiss_test_window(&w.ui);
            model.set_facet_option(6);
            model.invoke_facet_option_chosen(tier, position, option);
        };

        choose(5, 12.4, 6);
        assert_eq!(model.get_facet_option(), 5);
        assert_eq!(w.message(), error(FACET_POSITION_GONE));

        choose(5, 12.0, 999);
        assert_eq!(model.get_facet_option(), 5);
        assert_eq!(w.message(), error(NOT_A_FINISH));

        choose(-1, 12.0, 6);
        assert_eq!(w.message().0, "");

        w.ui.global::<EditorModel>().on_flush_pending_nudges(|| true);
        choose(5, 12.0, 6);
        assert_eq!(model.get_facet_option(), 5);
        assert_eq!(w.message().0, BUSY_EDIT_TEXT);
        assert_eq!(steps(), before);
        assert_eq!(w.state.borrow().design, kept);

        w.ui.global::<EditorModel>().on_flush_pending_nudges(|| false);
        choose(5, 12.0, 6);
        assert_eq!(model.get_facet_option(), 6);
        assert_eq!(steps(), before + 1);
    });
}

#[test]
fn the_waiting_edit_is_applied_before_the_facet_is_looked_up() {
    on_ui_thread(|| {
        let w = surfaces();
        let state = Rc::clone(&w.state);
        let applied = Cell::new(false);
        w.ui.global::<EditorModel>()
            .on_flush_pending_nudges(move || {
                if !applied.replace(true) {
                    state
                        .borrow_mut()
                        .apply(Edit::SetIndices {
                            index: 5,
                            indices: vec![0.0],
                            detached: Vec::new(),
                        })
                        .expect("the typed list applies");
                }
                false
            });
        let model = w.ui.global::<SurfaceModel>();
        model.set_facet_option(6);
        model.invoke_facet_option_chosen(5, 12.0, 6);
        assert_eq!(w.message(), error(FACET_POSITION_GONE));
        assert_eq!(w.state.borrow().design.tier_surface(5), None);
        assert_eq!(model.get_facet_option(), 0);
    });
}

#[test]
fn a_facet_chip_that_is_gone_says_so() {
    on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        setup_toggle_facet_frosted_callback(&w.ui, &w.state, &w.render_ctx, &w.solid_last_solved);
        setup_facet_remove_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        setup_facet_toggle_detach_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let model = w.ui.global::<EditorModel>();
        let design = || w.state.borrow().design.clone();
        let steps = || w.state.borrow().history().len_undo();
        let kept = design();

        for press in 0..3 {
            dismiss_test_window(&w.ui);
            match press {
                0 => model.invoke_toggle_facet_frosted(5, 12.4),
                1 => model.invoke_facet_remove(5, 12.4),
                _ => model.invoke_facet_toggle_detach(5, 12.4),
            }
            assert_eq!(w.message(), error(FACET_POSITION_GONE), "control {press}");
            assert_eq!(design(), kept, "control {press}");
        }

        dismiss_test_window(&w.ui);
        let expected = kept.frosting_with_facet_toggled(5, 12.0);
        model.invoke_toggle_facet_frosted(5, 12.0);
        assert_eq!(design().tier_frosting(5).cloned(), expected);
        assert_eq!(steps(), 1);

        model.invoke_toggle_facet_frosted(-1, 12.0);
        assert_eq!(w.message().0, "");
        assert_eq!(steps(), 1);

        model.on_flush_pending_nudges(|| true);
        let frosted = design();
        model.invoke_toggle_facet_frosted(5, 12.0);
        assert_eq!(w.message().0, BUSY_EDIT_TEXT);
        assert_eq!(design(), frosted);
    });
}
