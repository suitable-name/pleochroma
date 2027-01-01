//! Derives a design's measured proportions and shape from its own planes.
//!
//! The rule that turns a measured solid into the stored fields and the shape classification
//! are `pleochroma_vault::local`'s (shared with the Android core and the browser); the merge
//! of a re-import over an existing row is `pleochroma_vault::local::reconcile_import`. This
//! module supplies the one thing the vault does not own, the geometry:
//! [`FlatPlanes`] reconstructs the planes the viewport shows and measures them.

use crate::gui::library::detail::reconstruct_planes;
use glam::DVec3;
use pleochroma::geometry::{GpuFacetPlane, cuts::FacetSpec, girdle, stone_metrics};
use pleochroma_vault::{
    local::{SolidMeasure, SolidSource},
    model::{angle::AngleSetting, detail::FacetingDiagramDetail},
};

/// Fills in the proportion fields that the vault's `.asc` import leaves `None`.
///
/// The `.asc` header and tiers do not carry them. The planes are rebuilt as the viewport shows
/// them ([`reconstruct_planes`]) and measured with `stone_metrics::measure_solid`. A degenerate
/// solid leaves every field `None`, so no unmeasured number is stored.
///
/// Values are written with plain `f64::to_string()`. The ratio and volume columns are
/// REAL-affinity, so SQLite normalises the text whatever its decimal places.
pub fn apply_measured_metadata(detail: &mut FacetingDiagramDetail) {
    measure_flat(detail);
    if let Err(error) = apply_concave_rows(detail) {
        tracing::warn!("Import: {error}");
    }
}

/// The measurement alone, over the flat rows: the hook of
/// `pleochroma_vault::local::import_bytes` that runs right after the parse.
pub(super) fn measure_flat(detail: &mut FacetingDiagramDetail) {
    pleochroma_vault::local::apply_measured_metadata(detail, &mut FlatPlanes::default());
}

/// Records a design file's concave tiers on `detail`.
///
/// Each tier becomes one tool-carrying row in the angle table, and the `concave_tiers` and
/// `concave_facets` counts are set. The tiers are read from the `.psdd` attachment, the design of
/// record, so every writer records the same thing. A design without tiers ends with no tool rows
/// and both counts `0`. Runs after every attachment is in place and after the measurement,
/// which must see only the flat rows.
///
/// The import passes this to `pleochroma_vault::local::import_bytes` as the hook that runs
/// after the attachments, whose `Err` becomes a warning of the file, so it reaches the import
/// summary instead of only the log.
///
/// # Errors
///
/// A design file that is not UTF-8 text or does not parse: the tiers are then not recorded, and
/// the sentence says so.
pub(in crate::gui::library) fn apply_concave_rows(detail: &mut FacetingDiagramDetail) -> Result<(), String> {
    detail.angle_settings_table.retain(|row| row.tool.is_none());
    detail.concave_tiers = 0;
    detail.concave_facets = 0;
    let Some(position) = pleochroma_vault::local::native_design_attachment_position(
        detail.attached_files.iter().map(|f| f.name.as_str()),
    ) else {
        return Ok(());
    };
    let Ok(text) = std::str::from_utf8(&detail.attached_files[position].content) else {
        return Err("the design file is not UTF-8 text; no concave tiers recorded".to_owned());
    };
    // The native structure is parsed once and decides: the TOML spellings of a table
    // (`[[ concave_tiers ]]`, an inline array) are all read, and a planar design simply
    // has no tiers. A file that does not parse is reported, not mistaken for a planar one.
    let loaded = match pleochroma_cut_core::native::design_from_str(text) {
        Ok(loaded) => loaded,
        Err(error) => {
            return Err(format!(
                "the design file does not parse; no concave tiers recorded: {error}"
            ));
        }
    };
    let first = detail.angle_settings_table.len();
    for (i, tier) in loaded.design.concave_tiers.iter().enumerate() {
        let [angle, index, tool, tool_line] = tier.table_cells();
        detail.angle_settings_table.push(AngleSetting {
            order_index: u32::try_from(first + i).expect("tier row count fits u32"),
            facet: tier.name.clone(),
            angle,
            index,
            notes: tier.instructions.clone(),
            tool: Some(tool),
            tool_line: Some(tool_line),
        });
        detail.concave_facets +=
            u32::try_from(tier.indices.len()).expect("facet index count fits u32");
    }
    detail.concave_tiers =
        u32::try_from(loaded.design.concave_tiers.len()).expect("tier count fits u32");
    Ok(())
}

/// The desktop's [`pleochroma_vault::local::SolidSource`]: the viewport's reconstructed planes over the flat rows,
/// measured with `stone_metrics::measure_solid`.
#[derive(Default)]
struct FlatPlanes {
    /// The planes of the last [`SolidSource::measure`], for the girdle count.
    planes: Vec<GpuFacetPlane>,
}

impl SolidSource for FlatPlanes {
    fn measure(&mut self, detail: &FacetingDiagramDetail) -> Option<SolidMeasure> {
        let facet_specs: Vec<FacetSpec> = detail
            .angle_settings_table
            .iter()
            .filter(|a| a.tool.is_none())
            .map(|a| FacetSpec {
                facet: a.facet.clone(),
                angle: a.angle.clone(),
                index: a.index.clone(),
                notes: a.notes.clone(),
            })
            .collect();
        if facet_specs.is_empty() {
            return None;
        }
        self.planes = reconstruct_planes(None, detail.index_gear.as_deref(), &facet_specs);
        let dvec_planes: Vec<(DVec3, f64)> = self
            .planes
            .iter()
            .map(|p| {
                (
                    DVec3::new(
                        f64::from(p.normal[0]),
                        f64::from(p.normal[1]),
                        f64::from(p.normal[2]),
                    ),
                    // `measure_solid` wants unit outward normals with `n.x <= m`;
                    // `GpuFacetPlane`'s convention is `n.x + d = 0` (see
                    // `optics::raytracer::intersect`'s ray-plane test), i.e. `m = -d`.
                    -f64::from(p.d),
                )
            })
            .collect();
        let m = stone_metrics::measure_solid(&dvec_planes)?;
        Some(SolidMeasure {
            length_axis: m.length_axis,
            width_axis: m.width_axis,
            total_height: m.total_height,
            crown_height: m.crown_height,
            pavilion_depth: m.pavilion_depth,
            volume: m.volume,
        })
    }

    /// Counts the girdle sides from the same planes, so the count is measured rather than
    /// taken from the schedule.
    fn girdle_sides(&mut self) -> usize {
        girdle::classify_girdle_plane_indices(&self.planes).len()
    }
}

/// [`pleochroma_vault::local::classify_shape_by_sides`] over `planes`' girdle outline,
/// for the tests that pin the rule against real stones.
#[cfg(test)]
pub(super) fn classify_shape(planes: &[GpuFacetPlane], lw: f64) -> Option<String> {
    pleochroma_vault::local::classify_shape_by_sides(
        girdle::classify_girdle_plane_indices(planes).len(),
        lw,
    )
}
