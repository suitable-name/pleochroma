//! Renders a design's solved masts as 2D faceting diagrams (raster PNG and line drawings).
//! Pure: no file, dialog or UI dependency.

use super::{check_solve, error::SheetError};
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use pleochroma::geometry::{meet_solver::SolvedTier, stone_metrics::SolidMesh};
use pleochroma_cut_core::{Design, cutting_sheet::PreparedDrawing};
use pleochroma_solid::{
    diagram2d::{
        self, DiagramConfig, DiagramFrame, DiagramStyle, PanelKind, PrintSettings, VectorView,
    },
    facet_map::FacetMap,
    mesh_cache::CachedMesh,
};

/// A rendered 2D faceting diagram, already PNG-encoded.
///
/// [`render_cut_diagram`]'s output, shared by [`super::html::cutting_sheet_html`]
/// (embedded as a `data:` URI) and the desktop's diagram export (written to disk as-is).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramImage {
    /// Pixel width, matching what was requested of [`render_cut_diagram`].
    pub width: u32,
    /// Pixel height, matching what was requested of [`render_cut_diagram`].
    pub height: u32,
    /// The frame, PNG-encoded as RGBA8 without an ICC profile: viewers read it as sRGB,
    /// which matches the fixed diagram palette.
    pub png_bytes: Vec<u8>,
}

/// Builds `design`'s three-panel (crown/pavilion/profile) 2D faceting diagram at
/// `width` x `height` and PNG-encodes it.
///
/// It is drawn from the `solved` masts of the design's current solve.
///
/// Returns `None` on any failure. Use [`try_render_cut_diagram`] for the cause.
///
/// `placement_pt` is the width, in points, the picture prints at; its text is sized for it
/// ([`display_scale_for_placement`]).
#[must_use]
pub fn render_cut_diagram(
    design: &Design,
    solved: &[SolvedTier],
    width: u32,
    height: u32,
    placement_pt: f32,
) -> Option<DiagramImage> {
    try_render_cut_diagram(design, solved, width, height, placement_pt).ok()
}

/// Draws [`render_cut_diagram`]'s three-panel PNG and reports why it cannot be drawn.
///
/// # Errors
///
/// [`SheetError::Solve`] or [`SheetError::Unresolved`] for unusable masts,
/// [`SheetError::Concave`] when the concave tools cannot be placed or cut,
/// [`SheetError::Incomplete`] if flat reconstruction stops early, or
/// [`SheetError::NotClosed`] when the result is not a closed stone.
/// [`SheetError::Raster`] reports a refused mesh or frame size, [`SheetError::Font`]
/// a font that cannot be opened, and [`SheetError::Image`] a PNG encoding failure.
pub fn try_render_cut_diagram(
    design: &Design,
    solved: &[SolvedTier],
    width: u32,
    height: u32,
    placement_pt: f32,
) -> Result<DiagramImage, SheetError> {
    let stone = closed_stone(design, solved)?;
    let config = diagram_config(design, width, height);
    let mut style = diagram_style(&stone.facets);
    style.display_scale = display_scale_for_placement(width, placement_pt);
    let cached = CachedMesh::from_mesh(stone.mesh)?;
    frame_image(&diagram2d::try_render_diagram_prepared(
        &cached, &config, &style,
    )?)
}

/// The four views of a printed cutting sheet as shaded pictures, each a single-panel diagram.
///
/// They are the HTML sheet's renderings after the template; [`render_vector_cut_views`] draws
/// the same four views as the template's line drawings.
///
/// The labels are the cutting-instructions template's, and they name the side the stone is
/// seen from. The template's axes are the stone's own (`Z` along the stone's axis); the
/// code's world axes have the stone's axis on `Y`, so the template's `(X, Y, Z)` are the
/// world's `(Z, X, Y)`:
///
/// | Label | Field | Seen from (world) | Panel |
/// |---|---|---|---|
/// | `down +Z` | [`Self::top`] | `+Y`, above | crown |
/// | `down +X` | [`Self::side`] | `+Z` | profile |
/// | `down -Y` | [`Self::end`] | `-X` | end view |
/// | `down -Z` | [`Self::bottom`] | `-Y`, below | pavilion |
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutViews {
    /// `down +Z`: the crown, seen from above.
    pub top: DiagramImage,
    /// `down +X`: the side, the profile panel.
    pub side: DiagramImage,
    /// `down -Y`: the end, the side view a quarter turn from `side`.
    pub end: DiagramImage,
    /// `down -Z`: the pavilion, seen from below.
    pub bottom: DiagramImage,
}

/// Builds `design`'s four sheet views, each `width` x `height` pixels, PNG-encoded.
///
/// Returns `None` on any failure. Use [`try_render_cut_views`] for the cause.
/// The labels are the canonical tier codes the three-panel diagram prints, sized for
/// the picture's placement like its tooth numbers ([`display_scale_for_placement`]).
///
/// `placement_pt` is the width, in points, each view prints at on the sheet.
#[must_use]
pub fn render_cut_views(
    design: &Design,
    solved: &[SolvedTier],
    width: u32,
    height: u32,
    placement_pt: f32,
) -> Option<CutViews> {
    try_render_cut_views(design, solved, width, height, placement_pt).ok()
}

/// Draws [`render_cut_views`]'s four shaded pictures of the finished stone.
///
/// # Errors
///
/// As for [`try_render_cut_diagram`]. A failure in any view stops the set.
pub fn try_render_cut_views(
    design: &Design,
    solved: &[SolvedTier],
    width: u32,
    height: u32,
    placement_pt: f32,
) -> Result<CutViews, SheetError> {
    draw_cut_views(
        design,
        closed_stone(design, solved)?,
        width,
        height,
        placement_pt,
    )
}

/// Borrow the stone for the line drawings first, then move its mesh into
/// the raster cache shared by all four shaded views.
pub(super) fn draw_cut_views(
    design: &Design,
    stone: Stone,
    width: u32,
    height: u32,
    placement_pt: f32,
) -> Result<CutViews, SheetError> {
    let cached = CachedMesh::from_mesh(stone.mesh)?;
    let config = diagram_config(design, width, height);
    let mut style = diagram_style(&stone.facets);
    // The text has the printed size of the size table wherever the picture is placed.
    style.display_scale = display_scale_for_placement(width, placement_pt);
    let single = |panel| {
        frame_image(&diagram2d::try_render_diagram_single_panel_prepared(
            &cached, &config, &style, panel,
        )?)
    };
    Ok(CutViews {
        top: single(PanelKind::Crown)?,
        side: single(PanelKind::Profile)?,
        end: frame_image(&diagram2d::try_render_diagram_end_view_prepared(
            &cached, &config, &style,
        )?)?,
        bottom: single(PanelKind::Pavilion)?,
    })
}

/// `design`'s four sheet views as line drawings ([`diagram2d::render_vector_views`]).
///
/// Each is `width` x `height` drawing units, in the order `down +Z`, `down +X`, `down -Y`,
/// `down -Z` (the fields of [`CutViews`] in that order).
///
/// `points_per_unit` is the scale the template places the drawings at, in points per drawing
/// unit, and the text is sized for it: nothing prints below [`diagram2d::MIN_PRINT_PT`]. Each
/// template reads it from its own placement (`pdf::sheet_pdf`, `scale::html_view_scale`), so
/// the scale drawn with is the scale placed with.
///
/// The stone is the finished one, concave tools included: a groove or a dimple is drawn with
/// its walls, and the pieces of one curved facet carry no seam lines between them.
///
/// The facet labels are the tier codes alone (`P1`, `C2`, `T`): the raster views' labels with
/// the facet's index left off (`P1 24` becomes `P1`), since the template's line drawings are
/// small and their index lists already name the positions. A tier that finds no room for its
/// label in any view is listed in [`VectorView::unlabelled`].
///
/// # Errors
///
/// [`SheetError::Solve`] for a length mismatch, [`SheetError::Unresolved`] for unavailable
/// depths, [`SheetError::Concave`] for unresolved cuts, [`SheetError::Incomplete`] when flat
/// reconstruction stops early, [`SheetError::NotClosed`] for an open stone, and the drawing's own
/// reason when a closed stone cannot be drawn: [`SheetError::Drawing`] for a coordinate that is not
/// finite or a scale that is not a positive number, [`SheetError::Font`] for a font that cannot
/// be opened. The reasons stay apart so a sheet names the one that happened.
pub fn render_vector_cut_views(
    design: &Design,
    solved: &[SolvedTier],
    width: u32,
    height: u32,
    points_per_unit: f32,
) -> Result<[VectorView; 4], SheetError> {
    let stone = closed_stone(design, solved)?;
    draw_vector_views(design, &stone, width, height, points_per_unit)
}

/// The four line drawings of `stone`, the part of [`render_vector_cut_views`] after the stone
/// is built.
pub(super) fn draw_vector_views(
    design: &Design,
    stone: &Stone,
    width: u32,
    height: u32,
    points_per_unit: f32,
) -> Result<[VectorView; 4], SheetError> {
    let config = diagram_config(design, width, height);
    let mut style = diagram_style(&stone.facets);
    for label in &mut style.facet_labels {
        let code = label
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
        *label = code;
    }
    let print = PrintSettings {
        points_per_unit,
        facet_tiers: (0..stone.facets.facet_count())
            .map(|id| stone.facets.tier_of(id))
            .collect(),
    };
    Ok(diagram2d::render_vector_views(
        &stone.mesh,
        &config,
        &style,
        &print,
    )?)
}

/// Points per logical pixel: one logical pixel is a CSS pixel, 0.75 pt.
const POINTS_PER_LOGICAL_PIXEL: f32 = 0.75;

/// The display scale factor of a raster picture of `raster_width` pixels printed `placement_pt`
/// points wide: the raster pixels per logical pixel of the placement.
///
/// A sheet picture has no display; its text has the printed size of the size table, so a
/// label's capitals are the table value times 0.75 pt high wherever the picture is placed.
/// A placement that is not a positive number counts as a scale of `1`.
pub(super) fn display_scale_for_placement(raster_width: u32, placement_pt: f32) -> f32 {
    if placement_pt.is_finite() && placement_pt > 0.0 {
        raster_width as f32 / (placement_pt / POINTS_PER_LOGICAL_PIXEL)
    } else {
        1.0
    }
}

/// The diagram's frame size and index wheel for `design`.
pub(super) const fn diagram_config(design: &Design, width: u32, height: u32) -> DiagramConfig {
    DiagramConfig {
        width,
        height,
        gear_teeth: design.meta.gear_teeth_abs(),
        gear_index_offset: design.meta.gear_index_offset,
        symmetry_order: design.meta.symmetry_order,
        mirror: design.meta.mirror,
    }
}

/// The finished stone of a design as the sheet draws it: its mesh and the facet map that
/// names the mesh's facets.
pub(super) struct Stone {
    /// The closed mesh, the concave tools carved out of it.
    pub(super) mesh: SolidMesh,
    /// The facets of `mesh`: the flat ones, then one per tool, in the mesh's numbering.
    pub(super) facets: FacetMap,
}

impl Stone {
    /// Label the prepared mesh using its own plane and tool numbering.
    /// Text-only callers can skip building the facet map.
    pub(super) fn from_prepared(
        design: &Design,
        drawing: PreparedDrawing,
    ) -> Result<Self, SheetError> {
        let mesh = drawing
            .mesh
            .map_err(|error| SheetError::geometry(design, error))?
            .ok_or(SheetError::NotClosed)?;
        let facets = FacetMap::from_planes_with_tools(design, &drawing.planes, &drawing.placements);
        Ok(Self { mesh, facets })
    }
}

/// The finished stone for standalone diagrams. The mesh and facet map use the
/// same tool placements, so a tool piece keeps the facet id the mesh gave it.
/// A cut plane in a preform wall owns that face, as the facet map reads it.
///
/// An unusable solve, an unresolved tool, an incomplete reconstruction and an open
/// stone each keep their own error. No drawing may substitute the flat stone.
pub(super) fn closed_stone(design: &Design, solved: &[SolvedTier]) -> Result<Stone, SheetError> {
    check_solve(design, solved)?;
    Stone::from_prepared(design, design.prepare_drawing(solved)?)
}

/// The diagram's style for `facets`: the default look with every facet labelled by its tier,
/// and each tool facet told which block (crown or pavilion) it belongs to.
pub(super) fn diagram_style(facets: &FacetMap) -> DiagramStyle {
    DiagramStyle {
        facet_labels: (0..facets.facet_count())
            .map(|id| facets.facet_label(id))
            .collect(),
        tool_facet_block: facets.tool_facet_blocks(),
        ..DiagramStyle::default()
    }
}

/// Encode a rendered frame, keeping the cause of an empty frame or a failed PNG.
fn frame_image(frame: &DiagramFrame) -> Result<DiagramImage, SheetError> {
    if let Some(error) = frame.size_refused() {
        return Err(error.into());
    }
    if let Some(reason) = frame.text_status().error {
        return Err(SheetError::Font(reason));
    }
    let mut png_bytes = Vec::new();
    PngEncoder::new(&mut png_bytes)
        .write_image(
            frame.color(),
            frame.width(),
            frame.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|error| SheetError::Image(error.to_string()))?;
    Ok(DiagramImage {
        width: frame.width(),
        height: frame.height(),
        png_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::{POINTS_PER_LOGICAL_PIXEL, display_scale_for_placement};
    use pleochroma_solid::text::{TextRole, Typesetter};

    /// A label's printed capital height is the table value times 0.75 pt (a logical pixel is a
    /// CSS pixel), within one raster pixel of rounding, at two placement sizes of the same
    /// raster. Fails when the scale follows the raster's height instead of the placement.
    #[test]
    fn a_labels_printed_cap_height_is_the_table_value_in_points_at_any_placement() {
        let raster = 1600_u32;
        let metrics = Typesetter::new().expect("the fonts open").metrics();
        let table_pt = TextRole::FacetLabel.logical_size()
            * metrics.cap_height_ratio()
            * POINTS_PER_LOGICAL_PIXEL;
        for placement_pt in [271.2_f32, 554.4] {
            let scale = display_scale_for_placement(raster, placement_pt);
            let printed_pt =
                metrics.cap_height_px(TextRole::FacetLabel, scale) * placement_pt / raster as f32;
            let one_pixel_pt = placement_pt / raster as f32;
            assert!(
                (printed_pt - table_pt).abs() <= one_pixel_pt,
                "{placement_pt} pt: printed {printed_pt} pt, table {table_pt} pt"
            );
        }
        // The same raster at a larger placement needs less scale.
        assert!(
            display_scale_for_placement(raster, 554.4) < display_scale_for_placement(raster, 271.2)
        );
        assert!((display_scale_for_placement(raster, 0.0) - 1.0).abs() < 1e-6);
    }
}
