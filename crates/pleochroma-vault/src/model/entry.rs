use crate::model::{
    angle::AngleSetting, damaged::DamagedRow, field_set::FieldSet, file::AttachedFile,
    frosting::StoredTierFrosting,
};
use serde::{Deserialize, Serialize};

/// A catalogue row's identity fields -- what
/// [`crate::db::sqlite::Database::save_diagram_entry`] upserts into `diagram_entries`,
/// keyed on `url`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FacetingDiagramEntry {
    /// The design's display title.
    pub title: String,
    /// This design's stable identity key -- `diagram_entries.url` is `UNIQUE`, so
    /// saving the same `url` again upserts the existing row rather than creating a
    /// second one. A real page URL for a scraped source, or a synthetic
    /// `local://<file_name>` for a locally-imported `.asc` (see
    /// `crate::local::import_asc`).
    pub url: String,
    /// The scraped source's own design-id text, if any.
    pub design_id: String,
}

/// One row of a library search/display result.
///
/// The display-facing projection of a `diagram_entries`/`diagram_details` join (see
/// `crate::db::sqlite::search::build_search_predicate`'s fixed column list, which this
/// struct's field order matches).
///
/// The serde form of this type is the browser library's storage format
/// (`pleochroma-web-core`'s record store). A field added later carries `#[serde(default)]`, so
/// a record stored before it existed still loads.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagramListItem {
    /// `diagram_entries.id`.
    pub id: i64,
    /// The design's display title.
    pub title: String,
    /// This design's stable identity key -- see [`FacetingDiagramEntry::url`].
    pub url: String,
    /// The scraped source's own design-id text, if any.
    pub design_id: Option<String>,
    /// `diagram_details.shape` (free-text, not necessarily drawn from
    /// `crate::model::DEFAULT_SHAPES`).
    pub shape: Option<String>,
    /// The gear-tooth count, as display text.
    pub index_gear: Option<String>,
    /// The scraped-style `"55+6"` facet-count display text.
    pub facets_count: Option<String>,
    /// The free-text `"Designer; Publication citation"` display string.
    pub designer_info: Option<String>,
    /// Length/width ratio, as display text.
    pub lw_ratio: Option<String>,
    /// Refractive index, as display text.
    pub refractive_index: Option<String>,
    /// Volume, as display text.
    pub volume: Option<String>,
    /// The competition-entry class/label, for a competition-sourced design.
    pub competition_diagram: Option<String>,
    /// Whether the user has marked this design ignored (`diagram_entries.ignored`).
    /// Carried on the row, so a caller need not run the search twice (with
    /// `RangeFilter::include_ignored` on and off) and diff the ids, which would double
    /// the query cost.
    #[serde(default)]
    pub ignored: bool,
    /// The revision stamp of the row (`diagram_entries.updated_at`), read in the same statement
    /// as the rest of the row so a reply built from a list is one snapshot. `None` for a row that
    /// predates the column and for a row built outside the database.
    #[serde(default)]
    pub updated_at: Option<i64>,
    /// How many of the design's tiers are concave (`diagram_details.concave_tiers`); `0` for a
    /// planar design and for a row built outside the database.
    #[serde(default)]
    pub concave_tiers: u32,
}

/// One attachment's metadata -- id, name, url, and byte size -- WITHOUT its content.
///
/// Counterpart of [`crate::model::file::AttachedFile`] for a caller that needs to know
/// what attachments a design has without loading every one's bytes; see
/// [`crate::db::sqlite::Database::get_diagram_full_meta`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachedFileMeta {
    /// Database identifier.
    pub id: i64,
    /// Display name.
    pub name: String,
    /// Source URL.
    pub url: String,
    /// Size in bytes.
    pub size: i64,
}

/// The same record as [`FullDiagramRecord`], but without attachment content.
///
/// [`Self::attached_files`] carries each attachment's METADATA only, never its
/// `content` -- this query never selects `content` at all, so it doesn't pay to load
/// it. See [`crate::db::sqlite::Database::get_diagram_full_meta`].
///
/// Carries `hw_ratio`/`tw_ratio`/`uw_ratio`/`pw_ratio`/`cw_ratio`/`symmetry_order`/
/// `mirror_symmetry`/`designer`/`source_citation`/`pdf_file`/`gem_file`/`shape_category`:
/// `pleochroma_net::library::DesignRecord` is built from this type (never
/// [`FullDiagramRecord`], since it must never carry attachment content), so dropping
/// these fields here would blank the matching `apps/pleochroma-cut` detail-pane chips
/// for every remote-browsed design.
///
/// This is the BROWSING form of a design: it may be incomplete ([`Self::damaged`]). No save
/// method takes it, and a save over a design with damaged rows is refused.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FullDiagramMeta {
    /// Identifier of the library entry.
    pub entry_id: i64,
    /// Display title.
    pub title: String,
    /// Source URL.
    pub url: String,
    /// Identifier of the design within its source catalogue.
    pub design_id: Option<String>,
    /// URL of the page the design was taken from.
    pub page_url: String,
    /// File name of the diagram image.
    pub diagram_image_name: Option<String>,
    /// Raw bytes of the diagram image.
    pub diagram_image_data: Option<Vec<u8>>,
    /// Competition the diagram was entered in, if any.
    pub competition_diagram: Option<String>,
    /// Length-to-width ratio.
    pub lw_ratio: Option<String>,
    /// Refractive index.
    pub refractive_index: Option<String>,
    /// Index gear the design is cut on.
    pub index_gear: Option<String>,
    /// Stone volume.
    pub volume: Option<String>,
    /// Number of facets.
    pub facets_count: Option<String>,
    /// Shape category of the stone.
    pub shape: Option<String>,
    /// Free-text designer credit.
    pub designer_info: Option<String>,
    /// Height-to-width ratio.
    pub hw_ratio: Option<String>,
    /// Table-to-width ratio.
    pub tw_ratio: Option<String>,
    /// Upper-girdle-to-width ratio.
    pub uw_ratio: Option<String>,
    /// Pavilion-to-width ratio.
    pub pw_ratio: Option<String>,
    /// Crown-to-width ratio.
    pub cw_ratio: Option<String>,
    /// Rotational symmetry order.
    pub symmetry_order: Option<String>,
    /// Whether the design has mirror symmetry.
    pub mirror_symmetry: Option<bool>,
    /// Designer name.
    pub designer: Option<String>,
    /// See [`crate::model::detail::FacetingDiagramDetail::source_citation`].
    pub source_citation: Option<String>,
    /// See [`crate::model::detail::FacetingDiagramDetail::pdf_file`].
    pub pdf_file: Option<String>,
    /// See [`crate::model::detail::FacetingDiagramDetail::gem_file`].
    pub gem_file: Option<String>,
    /// See [`crate::model::detail::FacetingDiagramDetail::shape_category`].
    pub shape_category: Option<String>,
    /// Per-tier angle settings of the design.
    pub angle_settings: Vec<AngleSetting>,
    /// Files attached to the design.
    pub attached_files: Vec<AttachedFileMeta>,
    /// The frosted tiers and facets of the design (the `diagram_frosting` side table),
    /// tiers ascending; empty for a design without frosting.
    #[serde(default)]
    pub frosting: Vec<StoredTierFrosting>,
    /// The attachment and angle rows that do not decode and are therefore missing from
    /// [`Self::attached_files`] and [`Self::angle_settings`]; empty for a complete record. An
    /// empty list beside an empty attachment list means the design has no attachments.
    #[serde(default)]
    pub damaged: Vec<DamagedRow>,
}

/// Carries every `diagram_details` column [`crate::model::detail::FacetingDiagramDetail`] has.
///
/// Must stay in sync with `FacetingDiagramDetail`: a detail built from this record for
/// `Database::save_diagram_detail`, which replaces the whole detail row, would zero any
/// field missing here. `Database::update_diagram_metadata` edits metadata without that
/// path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FullDiagramRecord {
    /// Identifier of the library entry.
    pub entry_id: i64,
    /// Display title.
    pub title: String,
    /// Source URL.
    pub url: String,
    /// Identifier of the design within its source catalogue.
    pub design_id: Option<String>,
    /// URL of the page the design was taken from.
    pub page_url: String,
    /// File name of the diagram image.
    pub diagram_image_name: Option<String>,
    /// Raw bytes of the diagram image.
    pub diagram_image_data: Option<Vec<u8>>,
    /// Competition the diagram was entered in, if any.
    pub competition_diagram: Option<String>,
    /// Length-to-width ratio.
    pub lw_ratio: Option<String>,
    /// Refractive index.
    pub refractive_index: Option<String>,
    /// Index gear the design is cut on.
    pub index_gear: Option<String>,
    /// Stone volume.
    pub volume: Option<String>,
    /// Number of facets.
    pub facets_count: Option<String>,
    /// Shape category of the stone.
    pub shape: Option<String>,
    /// Free-text designer credit.
    pub designer_info: Option<String>,
    /// Height-to-width ratio.
    pub hw_ratio: Option<String>,
    /// Table-to-width ratio.
    pub tw_ratio: Option<String>,
    /// Upper-girdle-to-width ratio.
    pub uw_ratio: Option<String>,
    /// Pavilion-to-width ratio.
    pub pw_ratio: Option<String>,
    /// Crown-to-width ratio.
    pub cw_ratio: Option<String>,
    /// Rotational symmetry order.
    pub symmetry_order: Option<String>,
    /// Whether the design has mirror symmetry.
    pub mirror_symmetry: Option<bool>,
    /// Designer name.
    pub designer: Option<String>,
    /// Citation of the original source.
    pub source_citation: Option<String>,
    /// Name of the attached PDF.
    pub pdf_file: Option<String>,
    /// Name of the attached .gem file.
    pub gem_file: Option<String>,
    /// Normalised shape category.
    pub shape_category: Option<String>,
    /// Per-tier angle settings of the design.
    pub angle_settings: Vec<AngleSetting>,
    /// Files attached to the design.
    pub attached_files: Vec<AttachedFile>,
    /// The frosted tiers and facets of the design (the `diagram_frosting` side table),
    /// tiers ascending; empty for a design without frosting. `.asc` cannot state frosting,
    /// so a reader that builds the design from the `.asc` (or converted `.gem`/`.gcs`)
    /// attachment applies this beside it.
    #[serde(default)]
    pub frosting: Vec<StoredTierFrosting>,
    /// The fields of this design that were edited by hand (the rename and the metadata
    /// editor set them); a re-import keeps their stored values. Empty for a row stored before
    /// the library tracked it.
    #[serde(default)]
    pub hand_edits: FieldSet,
    /// The fields the file imported last for this design supplied a value for; a re-import
    /// whose file no longer supplies one clears it, unless it is in [`Self::hand_edits`].
    /// Empty for a row stored before the library tracked it.
    #[serde(default)]
    pub file_fields: FieldSet,
}
