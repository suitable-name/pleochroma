//! A design's printable cutting instructions as a single self-contained HTML string or a PDF.
//!
//! Printable cutting instructions as a self-contained HTML string or a PDF, plus the standalone
//! 2D faceting diagram (PNG bytes). All of them share one rendering pipeline.
//!
//! Everything here is a pure function of `&Design` + `&[SolvedTier]` and the caller's
//! [`SheetDetails`]: [`try_render_cut_diagram`] and [`try_render_cut_views`] (mesh ->
//! `pleochroma_solid::diagram2d` raster -> PNG bytes), [`render_vector_cut_views`] (the same
//! views as line drawings), [`cutting_sheet_document_with`] (HTML) and [`cutting_sheet_pdf_with`]
//! ([`SheetPdf`]), both written from [`SheetLayout`]. Nothing touches a file system, dialog or
//! clock: the caller writes the bytes and supplies the export date as text.
//!
//! Each export requires one usable mast per tier. After that check, HTML names an
//! open stone or unresolved concave cuts in place of its views. All drawings use
//! the finished stone, including every concave tool. Each export prepares one
//! mesh and shares its measurements across the layout and all views.
//!
//! # Layout
//!
//! The printed sheet follows the cutting-instructions template: a left column with the title,
//! subtitle, Author | Month and year, Facet Data, Size Data and Design Data; beside it a 2 x 2
//! grid of the four line-drawn views (`down +Z`, `down +X`, `down -Y`, `down -Z`); then Comments,
//! a Pavilion and a Crown section. The HTML and the PDF draw this template on US Letter. The
//! HTML adds an "Additional information" page with the shaded renderings, a Stone summary
//! ([`StoneSummary`]), the Orientation block and a mast table. The counts, ratios and rows are
//! computed once in [`SheetLayout`]; the HTML, PDF and text sheets are all written from it.
//!
//! # Pavilion/Crown sections
//!
//! A row's section comes from the solver's `classify_blocks` (one `Block` per tier, aligned with
//! the cutting sheet's rows), never from the sign of a formatted angle string. The girdle rows
//! belong to the Pavilion section. An index list prints index 0 as the gear's tooth count
//! (`96-24-48-72`).
//!
//! # Model-unit vs. mm masts
//!
//! The mast table's "Mast (mm)" column appears when
//! [`pleochroma_cut_core::Design::girdle_diameter_mm`] is set, even if the mm conversion does not
//! resolve (the cells then show `"-"`).

mod details;
mod diagram;
mod error;
mod html;
mod layout;
mod orientation;
mod pdf;
mod pdf_font;
mod scale;
mod summary;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_comments;
#[cfg(test)]
mod tests_figures;
#[cfg(test)]
mod tests_font;
#[cfg(test)]
mod tests_layout;
#[cfg(test)]
mod tests_layout_sheet;
#[cfg(test)]
mod tests_materials;
#[cfg(test)]
mod tests_notes;
#[cfg(test)]
mod tests_orientation;
#[cfg(test)]
mod tests_pdf;
#[cfg(test)]
mod tests_solve;
#[cfg(test)]
mod tests_views;
mod web_font;

pub use crate::material_lookup::SheetMaterials;
pub use details::{SheetDetails, month_year_text};
pub use diagram::{
    CutViews, DiagramImage, render_cut_diagram, render_cut_views, render_vector_cut_views,
    try_render_cut_diagram, try_render_cut_views,
};
pub use error::SheetError;
pub use html::{cutting_sheet_html, cutting_sheet_html_with, cutting_sheet_html_with_default};
pub use layout::{
    BlockCount, FacetData, LINE_BREAK, NO_VALUE, SectionLine, SheetLayout, SizeData, ri_range_text,
    UNTITLED_HEADING, template_instruction_on_gear,
};
pub(crate) use layout::{row_blocks, tool_width_mm};
#[cfg(test)]
pub(crate) use orientation::test_block;
pub use orientation::{AxisDiagram, AxisLine, axis_diagram};
pub use summary::{StoneSummary, SummaryRow};

use pleochroma_cut_core::SolveMismatch;

/// Resolution of the three-panel picture from [`render_cut_diagram`].
///
/// The printed sheet does not use this picture; it shows line drawings and the shaded views of
/// [`SHEET_VIEW_WIDTH`] x [`SHEET_VIEW_HEIGHT`].
pub const SHEET_DIAGRAM_WIDTH: u32 = 900;
/// See [`SHEET_DIAGRAM_WIDTH`].
pub const SHEET_DIAGRAM_HEIGHT: u32 = 360;

/// Resolution of each of the four shaded renderings in the HTML sheet's additional information.
///
/// Print resolution: two views per row of a 7.7 in column, so each prints about 3.8 in wide at
/// over 400 dpi.
pub const SHEET_VIEW_WIDTH: u32 = 1600;
/// See [`SHEET_VIEW_WIDTH`].
pub const SHEET_VIEW_HEIGHT: u32 = 1257;

/// Drawing size, in drawing units, of each line-drawing view of the template.
///
/// It has the aspect of the template's grid cells ([`render_vector_cut_views`]). The units are
/// the raster layout's pixels (a frame this size lays out exactly as the line drawing), and the
/// HTML and PDF scale each drawing into its cell.
pub const VECTOR_VIEW_WIDTH: u32 = 560;
/// See [`VECTOR_VIEW_WIDTH`].
pub const VECTOR_VIEW_HEIGHT: u32 = 600;

/// Resolution of the standalone diagram export: print quality, about 150 DPI at A4 landscape
/// width.
pub const DIAGRAM_EXPORT_WIDTH: u32 = 1800;
/// See [`DIAGRAM_EXPORT_WIDTH`].
pub const DIAGRAM_EXPORT_HEIGHT: u32 = 720;
/// The width, in points, the diagram export is printed at: [`DIAGRAM_EXPORT_WIDTH`] at 150 DPI
/// (12 in). Its labels are sized for this placement.
const DIAGRAM_EXPORT_PLACEMENT_PT: f32 = 864.0;

/// Check before any drawing, measurement or cutting instruction. Keep the
/// specific mismatch sentence even when the solve has other problems.
fn check_solve(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
) -> Result<(), SheetError> {
    if solved.len() != design.tiers.len() {
        return Err(SheetError::Solve(SolveMismatch {
            expected_tiers: design.tiers.len(),
            got_tiers: solved.len(),
        }));
    }
    if !crate::solve_policy::usable_geometry(design, solved) {
        return Err(SheetError::Unresolved);
    }
    Ok(())
}

/// The complete cutting instructions as the HTML string a caller writes or downloads.
///
/// The page shows the four views or explains why the stone does not close or its
/// concave tiers cannot be cut. The header comes from [`SheetDetails::from_design`],
/// as in [`cutting_sheet_document_with`] with those details.
/// `materials` resolves the refractive index, the orientation and the carat estimate.
///
/// # Errors
///
/// [`SheetError::Solve`] with the [`SolveMismatch`] that
/// [`pleochroma_cut_core::Design::try_cutting_sheet`] returns: `solved` must have one entry per
/// tier `design` currently has, in the same order. [`SheetError::Font`] when the font the page
/// is measured with cannot be embedded. [`SheetError::Unresolved`] for a failed mast,
/// a nonfinite mast or a design above the plane limit. [`SheetError::Incomplete`] if
/// flat reconstruction stops early. Drawing, raster and PNG failures keep their causes
/// as in [`render_vector_cut_views`] and [`try_render_cut_views`].
pub fn cutting_sheet_document(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    materials: SheetMaterials<'_>,
) -> Result<String, SheetError> {
    cutting_sheet_document_with(
        design,
        solved,
        materials,
        &SheetDetails::from_design(design),
    )
}

/// [`cutting_sheet_document`] with explicit header `details` (title, author, date, shape,
/// comments, ranges). Pure: it reads no clock, so the date is whatever `details.date_text`
/// says.
///
/// # Errors
///
/// See [`cutting_sheet_document`].
pub fn cutting_sheet_document_with(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    materials: SheetMaterials<'_>,
    details: &SheetDetails,
) -> Result<String, SheetError> {
    cutting_sheet_document_with_default(design, solved, materials, None, details)
}

/// [`cutting_sheet_document_with`] with the stored default orientation of the design's material.
///
/// The orientation is `LibraryMaterial::default_orientation` of its library row, so a custom
/// material whose cutter set "tilt 0" still prints its Orientation block. With `None` it is
/// [`cutting_sheet_document_with`].
///
/// The template's line drawings and the shaded renderings of the additional information
/// ([`SHEET_VIEW_WIDTH`] x [`SHEET_VIEW_HEIGHT`]) are both drawn here.
///
/// # Errors
///
/// See [`cutting_sheet_document`].
pub fn cutting_sheet_document_with_default(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    materials: SheetMaterials<'_>,
    stored_default: Option<pleochroma_cut_core::CrystalOrientation>,
    details: &SheetDetails,
) -> Result<String, SheetError> {
    html::sheet_page(design, solved, materials, stored_default, details, None)
}

/// The exported cutting sheet and any characters its embedded fonts could not print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetPdf {
    /// The complete PDF file to save or download.
    pub bytes: Vec<u8>,
    /// Non-whitespace characters in clusters with a missing glyph, once each in Unicode order.
    pub missing_characters: Vec<char>,
}

impl SheetPdf {
    /// A short notice for the cutter, or `None` if [`Self::missing_characters`] is empty.
    /// The notice lists up to 12 characters and gives the count of any others.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        const LIMIT: usize = 12;
        if self.missing_characters.is_empty() {
            return None;
        }
        let list = self
            .missing_characters
            .iter()
            .take(LIMIT)
            .map(char::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        let list = if self.missing_characters.len() > LIMIT {
            let more = self.missing_characters.len() - LIMIT;
            format!("{list} and {more} more")
        } else {
            list
        };
        Some(format!(
            "The PDF's font has no letters for {list}, so they print as boxes. The HTML sheet shows them."
        ))
    }
}

/// The complete cutting instructions as a PDF.
///
/// The header words come from [`SheetDetails::from_design`], as in [`cutting_sheet_pdf_with`]
/// with those details.
/// Characters the font lacks print as boxes and remain available for copying and searching.
/// [`SheetPdf::notice`] explains the boxes when any are present.
///
/// # Errors
///
/// [`SheetError::NotClosed`] when `design` does not currently close to a solid: the template's
/// four views would be empty, so nothing is written rather than a sheet without its drawings.
/// [`SheetError::Solve`] when `solved` does not have one entry per tier `design` currently has.
/// [`SheetError::Unresolved`] if those entries cannot supply the cutting depths.
/// [`SheetError::Concave`] when the concave tools cannot be placed or cut.
/// [`SheetError::Incomplete`] if flat reconstruction stops early.
/// [`SheetError::Drawing`] when the stone closes but its views cannot be drawn (a coordinate
/// that is not finite). [`SheetError::Font`] when the sheet's font cannot be opened or cut (the
/// compiled-in files make this unreachable). Each has its own sentence.
pub fn cutting_sheet_pdf(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    materials: SheetMaterials<'_>,
) -> Result<SheetPdf, SheetError> {
    cutting_sheet_pdf_with(
        design,
        solved,
        materials,
        &SheetDetails::from_design(design),
    )
}

/// [`cutting_sheet_pdf`] with explicit header `details`. Pure: it reads no clock.
///
/// # Errors
///
/// See [`cutting_sheet_pdf`].
pub fn cutting_sheet_pdf_with(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    materials: SheetMaterials<'_>,
    details: &SheetDetails,
) -> Result<SheetPdf, SheetError> {
    cutting_sheet_pdf_with_default(design, solved, materials, None, details)
}

/// The cutting instructions as a PDF: the official template on US Letter pages.
///
/// It is drawn from the same [`SheetLayout`] as [`cutting_sheet_document_with_default`]'s main
/// part, the four views as vector line drawings, text in Noto Sans Regular and Bold embedded as
/// subsets of the glyphs the sheet shows. The four views stay on the first page. Long header
/// fields, data rows, comments and cutting instructions continue on later pages as needed.
/// A title that exceeds three lines at 6 pt ends with an ellipsis in the heading and appears
/// in full at the start of Comments.
///
/// The export succeeds even when the font lacks a character. It prints as a box, and the PDF
/// keeps the original text for copying and searching. After saving [`SheetPdf::bytes`], show
/// the cutter the message from [`SheetPdf::notice`] if present. [`SheetPdf::missing_characters`]
/// gives the complete list of affected characters.
///
/// The PDF holds the template only: the shaded renderings, the Orientation block and the mast
/// table are in the HTML sheet's additional information. Deterministic: no date and no document
/// ID, so the same design gives the same bytes.
///
/// # Errors
///
/// See [`cutting_sheet_pdf`].
pub fn cutting_sheet_pdf_with_default(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    materials: SheetMaterials<'_>,
    stored_default: Option<pleochroma_cut_core::CrystalOrientation>,
    details: &SheetDetails,
) -> Result<SheetPdf, SheetError> {
    let (layout, geometry) =
        SheetLayout::prepare(design, solved, materials, stored_default, details)?;
    let stone = diagram::Stone::from_prepared(design, geometry)?;
    // The drawings are made for the scale the page places them at: the sheet measures its left
    // column first and asks for them at the scale of the cell they go into.
    let (bytes, typesetter) = pdf::sheet_pdf(
        &layout,
        |scale| {
            diagram::draw_vector_views(design, &stone, VECTOR_VIEW_WIDTH, VECTOR_VIEW_HEIGHT, scale)
        },
        pdf_font::Typesetter::new()?,
    )?;
    Ok(SheetPdf {
        bytes,
        missing_characters: typesetter.missing_characters(),
    })
}

/// The cutting instructions as plain text, under plain headings.
///
/// The blocks are the HTML sheet's (header, Facet Data, Size Data, Design Data, comments,
/// Pavilion, Crown). The four views are pictures and appear only in the HTML and the PDF.
///
/// # Errors
///
/// See [`SheetLayout::build`].
pub fn cutting_sheet_text_with(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
    materials: SheetMaterials<'_>,
    details: &SheetDetails,
) -> Result<String, SheetError> {
    Ok(SheetLayout::build(design, solved, materials, details)?.to_text())
}

/// The standalone diagram export: the 2D diagram alone at print resolution
/// ([`DIAGRAM_EXPORT_WIDTH`] x [`DIAGRAM_EXPORT_HEIGHT`]), PNG-encoded.
///
/// # Errors
///
/// The message of [`try_diagram_export_png`]'s error.
pub fn diagram_export_png(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
) -> Result<Vec<u8>, String> {
    try_diagram_export_png(design, solved).map_err(|error| error.to_string())
}

/// The print-resolution PNG of [`diagram_export_png`] with the typed export error.
///
/// # Errors
///
/// As for [`try_render_cut_diagram`].
pub fn try_diagram_export_png(
    design: &pleochroma_cut_core::Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
) -> Result<Vec<u8>, SheetError> {
    try_render_cut_diagram(
        design,
        solved,
        DIAGRAM_EXPORT_WIDTH,
        DIAGRAM_EXPORT_HEIGHT,
        DIAGRAM_EXPORT_PLACEMENT_PT,
    )
    .map(|image| image.png_bytes)
}
