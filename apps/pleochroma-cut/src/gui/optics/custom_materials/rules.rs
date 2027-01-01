//! The Slint glue of `MaterialRulesModel`: the material editor's shared templates, checks and
//! confirmation texts (`pleochroma_editor::material_editor`), the same ones the browser uses.

use super::gem_data_form::{CARE_LIMIT, care_problem, mohs_problem, toughness_options};
use crate::{MainWindow, MaterialRulesModel, MaterialTemplateView};
use pleochroma_editor::material_editor::{
    SaveBlocker, SaveBlockers, TEMPLATES, advanced_in_use, apply_template, birefringence_hint,
    birefringence_label, optics_message, prefill, save_blocked_reason, specific_gravity_problem,
    specific_gravity_value, template_labels,
    text::{
        DELETE_TITLE, DISCARD_TEXT, DISCARD_TITLE, OVERWRITE_TITLE, PICK_APPLY_HINT,
        TEMPLATES_NOTE, delete_text, overwrite_text,
    },
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// The combo index of the template labelled `label`.
pub(super) fn template_index(label: &str) -> Option<usize> {
    TEMPLATES
        .iter()
        .position(|template| template.label == label)
}

/// What the template labelled `label` fills in; `found` is false for the leading Custom entry
/// and for a name that is no entry.
pub(super) fn template_view(label: &str) -> MaterialTemplateView {
    let mut form = prefill(None).form;
    let found = template_index(label).is_some_and(|index| apply_template(index, &mut form));
    MaterialTemplateView {
        found,
        name: form.name.into(),
        ri: form.refractive_index,
        disp: form.dispersion,
        biref: form.birefringence,
        color_idx: form.color_index,
        crystal_system_idx: form.crystal_system_index,
        optical_character_idx: form.optical_character_index,
        biaxial_delta: form.biaxial_delta_beta_alpha,
    }
}

/// Whether a setting Simple mode hides is off its default.
pub(super) fn hidden_setting_in_use(
    birefringence: f32,
    crystal_system_index: i32,
    optical_character_index: i32,
) -> bool {
    let mut form = prefill(None).form;
    form.birefringence = birefringence;
    form.crystal_system_index = crystal_system_index;
    form.optical_character_index = optical_character_index;
    advanced_in_use(&form)
}

/// Pairs the dialog's stable checks with the blocker each one stands for. The flags come in
/// the order `MaterialRulesModel.save_blocked` passes them: the Color Pattern window is
/// open, the curves are unusable, the structure range is inverted, the coefficients are
/// unusable.
pub(super) const fn dialog_checks(
    [
        pattern_open,
        curves_unusable,
        structure_inverted,
        coefficients_unusable,
    ]: [bool; 4],
) -> [(SaveBlocker, bool); 4] {
    [
        (SaveBlocker::PatternWindowOpen, pattern_open),
        (SaveBlocker::CurvesUnusable, curves_unusable),
        (SaveBlocker::StructureRangeInverted, structure_inverted),
        (SaveBlocker::CoefficientsUnusable, coefficients_unusable),
    ]
}

/// The sentence why Save is unavailable from the dialog's stable checks, blank when they allow
/// it.
pub(super) fn blocked_reason(name: &str, checks: [(SaveBlocker, bool); 4]) -> &'static str {
    let mut blockers = SaveBlockers::default();
    name.clone_into(&mut blockers.name);
    for (blocker, raised) in checks {
        blockers.set(blocker, raised);
    }
    save_blocked_reason(&blockers).unwrap_or_default()
}

/// Why the Gem Data field's specific gravity cannot be saved, blank when it can.
pub(super) fn gravity_reason(text: &str) -> String {
    specific_gravity_problem(text).unwrap_or_default()
}

/// The number the specific gravity field's `text` stands for, 0.0 ("not recorded") for a blank
/// text and for one that cannot be saved.
pub(super) fn gravity_value(text: &str) -> f32 {
    specific_gravity_value(text).unwrap_or(0.0)
}

/// Fills `MaterialRulesModel` and registers its callbacks.
pub(super) fn setup(ui: &MainWindow) {
    let model = ui.global::<MaterialRulesModel>();
    let labels: Vec<SharedString> = template_labels()
        .into_iter()
        .map(SharedString::from)
        .collect();
    model.set_template_labels(ModelRc::new(VecModel::from(labels)));
    let words: Vec<SharedString> = toughness_options()
        .into_iter()
        .map(SharedString::from)
        .collect();
    model.set_toughness_words(ModelRc::new(VecModel::from(words)));
    model.on_birefringence_label(|index| birefringence_label(index).into());
    model.on_birefringence_hint(|index| birefringence_hint(index).into());
    model.set_templates_note(TEMPLATES_NOTE.into());
    model.set_pick_hint(PICK_APPLY_HINT.into());
    model.set_delete_title(DELETE_TITLE.into());
    model.set_overwrite_title(OVERWRITE_TITLE.into());
    model.set_discard_title(DISCARD_TITLE.into());
    model.set_discard_text(DISCARD_TEXT.into());
    model.on_template(|label| template_view(&label));
    model.on_template_index(|label| {
        template_index(&label)
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1)
    });
    model.on_optics_message(|simple, index, dispersion, character, birefringence, delta| {
        optics_message(simple, index, dispersion, character, birefringence, delta)
            .unwrap_or_default()
            .into()
    });
    model.on_advanced_in_use(hidden_setting_in_use);
    model.on_gravity_problem(|text| gravity_reason(&text).into());
    model.on_gravity_value(|text| gravity_value(&text));
    model.on_care_problem(|text| care_problem(&text).unwrap_or_default().into());
    model.on_mohs_problem(|text| mohs_problem(&text).unwrap_or_default().into());
    model.set_care_tooltip(
        format!("A short care note, at most {CARE_LIMIT} characters.").into(),
    );
    model.on_save_blocked(|name, pattern, curves, structure, coefficients| {
        let checks = dialog_checks([pattern, curves, structure, coefficients]);
        blocked_reason(&name, checks).into()
    });
    model.on_delete_text(|name| delete_text(&name).into());
    model.on_overwrite_text(|name| overwrite_text(&name).into());
}

#[cfg(test)]
mod tests {
    use crate::{MainWindow, MaterialRulesModel};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;

    #[test]
    fn the_dialog_asks_the_shared_label() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            super::setup(&ui);
            let model = ui.global::<MaterialRulesModel>();
            assert_eq!(
                model.invoke_birefringence_label(3).as_str(),
                "Birefringence (\u{394}n = n\u{3b3} \u{2212} n\u{3b1}):"
            );
            assert!(
                model
                    .invoke_birefringence_hint(3)
                    .contains("the highest and the lowest")
            );
            assert_eq!(
                model.invoke_birefringence_label(1).as_str(),
                "Birefringence (\u{394}n = ne \u{2212} no):"
            );
            assert!(
                model
                    .invoke_birefringence_hint(1)
                    .contains("the two refractive indices")
            );
        });
    }
}
