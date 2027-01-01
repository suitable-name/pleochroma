/// One tier's hand-recorded facet/angle/index/notes row -- see
/// [`angle::AngleSetting`].
pub mod angle;
/// Which steps of a design are marked done -- see [`cut_progress::CutProgressMark`].
pub mod cut_progress;
/// Stored rows that do not decode -- see [`damaged::DamagedRow`] and the strict/browsing rule.
pub mod damaged;
/// The design UUID that keys per-design side data -- see
/// [`design_key::catalogue_design_uuid`].
pub mod design_key;
/// A design's own lighting choice -- see [`design_lighting::DesignLighting`].
pub mod design_lighting;
/// Saved variants of a design -- see [`design_variant::VariantSummary`].
pub mod design_variant;
/// A design's full detail row and the child records it carries -- see
/// [`detail::FacetingDiagramDetail`].
pub mod detail;
/// A catalogue entry and its display-facing/full-record shapes -- see
/// [`entry::FacetingDiagramEntry`].
pub mod entry;
/// Parsing for the scraped `facets_count` field -- see [`facets::parse_facets_count`].
pub mod facets;
/// The set of catalogue fields a re-import treats on their own -- see
/// [`field_set::FieldSet`].
pub mod field_set;
/// One attachment's bytes plus its display-only metadata counterpart -- see
/// [`file::AttachedFile`].
pub mod file;
/// The library search/filter surface's range and tilt-performance filter bundle -- see
/// [`filter::RangeFilter`].
pub mod filter;
/// The frosting a stored design states -- see [`frosting::StoredTierFrosting`].
pub mod frosting;
/// A custom (user-authored) gem material's stored parameters.
pub mod material;
/// Refractive-index preset matching for preview-material selection -- see
/// [`material_match::pick_ri_preset`].
pub mod material_match;
/// The hand-correctable subset of a design's metadata -- see
/// [`metadata_update::MetadataUpdate`].
pub mod metadata_update;
/// An edit of single metadata fields -- see [`metadata_patch::MetadataPatch`].
pub mod metadata_patch;
/// Pull-mirror sync state for a design synced from a remote library.
///
/// See [`mirror::MirrorState`].
pub mod mirror;
/// Types for the tilt-performance search filters.
///
/// See [`performance::PerformanceFilter`].
pub mod performance;
/// Cached preview-render state -- see [`preview::PreviewImages`].
pub mod preview;
/// The desktop render queue's jobs -- see [`render_job::RenderJob`].
pub mod render_job;
/// RI ranges stored per design and threshold version.
pub mod ri_range;
/// Saved rough plans -- see [`saved_rough_plan::SavedRoughPlan`].
pub mod saved_rough_plan;
/// The seed shape vocabulary -- see [`shapes::DEFAULT_SHAPES`].
pub mod shapes;
/// Cached finished-solid extents for the Rough Planner -- see
/// [`solid_extents::SolidExtents`].
pub mod solid_extents;
/// Cached finished-solid convex hull vertices for the Rough Planner -- see
/// [`solid_hull::SolidHull`].
pub mod solid_hull;
/// The surface finish a stored design states -- see [`surface_finish::StoredSurfaceFinish`].
pub mod surface_finish;
/// A flat catalogue tag.
pub mod tag;
/// Packed tilt-performance sweep curves -- see
/// [`tilt_curves::TiltPerformanceCurves`].
pub mod tilt_curves;
/// Rough color and color zoning side-table rows -- see [`zoning::RoughColourRow`].
pub mod zoning;

pub use field_set::FieldSet;
pub use shapes::DEFAULT_SHAPES;
