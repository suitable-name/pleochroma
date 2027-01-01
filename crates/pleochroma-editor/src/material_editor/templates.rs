//! The Gem Material Editor's preset templates: the combo's entries and the optics values each
//! loads into the form.

use crate::material_editor::form::{MaterialForm, SYSTEM_NOT_RECORDED};

/// One entry of the material editor's template combo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialTemplate {
    /// The label the template combo shows.
    pub label: &'static str,
    /// The material name the template fills in.
    pub name: &'static str,
    /// The refractive index.
    pub refractive_index: f32,
    /// The Fraunhofer F-C dispersion.
    pub dispersion: f32,
    /// The birefringence.
    pub birefringence: f32,
    /// The color swatch index the template chooses.
    pub color_index: i32,
    /// The crystal-system combo index.
    pub crystal_system_index: i32,
    /// The optical-character combo index.
    pub optical_character_index: i32,
    /// The biaxial delta of a biaxial template, `None` for a uniaxial or isotropic one.
    pub biaxial_delta: Option<f32>,
}

/// The template combo's entries, in its order: the leading Custom entry, which leaves the
/// form as it is, then the gems alphabetically.
///
/// Each gem's values are its real classification from its built-in entry in the materials
/// tables; `dispersion` is the Fraunhofer F-C interval, not the wider gemological B-G figure.
/// The crystal-system indices are 0 Cubic, 1 Tetragonal, 2 Hexagonal, 3 Trigonal, 4
/// Orthorhombic, 5 Monoclinic, 6 Triclinic and 7 Not recorded. Optical characters are 0 Isotropic, 1
/// Uniaxial(+), 2 Uniaxial(-), 3 Biaxial(+), 4 Biaxial(-).
pub const TEMPLATES: &[MaterialTemplate] = &[
    MaterialTemplate {
        label: "Custom",
        name: "Custom Diamond",
        refractive_index: 2.417,
        dispersion: 0.0256,
        birefringence: 0.0,
        color_index: 0,
        crystal_system_index: SYSTEM_NOT_RECORDED,
        optical_character_index: 0,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Cubic Zirconia",
        name: "Custom CZ",
        refractive_index: 2.160,
        dispersion: 0.0346,
        birefringence: 0.0,
        color_index: 0,
        crystal_system_index: 0,
        optical_character_index: 0,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Diamond",
        name: "Custom Diamond",
        refractive_index: 2.417,
        dispersion: 0.0256,
        birefringence: 0.0,
        color_index: 0,
        crystal_system_index: 0,
        optical_character_index: 0,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Emerald",
        name: "Custom Emerald",
        refractive_index: 1.577,
        dispersion: 0.0082,
        birefringence: -0.006,
        color_index: 3,
        crystal_system_index: 2,
        optical_character_index: 2,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Quartz",
        name: "Custom Quartz",
        refractive_index: 1.544,
        dispersion: 0.0078,
        birefringence: 0.009,
        color_index: 0,
        crystal_system_index: 3,
        optical_character_index: 1,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Ruby",
        name: "Custom Ruby",
        refractive_index: 1.768,
        dispersion: 0.0106,
        birefringence: -0.008,
        color_index: 2,
        crystal_system_index: 3,
        optical_character_index: 2,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Sapphire",
        name: "Custom Sapphire",
        refractive_index: 1.768,
        dispersion: 0.0106,
        birefringence: -0.008,
        color_index: 1,
        crystal_system_index: 3,
        optical_character_index: 2,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Spinel",
        name: "Custom Spinel",
        refractive_index: 1.718,
        dispersion: 0.0118,
        birefringence: 0.0,
        color_index: 6,
        crystal_system_index: 0,
        optical_character_index: 0,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Synthetic Moissanite",
        name: "Custom Moissanite",
        refractive_index: 2.650,
        dispersion: 0.0635,
        birefringence: 0.043,
        color_index: 0,
        crystal_system_index: 2,
        optical_character_index: 1,
        biaxial_delta: None,
    },
    MaterialTemplate {
        label: "Tanzanite",
        name: "Custom Tanzanite",
        refractive_index: 1.691,
        dispersion: 0.0174,
        birefringence: 0.013,
        color_index: 4,
        crystal_system_index: 4,
        optical_character_index: 3,
        biaxial_delta: Some(0.0070),
    },
    MaterialTemplate {
        label: "Topaz",
        name: "Custom Topaz",
        refractive_index: 1.620,
        dispersion: 0.0082,
        birefringence: 0.008,
        color_index: 8,
        crystal_system_index: 4,
        optical_character_index: 3,
        biaxial_delta: Some(0.0024),
    },
    MaterialTemplate {
        label: "Zircon",
        name: "Custom Zircon",
        refractive_index: 1.950,
        dispersion: 0.0226,
        birefringence: 0.059,
        color_index: 7,
        crystal_system_index: 1,
        optical_character_index: 1,
        biaxial_delta: None,
    },
];

/// The template combo's labels, one per [`TEMPLATES`] entry in its order.
#[must_use]
pub fn template_labels() -> Vec<&'static str> {
    TEMPLATES.iter().map(|template| template.label).collect()
}

/// Applies the template at `index` to `form`: its name, refractive index, dispersion,
/// birefringence, color swatch and crystal classification.
///
/// Returns `false` for the leading Custom entry, which changes nothing, and for an index
/// outside [`TEMPLATES`]. The placeholder biaxial delta of a template without one is 0.0.
#[must_use]
pub fn apply_template(index: usize, form: &mut MaterialForm) -> bool {
    let Some(template) = TEMPLATES.get(index) else {
        return false;
    };
    if index == 0 {
        return false;
    }
    template.name.clone_into(&mut form.name);
    form.refractive_index = template.refractive_index;
    form.dispersion = template.dispersion;
    form.birefringence = template.birefringence;
    form.color_index = template.color_index;
    form.crystal_system_index = template.crystal_system_index;
    form.optical_character_index = template.optical_character_index;
    form.biaxial_delta_beta_alpha = template.biaxial_delta.unwrap_or(0.0);
    true
}
