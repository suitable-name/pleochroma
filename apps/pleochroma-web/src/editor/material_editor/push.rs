//! The Gem Material Editor's model pushes: the form's fields and the checks that gate Save.

use super::dispersion;
use crate::MaterialEditorModel;
use pleochroma_editor::material_editor::{
    KeptFrom, LibraryMaterialRecord, MaterialForm, SaveBlocker, SaveBlockers, advanced_in_use,
    birefringence_hint, birefringence_label, curves::set_save_blocker, optics_message,
    removed_gravity_note, save_blocked_reason,
};
use slint::{ModelRc, SharedString, VecModel};

/// A Slint string model.
pub(super) fn strings<S: Into<SharedString>>(
    items: impl IntoIterator<Item = S>,
) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items.into_iter().map(Into::into).collect::<Vec<_>>(),
    ))
}

/// Pushes `form`'s editable fields to the dialog's controls.
pub(super) fn push_form(model: &MaterialEditorModel<'_>, form: &MaterialForm) {
    model.set_name_text(form.name.as_str().into());
    model.set_refractive_index(form.refractive_index);
    model.set_dispersion(form.dispersion);
    model.set_birefringence(form.birefringence);
    model.set_color_index(form.color_index);
    model.set_crystal_system_index(form.crystal_system_index);
    model.set_optical_character_index(form.optical_character_index);
    model.set_biaxial_delta(form.biaxial_delta_beta_alpha);
}

/// Pushes what gates the dialog's buttons and lines: the sentence why Save is unavailable (the
/// name, optics, coefficient and per-axis curves checks of the editor crate, and the open
/// Color Pattern window), whether Save is enabled, the Simple-mode Advanced note, the
/// refused-name line, whether Delete is offered (for the stored custom material the dialog
/// opened on, while its name is unchanged) and the "Keep" swatch (drawn while `kept` names
/// where a kept color comes from).
pub(super) fn push_checks(
    model: &MaterialEditorModel<'_>,
    form: &MaterialForm,
    stored: Option<&LibraryMaterialRecord>,
    pattern_window_open: bool,
    kept: Option<KeptFrom>,
) {
    let mut blockers = SaveBlockers::default();
    blockers.name.clone_from(&form.name);
    blockers.set(SaveBlocker::PatternWindowOpen, pattern_window_open);
    let (_, coefficients_unusable) = dispersion::state_of(model);
    blockers.set(SaveBlocker::CoefficientsUnusable, coefficients_unusable);
    set_save_blocker(&form.curves, form.optical_character_index, &mut blockers);
    let optics = optics_message(
        form.dispersion_model_json.trim().is_empty(),
        form.refractive_index,
        form.dispersion,
        form.optical_character_index,
        form.birefringence,
        form.biaxial_delta_beta_alpha,
    );
    let reason = save_blocked_reason(&blockers).or(optics);
    model.set_block_reason(reason.unwrap_or_default().into());
    model.set_can_save(reason.is_none());
    // This dialog draws no specific-gravity field: the stored number travels in the form, and
    // one that cannot be saved is announced, not a blocker.
    model.set_save_note(
        removed_gravity_note(&form.specific_gravity_text)
            .unwrap_or_default()
            .into(),
    );
    model.set_advanced_in_use(advanced_in_use(form));
    model.set_birefringence_label(birefringence_label(form.optical_character_index).into());
    model.set_birefringence_hint(birefringence_hint(form.optical_character_index).into());
    model.set_name_collides(
        pleochroma_web_core::custom_material::builtin_name_conflict(form.name.trim()).is_some(),
    );
    model.set_can_delete(
        stored.is_some_and(|record| record.name.eq_ignore_ascii_case(form.name.trim())),
    );
    model.set_keep_offered(kept.is_some());
    model.set_keep_hint(kept.map_or_else(SharedString::default, |from| from.hint().into()));
}
