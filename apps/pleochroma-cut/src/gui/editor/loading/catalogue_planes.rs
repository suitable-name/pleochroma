//! The one resolution of "the facet planes of a catalogue record", used by every consumer
//! that shows or measures a stored design without opening it in the editor.
//!
//! The library detail view's 3D preview and the preview and tilt-curve batches (each local and
//! remote) all resolve through it.
//!
//! The design file comes first: the attachment `super::design`'s
//! `design_from_attachment` picks (the native `.psdd` file, else the first `.asc`, `.gem` or
//! `.gcs`, converted to cutting instructions; a damaged `.psdd` falls back to those), loaded
//! as a `Design` and solved into its planes. The angle table is only the fallback, used when
//! the record has no design file or the file does not read, convert, parse or solve. The fallback
//! is `gui::library::detail::reconstruct_planes` over the angle-settings rows, not the
//! zero-mast placeholder schedule `design_from_full_record` hands the editor (its facet
//! planes all pass through the origin).
//!
//! A design's concave tiers (curved-tool cuts) come with it: the design file keeps
//! them (the native `.psdd` attachment stores them directly), and
//! [`CataloguePlanes::tools`] holds them resolved. Tiers that fail to resolve set
//! [`CataloguePlanes::concave_error`] instead of silently yielding a flat stone,
//! and the angle table (which has no concave rows) is never used for such a design.
//!
//! The previews, the tilt curves and the detail view draw and measure the stone WITH its
//! tools ([`CataloguePlanes::render_tools`]): a design file's own concave tiers placed
//! against its planes, the way the editor places them, and, for a record whose design file
//! carries none (an `.asc` keeps them as footnotes) or that has no design file at all, the
//! concave rows of its angle table (`tools_from_table_rows`; the rows hold the tool at
//! the cutting sheet's rounded precision, see `ConcaveTier::from_table_row`).
//!
//! The design file also decides what the stone is made of and how big it is:
//! [`CataloguePlanes::material`] (its material selection, with the RI and body-color
//! overrides), [`CataloguePlanes::custom_material`] (the file's own snapshot of a custom
//! material the vault may lack) and [`CataloguePlanes::girdle_diameter_mm`]. The library's
//! consumers draw and score a design in that material at that size, as the editor and the
//! exports do (`gui::batch::catalogue_material`).

use super::{
    design::{AttachedDesign, AttachmentError, READERS, design_from_attachment},
    RecoveryNotice, recovery_notice,
};
use glam::DVec3;
use pleochroma::geometry::{GpuFacetPlane, cuts::FacetSpec, tool::ToolPrimitive};
use pleochroma_cut_core::{
    Design, StoneRenderEffects,
    design::{
        ConcaveFrame, ConcaveTableRow, ConcaveTier, ToolPlacements, resolve_tiers_on_planes_in,
    },
    material::MaterialSelection,
    native::CustomMaterialSnapshot,
    rough_plan::measure::{SolvedArrangement, solved_arrangement},
};
use pleochroma_vault::model::entry::FullDiagramRecord;
use tracing::{debug, warn};

/// Where [`resolve_catalogue_planes`] took a record's planes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CataloguePlanesSource {
    /// The record's design file (`.psdd`, else `.asc`, `.gem` or `.gcs`).
    DesignFile,
    /// The angle-settings table: the record has no design file, or it did not
    /// read, convert, parse or solve.
    AngleTable,
}

/// A catalogue record's facet planes and index-gear settings, as
/// [`resolve_catalogue_planes`] resolved them.
#[derive(Debug, Clone)]
pub struct CataloguePlanes {
    /// The facet planes in the tracer's `n . x + d <= 0` convention.
    pub planes: Vec<GpuFacetPlane>,
    /// The index gear's tooth count.
    pub gear_teeth: u32,
    /// The index gear's index offset, in teeth (`0.0` from the angle table,
    /// which records none); see
    /// [`pleochroma_cut_core::design::ScheduleMeta::gear_index_offset`].
    pub gear_index_offset: f64,
    /// Which source the planes came from.
    pub source: CataloguePlanesSource,
    /// How many of the leading `planes` are the design's preform planes rather
    /// than facet planes (`Design::planes` lists the preform's first). `0` on the
    /// angle-table path, which has no preform. The rough planner measures
    /// `planes[preform_plane_count..]` alone.
    pub preform_plane_count: usize,
    /// The design's concave tiers resolved to tool primitives, placed on the FACET
    /// stone (`planes[preform_plane_count..]`, see
    /// `Design::facet_geometry_from_solved`). Empty for a planar design, for the
    /// angle-table path, and when `concave_error` is set.
    pub tools: Vec<ToolPrimitive>,
    /// Why the design's concave tiers could not be resolved, when they could not.
    /// `planes` are then the flat facets only, which is NOT the stone the design
    /// describes: a consumer that measures or plans must skip the design rather
    /// than treat it as flat. (Display-only consumers just draw the flat planes.)
    pub concave_error: Option<String>,
    /// Why a design attachment could not be used, or a marker preserved from a recovery file.
    pub recovery_notice: Option<String>,
    /// The concave tools the stone is DRAWN and MEASURED with (the detail view, the
    /// preview and tilt-curve batches), placed against `planes` -- the whole arrangement,
    /// preform planes included -- exactly as the editor and the Compare window place them.
    /// For a design file with concave tiers these are
    /// [`Design::concave_tools_from_planes`]'s; for a record with none, the tools its angle
    /// table's concave rows describe (`tools_from_table_rows`). Empty for a planar design
    /// and when the tiers do not resolve (the flat stone is drawn then, as everywhere).
    /// Unlike [`Self::tools`], which the rough planner reads and which is empty on the
    /// angle-table path, this is never empty for a record whose concave tiers resolve.
    pub render_tools: Vec<ToolPrimitive>,
    /// `(concave tier, placement)` of each of [`Self::render_tools`].
    pub render_placements: ToolPlacements,
    /// The design file's whole material selection (`Design::material`): the species name,
    /// the refractive-index and body-color overrides, the absorption bands and the path
    /// scale. `Some` for every design file, though the selection may name no material
    /// (an imported schedule); `None` on the angle-table path, which carries none.
    pub material: Option<MaterialSelection>,
    /// The design file's girdle width in millimetres (`Design::girdle_diameter_mm`),
    /// kept only when it is finite and positive. `None` when the file sets none ("not set":
    /// the 7 mm calibration) and on the angle-table path.
    pub girdle_diameter_mm: Option<f64>,
    /// The file's own snapshot of the custom material it names, for a material no built-in
    /// preset answers to (`LoadedDesign::restorable_custom_material` of the native file).
    /// `None` when the material is a built-in,
    /// when the file names none or carried no snapshot, and on the angle-table path.
    pub custom_material: Option<CustomMaterialSnapshot>,
    /// The design file's own stone effects (`Design::render_effects`), whose Crystal Axis the
    /// thumbnails and tilt curves orient the stone with. Default (nothing set) on the
    /// angle-table path.
    pub render_effects: StoneRenderEffects,
    /// The whole stone's non-ideal facet surfaces, each plane with its packed finish
    /// (`bridge::render_effects::surface_table`), for a thumbnail to pick the words of the
    /// planes it draws. Empty on the angle-table path and when no tier sets a surface.
    pub surface_table: Vec<(GpuFacetPlane, u32)>,
    /// The record's stored frosting does not fit its angle table, so the stone is shown
    /// polished.
    pub finishes_unavailable: bool,
}

/// How far a record's planes can be trusted. Every consumer matches it: only [`Self::Measured`]
/// geometry may be measured, planned or labelled as the stone itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeometryFidelity<'a> {
    /// The record's own design file solved: the stone as designed.
    Measured,
    /// Rebuilt from the supplied cutting instructions: its planes are theirs, but facet depths
    /// are approximate.
    Schedule,
    /// Not the designed stone: a stock placeholder for a missing schedule, invalid schedule data,
    /// unresolved concave tiers or a recovered file. The reason says why. A diagnostic
    /// reconstruction may be drawn with it, never measured.
    Approximate(&'a str),
}

impl CataloguePlanes {
    /// The fidelity of these planes; see [`GeometryFidelity`].
    #[must_use]
    pub fn fidelity(&self) -> GeometryFidelity<'_> {
        if let Some(reason) = self
            .concave_error
            .as_deref()
            .or(self.recovery_notice.as_deref())
        {
            return GeometryFidelity::Approximate(reason);
        }
        match self.source {
            CataloguePlanesSource::DesignFile => GeometryFidelity::Measured,
            CataloguePlanesSource::AngleTable => GeometryFidelity::Schedule,
        }
    }
}

/// Resolves `full`'s facet planes: the design file first, the angle table only as
/// the fallback. See this module's doc comment for the rule and its consumers.
///
/// Reading, converting, parsing and solving the design file all run inside
/// `gui::background::guarded`, so a design file that panics anywhere
/// in that chain falls back to the angle table like one that fails cleanly. Logs
/// the source used for every record at debug level, and a design file that could
/// not be used at warn level.
///
/// Blocking: it parses the design file and runs one full meet-point solve, with no cancel
/// point. A caller that answers a user action calls it on
/// a worker thread, as the library detail view does; the batches already run it on
/// theirs.
#[must_use]
pub fn resolve_catalogue_planes(full: &FullDiagramRecord) -> CataloguePlanes {
    resolve_catalogue_planes_with_frosting(full).0
}

/// [`resolve_catalogue_planes`] plus the ascending indices of the frosted planes.
///
/// The indices are into the returned [`CataloguePlanes::planes`]: the planes the design frosts
/// (the `Design::frosted_planes_from_solved` of the design read from the record, which applies
/// the record's stored frosting, [`FullDiagramRecord::frosting`], or what a `.gcs` attachment
/// states, or a design file's own). The form `SceneState::frosted_planes` and
/// `pleochroma::geometry::facet_finishes_with_frosted` take, so the previews and the detail
/// view can render the finish the editor shows.
///
/// Empty for a design without frosting. On the angle-table path the record's stored rows
/// name the planes of their tiers (the table itself has no notation for frosting), so a
/// caller that ignores the list renders exactly as before.
#[must_use]
pub fn resolve_catalogue_planes_with_frosting(
    full: &FullDiagramRecord,
) -> (CataloguePlanes, Vec<u32>) {
    match design_file_planes(full) {
        Ok(Some((resolved, frosted))) => {
            debug!(
                "Catalog design #{}: {} facet planes from its design file ({} frosted)",
                full.entry_id,
                resolved.planes.len(),
                frosted.len()
            );
            return (resolved, frosted);
        }
        Ok(None) => debug!(
            "Catalog design #{}: no design file, planes from the angle table",
            full.entry_id
        ),
        Err(error) => {
            warn!("Catalog design #{}: {}", full.entry_id, error.message);
            let (mut diagnostic, specs) = angle_table_planes_with_specs(full);
            if error.concave {
                diagnostic.concave_error = Some(error.message);
                diagnostic.render_tools.clear();
                diagnostic.render_placements.clear();
            } else {
                diagnostic.recovery_notice = Some(error.message);
            }
            let frosted = table_frosting(full, &mut diagnostic, &specs);
            return (diagnostic, frosted);
        }
    }
    let (mut resolved, specs) = angle_table_planes_with_specs(full);
    let frosted = table_frosting(full, &mut resolved, &specs);
    (resolved, frosted)
}

/// The planes of `resolved`, the angle-table stone of `full` built from `specs`, that the
/// record's stored frosting names. Frosting that does not fit the table sets
/// [`CataloguePlanes::finishes_unavailable`] and names none.
fn table_frosting(
    full: &FullDiagramRecord,
    resolved: &mut CataloguePlanes,
    specs: &[FacetSpec],
) -> Vec<u32> {
    if full.frosting.is_empty() {
        return Vec::new();
    }
    let counts: Vec<usize> = specs
        .iter()
        .map(|spec| {
            pleochroma::geometry::cuts::StandardGemCuts::try_from_database_angles(
                std::slice::from_ref(spec),
                resolved.gear_teeth,
            )
            .map_or(0, |planes| planes.len())
        })
        .collect();
    let frosted = crate::gui::library::detail::table_frosted_planes(
        &counts,
        resolved.planes.len(),
        full.frosting
            .iter()
            .map(|tier| (tier.tier, tier.facets.as_slice())),
    );
    resolved.finishes_unavailable = frosted.is_none();
    frosted.unwrap_or_default()
}

/// `full`'s planes from its design-file attachment, with the indices of the frosted ones.
///
/// The design is solved once (`pleochroma_cut_core::rough_plan::measure::solved_arrangement`):
/// the planes, preform plane count, concave tools and concave error are its measuring rule's, and
/// this function builds the render-only extras (frosting, surface table, render tools, material)
/// from the same masts.
///
/// `Ok(None)` when it has none; `Err` (a ready message) when it has one that does not read,
/// convert, parse or solve, or panics doing so.
fn design_file_planes(
    full: &FullDiagramRecord,
) -> Result<Option<(CataloguePlanes, Vec<u32>)>, AttachmentError> {
    let guarded =
        crate::gui::background::guarded("resolving a library design file", || {
            let AttachedDesign {
                loaded,
                custom_material,
                ..
            } = match design_from_attachment(full, &READERS)? {
                Ok(attached) => attached,
                Err(e) => return Some(Err(e)),
            };
            let design = &loaded.design;
            let SolvedArrangement {
                solved,
                halfspaces,
                measuring,
            } = match solved_arrangement(design) {
                Ok(arrangement) => arrangement,
                Err(message) => return Some(Err(attachment_error(design, &message))),
            };
            let recovery_notice = recovery_notice(design).map(RecoveryNotice::sentence);
            let (render_tools, render_placements) = if recovery_notice.is_some() {
                (Vec::new(), Vec::new())
            } else {
                design_render_tools(full, design, &halfspaces)
            };
            let frosted = design.frosted_planes_from_solved(&solved);
            let surface_table =
                crate::bridge::render_effects::surface_table(design, Some(&solved));
            let planes = CataloguePlanes {
                planes: measuring.planes,
                gear_teeth: design.meta.gear_teeth_abs(),
                gear_index_offset: design.meta.gear_index_offset,
                source: CataloguePlanesSource::DesignFile,
                preform_plane_count: measuring.preform_plane_count,
                tools: measuring.tools,
                concave_error: measuring.concave_error,
                recovery_notice,
                render_tools,
                render_placements,
                material: Some(design.material.clone()),
                girdle_diameter_mm: design
                    .girdle_diameter_mm
                    .filter(|mm| mm.is_finite() && *mm > 0.0),
                custom_material,
                render_effects: design.render_effects,
                surface_table,
                finishes_unavailable: false,
            };
            Some(Ok((planes, frosted)))
        });
    match guarded {
        Ok(result) => result.transpose(),
        Err(panic_msg) => Err(AttachmentError::plain(format!(
            "internal error: {panic_msg}"
        ))),
    }
}

/// The attachment error for `design`: `message`, led by the recovery notice when there is one,
/// and marked concave when the design has concave tiers.
fn attachment_error(design: &Design, message: &str) -> AttachmentError {
    AttachmentError {
        message: recovery_notice(design).map_or_else(
            || message.to_owned(),
            |notice| format!("{} {message}", notice.sentence()),
        ),
        concave: !design.concave_tiers.is_empty(),
    }
}

/// `full`'s planes rebuilt from its angle-settings rows by
/// `gui::library::detail::reconstruct_planes`.
///
/// The gear tooth count is 96 when the record has no usable one. There is no index offset.
fn angle_table_planes_with_specs(full: &FullDiagramRecord) -> (CataloguePlanes, Vec<FacetSpec>) {
    let facet_specs: Vec<FacetSpec> = full
        .angle_settings
        .iter()
        // A concave row is a tool placement, not a flat facet plane.
        .filter(|a| a.tool.is_none())
        .map(|a| FacetSpec {
            facet: a.facet.clone(),
            angle: a.angle.clone(),
            index: a.index.clone(),
            notes: a.notes.clone(),
        })
        .collect();
    let planes = crate::gui::library::detail::reconstruct_planes(
        full.shape.as_deref(),
        full.index_gear.as_deref(),
        &facet_specs,
    );
    let gear_teeth = full
        .index_gear
        .as_deref()
        .and_then(|g| g.trim().parse::<u32>().ok())
        .filter(|&g| g > 0)
        .unwrap_or(96);
    // The table's concave rows are tools on this stone (the planes above are the flat rows
    // only). `tools` stays empty: the planner reads it and treats an angle-table design as
    // the flat stone it measures.
    let (render_tools, render_placements) =
        if full.angle_settings.iter().any(|row| row.tool.is_some()) {
            let facets: Vec<(DVec3, f64)> = planes
                .iter()
                .copied()
                .map(GpuFacetPlane::to_halfspace_f64)
                .collect();
            // No design file: the rows were written before frame `v1` existed.
            table_tools(
                full,
                ConcaveFrame::V0,
                &facets,
                i32::try_from(gear_teeth).unwrap_or(96),
                0.0,
            )
        } else {
            (Vec::new(), Vec::new())
        };
    let geometry_issue = if facet_specs.is_empty() {
        Some("The design has no usable cutting instructions.".to_owned())
    } else if planes.is_empty() {
        Some("The cutting instructions contain invalid gear or angle data.".to_owned())
    } else {
        None
    };
    (
        CataloguePlanes {
            planes,
            gear_teeth,
            gear_index_offset: 0.0,
            source: CataloguePlanesSource::AngleTable,
            preform_plane_count: 0,
            tools: Vec::new(),
            concave_error: None,
            recovery_notice: geometry_issue,
            render_tools,
            render_placements,
            material: None,
            girdle_diameter_mm: None,
            custom_material: None,
            render_effects: StoneRenderEffects::default(),
            surface_table: Vec::new(),
            finishes_unavailable: false,
        },
        facet_specs,
    )
}

/// The tools `full`'s stone is drawn and measured with, for a design file solved to
/// `halfspaces` (the whole arrangement, preform planes first).
///
/// A design with concave tiers places them on the whole arrangement
/// ([`Design::concave_tools_from_planes`], the editor's rule); a tier set that does not
/// resolve draws the flat stone ([`CataloguePlanes::concave_error`] says why). A design with
/// none (an `.asc`, `.gem` or `.gcs`, whose concave tiers are footnotes) takes the concave
/// rows of the record's angle table, placed on the facet stone alone, as the angle-table path
/// places them.
fn design_render_tools(
    full: &FullDiagramRecord,
    design: &Design,
    halfspaces: &[(DVec3, f64)],
) -> (Vec<ToolPrimitive>, ToolPlacements) {
    if !design.concave_tiers.is_empty() {
        return design
            .concave_tools_from_planes(halfspaces)
            .unwrap_or_default();
    }
    if !full.angle_settings.iter().any(|row| row.tool.is_some()) {
        return (Vec::new(), Vec::new());
    }
    let preform = design.preform.plane_count().min(halfspaces.len());
    table_tools(
        full,
        design.concave_frame,
        &halfspaces[preform..],
        design.meta.gear_teeth,
        design.meta.gear_index_offset,
    )
}

/// [`tools_from_table_rows`] over the concave rows of `full`'s angle table.
fn table_tools(
    full: &FullDiagramRecord,
    frame: ConcaveFrame,
    facets: &[(DVec3, f64)],
    gear_teeth: i32,
    gear_index_offset: f64,
) -> (Vec<ToolPrimitive>, ToolPlacements) {
    let rows = full
        .angle_settings
        .iter()
        .filter(|row| row.tool.is_some())
        .map(|row| ConcaveTableRow {
            facet: &row.facet,
            angle: &row.angle,
            index: &row.index,
            notes: &row.notes,
            tool: row.tool.as_deref().unwrap_or_default(),
            tool_line: row.tool_line.as_deref().unwrap_or_default(),
        });
    tools_from_table_rows(frame, rows, facets, gear_teeth, gear_index_offset)
}

/// The tools the concave `rows` of a library angle table describe, placed on the flat stone.
///
/// `facets` (`n . x <= m`) is that stone, of an index gear with `gear_teeth` teeth and the
/// given index offset (in teeth) -- the library's way of drawing and measuring a design that has no
/// concave tiers of its own to resolve.
///
/// The rows keep the tools at the cutting sheet's rounded precision, so a tool is placed to
/// that precision (`ConcaveTier::from_table_row`). A row that cannot be read, or tiers that do
/// not resolve (see `resolve_tiers_on_planes_in`), leave no tools at all: the flat stone is drawn,
/// never a half-resolved set. The reason is logged.
///
/// `frame` is the concave frame the record's rows were written in: the frame its design file
/// states, and [`ConcaveFrame::V0`] for a record without one. A stored design never moves its
/// tools.
#[must_use]
fn tools_from_table_rows<'a>(
    frame: ConcaveFrame,
    rows: impl IntoIterator<Item = ConcaveTableRow<'a>>,
    facets: &[(DVec3, f64)],
    gear_teeth: i32,
    gear_index_offset: f64,
) -> (Vec<ToolPrimitive>, ToolPlacements) {
    let tiers: Result<Vec<ConcaveTier>, String> = rows
        .into_iter()
        .map(|row| ConcaveTier::from_table_row(&row))
        .collect();
    let tiers = match tiers {
        Ok(tiers) if tiers.is_empty() => return (Vec::new(), Vec::new()),
        Ok(tiers) => tiers,
        Err(reason) => {
            warn!(
                "A concave row of the angle table could not be read ({reason}); drawing the flat stone"
            );
            return (Vec::new(), Vec::new());
        }
    };
    resolve_tiers_on_planes_in(frame, facets, &tiers, gear_teeth, gear_index_offset).unwrap_or_else(
        |error| {
            warn!(
                "The angle table's concave rows do not resolve ({error}); drawing the flat stone"
            );
            (Vec::new(), Vec::new())
        },
    )
}

#[cfg(test)]
mod tests;
