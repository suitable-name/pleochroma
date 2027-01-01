//! The material editor's form.
//!
//! It holds the values a dialog has when Save runs, what a save does with a field the dialog
//! may not draw, and the swatch and classification indices.

use pleochroma::optics::materials::{
    CrystalSystem, GemMaterial, OpticalCharacter,
    body_color::{BODY_COLOR_PRESETS, preset_index_for_rgb},
};
use pleochroma_cut_core::material::RayBandRows;

use crate::material_editor::{axis::DefaultAxisForm, curves::CurvesForm};

/// The material editor's "Custom (keep)" swatch index: one past [`BODY_COLOR_PRESETS`]' fixed
/// table.
///
/// A stored color that matches none of the nine presets is shown at this index, and a save at
/// it keeps the stored color.
pub const CUSTOM_KEEP_COLOR_INDEX: i32 = 9;

/// The final "Not recorded" choice after the seven named crystal systems.
pub const SYSTEM_NOT_RECORDED: i32 = 7;

/// What a save does with a field of the material's stored record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep<T> {
    /// Keep the stored record's value, or none when there is no stored record.
    Stored,
    /// Store this value; `None` (or a blank text) clears the stored value.
    Set(T),
}

/// The material editor's form: the values the dialog holds when Save runs.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialForm {
    /// The material name field, not yet trimmed.
    pub name: String,
    /// The refractive index field.
    pub refractive_index: f32,
    /// The dispersion field, `n_F - n_C`.
    pub dispersion: f32,
    /// The birefringence field.
    pub birefringence: f32,
    /// The color swatch index: 0 Clear through 8 Amber, and [`CUSTOM_KEEP_COLOR_INDEX`] for
    /// "Custom (keep)".
    pub color_index: i32,
    /// The crystal-system combo index.
    pub crystal_system_index: i32,
    /// The optical-character combo index.
    pub optical_character_index: i32,
    /// The biaxial `n_beta - n_alpha` field (meaningful only for the two biaxial optical
    /// characters).
    pub biaxial_delta_beta_alpha: f32,
    /// The specific-gravity number field; blank means "not recorded".
    pub specific_gravity_text: String,
    /// The color mode and recipe JSON text, blank for a plain fantasy color.
    pub color_recipe_json: String,
    /// The Dispersion section's model JSON text, blank for the plain refractive-index path.
    pub dispersion_model_json: String,
    /// The seven-band body color rows `[centre_nm, width_nm, amplitude_per_mm]`, or `None`.
    pub body_bands: Option<Vec<[f32; 3]>>,
    /// The per-direction body color rows of a pleochroic material, or `None`.
    pub body_rays: Option<RayBandRows>,
    /// The default crystal-axis direction.
    pub default_axis: Keep<DefaultAxisForm>,
    /// The Per-Axis Curves section's curves: the Simple | Curves mode, each curve's model
    /// kind and its coefficient texts.
    pub curves: Keep<CurvesForm>,
    /// What the Per-Axis Curves fields were last filled with: the stored curves when the dialog
    /// opened (`prefill`), or the Cauchy seed of the Curves switch. Only the model kinds and the
    /// texts are read: a save compares the curves it writes with them.
    pub curves_filled: CurvesForm,
    /// The oriented inclusion families JSON text.
    pub families: Keep<Option<String>>,
    /// The play-of-color structure JSON text.
    pub structure: Keep<Option<String>>,
    /// The gem data JSON text.
    pub gem_data: Keep<Option<String>>,
}

/// `CrystalSystem`'s 7 variants, in the order the material editor's crystal-system combo lists
/// them.
const CRYSTAL_SYSTEMS: [CrystalSystem; 7] = [
    CrystalSystem::Cubic,
    CrystalSystem::Tetragonal,
    CrystalSystem::Hexagonal,
    CrystalSystem::Trigonal,
    CrystalSystem::Orthorhombic,
    CrystalSystem::Monoclinic,
    CrystalSystem::Triclinic,
];

/// `OpticalCharacter`'s 5 variants, in the order the material editor's optical-character combo
/// lists them.
const OPTICAL_CHARACTERS: [OpticalCharacter; 5] = [
    OpticalCharacter::Isotropic,
    OpticalCharacter::UniaxialPositive,
    OpticalCharacter::UniaxialNegative,
    OpticalCharacter::BiaxialPositive,
    OpticalCharacter::BiaxialNegative,
];

/// [`BODY_COLOR_PRESETS`]' index -> absorption triple for the material editor's swatch row.
///
/// The nine swatches (index 0 "Clear" through 8 "Amber") are this table in the same order,
/// and [`color_index_for_absorption_rgb`] resolves against it too. An out-of-range index and
/// [`CUSTOM_KEEP_COLOR_INDEX`] give Clear.
#[must_use]
pub fn absorption_rgb_for_color_index(color_index: i32) -> [f32; 3] {
    usize::try_from(color_index)
        .ok()
        .and_then(|index| BODY_COLOR_PRESETS.get(index))
        .map_or([0.0, 0.0, 0.0], |preset| preset.absorption_rgb)
}

/// The swatch index of `rgb` (0 through 8), or `None` when it matches no preset: a stored
/// color that matches none is shown at [`CUSTOM_KEEP_COLOR_INDEX`].
#[must_use]
pub fn color_index_for_absorption_rgb(rgb: [f32; 3]) -> Option<i32> {
    preset_index_for_rgb(rgb).and_then(|index| i32::try_from(index).ok())
}

/// The named crystal system, or `None` for "Not recorded" or an invalid index.
#[must_use]
pub fn crystal_system_from_index(index: i32) -> Option<CrystalSystem> {
    usize::try_from(index)
        .ok()
        .and_then(|index| CRYSTAL_SYSTEMS.get(index).copied())
}

/// The optical character at an optical-character combo index, or `None` for an index outside
/// the combo.
#[must_use]
pub fn optical_character_from_index(index: i32) -> Option<OpticalCharacter> {
    usize::try_from(index)
        .ok()
        .and_then(|index| OPTICAL_CHARACTERS.get(index).copied())
}

/// The crystal-system combo index of `system`.
#[must_use]
pub fn crystal_system_to_index(system: CrystalSystem) -> i32 {
    CRYSTAL_SYSTEMS
        .iter()
        .position(|&candidate| candidate == system)
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(0)
}

/// The optical-character combo index of `character`.
#[must_use]
pub fn optical_character_to_index(character: OpticalCharacter) -> i32 {
    OPTICAL_CHARACTERS
        .iter()
        .position(|&candidate| candidate == character)
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(0)
}

/// Whether `character` is one of the two biaxial variants, the only ones the biaxial delta
/// means anything for.
#[must_use]
pub const fn is_biaxial(character: OpticalCharacter) -> bool {
    matches!(
        character,
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
    )
}

/// Sets the crystal system and optical character the form's combo indices name on `material`,
/// and keeps the biaxial delta only for a biaxial character: a material switched back to
/// uniaxial or isotropic never keeps a stale delta.
pub(crate) fn apply_classification(material: &mut GemMaterial, form: &MaterialForm) {
    if let Some(system) = crystal_system_from_index(form.crystal_system_index) {
        material.crystal_system = system;
    }
    if let Some(character) = optical_character_from_index(form.optical_character_index) {
        material.optical_character = character;
    }
    material.biaxial_delta_beta_alpha =
        is_biaxial(material.optical_character).then_some(form.biaxial_delta_beta_alpha);
}
