//! A custom material and its per-ray body color as they travel to a Worker.

use pleochroma::optics::{
    chromophore::ChromophoreCatalogue, fluorescence::Fluorescence, materials::GemMaterial,
};
use pleochroma_cut_core::native::{
    DesignFileError, SnapshotColor, snapshot_color, try_gem_material_from_custom_snapshot,
};
use pleochroma_formats::native::{ColorRecipeDto, CustomMaterialSnapshot, RayBandsTable};
use serde::{Deserialize, Serialize};

/// The per-ray body-color rows of a custom material on the wire: the three row lists of
/// `pleochroma_formats::native::RayBandsTable`, each row `[centre_nm, width_nm,
/// amplitude_per_mm]`.
///
/// A local mirror because `RayBandsTable` skips `beta` when it is `None` for TOML
/// (`skip_serializing_if`), which postcard (positional, not self-describing) cannot decode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RayBandsSpec {
    /// The ordinary ray (alpha for a biaxial material).
    pub o: Vec<[f64; 3]>,
    /// The extraordinary ray (gamma for a biaxial material).
    pub e: Vec<[f64; 3]>,
    /// The beta ray of a biaxial material; `None` otherwise (always one tag byte on the wire).
    pub beta: Option<Vec<[f64; 3]>>,
}

impl RayBandsSpec {
    /// The wire rows of a snapshot's table (the numbers are copied verbatim).
    #[must_use]
    pub fn from_table(table: &RayBandsTable) -> Self {
        Self {
            o: table.o.clone(),
            e: table.e.clone(),
            beta: table.beta.clone(),
        }
    }

    /// The snapshot table these rows stand for (the numbers are copied verbatim).
    #[must_use]
    pub fn to_table(&self) -> RayBandsTable {
        RayBandsTable {
            o: self.o.clone(),
            e: self.e.clone(),
            beta: self.beta.clone(),
            ..RayBandsTable::default()
        }
    }
}

/// A custom material as the design file's `[material.custom]` table records it --
/// the fields `native::try_gem_material_from_custom_snapshot` reads.
///
/// A mirror rather than `CustomMaterialSnapshot` itself: that type flattens unknown TOML
/// keys into a map, which postcard (not self-describing) cannot encode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomMaterialSpec {
    /// The name the material is registered and looked up under.
    pub name: String,
    /// Mean refractive index.
    pub mean_ri: f64,
    /// Dispersion (`n_F - n_C`-style delta).
    pub dispersion_delta: f64,
    /// Birefringence delta.
    pub birefringence_delta: f64,
    /// The body color (the snapshot's `absorption_rgb`); `None` is colorless.
    pub absorption_rgb: Option<[f64; 3]>,
    /// The snapshot's physics color recipe (`color_recipe`); when present the material
    /// renders from its stored resolved bands, `absorption_rgb` being only the fallback.
    pub color_recipe: Option<ColorRecipeDto>,
    /// The snapshot's seven-band body color (`absorption_bands_per_mm`, rows
    /// `[centre_nm, width_nm, amplitude_per_mm]`); empty is "no bands" and `absorption_rgb`
    /// colors the material. Wire version 12.
    #[serde(default)]
    pub absorption_bands: Vec<[f64; 3]>,
    /// The snapshot's `crystal_system` name (`"Orthorhombic"`, ...); empty means infer it from
    /// the birefringence. Wire version 16.
    #[serde(default)]
    pub crystal_system: String,
    /// The snapshot's `optical_character` name (`"BiaxialPositive"`, ...); empty as above. Wire
    /// version 16.
    #[serde(default)]
    pub optical_character: String,
    /// The snapshot's `biaxial_delta_beta_alpha`. Wire version 16.
    #[serde(default)]
    pub biaxial_delta_beta_alpha: Option<f64>,
    /// The snapshot's per-ray body color (`absorption_ray_bands_per_mm`): the rows of each
    /// direction of a material whose color depends on it. `None` for an isotropic color. It wins
    /// over [`Self::absorption_bands`] when it fits the material's optical character, as in
    /// `native::try_gem_material_from_custom_snapshot`. Wire version 31 (appended last; one `00`
    /// tag byte when `None`).
    #[serde(default)]
    pub absorption_ray_bands: Option<RayBandsSpec>,
}

impl CustomMaterialSpec {
    /// Copies the fields a snapshot's material is built from.
    #[must_use]
    pub fn from_snapshot(name: impl Into<String>, snapshot: &CustomMaterialSnapshot) -> Self {
        Self {
            name: name.into(),
            mean_ri: snapshot.mean_ri,
            dispersion_delta: snapshot.dispersion_delta,
            birefringence_delta: snapshot.birefringence_delta,
            absorption_rgb: snapshot.absorption_rgb,
            color_recipe: snapshot.color_recipe.clone(),
            absorption_bands: snapshot.absorption_bands_per_mm.clone().unwrap_or_default(),
            crystal_system: snapshot.crystal_system.clone(),
            optical_character: snapshot.optical_character.clone(),
            biaxial_delta_beta_alpha: snapshot.biaxial_delta_beta_alpha,
            absorption_ray_bands: snapshot
                .absorption_ray_bands_per_mm
                .as_ref()
                .map(RayBandsSpec::from_table),
        }
    }

    pub(super) fn to_snapshot(&self) -> CustomMaterialSnapshot {
        // f32 is the snapshot's absorption precision.
        let rows: Vec<[f32; 3]> = self
            .absorption_bands
            .iter()
            .map(|row| row.map(pleochroma::cast::f64_to_f32))
            .collect();
        CustomMaterialSnapshot::new(
            self.mean_ri,
            self.dispersion_delta,
            self.birefringence_delta,
            None,
            self.crystal_system.as_str(),
            self.optical_character.as_str(),
        )
        .with_biaxial_delta(self.biaxial_delta_beta_alpha)
        .with_absorption_rgb(self.absorption_rgb)
        .with_color_recipe(self.color_recipe.clone())
        .with_absorption_bands(&rows)
        .with_absorption_ray_bands(
            self.absorption_ray_bands
                .as_ref()
                .map(RayBandsSpec::to_table),
        )
    }

    /// Builds the material through `native::try_gem_material_from_custom_snapshot`, the
    /// same conversion the desktop uses when it restores a file's custom material.
    ///
    /// # Errors
    ///
    /// The snapshot holds a number the material cannot use (the conversion's own
    /// [`DesignFileError`]).
    pub fn try_to_gem_material(&self) -> Result<GemMaterial, DesignFileError> {
        try_gem_material_from_custom_snapshot(&self.name, &self.to_snapshot())
    }

    /// Whether this material's color renders from its physics recipe (which also decides
    /// whether it carries fluorescence). Derived from the recipe the spec carries -- present,
    /// physics active, and the top-level color not edited by an older build
    /// (`native::snapshot_color`) -- never from the shape of the built material's bands. The
    /// size rule needs no such flag: a physics material is tagged per-millimetre
    /// (`GemMaterial::absorption_unit`), and so takes the 7 mm default stone width even when
    /// its recipe emits no bands (a pure host).
    #[must_use]
    pub fn is_physics_color(&self) -> bool {
        self.color_recipe.is_some()
            && matches!(
                snapshot_color(&self.to_snapshot()),
                SnapshotColor::Physics(_)
            )
    }

    /// The fluorescence this material renders with: the emitters of its physics recipe
    /// (`ColorMode::fluorescence`, resolved from the recipe's elements and concentrations
    /// against the catalogue), empty for every other material -- fantasy colors, edited
    /// ones ([`Self::is_physics_color`] false) and recipes without emitters.
    #[must_use]
    pub fn fluorescence(&self) -> Fluorescence {
        match snapshot_color(&self.to_snapshot()) {
            SnapshotColor::Physics(mode) => mode.fluorescence(ChromophoreCatalogue::global()),
            _ => Fluorescence::new(Vec::new()),
        }
    }
}
