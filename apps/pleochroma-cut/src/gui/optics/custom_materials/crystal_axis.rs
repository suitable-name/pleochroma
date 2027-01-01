//! The material editor's Crystal Axis row: the default direction of a custom material's crystal
//! axis. The row's state lives in `CrystalAxisEditorModel`; [`push_row`] fills it when the
//! dialog's pre-fill is pushed and [`read_form`] reads it when Save runs. No database here.

use crate::{CrystalAxisEditorModel, MainWindow};
use pleochroma::render_setup::find_material;
use pleochroma::optics::materials::{GemMaterial, OpticalCharacter};
use pleochroma_editor::material_editor::DefaultAxisForm;
use pleochroma_vault::model::material::CustomMaterialRow;
use slint::ComponentHandle;

/// The text for a built-in material's own crystal axis, or `""` for an isotropic material (it
/// has none).
pub(super) fn built_in_axis_text(material: &GemMaterial) -> String {
    if material.optical_character == OpticalCharacter::Isotropic {
        return String::new();
    }
    let axis = material.c_axis;
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    if near(axis.x, 1.0) && near(axis.y, 0.0) && near(axis.z, 0.0) {
        "Along the Length (+X)".to_string()
    } else if near(axis.x, 0.0) && near(axis.y, 1.0) && near(axis.z, 0.0) {
        "Through the Table (+Y)".to_string()
    } else {
        "Along a Tilted Direction".to_string()
    }
}

/// Whole degrees as the spin box shows them.
fn whole_degrees(value: f32) -> i32 {
    pleochroma::cast::f32_to_i32(value.round())
}

/// Fills `CrystalAxisEditorModel` for the material the dialog is about to edit: the row's stored
/// default (or "Not Set") for a custom material, and the read-only text of the selected built-in
/// material's axis otherwise. The baselines are set to what is pushed, so a fresh dialog is
/// clean.
pub(super) fn push_row(ui: &MainWindow, row: Option<&CustomMaterialRow>, selected_name: &str) {
    let model = ui.global::<CrystalAxisEditorModel>();
    let stored = row.and_then(|r| Some((r.c_axis_tilt_deg?, r.c_axis_azimuth_deg?)));
    let (axis_mode, tilt, azimuth) = stored.map_or((0, 0, 0), |(tilt, azimuth)| {
        (1, whole_degrees(tilt), whole_degrees(azimuth))
    });
    let second = stored.and_then(|_| row.and_then(|r| r.c_axis_second_azimuth_deg));
    let (second_mode, second_deg) = second.map_or((0, 0), |s| (1, whole_degrees(s)));
    model.set_axis_mode(axis_mode);
    model.set_tilt_deg(tilt);
    model.set_azimuth_deg(azimuth);
    model.set_second_mode(second_mode);
    model.set_second_deg(second_deg);
    model.set_stored_tilt_deg(stored.map_or(0.0, |(tilt, _)| tilt));
    model.set_stored_azimuth_deg(stored.map_or(0.0, |(_, azimuth)| azimuth));
    model.set_stored_second_deg(second.unwrap_or(0.0));
    model.set_baseline_axis_mode(axis_mode);
    model.set_baseline_tilt_deg(tilt);
    model.set_baseline_azimuth_deg(azimuth);
    model.set_baseline_second_mode(second_mode);
    model.set_baseline_second_deg(second_deg);
    let text = if row.is_some() {
        String::new()
    } else {
        find_material(&[], selected_name).map_or_default(built_in_axis_text)
    };
    model.set_built_in_text(text.into());
}

/// `shown` whole degrees of the spin box, or the stored value itself while the box still shows
/// its rounding (a stored 12.5 stays 12.5 on a plain re-save).
fn degrees(shown: i32, stored: f32) -> f32 {
    if shown == whole_degrees(stored) {
        stored
    } else {
        // Whole degrees, at most 360: exact in f32.
        pleochroma::cast::f64_to_f32(f64::from(shown))
    }
}

/// The default axis the row holds right now (what the dialog's Save stores).
pub(super) fn read_form(ui: &MainWindow) -> DefaultAxisForm {
    let model = ui.global::<CrystalAxisEditorModel>();
    if model.get_axis_mode() != 1 {
        return DefaultAxisForm::default();
    }
    DefaultAxisForm {
        tilt: Some(degrees(model.get_tilt_deg(), model.get_stored_tilt_deg())),
        azimuth: Some(degrees(
            model.get_azimuth_deg(),
            model.get_stored_azimuth_deg(),
        )),
        second: (model.get_second_mode() == 1)
            .then(|| degrees(model.get_second_deg(), model.get_stored_second_deg())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_resave_keeps_a_stored_fraction() {
        assert!((degrees(13, 12.5) - 12.5).abs() < f32::EPSILON);
        assert!((degrees(20, 12.5) - 20.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_built_in_axis_reads_as_text() {
        let mut material = GemMaterial::new_custom("Probe", 1.76, 0.02, -0.008, [0.0; 3]);
        material.c_axis = glam::Vec3::X;
        assert_eq!(built_in_axis_text(&material), "Along the Length (+X)");
        material.c_axis = glam::Vec3::Y;
        assert_eq!(built_in_axis_text(&material), "Through the Table (+Y)");
        let isotropic = GemMaterial::new_custom("Iso", 1.5, 0.01, 0.0, [0.0; 3]);
        assert_eq!(built_in_axis_text(&isotropic), "");
    }
}
