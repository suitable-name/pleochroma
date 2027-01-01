//! The 2 x 2 grid of the four line drawings on the PDF page, the scale they are placed at, and
//! the note about the tiers they leave unlabelled.

use super::{
    BOTTOM, CONTENT_WIDTH, Canvas, Font, GRID, MARGIN, PAGE_WIDTH, VIEWS_WIDTH, VIEWS_X, wrap,
};
#[cfg(test)]
use super::{Column, SheetLayout};
#[cfg(test)]
use crate::cut_sheet::error::SheetError;
use crate::cut_sheet::scale::{CELL_INSET_PT, NOTE_PT, unlabelled_note, view_units};
use pdf_writer::types::LineCapStyle;
use pleochroma_solid::diagram2d::{LineWeight, VectorView};

/// A view cell of the grid whose left column ends at `bottom`: its width and height.
fn view_cell(bottom: f32) -> (f32, f32) {
    (VIEWS_WIDTH / 2.0, (bottom - MARGIN) / 2.0)
}

/// The scale a drawing of `view_width` x `view_height` units gets in a cell of `cell_width` x
/// `cell_height` points: it is fitted inside the inset with its aspect kept.
fn fit_scale(cell: (f32, f32), view_width: f32, view_height: f32) -> f32 {
    (CELL_INSET_PT.mul_add(-2.0, cell.0) / view_width)
        .min(CELL_INSET_PT.mul_add(-2.0, cell.1) / view_height)
}

/// Points per drawing unit of the views grid whose left column ends at `bottom`: [`fit_scale`]
/// of the cell [`draw_views`] places each drawing in, `view_units()` wide and tall.
pub(super) fn grid_scale(bottom: f32) -> f32 {
    let (width, height) = view_units();
    fit_scale(view_cell(bottom), width, height)
}

/// Points per drawing unit at which `layout`'s four views are placed.
///
/// The cell is the one [`draw_views`] fills: the grid's half width, and half the height of the
/// left column. The drawings are made for exactly this scale, and [`draw_vector_view`] fits
/// them with the same [`fit_scale`], so the text is never smaller on paper than it was sized
/// for. The export takes the same scale from its measuring pass ([`super::sheet_pdf`]).
///
/// # Errors
///
/// [`SheetError::Font`] when a compiled-in font cannot be opened (the left column is measured
/// with it).
#[cfg(test)]
pub(in crate::cut_sheet) fn view_scale(layout: &SheetLayout) -> Result<f32, SheetError> {
    Ok(grid_scale(left_bottom(layout)?))
}

/// Where the left column of `layout` ends, and so the views grid.
#[cfg(test)]
fn left_bottom(layout: &SheetLayout) -> Result<f32, SheetError> {
    let mut canvas = Canvas::new()?;
    Ok(Column::measure(&mut canvas, layout).grid_bottom())
}

/// The scale [`draw_vector_view`] fits `view` at on the page of `layout`: what the tests compare
/// with the scale the view was made for.
#[cfg(test)]
pub(in crate::cut_sheet) fn placed_scale(
    layout: &SheetLayout,
    view: &VectorView,
) -> Result<f32, SheetError> {
    Ok(fit_scale(
        view_cell(left_bottom(layout)?),
        view.width,
        view.height,
    ))
}

/// The 2 x 2 grid of the four views beside the left column, from the top margin to `bottom`:
/// its frame as one stroked rectangle, the two dividers, and each view fitted into its cell.
pub(super) fn draw_views(canvas: &mut Canvas, views: &[VectorView; 4], bottom: f32) {
    let (x, y) = (VIEWS_X, MARGIN);
    let (width, height) = (VIEWS_WIDTH, bottom - MARGIN);
    let (half_width, half_height) = view_cell(bottom);
    // The outer edges of the stroke fit the grid box. The drawings already
    // have their own inset and retain the cell geometry used for grid_scale.
    let inset = GRID / 2.0;
    canvas.frame(x + inset, y + inset, width - GRID, height - GRID, GRID);
    for (from, to) in [
        (
            (x + half_width, y + inset),
            (x + half_width, bottom - inset),
        ),
        (
            (x + inset, y + half_height),
            (x + width - inset, y + half_height),
        ),
    ] {
        canvas.line(from, to, GRID);
    }
    for (index, view) in views.iter().enumerate() {
        let column = (index % 2) as f32;
        let row = (index / 2) as f32;
        let cell = (
            column.mul_add(half_width, x),
            row.mul_add(half_height, y),
            half_width,
            half_height,
        );
        draw_vector_view(canvas, view, cell);
    }
}

/// The line pitch of a note that wraps onto further lines: 1.25 times its size.
pub(super) const NOTE_PITCH: f32 = NOTE_PT * 1.25;

/// The note under the views, wrapped across the content width, centred on the page: one line
/// per wrapped piece, each [`NOTE_PITCH`] below the one before. Returns the bottom of its last
/// line: `bottom` when there is no note.
pub(super) fn draw_unlabelled_note(
    canvas: &mut Canvas,
    views: &[VectorView; 4],
    bottom: f32,
) -> f32 {
    let Some(note) = unlabelled_note(views) else {
        return bottom;
    };
    let mut baseline = bottom + NOTE_PT + 2.0;
    let mut end = bottom;
    for line in wrap(canvas, &note, Font::Regular, NOTE_PT, CONTENT_WIDTH) {
        if baseline + 4.0 > BOTTOM {
            canvas.new_page();
            baseline = MARGIN + NOTE_PT + 2.0;
        }
        canvas.text_centred(Font::Regular, NOTE_PT, PAGE_WIDTH / 2.0, baseline, &line);
        end = baseline + 4.0;
        baseline += NOTE_PITCH;
    }
    end
}

/// `view` fitted into `cell` (`x`, `y`, width, height) with its aspect kept and a small inset:
/// its lines as vector paths (stroke widths scaled with the drawing), its labels and caption
/// as text in the font they were measured in. On a measuring canvas the paths are left out
/// and only the text is shown, to be recorded.
fn draw_vector_view(canvas: &mut Canvas, view: &VectorView, cell: (f32, f32, f32, f32)) {
    let (x, y, width, height) = cell;
    if view.width <= 0.0 || view.height <= 0.0 {
        return;
    }
    let scale = fit_scale((width, height), view.width, view.height);
    if scale <= 0.0 {
        return;
    }
    let left = view.width.mul_add(-scale, width).mul_add(0.5, x);
    let top = view.height.mul_add(-scale, height).mul_add(0.5, y);
    let map = |(px, py): (f32, f32)| (px.mul_add(scale, left), py.mul_add(scale, top));

    if let Some(stream) = canvas.stream() {
        stream.set_line_cap(LineCapStyle::RoundCap);
        // The leaders first, so every other line is drawn over them, as in the SVG.
        for weight in [
            LineWeight::Leader,
            LineWeight::Tick,
            LineWeight::Edge,
            LineWeight::Outline,
        ] {
            let mut any = false;
            for line in view.lines.iter().filter(|line| line.weight == weight) {
                if !any {
                    stream.set_line_width(view.stroke_width(weight) * scale);
                    any = true;
                }
                let (from, to) = (map(line.from), map(line.to));
                stream.move_to(from.0, Canvas::flip(from.1));
                stream.line_to(to.0, Canvas::flip(to.1));
            }
            if any {
                stream.stroke();
            }
        }
        stream.set_line_cap(LineCapStyle::ButtCap);
    }

    for label in view
        .labels
        .iter()
        .chain(std::iter::once(&view.caption_label))
    {
        // Exactly what was measured: the label's own weight and size, the pen starting half the
        // shaped advance left of the label's centre on the baseline.
        let size = label.size * scale;
        let (centre, middle) = map((label.x, label.y));
        canvas.text(
            Font::of_weight(label.weight),
            size,
            (-label.advance / 2.0).mul_add(scale, centre),
            label.baseline_drop.mul_add(scale, middle),
            &label.text,
        );
    }
}
