//! The owned stored shape of one custom material, [`LibraryMaterialRecord`].

use pleochroma::optics::{chromophore::ChromophoreCatalogue, fluorescence::Fluorescence};
use pleochroma_cut_core::material::{ColorMode, LibraryMaterial};

/// The physics color data a stored color recipe (`color_recipe_json`) gives the renderer:
/// `None` for no recipe and for one without an emitter. The one rule of both libraries.
#[must_use]
pub fn recipe_fluorescence(color_recipe_json: Option<&str>) -> Option<Fluorescence> {
    let mode = ColorMode::from_json(color_recipe_json?)?;
    let glow = mode.fluorescence(ChromophoreCatalogue::global());
    (!glow.is_empty()).then_some(glow)
}

/// One custom material as the libraries store it, owned: the fields of
/// `pleochroma_vault::model::material::CustomMaterialRow` one for one.
///
/// This is the stored shape of both libraries: the desktop copies a vault row into it, the
/// browser stores it as JSON, and [`LibraryMaterialRecord::as_library`] lends it as the
/// [`LibraryMaterial`] every builder reads.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct LibraryMaterialRecord {
    /// The material's name.
    pub name: String,
    /// The refractive index (the `n_d` of the model when `dispersion_model_json` is set).
    pub refractive_index: f32,
    /// The `n_F - n_C` figure (the model's own when `dispersion_model_json` is set).
    pub dispersion: f32,
    /// The birefringence.
    pub birefringence: f32,
    /// The body color as an absorption triple.
    pub absorption_rgb: [f32; 3],
    /// The stored [`crystal_system_name`](pleochroma_cut_core::material::crystal_system_name).
    /// `None` leaves the system unrecorded. Only the renderer infers a fallback.
    #[serde(default)]
    pub crystal_system: Option<String>,
    /// The stored
    /// [`optical_character_name`](pleochroma_cut_core::material::optical_character_name), or
    /// `None` for "infer it from the birefringence".
    #[serde(default)]
    pub optical_character: Option<String>,
    /// `n_beta - n_alpha` of a biaxial material, or `None`.
    #[serde(default)]
    pub biaxial_delta_beta_alpha: Option<f32>,
    /// The JSON of the per-axis dispersion curves (`per_axis_dispersion_to_json`), or `None`
    /// for the constant birefringence offset.
    #[serde(default)]
    pub per_axis_dispersion_json: Option<String>,
    /// The specific gravity, or `None` when none was recorded.
    #[serde(default)]
    pub specific_gravity: Option<f32>,
    /// The JSON of the material's
    /// [`ColorMode`](pleochroma_cut_core::material::ColorMode) (fantasy payload and physics
    /// recipe), or `None`.
    #[serde(default)]
    pub color_recipe_json: Option<String>,
    /// The JSON of the dispersion model (`dispersion_model_to_json`), or `None` for the plain
    /// refractive-index-and-dispersion path.
    #[serde(default)]
    pub dispersion_model_json: Option<String>,
    /// The JSON of the seven-band body color
    /// ([`absorption_bands_to_json`](pleochroma_cut_core::material::absorption_bands_to_json))
    /// or of the per-ray rows
    /// ([`absorption_ray_bands_to_json`](pleochroma_cut_core::material::absorption_ray_bands_to_json)),
    /// or `None` for "no bands": the material is then colored from [`Self::absorption_rgb`]
    /// alone.
    #[serde(default)]
    pub absorption_bands_json: Option<String>,
    /// The default tilt of the material's crystal axis from the stone's vertical, in degrees
    /// (0 to 90), or `None`. Read with [`Self::c_axis_azimuth_deg`] by the default
    /// orientation of [`LibraryMaterialRecord::as_library`].
    #[serde(default)]
    pub c_axis_tilt_deg: Option<f32>,
    /// The default azimuth of the material's crystal axis, in degrees (0 to 360), or `None`.
    #[serde(default)]
    pub c_axis_azimuth_deg: Option<f32>,
    /// The default Second Axis turn of a biaxial material, in degrees (0 to 180), or `None`.
    #[serde(default)]
    pub c_axis_second_azimuth_deg: Option<f32>,
    /// The JSON of the oriented inclusion families (`inclusion_families_to_json`), or `None`
    /// for "no inclusions".
    #[serde(default)]
    pub inclusion_families_json: Option<String>,
    /// The JSON of the play-of-color choice (`structure_spec_to_json`), or `None` for "no
    /// structure".
    #[serde(default)]
    pub structure_json: Option<String>,
    /// The JSON of the gem data the author entered ([`LibraryMaterial::encode_gem_data`]), or
    /// `None` for "not recorded".
    #[serde(default)]
    pub gem_data_json: Option<String>,
}

impl LibraryMaterialRecord {
    /// This record as the borrowed [`LibraryMaterial`] view that builds the material, the
    /// snapshot and the default orientation.
    #[must_use]
    pub fn as_library(&self) -> LibraryMaterial<'_> {
        LibraryMaterial {
            name: &self.name,
            refractive_index: self.refractive_index,
            dispersion: self.dispersion,
            birefringence: self.birefringence,
            absorption_rgb: self.absorption_rgb,
            crystal_system: self.crystal_system.as_deref(),
            optical_character: self.optical_character.as_deref(),
            biaxial_delta_beta_alpha: self.biaxial_delta_beta_alpha,
            specific_gravity: self.specific_gravity,
            color_recipe_json: self.color_recipe_json.as_deref(),
            dispersion_model_json: self.dispersion_model_json.as_deref(),
            absorption_bands_json: self.absorption_bands_json.as_deref(),
            c_axis_tilt_deg: self.c_axis_tilt_deg,
            c_axis_azimuth_deg: self.c_axis_azimuth_deg,
            c_axis_second_azimuth_deg: self.c_axis_second_azimuth_deg,
            per_axis_dispersion_json: self.per_axis_dispersion_json.as_deref(),
            inclusion_families_json: self.inclusion_families_json.as_deref(),
            structure_json: self.structure_json.as_deref(),
            gem_data_json: self.gem_data_json.as_deref(),
        }
    }
}
