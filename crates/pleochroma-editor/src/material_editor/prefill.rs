//! The material editor's opening state: the form and display texts a stored record fills, and
//! the baseline the unsaved-changes check compares against.

use pleochroma_cut_core::{
    material::{
        ColorMode, absorption_bands_from_json, absorption_ray_bands_from_json,
        crystal_system_from_name,
    },
    native::dispersion_model_from_json,
};

use pleochroma::cast::f64_to_f32;

use crate::loading::eval_number;
use crate::material_editor::{
    axis::DefaultAxisForm,
    curves::CurvesForm,
    form::{
        CUSTOM_KEEP_COLOR_INDEX, Keep, MaterialForm, SYSTEM_NOT_RECORDED,
        color_index_for_absorption_rgb, crystal_system_to_index, optical_character_to_index,
    },
    record::LibraryMaterialRecord,
    templates::TEMPLATES,
};

/// The material editor's opening state: the form a dialog opens on and the display texts of
/// its number fields.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialPrefill {
    /// The form the dialog edits.
    pub form: MaterialForm,
    /// The refractive index as the number field shows it.
    pub refractive_index_text: String,
    /// The dispersion as the number field shows it.
    pub dispersion_text: String,
    /// The birefringence as the number field shows it.
    pub birefringence_text: String,
    /// The biaxial delta as the number field shows it.
    pub biaxial_delta_text: String,
}

impl MaterialPrefill {
    /// The prefill of `form`, with every number field's text.
    fn of(form: MaterialForm) -> Self {
        Self {
            refractive_index_text: form.refractive_index.to_string(),
            dispersion_text: form.dispersion.to_string(),
            birefringence_text: form.birefringence.to_string(),
            biaxial_delta_text: form.biaxial_delta_beta_alpha.to_string(),
            form,
        }
    }
}

/// The state the material editor opens on for `record`: the Custom template's defaults for
/// `None`, the record's values for `Some`.
///
/// The form's curves, families, structure and gem data are [`Keep::Stored`]: a section a front
/// end does not draw leaves the stored text alone. A stored color triple that matches no
/// preset opens on [`CUSTOM_KEEP_COLOR_INDEX`], and the default axis on the stored angles.
#[must_use]
pub fn prefill(record: Option<&LibraryMaterialRecord>) -> MaterialPrefill {
    let Some(record) = record else {
        return MaterialPrefill::of(custom_defaults());
    };
    let material = record.as_library().gem_material();
    let mode = record
        .color_recipe_json
        .as_deref()
        .and_then(ColorMode::from_json);
    let fantasy_rgb = mode
        .as_ref()
        .map_or(record.absorption_rgb, |mode| mode.fantasy_rgb);
    let form = MaterialForm {
        name: record.name.clone(),
        refractive_index: record.refractive_index,
        dispersion: record.dispersion,
        birefringence: record.birefringence,
        color_index: color_index_for_absorption_rgb(fantasy_rgb).unwrap_or(CUSTOM_KEEP_COLOR_INDEX),
        crystal_system_index: record
            .crystal_system
            .as_deref()
            .and_then(crystal_system_from_name)
            .map_or(SYSTEM_NOT_RECORDED, crystal_system_to_index),
        optical_character_index: optical_character_to_index(material.optical_character),
        biaxial_delta_beta_alpha: material.biaxial_delta_beta_alpha.unwrap_or(0.0),
        specific_gravity_text: specific_gravity_display(record.specific_gravity),
        color_recipe_json: record
            .color_recipe_json
            .as_deref()
            .map(str::trim)
            .filter(|_| mode.is_some())
            .unwrap_or_default()
            .to_owned(),
        dispersion_model_json: record
            .dispersion_model_json
            .as_deref()
            .filter(|text| dispersion_model_from_json(text).is_some())
            .unwrap_or_default()
            .to_owned(),
        body_bands: record
            .absorption_bands_json
            .as_deref()
            .and_then(absorption_bands_from_json),
        body_rays: record
            .absorption_bands_json
            .as_deref()
            .and_then(absorption_ray_bands_from_json),
        default_axis: Keep::Set(stored_axis(record)),
        curves: Keep::Stored,
        curves_filled: CurvesForm::from_stored(record.per_axis_dispersion_json.as_deref()),
        families: Keep::Stored,
        structure: Keep::Stored,
        gem_data: Keep::Stored,
    };
    MaterialPrefill::of(form)
}

/// The Custom template's values, which are the dialog's own opening defaults.
fn custom_defaults() -> MaterialForm {
    let template = &TEMPLATES[0];
    MaterialForm {
        name: template.name.to_owned(),
        refractive_index: template.refractive_index,
        dispersion: template.dispersion,
        birefringence: template.birefringence,
        color_index: template.color_index,
        crystal_system_index: template.crystal_system_index,
        optical_character_index: template.optical_character_index,
        biaxial_delta_beta_alpha: template.biaxial_delta.unwrap_or(0.0),
        specific_gravity_text: String::new(),
        color_recipe_json: String::new(),
        dispersion_model_json: String::new(),
        body_bands: None,
        body_rays: None,
        default_axis: Keep::Set(DefaultAxisForm::default()),
        curves: Keep::Stored,
        curves_filled: CurvesForm::default(),
        families: Keep::Stored,
        structure: Keep::Stored,
        gem_data: Keep::Stored,
    }
}

/// The default axis a stored record opens on: its tilt and azimuth when both are stored, and
/// its Second Axis turn when one is.
fn stored_axis(record: &LibraryMaterialRecord) -> DefaultAxisForm {
    match (record.c_axis_tilt_deg, record.c_axis_azimuth_deg) {
        (Some(tilt), Some(azimuth)) => DefaultAxisForm {
            tilt: Some(tilt),
            azimuth: Some(azimuth),
            second: record.c_axis_second_azimuth_deg,
        },
        _ => DefaultAxisForm::default(),
    }
}

/// The specific-gravity field's text for a stored value, blank for "not recorded". It is the
/// shortest text that reads back as the same number, so a save without a change keeps it.
fn specific_gravity_display(value: Option<f32>) -> String {
    value
        .filter(|value| *value > 0.0001)
        .map_or_else(String::new, |value| value.to_string())
}

/// The state the material editor opened with, for the unsaved-changes check.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorBaseline {
    form: MaterialForm,
}

/// The threshold within which two typed optics figures count as the same.
const NUMBER_TOLERANCE: f32 = 0.0001;

impl EditorBaseline {
    /// The baseline of the form the dialog opens on.
    #[must_use]
    pub fn of(form: &MaterialForm) -> Self {
        Self { form: form.clone() }
    }

    /// Whether `now` differs from the opening state: a text or an index differs, a number
    /// differs by more than 0.0001, or a color, axis or kept section differs.
    #[must_use]
    pub fn is_dirty(&self, now: &MaterialForm) -> bool {
        let base = &self.form;
        now.name != base.name
            || number_changed(now.refractive_index, base.refractive_index)
            || number_changed(now.dispersion, base.dispersion)
            || number_changed(now.birefringence, base.birefringence)
            || number_changed(now.biaxial_delta_beta_alpha, base.biaxial_delta_beta_alpha)
            || specific_gravity_changed(&base.specific_gravity_text, &now.specific_gravity_text)
            || now.color_index != base.color_index
            || now.crystal_system_index != base.crystal_system_index
            || now.optical_character_index != base.optical_character_index
            || now.color_recipe_json != base.color_recipe_json
            || now.dispersion_model_json != base.dispersion_model_json
            || now.body_bands != base.body_bands
            || now.body_rays != base.body_rays
            || now.default_axis != base.default_axis
            || now.curves != base.curves
            || now.families != base.families
            || now.structure != base.structure
            || now.gem_data != base.gem_data
    }
}

/// Whether `now` differs from `baseline` by more than [`NUMBER_TOLERANCE`].
fn number_changed(now: f32, baseline: f32) -> bool {
    (now - baseline).abs() > NUMBER_TOLERANCE
}

/// Whether the specific-gravity field changed: by more than [`NUMBER_TOLERANCE`] when both
/// texts hold a recorded value, else by its text.
fn specific_gravity_changed(baseline: &str, now: &str) -> bool {
    match (
        recorded_specific_gravity(baseline),
        recorded_specific_gravity(now),
    ) {
        (Some(was), Some(is)) => number_changed(is, was),
        _ => baseline.trim() != now.trim(),
    }
}

/// The specific gravity a text records: a finite number above 0.0001.
fn recorded_specific_gravity(text: &str) -> Option<f32> {
    eval_number(text, None)
        .ok()
        .map(f64_to_f32)
        .filter(|value| value.is_finite() && *value > 0.0001)
}
