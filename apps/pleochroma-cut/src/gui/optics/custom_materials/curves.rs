//! The Slint glue of the material editor's per-axis curves section: [`push`] fills
//! `AxisCurvesModel` when the dialog's pre-fill is pushed and [`read_form`] reads it when Save
//! runs. The form, its rules and its texts are the editor crate's
//! (`pleochroma_editor::material_editor::curves`), the same ones the browser uses.

use crate::{AxisCurvesModel, MainWindow, gui::model_sync::tracked_rows};
use pleochroma_editor::material_editor::{
    CurvesForm,
    curves::{BIAXIAL_NOTE, CURVE_FOR_LABELS, EXTRAORDINARY_RAY, readout_line, seeded},
    dispersion::{AxisRay, FIELD_COUNT, ModelKind, axis_copied_texts, axis_copy_options},
    prefill,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

/// The dialog's numbers a new curve is seeded from.
#[derive(Debug, Clone, Copy)]
pub(super) struct SeedNumbers {
    /// The main refractive index.
    pub(super) refractive_index: f32,
    /// The dispersion, `n_F - n_C`.
    pub(super) dispersion: f32,
    /// The birefringence.
    pub(super) birefringence: f32,
    /// The biaxial `n_beta - n_alpha`.
    pub(super) biaxial_delta: f32,
    /// The optical-character combo index.
    pub(super) character_index: i32,
}

/// The text of field `slot` (curve * 6 + field) of the shared Cauchy seed, blank outside the
/// section.
pub(super) fn seed_text(numbers: SeedNumbers, slot: i32) -> String {
    let mut form = prefill(None).form;
    form.refractive_index = numbers.refractive_index;
    form.dispersion = numbers.dispersion;
    form.birefringence = numbers.birefringence;
    form.biaxial_delta_beta_alpha = numbers.biaxial_delta;
    form.optical_character_index = numbers.character_index;
    let seed = seeded(&form);
    usize::try_from(slot)
        .ok()
        .and_then(|slot| {
            seed.texts
                .get(slot / FIELD_COUNT)?
                .get(slot % FIELD_COUNT)
                .cloned()
        })
        .unwrap_or_default()
}

/// The Copy From entries of a ray for a model kind; none for a number that stands for neither.
fn ray_options(ray: i32, kind: i32) -> Vec<String> {
    AxisRay::from_index(ray)
        .zip(ModelKind::from_index(kind))
        .map_or_default(|(ray, kind)| axis_copy_options(ray, kind))
}

/// One coefficient text of the entry `name`; "" when there is none.
fn ray_coefficient(ray: i32, kind: i32, name: &str, field: i32) -> String {
    let texts = AxisRay::from_index(ray)
        .zip(ModelKind::from_index(kind))
        .map_or_default(|(ray, kind)| axis_copied_texts(ray, kind, name));
    usize::try_from(field)
        .ok()
        .and_then(|field| texts.get(field).cloned())
        .unwrap_or_default()
}

/// Pushes the section's shared labels and registers its seed, readout and Copy From callbacks.
pub(super) fn setup(ui: &MainWindow) {
    let model = ui.global::<AxisCurvesModel>();
    let labels: Vec<SharedString> = CURVE_FOR_LABELS.map(SharedString::from).to_vec();
    model.set_curve_for_labels(ModelRc::new(VecModel::from(labels)));
    model.set_extraordinary_ray(EXTRAORDINARY_RAY.into());
    model.set_biaxial_note(BIAXIAL_NOTE.into());
    model.on_seed_text(
        |refractive_index, dispersion, birefringence, biaxial_delta, character_index, slot| {
            let numbers = SeedNumbers {
                refractive_index,
                dispersion,
                birefringence,
                biaxial_delta,
                character_index,
            };
            seed_text(numbers, slot).into()
        },
    );
    model.on_readout(|kind, texts| {
        let texts: Vec<String> = tracked_rows(&texts).iter().map(String::from).collect();
        readout_line(kind, &texts).into()
    });
    model.on_copy_options(|ray, kind| {
        let options: Vec<SharedString> = ray_options(ray, kind)
            .into_iter()
            .map(SharedString::from)
            .collect();
        ModelRc::new(VecModel::from(options))
    });
    model.on_coefficient(|ray, kind, name, field| ray_coefficient(ray, kind, &name, field).into());
}

/// Fills `AxisCurvesModel` for the material the dialog is about to edit.
pub(super) fn push(ui: &MainWindow, form: &CurvesForm) {
    let model = ui.global::<AxisCurvesModel>();
    model.set_mode(i32::from(form.on));
    model.set_kinds(ModelRc::new(VecModel::from(form.kinds.to_vec())));
    let texts: Vec<SharedString> = form
        .texts
        .iter()
        .flat_map(|curve| {
            curve
                .iter()
                .cloned()
                .chain(std::iter::repeat(String::new()))
                .take(FIELD_COUNT)
        })
        .map(SharedString::from)
        .collect();
    // What the dialog opens on is also what its fields were filled with.
    model.set_filled_kinds(ModelRc::new(VecModel::from(form.kinds.to_vec())));
    model.set_filled_texts(ModelRc::new(VecModel::from(texts.clone())));
    model.set_texts(ModelRc::new(VecModel::from(texts)));
}

/// The section as it stands right now (what the dialog's Save stores).
pub(super) fn read_form(ui: &MainWindow) -> CurvesForm {
    let model = ui.global::<AxisCurvesModel>();
    let kinds: Vec<i32> = model.get_kinds().iter().collect();
    let texts: Vec<String> = model.get_texts().iter().map(String::from).collect();
    CurvesForm::from_raw(model.get_mode(), &kinds, &texts)
}

/// What the section's fields were last filled with, by [`push`] or by the section's Cauchy
/// seed. Its mode carries no meaning.
pub(super) fn read_filled(ui: &MainWindow) -> CurvesForm {
    let model = ui.global::<AxisCurvesModel>();
    let kinds: Vec<i32> = model.get_filled_kinds().iter().collect();
    let texts: Vec<String> = model.get_filled_texts().iter().map(String::from).collect();
    CurvesForm::from_raw(model.get_mode(), &kinds, &texts)
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_ui_units::on_ui_thread;

    use super::{
        AxisRay, ModelKind, axis_copied_texts, axis_copy_options, readout_line, setup,
    };
    use crate::{AxisCurvesModel, MainWindow};
    use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

    #[test]
    fn the_ray_callbacks_answer_with_the_shared_lists() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup(&ui);
            let axis = ui.global::<AxisCurvesModel>();
            let options = |ray, kind| -> Vec<String> {
                axis.invoke_copy_options(ray, kind)
                    .iter()
                    .map(String::from)
                    .collect()
            };

            let kind = ModelKind::Sellmeier3;
            assert_eq!(
                options(0, 1),
                axis_copy_options(AxisRay::Extraordinary, kind)
            );
            assert_eq!(options(1, 1), axis_copy_options(AxisRay::Alpha, kind));
            assert_eq!(options(3, 1), Vec::<String>::new());
            assert_eq!(options(0, 7), Vec::<String>::new());

            let coefficient = |ray, field| {
                String::from(axis.invoke_coefficient(ray, 1, "Sapphire".into(), field))
            };
            let texts = axis_copied_texts(AxisRay::Extraordinary, kind, "Sapphire");
            assert_eq!(coefficient(0, 0), texts[0]);
            assert_eq!(coefficient(0, 6), "");
            assert_eq!(coefficient(0, -1), "");
            assert_eq!(coefficient(5, 0), "");
        });
    }

    #[test]
    fn the_readout_callback_answers_with_the_shared_line() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup(&ui);
            let axis = ui.global::<AxisCurvesModel>();
            let texts = ["1.5046", "0.0042", "0", "", "", ""];
            let model = ModelRc::new(VecModel::from(texts.map(SharedString::from).to_vec()));

            assert_eq!(
                axis.invoke_readout(2, model).as_str(),
                readout_line(2, &texts.map(String::from)),
            );
            let empty = ModelRc::new(VecModel::from(Vec::<SharedString>::new()));
            assert_eq!(axis.invoke_readout(2, empty).as_str(), readout_line(2, &[]));
        });
    }
}
