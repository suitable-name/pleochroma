//! The tables of the native design file: plain, `serde`-deriving mirrors of an editor's own
//! in-memory types.
//!
//! Those types belong to `pleochroma-cut-core`, which alone can see both sides, so the conversion
//! is its job. The design file ([`super::design`]) assembles the tables into the whole document.
//! See the parent module for the format choice and how unknown keys are kept.

pub use super::custom_material::CustomMaterialSnapshot;

mod tier;

pub use tier::{
    ConcaveTierTable, MeetPickFacetTable, SurfaceColumns, SurfaceFacetTable, TierTable,
};

/// `true` for the default of the type (`false`, `0.0`): the `skip_serializing_if` predicate of
/// the fields that are written only when set. Serde passes the field by reference; the generic
/// parameter keeps the predicate one function for the boolean and the `f64` fields.
pub fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// The on-disk mirror of a tier's authored meet constraint.
///
/// A total, lossless TOML encoding of the editor's own meet-constraint type (owned by
/// `pleochroma`'s geometry crate, not this one) -- converting between the two is
/// `pleochroma-cut-core`'s job, not this module's, since only that crate can see both
/// types.
///
/// Internally tagged (`kind`) rather than TOML's untagged-by-shape default so the
/// on-disk form stays self-describing: `{ kind = "scale_reference", mast = 0.65 }`
/// names itself; a bare `{ mast = 0.65 }` would not.
///
/// Adding a variant to any internally tagged enum ([`NativeMeetConstraint`],
/// [`NativeTierTarget`], [`NativePreformShape`]) needs a new `DESIGN_VERSION_*` and a
/// `needed_version()` arm, so an older build refuses with `UnsupportedVersion` instead of a
/// parse error.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum NativeMeetConstraint {
    /// Mirrors the editor's "meet whatever facet already occupies this position"
    /// constraint.
    MeetExisting,
    /// Mirrors the editor's "meet a facet by name" constraint.
    MeetNamed { names: Vec<String> },
    /// Mirrors the editor's "pin this tier's mast to an exact scale reference"
    /// constraint. This is the variant the format exists for: it can be stored as
    /// authored intent at all (see the parent module's "Why it exists").
    ScaleReference { mast: f64 },
}

/// The on-disk mirror of a tier's authoring-level target.
///
/// Mirrors `pleochroma_cut_core::design::TierTarget` one-to-one, same
/// lossless-mirror convention as [`NativeMeetConstraint`] -- "cut to 3.20 mm",
/// "girdle 2.5% of width", "table 4.10 mm wide": girdle thickness and table
/// size as authoring targets, not just readouts.
///
/// The three kinds `girdle_thickness_ratio`, `table_width_ratio` and `center_point` are
/// written only into a file of version `DESIGN_VERSION_TARGET_KINDS` or later: an older
/// build does not know them and refuses the file.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum NativeTierTarget {
    /// Mirrors `TierTarget::DepthMm`.
    DepthMm { mm: f64 },
    /// Mirrors `TierTarget::GirdleThicknessMm`.
    GirdleThicknessMm { mm: f64 },
    /// Mirrors `TierTarget::TableWidthMm`.
    TableWidthMm { mm: f64 },
    /// Mirrors `TierTarget::GirdleThicknessRatio`: `0.02` is 2 % of the stone's width.
    GirdleThicknessRatio { ratio: f64 },
    /// Mirrors `TierTarget::TableWidthRatio`: `0.55` is 55 % of the stone's width.
    TableWidthRatio { ratio: f64 },
    /// Mirrors `TierTarget::CenterPoint`: no number.
    CenterPoint,
}

/// The on-disk mirror of a preform's shape.
///
/// Same lossless round trip as [`NativeMeetConstraint`], for the editor's own
/// preform-shape type -- kept as a dedicated mirror so this crate's schema never
/// needs that type (or the crate that owns it) in scope.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum NativePreformShape {
    Block,
    /// A polygonal prism. `sides` has the same range on every target (a design file is
    /// refused above `AscParseError::MAX_GEAR_TEETH` sides, the tooth count of the largest
    /// index gear). Values below 3 are stored as written and clamped to 3 by
    /// `pleochroma-cut-core`.
    Cylinder {
        sides: u32,
    },
    /// A convex plane set in model units: `planes` holds `[nx, ny, nz, m]` rows of
    /// `n . x <= m` in the design's own frame. `source` says where it came from (the Rough
    /// Planner's piece) and may be empty. An older build does not know this kind and refuses
    /// the file.
    Planes {
        planes: Vec<[f64; 4]>,
        #[serde(default)]
        source: String,
    },
}

/// The `[preform]` table: a TOML mirror of the editor's own preform spec.
///
/// See the module doc comment for why `.asc` has no room for this. Reading one back
/// into an actual preform spec is `pleochroma-cut-core`'s job; building one from a
/// fresh design's preform spec is [`PreformTable::new`]'s.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PreformTable {
    /// Shape category of the stone.
    pub shape: NativePreformShape,
    /// Half the preform width. For a [`NativePreformShape::Planes`] shape this and the next
    /// two fields describe the set's bounding box and are informational: the planes decide
    /// the solid.
    pub half_width: f64,
    /// Preform length divided by its width.
    pub length_over_width: f64,
    /// Preform depth.
    pub depth: f64,
    /// How far the preform's own vertical span is shifted from centred, mirroring
    /// `pleochroma_cut_core::design::Design::preform_y_offset` one-to-one.
    /// Absent in older files, which load as `0.0`: the always-centred span those
    /// preforms had.
    #[serde(default)]
    pub y_offset: f64,
    /// Keys this build does not claim, kept so they round-trip. Empty for a table built
    /// by [`PreformTable::new`]; only non-empty after parsing a newer file.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

impl PreformTable {
    /// Builds a fresh table with no unknown/future fields carried over, and
    /// `y_offset` at `0.0` (see [`Self::with_y_offset`]) -- the shape every
    /// freshly-authored (never parsed) table has. `shape`/`half_width`/
    /// `length_over_width`/`depth` mirror an editor preform spec's own fields
    /// one-to-one; building the mirror from an actual spec is
    /// `pleochroma-cut-core`'s job (that crate has no reason to name
    /// [`toml::Table`] itself just to fill in `unknown`).
    #[must_use]
    pub fn new(
        shape: NativePreformShape,
        half_width: f64,
        length_over_width: f64,
        depth: f64,
    ) -> Self {
        Self {
            shape,
            half_width,
            length_over_width,
            depth,
            y_offset: 0.0,
            unknown: toml::Table::new(),
        }
    }

    /// Attaches [`Self::y_offset`] -- see that field's own doc comment.
    #[must_use]
    pub const fn with_y_offset(mut self, y_offset: f64) -> Self {
        self.y_offset = y_offset;
        self
    }
}

/// The `[material]` table: a TOML mirror of the editor's own material selection.
///
/// Building one from -- or reading one back into -- an actual material selection is
/// `pleochroma-cut-core`'s job, same as [`PreformTable`].
///
/// Reading also accepts the legacy British spelling of the key of
/// [`Self::body_color_override`]; writing always uses the current name.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "MaterialTableWire")]
pub struct MaterialTable {
    /// Display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Specific gravity overriding the material default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specific_gravity_override: Option<f64>,
    /// Absent in older files, which load with `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refractive_index_override: Option<f64>,
    /// See [`CustomMaterialSnapshot`]. Absent for a design on a built-in material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<CustomMaterialSnapshot>,
    /// The design's per-design body color, `body_color_override = [r, g, b]`: the
    /// absorption-RGB triple the editor applies on top of `name`'s own material
    /// (`None` = the material's own color). Omitted when unset.
    ///
    /// Stored as `f64` (TOML's only float) even though the editor's triple is `f32`:
    /// `pleochroma-cut-core`'s converter writes each component's shortest
    /// round-trip decimal, so the file reads `[0.2, 0.4, 2.8]` rather than
    /// `[0.20000000298023224, ...]`, and loads back to the identical `f32` bits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_color_override: Option<[f64; 3]>,
    /// The N-band form of the per-design body color (path-aware L*C*h editor),
    /// `body_color_bands_override = [[centre_nm, width_nm, amplitude_per_mm], ...]`. Written
    /// next to the nearest [`Self::body_color_override`] triple, so a build that keeps the
    /// unknown key (see [`Self::unknown`]) still shows a close color. When present and
    /// non-empty the bands win on load. Omitted when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_color_bands_override: Option<Vec<[f64; 3]>>,
    /// Millimetres per model unit the bands were solved for
    /// (`absorption_path_scale_override = 24.5`); only meaningful with
    /// [`Self::body_color_bands_override`]. Omitted when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorption_path_scale_override: Option<f64>,
    /// This stone's color pattern as versioned JSON, independent of the material preset.
    /// The core reader validates the pattern before applying it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_pattern_override: Option<String>,
    /// The design's color variant, `[material.color_variant]`: the full per-axis absorption
    /// tensor the stone was recolored with (see [`ColorVariantTable`]). Written next to the
    /// nearest [`Self::body_color_override`] triple, so a build that keeps the unknown table
    /// (see [`Self::unknown`]) still shows a close color. When present the variant wins on
    /// load and the triple is ignored, unless the triple no longer equals the
    /// [`ColorVariantTable::fallback_rgb`] stored in the table, which means an older build
    /// changed the color. Omitted when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_variant: Option<ColorVariantTable>,
    /// See [`PreformTable::unknown`]'s doc comment.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

/// The unit name of a variant whose amplitudes are per millimetre.
pub const COLOR_VARIANT_UNIT_PER_MM: &str = "per_mm";

/// The unit name of a variant whose amplitudes are per model unit.
pub const COLOR_VARIANT_UNIT_MODEL_UNIT: &str = "model_unit";

/// The band shape name of a Gaussian in wavelength (its width is a sigma in nm).
pub const COLOR_VARIANT_SHAPE_WAVELENGTH: &str = "wavelength";

/// The band shape name of a Gaussian in energy (its width is a sigma in cm^-1).
pub const COLOR_VARIANT_SHAPE_ENERGY: &str = "energy";

/// One stored absorption band of a [`ColorVariantTable`] ray: a plain mirror of the editor's
/// absorption band (this crate does not depend on `pleochroma`; converting is
/// `pleochroma-cut-core`'s job).
///
/// Values are `f64` (TOML's only float), written as each `f32`'s shortest round-trip decimal
/// so the file reads `peak = 0.35` and loads back to the identical `f32` bits.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ColorVariantBandTable {
    /// Band centre wavelength in nanometres.
    pub center_nm: f64,
    /// The band's own width: sigma in nm for shape `"wavelength"`, sigma in cm^-1 for shape
    /// `"energy"`.
    pub width_nm: f64,
    /// Peak absorption amplitude, in the table's unit.
    pub peak: f64,
    /// [`COLOR_VARIANT_SHAPE_WAVELENGTH`] or [`COLOR_VARIANT_SHAPE_ENERGY`]; explicit, never
    /// inferred from the width. A name this build does not know makes `pleochroma-cut-core`
    /// skip the variant and use the `body_color_override` triple (like `unit`); this crate
    /// stores any string.
    pub shape: String,
    /// Keys this build does not claim, written back as read.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

/// The `[material.color_variant]` table: a design's color variant as a snapshot of its
/// per-axis absorption tensor.
///
/// A plain mirror of `pleochroma-cut-core`'s `VariantChoice`; building it from, and reading it
/// back into, that type is `pleochroma-cut-core`'s job.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ColorVariantTable {
    /// The variant's stable key: `"sapphire.padparadscha"`, `"user.<uuid>"` or `"custom"`.
    pub key: String,
    /// The display label, Title Case. A file without it loads with an empty label.
    #[serde(default)]
    pub label: String,
    /// [`COLOR_VARIANT_UNIT_PER_MM`] or [`COLOR_VARIANT_UNIT_MODEL_UNIT`]. A name this build does
    /// not know (a newer build's unit) makes the reader skip the variant and use the
    /// `body_color_override` triple instead; checked by `pleochroma-cut-core`, not here.
    pub unit: String,
    /// The stone width in millimetres the variant's numbers are calibrated for. The name is
    /// kept for compatibility; the value is a width, not a light path. The face-up color is
    /// evaluated over the face-up path of a stone of this width, `variants::face_up_swatch_path`
    /// of `pleochroma`: 7 for a built-in variant, the width of the stone a Custom Color was
    /// solved on.
    pub reference_path_mm: f64,
    /// The `body_color_override` triple written next to this table (the nearest triple to
    /// the variant's face-up color). A reader compares it with the top-level triple: when the
    /// top-level triple no longer equals this one (compared as `f32`), the older build's color
    /// wins and the table is dropped. `None` in files without the field: the table wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_rgb: Option<[f64; 3]>,
    /// The ordinary-ray (uniaxial) / alpha-axis (biaxial) bands.
    #[serde(default)]
    pub o_ray: Vec<ColorVariantBandTable>,
    /// The extraordinary-ray (uniaxial) / gamma-axis (biaxial) bands.
    #[serde(default)]
    pub e_ray: Vec<ColorVariantBandTable>,
    /// The beta-axis bands of a trichroic biaxial variant; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beta_ray: Option<Vec<ColorVariantBandTable>>,
    /// Whether the rays use different band sets.
    pub pleochroic: bool,
    /// See [`PreformTable::unknown`]'s doc comment.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

impl MaterialTable {
    /// Builds a fresh table with no unknown/future fields carried over -- see
    /// [`PreformTable::new`]'s own doc comment for why this lives here rather than
    /// in `pleochroma-cut-core`.
    #[must_use]
    pub fn new(
        name: Option<String>,
        specific_gravity_override: Option<f64>,
        refractive_index_override: Option<f64>,
    ) -> Self {
        Self {
            name,
            specific_gravity_override,
            refractive_index_override,
            custom: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant: None,
            unknown: toml::Table::new(),
        }
    }

    /// Attaches [`Self::color_variant`] -- see that field's own doc comment.
    #[must_use]
    pub fn with_color_variant(mut self, variant: Option<ColorVariantTable>) -> Self {
        self.color_variant = variant;
        self
    }

    /// Attaches [`Self::body_color_bands_override`] and
    /// [`Self::absorption_path_scale_override`] -- see those fields' doc comments.
    #[must_use]
    pub fn with_body_color_bands_override(
        mut self,
        bands: Option<Vec<[f64; 3]>>,
        path_scale: Option<f64>,
    ) -> Self {
        self.absorption_path_scale_override = bands.as_ref().and(path_scale);
        self.body_color_bands_override = bands;
        self
    }

    /// Attaches [`Self::custom`] -- see that field's own doc comment.
    #[must_use]
    pub fn with_custom(mut self, custom: Option<CustomMaterialSnapshot>) -> Self {
        self.custom = custom;
        self
    }

    /// Attaches [`Self::body_color_override`] -- see that field's own doc comment.
    #[must_use]
    pub const fn with_body_color_override(mut self, rgb: Option<[f64; 3]>) -> Self {
        self.body_color_override = rgb;
        self
    }
}

/// Legacy spelling of the `body_color_override` key. Read, never written.
const LEGACY_BODY_COLOUR_KEY: &str = "body_colour_override";

/// What [`MaterialTable`] is parsed through: the same keys, plus the legacy spelling of the
/// body-color key as a field of its own.
///
/// A plain `serde(alias)` would fail a file holding both spellings ("duplicate field"), and
/// leaving the old key to the catch-all `unknown` table would write it back next to the new
/// one. As a named field here, the old key is always consumed. When both spellings are
/// present, the new one wins.
#[derive(serde::Deserialize)]
struct MaterialTableWire {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    specific_gravity_override: Option<f64>,
    #[serde(default)]
    refractive_index_override: Option<f64>,
    #[serde(default)]
    custom: Option<CustomMaterialSnapshot>,
    #[serde(default)]
    body_color_override: Option<[f64; 3]>,
    #[serde(default)]
    body_color_bands_override: Option<Vec<[f64; 3]>>,
    #[serde(default)]
    absorption_path_scale_override: Option<f64>,
    #[serde(default)]
    color_pattern_override: Option<String>,
    #[serde(default)]
    color_variant: Option<ColorVariantTable>,
    /// Kept as a loose value so a malformed old key is parked in `unknown` untouched
    /// instead of failing the whole file.
    #[serde(default, rename = "body_colour_override")]
    legacy_body_key: Option<toml::Value>,
    #[serde(flatten, default)]
    unknown: toml::Table,
}

impl From<MaterialTableWire> for MaterialTable {
    fn from(wire: MaterialTableWire) -> Self {
        let MaterialTableWire {
            name,
            specific_gravity_override,
            refractive_index_override,
            custom,
            mut body_color_override,
            body_color_bands_override,
            absorption_path_scale_override,
            color_pattern_override,
            color_variant,
            legacy_body_key,
            mut unknown,
        } = wire;
        if let Some(legacy) = legacy_body_key {
            match legacy.clone().try_into::<[f64; 3]>() {
                Ok(rgb) => body_color_override = body_color_override.or(Some(rgb)),
                Err(_) => {
                    unknown.insert(LEGACY_BODY_COLOUR_KEY.to_owned(), legacy);
                }
            }
        }
        Self {
            name,
            specific_gravity_override,
            refractive_index_override,
            custom,
            body_color_override,
            body_color_bands_override,
            absorption_path_scale_override,
            color_pattern_override,
            color_variant,
            unknown,
        }
    }
}

/// The `[source]` table: the printed/measured proportions a catalogue row supplied
/// when this design was loaded, if any.
///
/// Without it, reopening a catalogue design would lose `printed_proportions` and disable
/// Deep Solve. Every field mirrors one
/// `pleochroma::geometry::stone_metrics::ExternalProportions` figure one-to-one;
/// building/reading the actual type is `pleochroma-cut-core`'s job (this crate has no
/// dependency on `pleochroma`), same split as [`PreformTable`]/[`MaterialTable`]. Optional
/// at the top level (`DesignFile::source`): a design not loaded from a catalogue row has
/// nothing to record here.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SourceTable {
    /// Printed `Vol/W^3`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vol_w3: Option<f64>,
    /// Printed `L/W`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lw: Option<f64>,
    /// Printed `C/W`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cw: Option<f64>,
    /// Printed `P/W`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pw: Option<f64>,
    /// Printed `H/W`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hw: Option<f64>,
    /// Keys this build does not claim, written back as read.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

impl SourceTable {
    /// `true` iff every field is `None` and no unknown key is kept -- a table with nothing
    /// worth writing at all (checked before attaching one, see `DesignFile::with_source`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.vol_w3.is_none()
            && self.lw.is_none()
            && self.cw.is_none()
            && self.pw.is_none()
            && self.hw.is_none()
            && self.unknown.is_empty()
    }
}

/// The `[history]` table: a bounded, human-readable trail of edits made to this
/// design since it was first saved natively.
///
/// Each entry is one already-formatted description (oldest first) -- building and
/// bounding the list from the editor's own `History` stack of `Edit`s is
/// `pleochroma-cut-core`'s job, same split as every other table in this file; this
/// schema only needs to round-trip strings. There is deliberately no per-entry
/// timestamp or structured `Edit` payload: the list exists for a cutter (or
/// support conversation) to read, not to be replayed.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HistoryTable {
    /// Entry names in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<String>,
    /// See [`PreformTable::unknown`]'s doc comment.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

impl HistoryTable {
    /// Builds a fresh table from `entries`, with no unknown/future fields carried
    /// over -- see [`PreformTable::new`]'s own doc comment for why this lives here
    /// rather than in `pleochroma-cut-core`.
    #[must_use]
    pub fn new(entries: Vec<String>) -> Self {
        Self {
            entries,
            unknown: toml::Table::new(),
        }
    }

    /// `true` iff there is nothing worth writing at all, not even an unknown key kept in
    /// [`Self::unknown`] (checked before attaching one, see `DesignFile::with_history`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.unknown.is_empty()
    }
}
