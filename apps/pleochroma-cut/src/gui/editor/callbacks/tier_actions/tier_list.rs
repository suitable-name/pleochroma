//! Registers every callback of the tier table and of the Tier tab's facet, finish and relation
//! sections.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use super::{
    adopt::{setup_adopt_all_callback, setup_adopt_selected_callback, setup_pin_to_mast_callback},
    facet_editing::{
        setup_facet_remove_callback, setup_facet_toggle_detach_callback,
        setup_highlight_tooth_callback, setup_tier_mirror_indices_callback,
    },
    tier_crud::{
        setup_clear_multi_select_callback, setup_complete_orbit_callback, setup_move_tier_callback,
        setup_remove_multi_selected_callback, setup_toggle_detach_callback,
    },
    tier_generation::{
        setup_generate_step_series_callback, setup_mirror_tier_to_other_block_callback,
    },
};
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{relation_ui::setup_relation_callbacks, state::EditorState, view::SolidLastSolved},
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// Registers the callbacks of the tier list: detach, move, complete orbit, multi-select clear and
/// remove, facet editing, frosting, surface finish, adopt and pin, tooth highlight, generated
/// series, relations and mirroring to the other block.
pub(in crate::gui::editor) fn setup_tier_list_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    setup_toggle_detach_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    setup_move_tier_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    setup_complete_orbit_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    setup_clear_multi_select_callback(ui, state);
    setup_remove_multi_selected_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    // Per-facet index editing.
    setup_facet_remove_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    setup_facet_toggle_detach_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    // Frosted tier and frosted facet: one undo step each, no replan (see `frosting`).
    super::frosting::setup_set_tier_frosted_callback(ui, state, render_ctx, solid_last_solved);
    super::frosting::setup_toggle_facet_frosted_callback(ui, state, render_ctx, solid_last_solved);
    // Surface finish of a tier and of a facet: one undo step each, no replan (see `surface`).
    super::surface::setup_surface_callbacks(ui, state, render_ctx, solid_last_solved);
    setup_tier_mirror_indices_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    setup_adopt_all_callback(ui, state, render_ctx);
    setup_adopt_selected_callback(ui, state, render_ctx);
    setup_pin_to_mast_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    setup_highlight_tooth_callback(ui, state);
    setup_generate_step_series_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    // Tier relations: "Remove relation" and the hint for an angle that cannot be edited
    // (the linked step series registers with the plain one just above).
    setup_relation_callbacks(ui, state, render_ctx, preview_state, solid_last_solved);
    setup_mirror_tier_to_other_block_callback(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use pleochroma_cut_core::Design;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle as _;

    use super::setup_tier_list_callbacks;
    use crate::{
        EditorModel, RelationModel, SurfaceModel,
        gui::editor::callbacks::test_window::{TestWindow, round_brilliant},
    };

    /// A fresh window over `design` with the whole tier list wired.
    fn wired(design: Design) -> TestWindow {
        let w = TestWindow::on(design);
        setup_tier_list_callbacks(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        w
    }

    /// The design after `press` on a fresh round brilliant.
    fn after(press: impl FnOnce(&TestWindow)) -> Design {
        let w = wired(round_brilliant());
        press(&w);
        w.state.borrow().design.clone()
    }

    /// `press` on a fresh round brilliant changes the design in one undo step.
    fn one_step(name: &str, press: impl FnOnce(&TestWindow)) {
        let w = wired(round_brilliant());
        press(&w);
        let st = w.state.borrow();
        assert_ne!(st.design, round_brilliant(), "{name}");
        assert_eq!(st.history_position(), 1, "{name}");
    }

    #[test]
    fn the_tier_list_answers_every_callback_it_registers() {
        on_ui_thread(|| {
            let design = after(|w| w.ui.global::<EditorModel>().invoke_toggle_detach(5));
            assert_eq!(design.tiers[5].detached.len(), 8);

            let design = after(|w| w.ui.global::<EditorModel>().invoke_move_tier(0, 1));
            assert_eq!(design.tiers[1].name, "Table");

            let mut incomplete = round_brilliant();
            incomplete.tiers[1].indices = vec![6.0];
            let w = wired(incomplete);
            w.ui.global::<EditorModel>().invoke_complete_orbit(1);
            assert_eq!(w.state.borrow().design.tiers[1].indices.len(), 8);

            let w = wired(round_brilliant());
            w.state.borrow_mut().multi_selected = BTreeSet::from([5, 6]);
            w.ui.global::<EditorModel>().invoke_clear_multi_select();
            assert!(w.state.borrow().multi_selected.is_empty());

            let design = after(|w| {
                w.state.borrow_mut().multi_selected = BTreeSet::from([7]);
                w.ui.global::<EditorModel>().invoke_remove_multi_selected();
            });
            assert_eq!(design.tiers.len(), 7);

            one_step("facet remove", |w| {
                w.ui.global::<EditorModel>().invoke_facet_remove(5, 12.0);
            });
            one_step("facet detach", |w| {
                w.ui.global::<EditorModel>()
                    .invoke_facet_toggle_detach(5, 12.0);
            });
            one_step("frosted tier", |w| {
                w.ui.global::<EditorModel>().invoke_set_tier_frosted(5, true);
            });
            one_step("frosted facet", |w| {
                w.ui.global::<EditorModel>()
                    .invoke_toggle_facet_frosted(5, 12.0);
            });
            one_step("surface grade", |w| {
                w.ui.global::<SurfaceModel>().invoke_grade_chosen(5, 2);
            });

            let design = after(|w| {
                w.ui.global::<EditorModel>().invoke_generate_step_series(
                    "S".into(),
                    "-40".into(),
                    "2".into(),
                    "3".into(),
                    "0, 24".into(),
                    "0.6".into(),
                );
            });
            assert_eq!(design.tiers.len(), 11);

            let design = after(|w| {
                w.ui.global::<RelationModel>()
                    .invoke_generate_step_series_linked(
                        "S".into(),
                        "-40".into(),
                        "2".into(),
                        "3".into(),
                        "0, 24".into(),
                        "0.6".into(),
                    );
            });
            assert_eq!(design.tiers.len(), 11);
            assert_eq!(design.tier_relations.len(), 2);

            let design = after(|w| {
                w.ui.global::<EditorModel>()
                    .invoke_mirror_tier_to_other_block(5, "'".into());
            });
            assert_eq!(design.tiers.len(), 9);
            // A generated name is one token, as a plain `.asc` export writes it.
            assert_eq!(design.tiers[8].name, "Pavilion_Main'");
        });
    }
}
