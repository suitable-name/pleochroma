//! The Pavilion and Crown sections of the PDF sheet: each tier's row measured into its
//! columns, drawn on its band, and continued on a new page under the heading and "(continued)"
//! when it does not fit. A tier taller than a whole page breaks between its own text lines.

use super::{
    ANGLE_RIGHT, BOTTOM, CODE_CENTRE, CODE_WIDTH, CONTENT_WIDTH, Canvas, Font, HEADING_HEIGHT,
    INDEX_LEFT, INDEX_WIDTH, INSTRUCTION_LEFT, INSTRUCTION_WIDTH, LINE_PITCH, MARGIN,
    MIN_INDEX_FONT, MIN_PRINT_PT, ROW_BASELINE, ROW_FONT, ROW_PITCH, THICK, fit_cell, wrap,
};
use crate::cut_sheet::SectionLine;
use std::ops::Range;

/// One section line, measured: its columns' text and the size each is set at.
struct MeasuredLine<'a> {
    line: &'a SectionLine,
    code_size: f32,
    code: Vec<String>,
    index_size: f32,
    indices: Vec<String>,
    instruction: Vec<String>,
}

/// The height of `count` text lines of a row (at least one): one row pitch and a line pitch
/// for each further line.
fn lines_height(count: usize) -> f32 {
    ((count.max(1) - 1) as f32).mul_add(LINE_PITCH, ROW_PITCH)
}

impl MeasuredLine<'_> {
    /// The number of text lines the row takes: the most of its code, index and instruction
    /// columns, and at least one.
    fn line_count(&self) -> usize {
        self.code
            .len()
            .max(self.indices.len())
            .max(self.instruction.len())
            .max(1)
    }

    /// The row's height: one row pitch, plus a line pitch for every text line beyond its first.
    fn height(&self) -> f32 {
        lines_height(self.line_count())
    }
}

/// The height of a tier's lines together.
fn group_height(group: &[MeasuredLine<'_>]) -> f32 {
    group.iter().map(MeasuredLine::height).sum()
}

/// `line` measured for the section's columns: the code fitted to its column down to
/// [`MIN_PRINT_PT`], the index list fitted down to [`MIN_INDEX_FONT`] and then wrapped, the
/// instruction wrapped at [`ROW_FONT`].
fn measure<'a>(canvas: &mut Canvas, line: &'a SectionLine) -> MeasuredLine<'a> {
    let code = fit_cell(
        canvas,
        &line.code,
        Font::Regular,
        ROW_FONT,
        MIN_PRINT_PT,
        CODE_WIDTH,
    );
    let indices = fit_cell(
        canvas,
        &line.indices,
        Font::Regular,
        ROW_FONT,
        MIN_INDEX_FONT,
        INDEX_WIDTH,
    );
    MeasuredLine {
        line,
        code_size: code.size,
        code: code.lines,
        index_size: indices.size,
        indices: indices.lines,
        instruction: wrap(
            canvas,
            &line.instruction,
            Font::Regular,
            ROW_FONT,
            INSTRUCTION_WIDTH,
        ),
    }
}

/// `line` measured for the section's columns; returns the index column's size and the lines
/// it prints on, for the tests of the fit.
#[cfg(test)]
pub(super) fn measured_indices(canvas: &mut Canvas, line: &SectionLine) -> (f32, Vec<String>) {
    let measured = measure(canvas, line);
    (measured.index_size, measured.indices)
}

/// Text lines `lines` of one measured row, their first line's top at `top`: the band (when
/// shaded), the angle on the first line, and every column's own lines of the range. Returns
/// the row's bottom after the lines drawn.
fn draw_row_lines(
    canvas: &mut Canvas,
    row: &MeasuredLine<'_>,
    top: f32,
    lines: Range<usize>,
) -> f32 {
    let height = lines_height(lines.len());
    if row.line.shaded {
        canvas.shade(MARGIN, top, CONTENT_WIDTH, height);
    }
    let baseline = top + ROW_BASELINE;
    if lines.start == 0 {
        canvas.text_right(
            Font::Regular,
            ROW_FONT,
            MARGIN + ANGLE_RIGHT,
            baseline,
            &row.line.angle,
        );
    }
    for (offset, index) in lines.enumerate() {
        let at = (offset as f32).mul_add(LINE_PITCH, baseline);
        if let Some(text) = row.code.get(index) {
            canvas.text_centred(Font::Regular, row.code_size, MARGIN + CODE_CENTRE, at, text);
        }
        if let Some(text) = row.indices.get(index) {
            canvas.text(Font::Regular, row.index_size, MARGIN + INDEX_LEFT, at, text);
        }
        if let Some(text) = row.instruction.get(index) {
            canvas.text(Font::Regular, ROW_FONT, MARGIN + INSTRUCTION_LEFT, at, text);
        }
    }
    top + height
}

/// A section's heading at `y` (24 pt bold with a short thick underline). Returns the top of
/// its first row.
pub(super) fn section_heading(canvas: &mut Canvas, heading: &str, y: f32) -> f32 {
    const SIZE: f32 = 24.0;
    let baseline = y + 38.0;
    canvas.text(Font::Bold, SIZE, MARGIN + 9.0, baseline, heading);
    let underline = (canvas.width(heading, Font::Bold, SIZE) + 18.0).max(77.0);
    let rule = baseline + 8.5;
    canvas.rule(MARGIN, MARGIN + underline, rule, THICK);
    rule + THICK / 2.0
}

/// Draws `group` when its rows together are taller than a fresh page: the text lines that fit
/// above `BOTTOM` are drawn, and a new page with the continued heading starts until every line
/// of every row is drawn. Returns the bottom of the last line drawn.
fn draw_tall_group(
    canvas: &mut Canvas,
    heading: &str,
    group: &[MeasuredLine<'_>],
    mut top: f32,
) -> f32 {
    let continued = format!("{heading} (continued)");
    for row in group {
        let total = row.line_count();
        let mut drawn = 0;
        while drawn < total {
            let room = BOTTOM - top;
            let mut fit = 0;
            while fit < total - drawn && lines_height(fit + 1) <= room {
                fit += 1;
            }
            if fit == 0 {
                canvas.new_page();
                top = section_heading(canvas, &continued, MARGIN);
                continue;
            }
            top = draw_row_lines(canvas, row, top, drawn..drawn + fit);
            drawn += fit;
            if drawn < total {
                canvas.new_page();
                top = section_heading(canvas, &continued, MARGIN);
            }
        }
    }
    top
}

/// One section (`Pavilion` or `Crown`) from `y`: its heading, then its lines one tier at a time
/// (a concave tier's facet and tool lines together), continuing on a new page with the heading
/// and "(continued)" when a tier does not fit. The heading keeps with its first tier, or with
/// one text line of a tier taller than a whole page; such a tier breaks between its own text
/// lines under the heading and the continued heading. Returns where the next block starts;
/// nothing is drawn for a section with no lines.
pub(super) fn draw_section(
    canvas: &mut Canvas,
    heading: &str,
    lines: &[SectionLine],
    y: f32,
) -> f32 {
    if lines.is_empty() {
        return y;
    }
    // One group per tier: a flat tier's line, or a concave tier's facet line and tool line.
    let mut groups: Vec<Vec<MeasuredLine<'_>>> = Vec::new();
    for line in lines {
        let measured = measure(canvas, line);
        if line.tool
            && let Some(group) = groups.last_mut()
        {
            group.push(measured);
        } else {
            groups.push(vec![measured]);
        }
    }

    // The heading never stands alone at the foot of a page. A first tier that fits on a page
    // moves to the next page whole with its heading; only a tier taller than a whole page
    // needs no more than the heading and its first text line on this page. A heading already
    // at the top of a page starts no further page.
    let mut y = y;
    let first = groups.first().map_or(ROW_PITCH, |group| {
        let height = group_height(group);
        if MARGIN + HEADING_HEIGHT + height <= BOTTOM {
            height
        } else {
            ROW_PITCH
        }
    });
    if y > MARGIN && y + HEADING_HEIGHT + first > BOTTOM {
        canvas.new_page();
        y = MARGIN;
    }
    let mut top = section_heading(canvas, heading, y);
    for group in &groups {
        let height = group_height(group);
        if top + height > BOTTOM {
            if MARGIN + HEADING_HEIGHT + height <= BOTTOM {
                canvas.new_page();
                top = section_heading(canvas, &format!("{heading} (continued)"), MARGIN);
            } else {
                top = draw_tall_group(canvas, heading, group, top);
                continue;
            }
        }
        for row in group {
            top = draw_row_lines(canvas, row, top, 0..row.line_count());
        }
    }
    top
}
