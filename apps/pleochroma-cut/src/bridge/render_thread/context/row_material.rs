//! What the library row on the picture says about its material.

use pleochroma_cut_core::{material::MaterialSelection, native::CustomMaterialSnapshot};

/// What a library row says about its material: everything `apply_catalogue_material` needs, so
/// that the row on the picture can be resolved again when the list of materials changes.
#[derive(Debug, Clone, Default)]
pub struct RowMaterial {
    /// The row's refractive index, as the library holds it.
    pub refractive_index: Option<String>,
    /// `None` also for a row the batches marked as unresolved: no material, not a stand-in.
    pub preview_material: Option<String>,
    /// What the row's design file says.
    pub file: DesignFileMaterial,
}

/// The material and size a catalogue design's own file records.
///
/// The detail view draws the stone with them, as the editor and the exports do. The preview
/// and tilt batches apply the same rule (`gui::batch::catalogue_material`).
///
/// A design without a design file has none: it converts to the [`Default`], so the
/// persisted-material and refractive-index rules apply.
#[derive(Debug, Clone, Default)]
pub struct DesignFileMaterial {
    /// The design file's material selection: the species name, and the refractive-index and
    /// body-color overrides applied on top of it. `None` when there is no design file.
    pub selection: Option<MaterialSelection>,
    /// The design file's own snapshot of a custom material the vault may lack.
    pub custom_snapshot: Option<CustomMaterialSnapshot>,
    /// The design file's girdle width in millimeters; `None` is "not set".
    pub girdle_mm: Option<f64>,
}

impl DesignFileMaterial {
    /// The stone width the viewport draws the design at, in millimeters: the file's girdle
    /// width, or `0.0` -- "not set", the 7 mm the built-in colors are tuned for.
    #[must_use]
    pub fn stone_width_mm(&self) -> f32 {
        self.girdle_mm
            .filter(|mm| mm.is_finite() && *mm > 0.0)
            .map_or(0.0, pleochroma::cast::f64_to_f32)
    }
}
