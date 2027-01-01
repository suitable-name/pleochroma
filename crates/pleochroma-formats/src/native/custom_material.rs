//! The `[material.custom]` snapshot table of the native document: everything a custom
//! material needs to be rebuilt on load. [`super::schema`] re-exports the type.

use crate::cast::f64_to_f32;

/// The `[material.custom]` snapshot for a design's custom catalogue material.
///
/// Holds everything needed to rebuild the material on load. Without it, a file naming a
/// custom material resolves only on the machine that has that library row, and elsewhere
/// the name would silently fall back to Diamond. Every field is a plain primitive, since
/// this crate has no dependency on `pleochroma`. Building the snapshot from a
/// `GemMaterial`, and registering it again when the name fails to resolve, is
/// `pleochroma-cut-core`'s job.
///
/// `crystal_system` and `optical_character` hold `Debug`-style names (e.g. `"Trigonal"`,
/// `"BiaxialPositive"`). When a name is empty or unrecognised, `GemMaterial::new_custom`
/// infers the character from the sign of `birefringence_delta`. A usable
/// `biaxial_delta_beta_alpha` makes the reader pick the biaxial character itself (positive
/// when `2 * delta < |birefringence_delta|`, negative otherwise). `specific_gravity` is
/// `None` when the material carried no SG.
///
/// Reading is tolerant for the dispersion curves and the gem data: a value there that this
/// build cannot read (a model kind from a newer build, or a malformed table) loads as
/// `None`, and the raw value stays in [`Self::unknown`] under its own key, so the next save
/// writes it back unchanged.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "CustomMaterialSnapshotWire")]
pub struct CustomMaterialSnapshot {
    /// Mean refractive index.
    pub mean_ri: f64,
    /// Dispersion offset from the reference value.
    pub dispersion_delta: f64,
    /// Birefringence offset from the reference value.
    pub birefringence_delta: f64,
    /// Specific gravity, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specific_gravity: Option<f64>,
    /// Crystal system of the material.
    pub crystal_system: String,
    /// Optical character of the material.
    pub optical_character: String,
    /// `n_beta - n_alpha` of a biaxial material (`biaxial_delta_beta_alpha = 0.004`). Written
    /// only for biaxial materials. A usable value (finite, positive, not above
    /// `|birefringence_delta|`) marks the material as biaxial even when
    /// [`Self::optical_character`] is empty or unrecognised. `None` for isotropic and uniaxial
    /// materials and for files without the key. Missing keys read as `None`, so the schema
    /// version does not change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biaxial_delta_beta_alpha: Option<f64>,
    /// The material's body color, `absorption_rgb = [r, g, b]`: the isotropic absorption
    /// triple `GemMaterial::new_custom` takes (`None` = colorless). Stored as `f64` (TOML's
    /// only float) through each `f32` component's shortest round-trip decimal; see
    /// [`Self::with_body_color`]. Missing keys read as `None`. A hand-written value with more
    /// than `f32` precision is rounded to the nearest `f32` on load and saved back as that
    /// `f32`'s shortest decimal. The triple is a frozen shape: a new column needs a new key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorption_rgb: Option<[f64; 3]>,
    /// The N-band body color (path-aware L*C*h editor):
    /// `absorption_bands_per_mm = [[centre_nm, width_nm, amplitude_per_mm], ...]`. Written next
    /// to the fitted [`Self::absorption_rgb`] triple, the nearest three-band color, so an older
    /// build still shows a close color. When present and non-empty the bands win on load.
    /// Omitted when unset. The rows are a frozen `[f64; 3]` shape: a new column needs a new
    /// key. A hand-written value with more than `f32` precision is rounded to the nearest
    /// `f32` on load and saved back as that `f32`'s shortest decimal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorption_bands_per_mm: Option<Vec<[f64; 3]>>,
    /// Per-ray N-band body color of a direction-dependent material
    /// (`[material.custom.absorption_ray_bands_per_mm]`, see [`RayBandsTable`]): the ordinary
    /// and extraordinary rays and, for a biaxial material, a beta ray. Without it, a design
    /// opened on a machine that lacks the library row would color the stone isotropic.
    /// Written next to the triple. When present and usable for the material's optical
    /// character it wins over [`Self::absorption_bands_per_mm`] on load. Omitted when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorption_ray_bands_per_mm: Option<RayBandsTable>,
    /// Optional physically based color recipe and fallback tracking. A table with a key this
    /// build does not know loads as `None` and stays in [`Self::unknown`] under
    /// `color_recipe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_recipe: Option<ColorRecipeDto>,
    /// The material's dispersion curve as coefficients (`[material.custom.dispersion_model]`),
    /// when the author typed Sellmeier or Cauchy coefficients instead of a refractive index
    /// and an `n_F - n_C` figure.
    ///
    /// `None` is the plain path: the material is the Cauchy fit `GemMaterial::new_custom`
    /// builds from [`Self::mean_ri`] and [`Self::dispersion_delta`]. Nothing is written while
    /// it is `None`. With a model present, `mean_ri` and `dispersion_delta` still hold the
    /// model's `n_d` and `n_F - n_C`, so an older build that keeps the table (see
    /// [`Self::unknown`]) restores a close Cauchy stand-in. A table this build cannot read (a
    /// model kind from a newer build, or a malformed one) loads as `None` and stays in
    /// [`Self::unknown`] under `dispersion_model`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispersion_model: Option<DispersionModelDto>,
    /// The material's color pattern as JSON text, written by
    /// `pleochroma_cut_core::material::encode_pattern`. Stored as the plain key
    /// `pattern = "<json>"`. A string, so this crate needs no cut-core type. `None` for a
    /// material without a pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// The material's default crystal-axis tilt in degrees (`c_axis_tilt_deg = 30.0`), with
    /// [`Self::c_axis_azimuth_deg`]: the orientation a design takes for this material when it
    /// does not set its own. `None` for a material without a default. Nothing is written
    /// while it is `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c_axis_tilt_deg: Option<f64>,
    /// The default crystal-axis azimuth in degrees; see [`Self::c_axis_tilt_deg`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c_axis_azimuth_deg: Option<f64>,
    /// The default Second Axis turn in degrees (0 to 180) of a biaxial material; see
    /// [`Self::c_axis_tilt_deg`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c_axis_second_azimuth_deg: Option<f64>,
    /// The extraordinary-ray curve of a uniaxial material
    /// (`[material.custom.dispersion_model_e]`), in the same form as
    /// [`Self::dispersion_model`] (the ordinary ray). `None` when the e-ray follows the
    /// ordinary curve plus `birefringence_delta`. Nothing is written while it is `None`. A
    /// table this build cannot read loads as `None` and stays in [`Self::unknown`], like
    /// [`Self::dispersion_model`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispersion_model_e: Option<DispersionModelDto>,
    /// The `n_alpha` curve of a biaxial material (`[material.custom.dispersion_model_alpha]`),
    /// with [`Self::dispersion_model_gamma`]; [`Self::dispersion_model`] is `n_beta`. Same rules
    /// as [`Self::dispersion_model_e`]. Both tables are needed to mean anything; one alone is
    /// ignored by the reader.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispersion_model_alpha: Option<DispersionModelDto>,
    /// The `n_gamma` curve of a biaxial material; see [`Self::dispersion_model_alpha`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispersion_model_gamma: Option<DispersionModelDto>,
    /// The material's inclusion families as JSON text (the vault's `inclusion_families_json`
    /// column), stored as `inclusions = "<json>"`. A string, so this crate needs no inclusion
    /// type. `None` for a material without families; nothing is written while it is `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inclusions: Option<String>,
    /// The material's play-of-color structure: the JSON text of the vault's `structure_json`
    /// column, stored as `structure = "<json>"`. Same rules as [`Self::inclusions`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure: Option<String>,
    /// The gem data the author entered for the material
    /// (`[material.custom.gem_data]`, see [`CustomGemDataTable`]). `None` for a material
    /// without any; nothing is written while it is `None`. A value that is not a table loads
    /// as `None` and stays in [`Self::unknown`] under `gem_data`. Missing keys read as `None`,
    /// so the schema version does not change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gem_data: Option<CustomGemDataTable>,
    /// See [`PreformTable::unknown`]'s doc comment. Also holds a dispersion curve or the gem
    /// data this build could not read, under the key it had. A caller that sets one of those
    /// fields itself through a `with_*` method replaces the parked value; one that sets the
    /// public field directly must remove the matching key here, or the file would carry it
    /// twice.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

/// The keys of the tolerant fields of [`CustomMaterialSnapshot`], under which an unreadable
/// value is parked in its `unknown` table.
const KEY_DISPERSION_MODEL: &str = "dispersion_model";
const KEY_DISPERSION_MODEL_E: &str = "dispersion_model_e";
const KEY_DISPERSION_MODEL_ALPHA: &str = "dispersion_model_alpha";
const KEY_DISPERSION_MODEL_GAMMA: &str = "dispersion_model_gamma";
const KEY_GEM_DATA: &str = "gem_data";
const KEY_COLOR_RECIPE: &str = "color_recipe";

/// What [`CustomMaterialSnapshot`] is parsed through: the same keys, with the tolerant
/// fields held as loose values so one this build cannot read can be parked in `unknown`
/// instead of being dropped.
#[derive(serde::Deserialize)]
struct CustomMaterialSnapshotWire {
    mean_ri: f64,
    dispersion_delta: f64,
    birefringence_delta: f64,
    #[serde(default)]
    specific_gravity: Option<f64>,
    crystal_system: String,
    optical_character: String,
    #[serde(default)]
    biaxial_delta_beta_alpha: Option<f64>,
    #[serde(default)]
    absorption_rgb: Option<[f64; 3]>,
    #[serde(default)]
    absorption_bands_per_mm: Option<Vec<[f64; 3]>>,
    #[serde(default)]
    absorption_ray_bands_per_mm: Option<RayBandsTable>,
    #[serde(default)]
    color_recipe: Option<toml::Value>,
    #[serde(default)]
    dispersion_model: Option<toml::Value>,
    #[serde(default)]
    pattern: Option<String>,
    #[serde(default)]
    c_axis_tilt_deg: Option<f64>,
    #[serde(default)]
    c_axis_azimuth_deg: Option<f64>,
    #[serde(default)]
    c_axis_second_azimuth_deg: Option<f64>,
    #[serde(default)]
    dispersion_model_e: Option<toml::Value>,
    #[serde(default)]
    dispersion_model_alpha: Option<toml::Value>,
    #[serde(default)]
    dispersion_model_gamma: Option<toml::Value>,
    #[serde(default)]
    inclusions: Option<String>,
    #[serde(default)]
    structure: Option<String>,
    #[serde(default)]
    gem_data: Option<toml::Value>,
    #[serde(flatten, default)]
    unknown: toml::Table,
}

/// Converts a value held loose into its type. A value that does not convert is parked in
/// `unknown` under `key` and reads as `None`.
///
/// The tolerance covers the buffered value only: an error of the deserializer itself
/// (malformed input in a streaming format) still fails the read, because the loose value is
/// taken from it before this function runs.
fn typed_or_park<T: serde::de::DeserializeOwned>(
    raw: Option<toml::Value>,
    key: &str,
    unknown: &mut toml::Table,
) -> Option<T> {
    let raw = raw?;
    let Ok(value) = raw.clone().try_into::<T>() else {
        unknown.insert(key.to_owned(), raw);
        return None;
    };
    Some(value)
}

/// Like [`typed_or_park`], and also parks a table that carries a key the typed value would
/// not write back.
///
/// The typed value is written again and compared with the raw table. When the raw table has
/// a key the written one lacks (a field a newer build added), the raw value is parked under
/// `key` and the result is `None`, so the next save keeps the newer table verbatim. A reader
/// of this build then uses the documented stand-in for a missing value.
fn typed_or_park_exact<T: serde::de::DeserializeOwned + serde::Serialize>(
    raw: Option<toml::Value>,
    key: &str,
    unknown: &mut toml::Table,
) -> Option<T> {
    let raw = raw?;
    let Ok(value) = raw.clone().try_into::<T>() else {
        unknown.insert(key.to_owned(), raw);
        return None;
    };
    if let (toml::Value::Table(raw_table), Ok(toml::Value::Table(written))) =
        (&raw, toml::Value::try_from(&value))
        && raw_table.keys().any(|k| !written.contains_key(k))
    {
        unknown.insert(key.to_owned(), raw);
        return None;
    }
    Some(value)
}

impl From<CustomMaterialSnapshotWire> for CustomMaterialSnapshot {
    fn from(wire: CustomMaterialSnapshotWire) -> Self {
        let CustomMaterialSnapshotWire {
            mean_ri,
            dispersion_delta,
            birefringence_delta,
            specific_gravity,
            crystal_system,
            optical_character,
            biaxial_delta_beta_alpha,
            absorption_rgb,
            absorption_bands_per_mm,
            absorption_ray_bands_per_mm,
            color_recipe,
            dispersion_model,
            pattern,
            c_axis_tilt_deg,
            c_axis_azimuth_deg,
            c_axis_second_azimuth_deg,
            dispersion_model_e,
            dispersion_model_alpha,
            dispersion_model_gamma,
            inclusions,
            structure,
            gem_data,
            mut unknown,
        } = wire;
        let color_recipe = typed_or_park_exact(color_recipe, KEY_COLOR_RECIPE, &mut unknown);
        let dispersion_model =
            typed_or_park_exact(dispersion_model, KEY_DISPERSION_MODEL, &mut unknown);
        let dispersion_model_e =
            typed_or_park_exact(dispersion_model_e, KEY_DISPERSION_MODEL_E, &mut unknown);
        let dispersion_model_alpha = typed_or_park_exact(
            dispersion_model_alpha,
            KEY_DISPERSION_MODEL_ALPHA,
            &mut unknown,
        );
        let dispersion_model_gamma = typed_or_park_exact(
            dispersion_model_gamma,
            KEY_DISPERSION_MODEL_GAMMA,
            &mut unknown,
        );
        let gem_data = typed_or_park(gem_data, KEY_GEM_DATA, &mut unknown);
        Self {
            mean_ri,
            dispersion_delta,
            birefringence_delta,
            specific_gravity,
            crystal_system,
            optical_character,
            biaxial_delta_beta_alpha,
            absorption_rgb,
            absorption_bands_per_mm,
            absorption_ray_bands_per_mm,
            color_recipe,
            dispersion_model,
            pattern,
            c_axis_tilt_deg,
            c_axis_azimuth_deg,
            c_axis_second_azimuth_deg,
            dispersion_model_e,
            dispersion_model_alpha,
            dispersion_model_gamma,
            inclusions,
            structure,
            gem_data,
            unknown,
        }
    }
}

mod gem_data;

pub use gem_data::{CustomGemDataTable, GEM_TOUGHNESS_WORDS, gem_toughness_rank};

/// The per-ray body-color rows of a custom material, as plain numbers.
///
/// One list of `[centre_nm, width_nm, amplitude_per_mm]` rows per ray, in the form of
/// [`CustomMaterialSnapshot::absorption_bands_per_mm`] (a width above 500 is an energy band, a
/// sigma in cm^-1; otherwise a wavelength band, a sigma in nm). A uniaxial material has `o`
/// and `e`; a biaxial one also has `beta` (alpha is `o`, gamma is `e`). Values are `f64`
/// written through each `f32`'s shortest round-trip decimal, like every other color number of
/// the file.
///
/// A hand-written value with more than `f32` precision is rounded to the nearest `f32` on
/// load and saved back as that `f32`'s shortest decimal. The rows are frozen
/// `[f64; 3]` shapes: a new column needs a new key, not a longer row.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RayBandsTable {
    /// The ordinary ray (alpha for a biaxial material).
    #[serde(default)]
    pub o: Vec<[f64; 3]>,
    /// The extraordinary ray (gamma for a biaxial material).
    #[serde(default)]
    pub e: Vec<[f64; 3]>,
    /// The beta ray of a biaxial material; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beta: Option<Vec<[f64; 3]>>,
    /// Keys this build does not claim, written back as read.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

/// The `f64` the file stores for `v`: its shortest round-trip decimal read as `f64`, so the
/// file shows `0.2` and not `0.20000000298023224`.
///
/// Reading that decimal as `f64` and narrowing it again rounds twice. When the result is not
/// `v`, the exact widening `f64::from(v)` is stored instead, so narrowing a stored value
/// always returns the identical `f32` bits. A non-finite input is returned unchanged;
/// finiteness is the caller's check (`pleochroma-cut-core`'s `check_custom_snapshot`).
/// A hand-written value with more than `f32` precision is rounded to the nearest `f32` on
/// load and saved back as that `f32`'s shortest decimal.
#[must_use]
pub fn stored_f64(v: f32) -> f64 {
    let decimal = v.to_string().parse::<f64>().ok();
    choose_stored(v, decimal)
}

/// The decision of [`stored_f64`]: `decimal` (the shortest decimal of `v` read as `f64`) when
/// narrowing it returns `v`, else the exact widening of `v`.
///
/// Narrowing rounds to the nearest `f32`, ties to even, so `decimal` narrows to `v` exactly
/// when it lies between the midpoints to the two neighbouring `f32` values (the midpoints
/// themselves only when the mantissa of `v` is even). The test is done on the widened
/// neighbours, without a cast.
pub(super) fn choose_stored(v: f32, decimal: Option<f64>) -> f64 {
    let exact = f64::from(v);
    if !v.is_finite() {
        return exact;
    }
    let Some(decimal) = decimal else {
        return exact;
    };
    let bits = v.to_bits();
    let (up, down) = if v == 0.0 {
        (f32::from_bits(1), -f32::from_bits(1))
    } else if v > 0.0 {
        (f32::from_bits(bits + 1), f32::from_bits(bits - 1))
    } else {
        (f32::from_bits(bits - 1), f32::from_bits(bits + 1))
    };
    // Beyond the largest finite value the neighbour is infinite: mirror the other spacing.
    let below = if down.is_finite() {
        f64::midpoint(f64::from(down), exact)
    } else {
        exact - (f64::from(up) - exact) / 2.0
    };
    let above = if up.is_finite() {
        f64::midpoint(f64::from(up), exact)
    } else {
        exact + (exact - f64::from(down)) / 2.0
    };
    let even = bits & 1 == 0;
    let inside = if even {
        (below..=above).contains(&decimal)
    } else {
        decimal > below && decimal < above
    };
    if inside { decimal } else { exact }
}

/// `f32` rows as the `f64` rows the file stores, each number through [`stored_f64`].
fn stored_rows(rows: &[[f32; 3]]) -> Vec<[f64; 3]> {
    rows.iter().map(|r| r.map(stored_f64)).collect()
}

/// Stored `f64` rows at the `f32` precision the editor uses (the inverse of [`stored_rows`]).
fn narrowed_rows(rows: &[[f64; 3]]) -> Vec<[f32; 3]> {
    rows.iter().map(|r| r.map(f64_to_f32)).collect()
}

impl RayBandsTable {
    /// The table of three `f32` row lists (`beta` only for a biaxial material).
    #[must_use]
    pub fn from_rows(o: &[[f32; 3]], e: &[[f32; 3]], beta: Option<&[[f32; 3]]>) -> Self {
        Self {
            o: stored_rows(o),
            e: stored_rows(e),
            beta: beta.map(stored_rows),
            unknown: toml::Table::new(),
        }
    }

    /// The ordinary ray's rows as `f32`.
    #[must_use]
    pub fn o_rows(&self) -> Vec<[f32; 3]> {
        narrowed_rows(&self.o)
    }

    /// The extraordinary ray's rows as `f32`.
    #[must_use]
    pub fn e_rows(&self) -> Vec<[f32; 3]> {
        narrowed_rows(&self.e)
    }

    /// The beta ray's rows as `f32`, `None` for a uniaxial material.
    #[must_use]
    pub fn beta_rows(&self) -> Option<Vec<[f32; 3]>> {
        self.beta.as_deref().map(narrowed_rows)
    }
}

/// A custom material's dispersion curve in the native file, as plain numbers.
///
/// The same three closed forms as `pleochroma::optics::dispersion::DispersionModel` (this
/// crate has no dependency on `pleochroma`; `pleochroma-cut-core` converts both ways).
///
/// Wavelengths in the formulas are in micrometers: Sellmeier `n^2 = 1 + sum(B_i * l^2 /
/// (l^2 - C_i))` with `C` in square micrometers, Cauchy `n = a + b / l^2 + c / l^4`. Written
/// as a table with a `kind` key, for example:
///
/// ```toml
/// [material.custom.dispersion_model]
/// kind = "cauchy"
/// a = 1.7
/// b = 0.006
/// c = 0.0
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum DispersionModelDto {
    /// One Sellmeier term.
    Sellmeier1 {
        /// The term's weight (dimensionless).
        b1: f64,
        /// The term's resonance, in square micrometers.
        c1: f64,
    },
    /// Three Sellmeier terms.
    Sellmeier3 {
        /// The three weights (dimensionless).
        b: [f64; 3],
        /// The three resonances, in square micrometers.
        c: [f64; 3],
    },
    /// A Cauchy fit.
    Cauchy {
        /// The constant term.
        a: f64,
        /// The `1 / l^2` coefficient, in square micrometers.
        b: f64,
        /// The `1 / l^4` coefficient, in micrometers to the fourth.
        c: f64,
    },
}

/// Serialized DTO for a physically based color recipe in the native format.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ColorRecipeDto {
    /// Raw recipe JSON string containing recipe data, `resolved_bands`, and `data_version`.
    pub recipe_json: String,
    /// The fallback absorption RGB triple written alongside the recipe. Absent reads as
    /// `[0, 0, 0]`, matching a missing top-level `absorption_rgb`, so an absent pair compares
    /// unchanged.
    #[serde(default)]
    pub fallback_rgb: [f64; 3],
}

impl CustomMaterialSnapshot {
    /// Builds a fresh snapshot with no unknown/future fields carried over -- see
    /// [`PreformTable::new`]'s own doc comment for why this lives here rather than
    /// in `pleochroma-cut-core`.
    #[must_use]
    pub fn new(
        mean_ri: f64,
        dispersion_delta: f64,
        birefringence_delta: f64,
        specific_gravity: Option<f64>,
        crystal_system: impl Into<String>,
        optical_character: impl Into<String>,
    ) -> Self {
        Self {
            mean_ri,
            dispersion_delta,
            birefringence_delta,
            specific_gravity,
            crystal_system: crystal_system.into(),
            optical_character: optical_character.into(),
            biaxial_delta_beta_alpha: None,
            absorption_rgb: None,
            absorption_bands_per_mm: None,
            absorption_ray_bands_per_mm: None,
            color_recipe: None,
            dispersion_model: None,
            pattern: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            dispersion_model_e: None,
            dispersion_model_alpha: None,
            dispersion_model_gamma: None,
            inclusions: None,
            structure: None,
            gem_data: None,
            unknown: toml::Table::new(),
        }
    }

    /// Attaches [`Self::gem_data`]. A table with no field set stores `None`. A table that is
    /// set replaces a `gem_data` value parked in [`Self::unknown`].
    #[must_use]
    pub fn with_gem_data(mut self, gem_data: Option<CustomGemDataTable>) -> Self {
        self.gem_data = gem_data.filter(|table| !table.is_empty());
        if self.gem_data.is_some() {
            self.unknown.remove(KEY_GEM_DATA);
        }
        self
    }

    /// Attaches the per-axis curves ([`Self::dispersion_model_e`], and the pair
    /// [`Self::dispersion_model_alpha`] / [`Self::dispersion_model_gamma`]). A curve that is
    /// set replaces the one parked under its key in [`Self::unknown`].
    #[must_use]
    pub fn with_axis_dispersion(
        mut self,
        e: Option<DispersionModelDto>,
        alpha: Option<DispersionModelDto>,
        gamma: Option<DispersionModelDto>,
    ) -> Self {
        for (key, set) in [
            (KEY_DISPERSION_MODEL_E, e.is_some()),
            (KEY_DISPERSION_MODEL_ALPHA, alpha.is_some()),
            (KEY_DISPERSION_MODEL_GAMMA, gamma.is_some()),
        ] {
            if set {
                self.unknown.remove(key);
            }
        }
        self.dispersion_model_e = e;
        self.dispersion_model_alpha = alpha;
        self.dispersion_model_gamma = gamma;
        self
    }

    /// Attaches [`Self::inclusions`] and [`Self::structure`], the JSON texts of the vault
    /// columns. Blank text stores `None`.
    #[must_use]
    pub fn with_inclusion_families(
        mut self,
        inclusions: Option<String>,
        structure: Option<String>,
    ) -> Self {
        let keep = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
        self.inclusions = keep(inclusions);
        self.structure = keep(structure);
        self
    }

    /// Attaches the default crystal-axis orientation ([`Self::c_axis_tilt_deg`],
    /// [`Self::c_axis_azimuth_deg`], [`Self::c_axis_second_azimuth_deg`]) from the library
    /// row's `f32` degrees, each through its shortest round-trip decimal (see
    /// [`Self::with_body_color`]).
    #[must_use]
    pub fn with_default_orientation(
        mut self,
        tilt_deg: Option<f32>,
        azimuth_deg: Option<f32>,
        second_azimuth_deg: Option<f32>,
    ) -> Self {
        self.c_axis_tilt_deg = tilt_deg.map(stored_f64);
        self.c_axis_azimuth_deg = azimuth_deg.map(stored_f64);
        self.c_axis_second_azimuth_deg = second_azimuth_deg.map(stored_f64);
        self
    }

    /// The default crystal-axis orientation as the library row's `f32` degrees: tilt, azimuth
    /// and Second Axis turn, each `None` when absent.
    #[must_use]
    pub fn default_orientation(&self) -> (Option<f32>, Option<f32>, Option<f32>) {
        (
            self.c_axis_tilt_deg.map(f64_to_f32),
            self.c_axis_azimuth_deg.map(f64_to_f32),
            self.c_axis_second_azimuth_deg.map(f64_to_f32),
        )
    }

    /// Attaches [`Self::pattern`], the encoded color pattern text.
    #[must_use]
    pub fn with_pattern(mut self, pattern: Option<String>) -> Self {
        self.pattern = pattern;
        self
    }

    /// Attaches [`Self::biaxial_delta_beta_alpha`].
    #[must_use]
    pub const fn with_biaxial_delta(mut self, delta: Option<f64>) -> Self {
        self.biaxial_delta_beta_alpha = delta;
        self
    }

    /// Attaches [`Self::dispersion_model`]. A model that is set replaces a `dispersion_model`
    /// value parked in [`Self::unknown`].
    #[must_use]
    pub fn with_dispersion_model(mut self, model: Option<DispersionModelDto>) -> Self {
        if model.is_some() {
            self.unknown.remove(KEY_DISPERSION_MODEL);
        }
        self.dispersion_model = model;
        self
    }

    /// Attaches [`Self::color_recipe`]. A recipe that is set replaces a `color_recipe` value
    /// parked in [`Self::unknown`].
    #[must_use]
    pub fn with_color_recipe(mut self, recipe: Option<ColorRecipeDto>) -> Self {
        if recipe.is_some() {
            self.unknown.remove(KEY_COLOR_RECIPE);
        }
        self.color_recipe = recipe;
        self
    }

    /// Attaches [`Self::absorption_rgb`] as the `f64` triple stored on disk.
    #[must_use]
    pub const fn with_absorption_rgb(mut self, rgb: Option<[f64; 3]>) -> Self {
        self.absorption_rgb = rgb;
        self
    }

    /// Attaches [`Self::absorption_bands_per_mm`] from `f32` rows
    /// (`[centre_nm, width_nm, amplitude_per_mm]`), each component through its shortest
    /// round-trip decimal (see [`Self::with_body_color`]). An empty list stores `None`.
    #[must_use]
    pub fn with_absorption_bands(mut self, rows: &[[f32; 3]]) -> Self {
        self.absorption_bands_per_mm = (!rows.is_empty()).then(|| stored_rows(rows));
        self
    }

    /// Attaches [`Self::absorption_ray_bands_per_mm`] (`None` stores nothing).
    #[must_use]
    pub fn with_absorption_ray_bands(mut self, rays: Option<RayBandsTable>) -> Self {
        self.absorption_ray_bands_per_mm = rays;
        self
    }

    /// The N-band body color as `f32` rows (`None` when absent or empty).
    #[must_use]
    pub fn absorption_bands(&self) -> Option<Vec<[f32; 3]>> {
        self.absorption_bands_per_mm
            .as_ref()
            .filter(|b| !b.is_empty())
            .map(|rows| narrowed_rows(rows))
    }

    /// Attaches the body color from an editor's `f32` absorption triple.
    ///
    /// Each component is stored as its shortest round-trip decimal rather than a plain
    /// widening cast: `f64::from(0.2_f32)` would be written as `0.20000000298023224`,
    /// which is what a cutter reading the raw file would then see for a color picked
    /// as "0.2". The decimal text identifies the `f32` uniquely, so
    /// [`Self::body_color`] returns the identical bits.
    #[must_use]
    pub fn with_body_color(self, rgb: Option<[f32; 3]>) -> Self {
        self.with_absorption_rgb(rgb.map(|rgb| rgb.map(stored_f64)))
    }

    /// The body color as the editor's `f32` absorption triple (`None` = colorless).
    #[must_use]
    pub fn body_color(&self) -> Option<[f32; 3]> {
        self.absorption_rgb.map(|rgb| rgb.map(f64_to_f32))
    }
}
