//! The cached finished-solid extents this crate stores per design, for the Rough Planner.
//!
//! See `crate::db::sqlite::Database::save_solid_extents_and_hull`/`solid_extents_for`/
//! `delete_solid_extents` for the storage side and
//! `DIAGRAM_SOLID_EXTENTS_TABLE_SQL` in `crate::db::sqlite::migrations::schema` for why this
//! is a side table keyed by `entry_id`.
//!
//! # Measuring rule
//!
//! The scan that fills this cache (in `pleochroma-cut-core`, not this crate) measures a
//! design's FACET planes alone, never the preform's: a catalogue `.asc` gets a
//! deliberately oversized default preform cylinder, so a schedule that does not close on
//! its own would otherwise measure as a fat cylinder-sized blob with an inflated volume.
//!
//! - The design file's planes are split at the preform's plane count and only the facet
//!   planes are measured. If they close, the row is stored with
//!   [`SolidExtentsSource::DesignFile`]. Its widths, lengths and height are the flat facet
//!   stone's; its `volume` is that stone minus the design's concave tools (curved-tool
//!   cuts), so it equals the flat volume for a planar design.
//! - If they do not close, the row is stored with NULL extents and
//!   [`SolidExtentsSource::Unbounded`] ("measured, unusable"), so the scan does not retry
//!   it every run. An incomplete reconstruction leaves the cache empty for that design.
//! - A design with no design file at all falls back to the synthetic angle-table
//!   geometry and is stored with [`SolidExtentsSource::AngleTable`]; those extents are
//!   fabricated, so the planner skips them.
//!
//! All lengths are in model ("mast") units, so only ratios are meaningful until a scale
//! is chosen.

/// The measuring rule's version.
///
/// Bump it whenever the rule that produces [`SolidExtents`] changes: a stored row whose
/// `extents_version` differs from this is treated as missing by
/// `Database::solid_extents_for`, so the scan re-measures it.
///
/// A design with concave tools is measured from its carved stone: `width_*`, `length_*`
/// and `height` are those of the convex hull of the carved mesh, and `volume` is the
/// carved volume. A design without tools is measured from its flat facet stone.
pub const SOLID_EXTENTS_VERSION: u32 = 7;

/// One finished stone's bounding dimensions and volume, in model units.
///
/// The horizontal pair used by the planner is [`Self::width_caliper`]/
/// [`Self::length_caliper`], the rotation-invariant minimum-width bounding rectangle of
/// the x/z outline (a stone can be dopped at any rotation about its table normal). The
/// axis-aligned pair is stored too, so that choice can be revisited without a re-scan.
///
/// Serde is for the browser's worker messages and measurement cache; the SQLite columns are
/// unchanged.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SolidExtents {
    /// Minimum width of the x/z outline over all rotations about y; `<= length_caliper`.
    pub width_caliper: f64,
    /// The outline's extent perpendicular to the minimum-width direction.
    pub length_caliper: f64,
    /// The smaller of the two axis-aligned horizontal extents (`x` and `z`).
    pub width_axis: f64,
    /// The larger of the two axis-aligned horizontal extents (`x` and `z`).
    pub length_axis: f64,
    /// The y extent (table to culet).
    pub height: f64,
    /// The enclosed volume.
    pub volume: f64,
}

/// Where a design's cached [`SolidExtents`] geometry came from.
///
/// Serde is for the browser's worker messages and measurement cache; the SQLite columns are
/// unchanged.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SolidExtentsSource {
    /// Measured from the design file's facet planes.
    DesignFile,
    /// Measured from the synthetic angle-table fallback geometry; fabricated, not
    /// recorded masts.
    AngleTable,
    /// The design file's facet planes alone do not close, so it relies on its preform to
    /// bound it; stored with no extents.
    Unbounded,
}

impl SolidExtentsSource {
    /// The exact text stored in the `source` column.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DesignFile => "design_file",
            Self::AngleTable => "angle_table",
            Self::Unbounded => "unbounded",
        }
    }

    /// Parses the text stored in the `source` column; `None` for any other text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "design_file" => Some(Self::DesignFile),
            "angle_table" => Some(Self::AngleTable),
            "unbounded" => Some(Self::Unbounded),
            _ => None,
        }
    }
}

/// One design's cached extents row, exactly as stored -- the value type of
/// `crate::db::sqlite::Database::solid_extents_for`.
///
/// Serde is for the browser's worker messages and measurement cache; the SQLite columns are
/// unchanged.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredSolidExtents {
    /// The measured extents, or `None` for "measured, unusable" (its planes did not
    /// close).
    pub extents: Option<SolidExtents>,
    /// Where the geometry came from.
    pub source: SolidExtentsSource,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_text_round_trips_and_rejects_unknown_text() {
        for source in [
            SolidExtentsSource::DesignFile,
            SolidExtentsSource::AngleTable,
            SolidExtentsSource::Unbounded,
        ] {
            assert_eq!(SolidExtentsSource::parse(source.as_str()), Some(source));
        }
        assert_eq!(SolidExtentsSource::parse("Design_File"), None);
        assert_eq!(SolidExtentsSource::parse(""), None);
    }

    #[test]
    fn stored_extents_round_trip_through_serde() {
        let stored = StoredSolidExtents {
            extents: Some(SolidExtents {
                width_caliper: 1.0,
                length_caliper: 1.5,
                width_axis: 1.0,
                length_axis: 1.5,
                height: 0.7,
                volume: 0.9,
            }),
            source: SolidExtentsSource::DesignFile,
        };
        let text = serde_json::to_string(&stored).expect("serialise the stored extents");
        let back: StoredSolidExtents =
            serde_json::from_str(&text).expect("deserialise the stored extents");
        assert_eq!(back, stored);
        let unbounded = StoredSolidExtents {
            extents: None,
            source: SolidExtentsSource::Unbounded,
        };
        let text = serde_json::to_string(&unbounded).expect("serialise the unbounded row");
        let back: StoredSolidExtents =
            serde_json::from_str(&text).expect("deserialise the unbounded row");
        assert_eq!(back, unbounded);
    }
}
