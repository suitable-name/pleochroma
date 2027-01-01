//! The cached front/top preview renders this crate stores per design.
//!
//! See `crate::db::sqlite::Database::save_preview_images`/`get_preview_images`/
//! `ensure_preview_material` for the storage side, and `crate::model::material_match`
//! for the pure RI-to-preset matching logic that picks [`PreviewImages::material`]'s
//! value.

/// One design's cached preview state, exactly as stored -- the result of
/// `crate::db::sqlite::Database::get_preview_images`.
///
/// Every field is independently `Option`. "Attempted" and "this particular image
/// exists" are deliberately not collapsed into one flag: a design whose generation was
/// attempted but where one view's render failed can have `front` populated and `top`
/// `None` while `generated_at` is still `Some`, so a caller can tell "never tried" from
/// "tried, one view came back empty" (this crate makes no retry-policy decision itself).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreviewImages {
    /// PNG bytes of the front-view render, or `None` if never generated or that view's
    /// render failed.
    pub front: Option<Vec<u8>>,
    /// PNG bytes of the top-view render, or `None` if never generated or that view's
    /// render failed.
    pub top: Option<Vec<u8>>,
    /// The `pleochroma::optics::materials::GemMaterial` preset name these previews were
    /// (or will be) rendered with -- see
    /// `crate::db::sqlite::Database::ensure_preview_material` for the "rolled once,
    /// reused forever" contract that keeps a design's rendered color stable. Can be
    /// `Some` even while `front`/`top` are both `None`: the material is chosen and
    /// persisted before rendering happens.
    pub material: Option<String>,
    /// Unix seconds of the last time preview generation was *attempted*, or `None` if
    /// never. Answers "never generated" vs "generated and genuinely came back empty" --
    /// `front`/`top` being `None` is ambiguous alone, `generated_at` is not.
    pub generated_at: Option<i64>,
}

/// How a design's persisted preview material was decided
/// (`diagram_previews.preview_material_source`).
///
/// The source decides how long the stored name is trusted: a refractive-index pick is
/// "rolled once, reused forever" (`crate::db::sqlite::Database::ensure_preview_material`),
/// while a name taken from the design's own file is overwritten every time the design is
/// resolved again (`crate::db::sqlite::Database::set_preview_material`), because the file
/// is the authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewMaterialSource {
    /// Picked from the design's refractive index. Also how a row written before the
    /// column existed (a `NULL` source) reads.
    #[default]
    RefractiveIndex,
    /// Named by the design's own file (its material, with the file's overrides).
    DesignFile,
    /// Material resolution found no usable material. The stored name records what was refused.
    Unresolved,
}

impl PreviewMaterialSource {
    /// The stable source text stored in the column.
    #[must_use]
    pub const fn as_column_text(self) -> &'static str {
        match self {
            Self::RefractiveIndex => "ri",
            Self::DesignFile => "design",
            Self::Unresolved => "unresolved",
        }
    }

    /// Reads the stored source. Unknown and absent text use the refractive-index source.
    #[must_use]
    pub fn from_column_text(text: Option<&str>) -> Self {
        match text {
            Some("design") => Self::DesignFile,
            Some("unresolved") => Self::Unresolved,
            _ => Self::RefractiveIndex,
        }
    }
}

/// What `diagram_previews` persists about the material a design's cached renders are made in.
///
/// Its name, the stone size it was sized with and how the name was decided. Read by
/// the staleness scans (`crate::db::sqlite::Database::entry_ids_missing_previews`,
/// `entry_ids_missing_tilt_curves_with`) so the fingerprint they compare is the one a render
/// made now would store, without resolving any design file.
///
/// `Default` is the state of a row that has none of it: no name, no size, a
/// refractive-index source.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PreviewMaterialState {
    /// The material's name, or `None` before one has been picked.
    pub name: Option<String>,
    /// The girdle width in millimetres the material was sized with, or `None` for
    /// "not set" (the 7 mm calibration).
    pub girdle_mm: Option<f64>,
    /// How [`Self::name`] was decided.
    pub source: PreviewMaterialSource,
}

/// A design marked as having no usable preview material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedMaterial {
    /// The library entry.
    pub entry_id: i64,
    /// The refused name, if the design named a material.
    pub name: Option<String>,
    /// The library's current refractive index text.
    pub refractive_index: Option<String>,
    /// The fingerprint of the inputs used to mark the material unresolved.
    pub fingerprint: Option<String>,
}

/// The crystal axis a design's own file sets for its stone.
///
/// The Crystal Axis tilt and azimuth and, when the file sets one, the Second Axis turn,
/// all in degrees. The cached-render fingerprints (`diagram_preview_axes`) name it the
/// same way.
///
/// Stored only for a design whose file turns the axis override on; a design without a row
/// draws with its material's own axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewAxis {
    /// Tilt from the table normal, `0..=90`.
    pub tilt_deg: f32,
    /// Azimuth around the table normal, `0..=360`.
    pub azimuth_deg: f32,
    /// Second Axis turn, `0..=180`, when the file sets one.
    pub second_deg: Option<f32>,
}

impl PreviewAxis {
    /// The axis a file's `[render_effects]` values describe: `None` while the override is
    /// off. The values are brought into their legal ranges the way the design's own effects
    /// are (anything that is not a number reads as `0`, the Second Axis as unset).
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "angles in degrees are in the normal f32 range"
    )]
    pub fn from_effects(
        enabled: bool,
        tilt_deg: f64,
        azimuth_deg: f64,
        second_deg: Option<f64>,
    ) -> Option<Self> {
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        enabled.then(|| Self {
            tilt_deg: finite(tilt_deg).clamp(0.0, 90.0) as f32,
            azimuth_deg: finite(azimuth_deg).clamp(0.0, 360.0) as f32,
            second_deg: second_deg
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(0.0, 180.0) as f32),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::PreviewMaterialSource;

    #[test]
    fn the_unresolved_source_reads_back() {
        use PreviewMaterialSource::{DesignFile, RefractiveIndex, Unresolved};

        for (source, text) in [(RefractiveIndex, "ri"), (DesignFile, "design"), (Unresolved, "unresolved")] {
            assert_eq!(source.as_column_text(), text);
            assert_eq!(PreviewMaterialSource::from_column_text(Some(source.as_column_text())), source);
        }
        for text in [None, Some("other")] {
            assert_eq!(PreviewMaterialSource::from_column_text(text), RefractiveIndex);
        }
    }
}
