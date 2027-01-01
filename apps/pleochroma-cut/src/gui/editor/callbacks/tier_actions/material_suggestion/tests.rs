//! "Set Material" on the suggestion banner, through the function its callback calls.

use pleochroma_cut_core::{Edit, StoneRenderEffects};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle;

use super::super::materials_symmetry::{
    setup_apply_symmetry_callback, setup_material_guess_set_callback, setup_material_row_callbacks,
};
use super::{accept_suggestion, setup_material_suggestion_accept_callback};
use crate::{
    EditorModel,
    gui::editor::{
        BUSY_EDIT_TEXT,
        callbacks::test_window::{TestWindow, round_brilliant},
        state::EditorState,
    },
};

fn look_of(material: &str) -> StoneRenderEffects {
    StoneRenderEffects::default()
        .with_material_look(material)
        .expect("a material with a look")
}

fn label(state: &EditorState) -> String {
    state
        .session
        .history_entries()
        .last()
        .expect("one step")
        .label
        .clone()
}

/// Accepting a suggestion brings the new material's default look and takes the untouched
/// look of the one it leaves, in one undo step. Fails on a plain `SetMaterial`, which changes no
/// render effect.
#[test]
fn accepting_a_suggestion_carries_the_looks_in_one_step() {
    let mut state = EditorState::fresh();
    let plain = state.design.render_effects;

    accept_suggestion(&mut state, "Labradorite").expect("applies");
    assert_eq!(state.design.render_effects, look_of("Labradorite"));
    assert_eq!(label(&state), "Set material to Labradorite");
    let labradorite = state.design.clone();

    accept_suggestion(&mut state, "Sapphire").expect("applies");
    assert_eq!(state.design.material.name.as_deref(), Some("Sapphire"));
    assert_eq!(state.design.render_effects, plain);
    assert_eq!(label(&state), "Set material to Sapphire");
    assert!(state.undo().expect("undoes").is_some());
    assert_eq!(state.design, labradorite, "one step");
}

/// A setting the cutter changed stays on the accepted material.
#[test]
fn accepting_a_suggestion_keeps_a_changed_setting() {
    let mut state = EditorState::fresh();
    accept_suggestion(&mut state, "Labradorite").expect("applies");
    let mut changed = state.design.render_effects;
    changed.structure.as_mut().expect("schiller").coverage = 0.5;
    state
        .apply(Edit::SetRenderEffects { effects: changed })
        .expect("the change applies");

    accept_suggestion(&mut state, "Sapphire").expect("applies");
    assert_eq!(state.design.render_effects.structure, changed.structure);
}

#[test]
fn a_busy_editor_refuses_a_pick_and_the_banner_keeps_its_offer() {
    const OFFER: &str = "Set material to Sapphire (RI 1.7681)?";
    on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        for setup in [
            setup_material_row_callbacks,
            setup_material_guess_set_callback,
            setup_apply_symmetry_callback,
            setup_material_suggestion_accept_callback,
        ] {
            setup(
                &w.ui,
                &w.state,
                &w.render_ctx,
                &w.preview_state,
                &w.solid_last_solved,
            );
        }
        let editor = w.ui.global::<EditorModel>();
        editor.set_material_suggestion_name("Sapphire".into());
        editor.set_material_suggestion_text(OFFER.into());
        let refused = |call: &dyn Fn()| {
            // The next message clears the stack, so each call has to say it anew.
            w.ui.set_toast_visible(false);
            call();
            assert!(w.ui.get_toast_visible());
            assert_eq!(
                w.message(),
                (BUSY_EDIT_TEXT.to_owned(), "warning".to_owned())
            );
        };

        let held = w.state.borrow_mut();
        refused(&|| editor.invoke_material_suggestion_accept("Sapphire".into()));
        refused(&|| editor.invoke_material_picked(0));
        refused(&|| editor.invoke_set_material_from_guess("Sapphire".into()));
        refused(&|| {
            editor.invoke_apply_symmetry("4".into(), true);
        });
        editor.set_symmetry_preview_text("kept".into());
        editor.invoke_request_symmetry_preview("4".into(), true);
        assert_eq!(editor.get_symmetry_preview_text().as_str(), "kept");
        assert_eq!(editor.get_material_suggestion_name().as_str(), "Sapphire");
        assert_eq!(editor.get_material_suggestion_text().as_str(), OFFER);
        drop(held);
        editor.invoke_request_symmetry_preview("4".into(), true);
        assert_ne!(editor.get_symmetry_preview_text().as_str(), "kept");

        editor.invoke_material_suggestion_accept("Sapphire".into());
        assert_eq!(
            w.state.borrow().design.material.name.as_deref(),
            Some("Sapphire")
        );
        assert_eq!(editor.get_material_suggestion_name().as_str(), "");
        assert_eq!(editor.get_material_suggestion_text().as_str(), "");
    });
}
