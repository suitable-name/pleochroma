//! The title and left-column rows. Fit each cell once, then split rows between
//! printed lines. Both PDF passes use those same lines and page boundaries.

use super::{
    BOTTOM, COMMENTS_HEADING, Canvas, Font, LEFT_WIDTH, LINE_BREAK, LINE_PITCH, MARGIN,
    MIN_PRINT_PT, ROW_BASELINE, ROW_PITCH, SheetLayout, THICK, THIN, TITLE_MAX_LINES,
    block_heading, fit_cell, wrap,
};
use std::ops::Range;

const CENTRE: f32 = MARGIN + LEFT_WIDTH / 2.0;
const RIGHT: f32 = MARGIN + LEFT_WIDTH;

/// The height of a title of `count` lines at `size` in the left column: its lines at 1.15
/// leading and 14 pt of room below them, and at least 41 pt for the thick rule.
fn title_block(size: f32, count: usize) -> f32 {
    let text_height = size * 1.15 * count as f32;
    (text_height + 14.0).max(41.0)
}

/// At most three lines. The complete title precedes the comments when cut.
struct Title {
    size: f32,
    lines: Vec<String>,
    cut: bool,
}

impl Title {
    fn fit(canvas: &mut Canvas, heading: &str, below_height: f32) -> Self {
        // Try to keep the whole column on page one. If even the smallest title
        // needs a continuation below it, give the title its normal room.
        let room = BOTTOM - MARGIN - THICK / 2.0 - below_height;
        let can_fit = room >= title_block(MIN_PRINT_PT, TITLE_MAX_LINES);
        for size in [18.0_f32, 14.0, 12.0, 10.0, 8.0] {
            let lines = wrap(canvas, heading, Font::Bold, size, LEFT_WIDTH);
            if lines.len() <= TITLE_MAX_LINES
                && (!can_fit || title_block(size, lines.len()) <= room)
            {
                return Self {
                    size,
                    lines,
                    cut: false,
                };
            }
        }
        let size = MIN_PRINT_PT;
        let mut lines = wrap(canvas, heading, Font::Bold, size, LEFT_WIDTH);
        let cut = lines.len() > TITLE_MAX_LINES;
        if cut {
            lines.truncate(TITLE_MAX_LINES);
            if let Some(last) = lines.last_mut() {
                while !last.is_empty()
                    && canvas.width(&format!("{last}…"), Font::Bold, size) > LEFT_WIDTH
                {
                    last.pop();
                }
                last.push('…');
            }
        }
        Self { size, lines, cut }
    }

    fn height(&self) -> f32 {
        title_block(self.size, self.lines.len())
    }

    fn draw(&self, canvas: &mut Canvas) {
        let leading = self.size * 1.15;
        let text_height = leading * self.lines.len() as f32;
        let block = self.height();
        let first = self
            .size
            .mul_add(0.85, (block - text_height).mul_add(0.5, MARGIN));
        for (index, line) in self.lines.iter().enumerate() {
            let baseline = (index as f32).mul_add(leading, first);
            canvas.text_centred(Font::Bold, self.size, CENTRE, baseline, line);
        }
        canvas.rule(MARGIN, RIGHT, MARGIN + block, THICK);
    }
}

/// The widest a left-column cell's text may be when it is centred on `centre` (a fraction of
/// the column's width): twice the distance to the nearer edge of its half, less a margin.
pub(super) fn cell_room(centre: f32) -> f32 {
    let half = if centre <= 0.5 {
        centre.min(0.5 - centre)
    } else {
        (centre - 0.5).min(1.0 - centre)
    };
    (2.0 * half).mul_add(LEFT_WIDTH, -4.0)
}

/// A cell may contain several explicit lines, each fitted independently.
struct Cell {
    x: f32,
    lines: Vec<(f32, String)>,
}

impl Cell {
    fn fit(canvas: &mut Canvas, text: &str, centre: f32, size: f32, room: f32) -> Self {
        let mut lines = Vec::new();
        for line in text.split(LINE_BREAK) {
            let fitted = fit_cell(
                canvas,
                line.trim_end_matches('\r'),
                Font::Regular,
                size,
                MIN_PRINT_PT,
                room,
            );
            for piece in fitted.lines {
                lines.push((fitted.size, piece));
            }
        }
        Self {
            x: centre.mul_add(LEFT_WIDTH, MARGIN),
            lines,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Subtitle,
    Byline,
    Data(&'static str),
}

impl Kind {
    fn height(self, count: usize) -> f32 {
        let first = match self {
            Self::Subtitle => 26.5 + THIN / 2.0,
            Self::Byline => 14.0,
            Self::Data(_) => ROW_PITCH,
        };
        ((count - 1) as f32).mul_add(LINE_PITCH, first)
    }
}

/// One row, as tall as its tallest cell.
struct Row {
    kind: Kind,
    cells: Vec<Cell>,
}

impl Row {
    fn data(
        canvas: &mut Canvas,
        heading: &'static str,
        size: f32,
        centres: &[f32],
        texts: &[&str],
    ) -> Self {
        let cells = texts
            .iter()
            .zip(centres)
            .map(|(text, &centre)| Cell::fit(canvas, text, centre, size, cell_room(centre)))
            .collect();
        Self {
            kind: Kind::Data(heading),
            cells,
        }
    }

    fn design(canvas: &mut Canvas, label: &str, value: &str) -> Self {
        Self::data(canvas, "Design Data", 10.0, &[0.25, 0.75], &[label, value])
    }

    fn count(&self) -> usize {
        self.cells
            .iter()
            .map(|cell| cell.lines.len())
            .max()
            .unwrap_or(1)
    }

    fn draw(&self, canvas: &mut Canvas, top: f32, lines: &Range<usize>) -> f32 {
        let baseline = top
            + match self.kind {
                Kind::Subtitle => 17.0,
                Kind::Byline => 10.5,
                Kind::Data(_) => ROW_BASELINE,
            };
        for cell in &self.cells {
            for (offset, i) in lines.clone().enumerate() {
                if let Some((size, text)) = cell.lines.get(i) {
                    let y = (offset as f32).mul_add(LINE_PITCH, baseline);
                    canvas.text_centred(Font::Regular, *size, cell.x, y, text);
                }
            }
        }
        let bottom = top + self.kind.height(lines.len());
        if self.kind == Kind::Subtitle {
            canvas.rule(MARGIN, RIGHT, bottom - THIN / 2.0, THIN);
        } else {
            canvas.line((CENTRE, top), (CENTRE, bottom), THIN);
        }
        bottom
    }
}

/// The template's rows in reading order, with the original cell widths and centres.
fn measure_rows(canvas: &mut Canvas, layout: &SheetLayout) -> Vec<Row> {
    let details = &layout.details;
    let mut rows = vec![
        Row {
            kind: Kind::Subtitle,
            cells: vec![Cell::fit(
                canvas,
                details.subtitle.trim(),
                0.5,
                11.0,
                LEFT_WIDTH - 8.0,
            )],
        },
        Row {
            kind: Kind::Byline,
            cells: vec![
                Cell::fit(
                    canvas,
                    details.author.trim(),
                    0.25,
                    11.0,
                    LEFT_WIDTH / 2.0 - 6.0,
                ),
                Cell::fit(
                    canvas,
                    details.date_text.trim(),
                    0.75,
                    11.0,
                    LEFT_WIDTH / 2.0 - 6.0,
                ),
            ],
        },
    ];
    for (label, facets, tier_label, tiers) in layout.facets.template_rows() {
        rows.push(Row::data(
            canvas,
            "Facet Data",
            8.0,
            &[0.17, 0.42, 0.69, 0.94],
            &[label, &facets, tier_label, &tiers],
        ));
    }
    let cells = layout.sizes.cells();
    for i in 0..3 {
        rows.push(Row::data(
            canvas,
            "Size Data",
            10.0,
            &[0.085, 0.335, 0.665, 0.915],
            &[cells[i].0, &cells[i].1, cells[i + 3].0, &cells[i + 3].1],
        ));
    }
    for (label, value) in &layout.design_data {
        rows.push(Row::design(canvas, label, value));
    }
    rows
}

/// A slice of a row on one page. All cells advance by the same line range,
/// so a short label is printed once even if its value spans several pages.
struct Part {
    row: usize,
    lines: Range<usize>,
    heading: Option<String>,
}

struct Page {
    top: f32,
    bottom: f32,
    parts: Vec<Part>,
}

impl Page {
    const fn new(top: f32) -> Self {
        Self {
            top,
            bottom: top,
            parts: Vec::new(),
        }
    }

    fn draw(&self, canvas: &mut Canvas, rows: &[Row]) {
        let mut y = self.top;
        for part in &self.parts {
            if let Some(heading) = &part.heading {
                y = block_heading(canvas, heading, MARGIN, LEFT_WIDTH, y);
            }
            y = rows[part.row].draw(canvas, y, &part.lines);
        }
    }
}

/// A fitted title and all rows, with the breaks that also determine the views' scale.
pub(super) struct Column {
    title: Title,
    rows: Vec<Row>,
    pages: Vec<Page>,
}

impl Column {
    pub(super) fn measure(canvas: &mut Canvas, layout: &SheetLayout) -> Self {
        let rows = measure_rows(canvas, layout);
        let height: f32 = rows.iter().map(|row| row.kind.height(row.count())).sum();
        let title = Title::fit(
            canvas,
            layout.heading(),
            3.0_f32.mul_add(COMMENTS_HEADING, height),
        );
        let mut page = Page::new(MARGIN + title.height() + THICK / 2.0);
        let mut pages = Vec::new();
        let mut previous = None;
        for (index, row) in rows.iter().enumerate() {
            let kind = row.kind;
            let total = row.count();
            let mut start = 0;
            while start < total {
                let heading = match kind {
                    Kind::Data(name) if previous != Some(kind) => Some(name.to_string()),
                    Kind::Data(name) if page.parts.is_empty() => {
                        Some(format!("{name} (continued)"))
                    }
                    _ => None,
                };
                let top = if heading.is_some() {
                    page.bottom + COMMENTS_HEADING
                } else {
                    page.bottom
                };
                // A heading always has room for at least one printed line.
                let mut end = start;
                while end < total && top + kind.height(end + 1 - start) <= BOTTOM {
                    end += 1;
                }
                if end > start {
                    page.parts.push(Part {
                        row: index,
                        lines: start..end,
                        heading,
                    });
                    page.bottom = top + kind.height(end - start);
                    start = end;
                    previous = Some(kind);
                }
                if start < total {
                    pages.push(page);
                    page = Page::new(MARGIN);
                }
            }
        }
        pages.push(page);
        Self { title, rows, pages }
    }

    pub(super) fn grid_bottom(&self) -> f32 {
        self.pages[0].bottom
    }

    pub(super) const fn title_cut(&self) -> bool {
        self.title.cut
    }

    pub(super) fn draw_first(&self, canvas: &mut Canvas) {
        self.title.draw(canvas);
        self.pages[0].draw(canvas, &self.rows);
    }

    /// The flow below the views resumes at the end of the last metadata page.
    pub(super) fn draw_continuations(&self, canvas: &mut Canvas) -> f32 {
        let mut bottom = self.grid_bottom();
        for page in &self.pages[1..] {
            canvas.new_page();
            page.draw(canvas, &self.rows);
            bottom = page.bottom;
        }
        bottom
    }
}

/// A single design row without the surrounding template.
#[cfg(test)]
pub(super) fn draw_design_row(canvas: &mut Canvas, top: f32, label: &str, value: &str) -> f32 {
    let row = Row::design(canvas, label, value);
    row.draw(canvas, top, &(0..row.count()))
}
