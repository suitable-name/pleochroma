//! The question "Custom RI..." of the Material list: when it is open and what its answer changes.

use super::{pick, row_of};
use crate::gui::editor::{
    callbacks::tier_actions::materials_symmetry::material_row::{
        MaterialRowEdit, apply_row, note_material_pick,
    },
    state::EditorState,
};

/// The index of the last row of `options`, "Custom RI...".
fn last_row(options: &[String]) -> i32 {
    i32::try_from(options.len() - 1).expect("a small index")
}

#[test]
fn custom_ri_is_a_question_until_the_design_changes() {
    let mut state = EditorState::fresh();
    pick(&mut state, "Sapphire");
    let options = state.material_combo_options(&[]);
    let last = last_row(&options);
    let asked_for = state.current_design_id();

    assert!(note_material_pick(&state, last, &options));
    assert!(state.custom_ri_pending());
    assert_eq!(state.design.material.name.as_deref(), Some("Sapphire"));
    assert_eq!(state.current_design_id(), asked_for, "no edit");

    assert!(!note_material_pick(
        &state,
        row_of(&options, "Sapphire"),
        &options
    ));
    assert!(!state.custom_ri_pending());

    assert!(note_material_pick(&state, last, &options));
    pick(&mut state, "Ruby");
    assert!(!state.custom_ri_pending());

    assert!(state.undo().expect("undoes").is_some());
    assert_eq!(state.design.material.name.as_deref(), Some("Sapphire"));
    assert_eq!(state.current_design_id(), asked_for);
    assert!(!state.custom_ri_pending(), "an Undo does not ask again");

    assert!(note_material_pick(&state, last, &options));
    assert!(!note_material_pick(&state, -1, &options));
    assert!(!state.custom_ri_pending());

    assert!(note_material_pick(&state, last, &options));
    state.custom_ri_question.withdraw();
    assert!(!state.custom_ri_pending());

    pick(&mut state, "(none)");
    apply_row(&mut state, &MaterialRowEdit::Index("1.66"), &options, &[]).expect("applies");
    assert_eq!(state.design.material.name, None);
    assert!(note_material_pick(&state, last, &options));
    assert!(!state.custom_ri_pending(), "the design has a custom index already");

    assert!(!note_material_pick(&state, 0, &[]));
}

#[test]
fn the_typed_index_and_the_cleared_material_are_one_step() {
    let mut state = EditorState::fresh();
    pick(&mut state, "Labradorite");
    assert!(state.design.render_effects.structure.is_some(), "schiller on");
    let options = state.material_combo_options(&[]);
    apply_row(&mut state, &MaterialRowEdit::Index("1.9"), &options, &[]).expect("applies");
    apply_row(&mut state, &MaterialRowEdit::Color(1), &options, &[]).expect("applies");
    let before = state.design.material.clone();
    let effects_before = state.design.render_effects;

    assert!(note_material_pick(&state, last_row(&options), &options));
    assert_eq!(
        apply_row(&mut state, &MaterialRowEdit::Index("abc"), &options, &[]),
        Err("Refractive index 'abc' is not a number.".to_owned())
    );
    assert!(state.custom_ri_pending());
    assert_eq!(state.design.material, before);

    assert_eq!(
        apply_row(&mut state, &MaterialRowEdit::Index("  "), &options, &[]),
        Ok(false)
    );
    assert!(state.custom_ri_pending());
    assert_eq!(state.design.material.refractive_index_override, Some(1.9));

    assert_eq!(
        apply_row(&mut state, &MaterialRowEdit::Index("1.66"), &options, &[]),
        Ok(true)
    );
    assert_eq!(state.design.material.name, None);
    assert_eq!(state.design.material.refractive_index_override, Some(1.66));
    assert_eq!(state.design.material.body_color_override, None);
    assert!(state.design.render_effects.structure.is_none());
    assert!(!state.custom_ri_pending());

    assert!(state.undo().expect("undoes").is_some());
    assert_eq!(state.design.material, before);
    assert_eq!(state.design.render_effects, effects_before);
    assert!(!state.custom_ri_pending());

    pick(&mut state, "Sapphire");
    apply_row(&mut state, &MaterialRowEdit::Index("1.66"), &options, &[]).expect("applies");
    assert_eq!(state.design.material.name.as_deref(), Some("Sapphire"));
}
