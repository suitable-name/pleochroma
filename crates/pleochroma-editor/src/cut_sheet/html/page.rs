//! Decide which drawings and measurements belong on a printable HTML page.

use super::{
    CrystalOrientation, Design, Renderings, SheetDetails, SheetError, SheetLayout, SheetMaterials,
    SolvedTier, Stone, build_html, html_vector_views, write_page,
};
use crate::cut_sheet::{
    SHEET_VIEW_HEIGHT, SHEET_VIEW_WIDTH, diagram::draw_cut_views, scale::html_render_width_pt,
};

/// A full document generates shaded views. The other entry points specify
/// exactly which pictures to include with `supplied`, including no pictures.
pub(in crate::cut_sheet) fn sheet_page(
    design: &Design,
    solved: &[SolvedTier],
    materials: SheetMaterials<'_>,
    stored_default: Option<CrystalOrientation>,
    details: &SheetDetails,
    supplied: Option<Renderings<'_>>,
) -> Result<String, SheetError> {
    let (layout, geometry) =
        SheetLayout::prepare(design, solved, materials, stored_default, details)?;
    let stone = match Stone::from_prepared(design, geometry) {
        Ok(stone) => stone,
        // A supplied picture might show an earlier stone. Show the original
        // cause and the unscaled rows alone when the current stone is unavailable.
        Err(SheetError::NotClosed) => return build_html(&layout, None, Renderings::Missing),
        Err(error @ SheetError::Concave(_)) => {
            return write_page(&layout, Err(&error), Renderings::Missing);
        }
        Err(error) => return Err(error),
    };
    let vectors = html_vector_views(design, &stone)?;
    if let Some(renderings) = supplied {
        return build_html(&layout, Some(&vectors), renderings);
    }
    let views = draw_cut_views(
        design,
        stone,
        SHEET_VIEW_WIDTH,
        SHEET_VIEW_HEIGHT,
        html_render_width_pt(),
    )?;
    build_html(&layout, Some(&vectors), Renderings::Four(&views))
}
