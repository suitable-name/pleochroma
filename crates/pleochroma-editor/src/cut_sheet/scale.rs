//! The scale of the template's line drawings, and the note about the tiers they leave unlabelled.
//!
//! The drawings are made in drawing units ([`super::VECTOR_VIEW_WIDTH`] x
//! [`super::VECTOR_VIEW_HEIGHT`]) and each template places them into its grid cell. The text
//! of a drawing is sized for the scale of that placement, so each template has one source for
//! it: the PDF from its own page geometry (`pdf::sheet_pdf` hands the drawings the scale of
//! the cell it places them in), the HTML from the measures of its stylesheet
//! ([`html_view_scale`]).

use super::{VECTOR_VIEW_HEIGHT, VECTOR_VIEW_WIDTH};
use pleochroma_solid::diagram2d::VectorView;

/// The template's column on US Letter, in points: the page's content width between the
/// margins of the PDF sheet (7.7 in).
const COLUMN_PT: f32 = super::pdf::CONTENT_WIDTH;
/// The views grid's share of the column (`.views { width: 58% }`).
const GRID_FRACTION: f32 = 0.58;
/// The grid's own border and the dividers between the cells (`1.2pt`).
const GRID_BORDER_PT: f32 = 1.2;
/// How far a drawing sits inside its cell (`left: 4pt; top: 4pt`).
pub(super) const CELL_INSET_PT: f32 = 4.0;
/// The size of the note line under the grid, in points (above the print minimum).
pub(super) const NOTE_PT: f32 = 8.0;

/// The measures of the views grid's stylesheet rules: the same constants that [`html_view_scale`]
/// reads, written as the CSS of the page (`{VIEWS_CSS}` of the page head). The scale the
/// drawings are made for and the boxes the browser lays out therefore have one source.
///
/// The grid is `GRID_FRACTION` of the column wide with a border of `GRID_BORDER_PT`; its two
/// columns are the cells, divided by the same border, and a drawing sits `CELL_INSET_PT` inside
/// its cell. A cell has the aspect of a box that holds a drawing at the scale of the column's
/// width: the browser's rows are never shorter than that, and take more when the left column of
/// the template is taller, so the width fit is the scale a drawing prints at, never the height.
pub(super) fn views_css() -> String {
    let (cell_width, cell_height) = cell_box_pt();
    format!(
        "  .views {{\n    width: {:.1}%; display: grid;\n    \
         grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);\n    \
         grid-template-rows: auto auto;\n    border: {GRID_BORDER_PT:.1}pt solid #000000;\n  }}\n  \
         .views .cell {{ position: relative; aspect-ratio: {cell_width:.3} / {cell_height:.3}; }}\n  \
         .views .cell:nth-child(odd) {{ border-right: {GRID_BORDER_PT:.1}pt solid #000000; }}\n  \
         .views .cell:nth-child(-n+2) {{ border-bottom: {GRID_BORDER_PT:.1}pt solid #000000; }}\n  \
         .views .cell svg {{\n    position: absolute; left: {CELL_INSET_PT:.1}pt; top: {CELL_INSET_PT:.1}pt;\n    \
         width: calc(100% - {:.1}pt); height: calc(100% - {:.1}pt);\n  }}\n",
        GRID_FRACTION * 100.0,
        2.0 * CELL_INSET_PT,
        2.0 * CELL_INSET_PT,
    )
}

/// A cell's box in points, border included: its width, and the height that holds a drawing at
/// [`html_view_scale`] inside the inset (the cell's bottom border is part of the first row).
fn cell_box_pt() -> (f32, f32) {
    let width = 2.0_f32.mul_add(-GRID_BORDER_PT, COLUMN_PT * GRID_FRACTION) / 2.0;
    let height = view_units().1.mul_add(
        html_view_scale(),
        2.0_f32.mul_add(CELL_INSET_PT, GRID_BORDER_PT),
    );
    (width, height)
}

/// The size of a drawing in drawing units as `f32`: width, height.
pub(super) fn view_units() -> (f32, f32) {
    let unit = |value: u32| f32::from(u16::try_from(value).unwrap_or(u16::MAX));
    (unit(VECTOR_VIEW_WIDTH), unit(VECTOR_VIEW_HEIGHT))
}

/// Points per drawing unit of the HTML sheet's views.
///
/// The width of the narrower (left) cell of the grid, inside its borders and the drawing's
/// inset, over the drawing's width. The cell's height follows the left column and is not
/// fixed by the stylesheet; it is taller than the drawing's aspect needs, so the width is what
/// limits the scale.
pub(super) fn html_view_scale() -> f32 {
    let grid = COLUMN_PT * GRID_FRACTION;
    let inner = 2.0_f32.mul_add(-GRID_BORDER_PT, grid);
    let cell = inner / 2.0 - GRID_BORDER_PT;
    let drawing = 2.0_f32.mul_add(-CELL_INSET_PT, cell);
    drawing / view_units().0
}

/// The gap between the two columns of the Renderings grid (`.renders { gap: 10pt 12pt }`).
const RENDER_GAP_PT: f32 = 12.0;

/// The width, in points, one shaded rendering takes on the HTML sheet: half the column, less
/// the gap between the two columns of the Renderings grid.
pub(super) fn html_render_width_pt() -> f32 {
    (COLUMN_PT - RENDER_GAP_PT) / 2.0
}

/// The note that names the tiers no view has room to label, or `None` when every tier is
/// labelled.
///
/// The codes of the four views together, each once, in the order they first occur.
pub(super) fn unlabelled_note(views: &[VectorView; 4]) -> Option<String> {
    let mut codes: Vec<&str> = Vec::new();
    for code in views.iter().flat_map(|view| view.unlabelled.iter()) {
        if !codes.contains(&code.as_str()) {
            codes.push(code);
        }
    }
    if codes.is_empty() {
        return None;
    }
    Some(format!(
        "Not labelled in the drawings, too small: {}.",
        codes.join(", ")
    ))
}
