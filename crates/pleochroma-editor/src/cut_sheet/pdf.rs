//! The cutting instructions as a PDF: the official template, drawn with `pdf-writer` on US
//! Letter pages.
//!
//! The page is the HTML sheet's main part ([`super::html`]) block for block, from the same
//! [`SheetLayout`]:
//!
//! - the left column (37 % of the width): title, thick rule, subtitle, thin rule, Author |
//!   Month and year, Facet Data, Size Data and Design Data;
//! - the 2 x 2 grid of the four views beside it (58 %), as tall as the left column, each view
//!   the vector paths of its [`VectorView`] fitted into its cell with its aspect kept;
//! - Comments, centred across the page;
//! - the Pavilion and the Crown section: a 24 pt heading with a short thick underline, then the
//!   tier lines on alternating grey (`#d9d9d9`) bands, the shading a filled rectangle.
//!
//! Text is Noto Sans Regular and Bold from `pleochroma-text`, embedded as subsets of the glyphs
//! the sheet shows ([`embed`]), so a name in any script the font covers prints as itself and the
//! text of the sheet can still be searched and copied. One typesetter lays the sheet out: a
//! measuring canvas, which writes no operators, records every glyph the first pass shows
//! ([`super::pdf_font`]), the subsets are cut from them, and the sheet is written once with the
//! ids they give, shaping no text the measuring pass did not. A character the font lacks prints
//! the font's missing-glyph box. The run carries its original text as `ActualText` for copying
//! and searching, and [`super::SheetPdf`] reports the affected characters.
//!
//! Every text cell is shrunk to fit its width down to the print minimum (6 pt), then
//! wrapped at the print minimum; a unit wider than its cell is broken between characters, so
//! nothing is drawn below the print minimum or outside its cell. When the Pavilion or Crown
//! lines do not fit on the first page they continue on further pages, each starting with the
//! section's heading and "(continued)". A concave tier's facet and tool lines stay on one page
//! when they fit; a tier taller than a page continues on the next page between its text lines.
//! The title takes at most three lines. A longer title ends with "…" and appears in full
//! under Comments. Other metadata can continue across pages between any two printed lines.
//! The four views stay beside the first page's rows.
//!
//! The output is deterministic: no date, no document ID, uncompressed streams.

use super::{
    error::SheetError,
    layout::{LINE_BREAK, SheetLayout},
    pdf_font::{Embedded, Font, Typesetter},
};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref};
use pleochroma_solid::diagram2d::{MIN_PRINT_PT, VectorView};
use pleochroma_text::CacheStats;

mod column;
mod embed;
mod section;
#[cfg(test)]
pub(super) mod test_reader;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_font;
mod text;
mod views;
use column::Column;
#[cfg(test)]
use column::{cell_room, draw_design_row};
use section::draw_section;
#[cfg(test)]
use section::{measured_indices, section_heading};
#[cfg(test)]
use text::{break_units, shrink_to_fit};
use text::{fit_cell, wrap};
#[cfg(test)]
pub(super) use views::placed_scale;
#[cfg(test)]
pub(super) use views::view_scale;
use views::{draw_unlabelled_note, draw_views, grid_scale};

/// US Letter, portrait, in points.
const PAGE_WIDTH: f32 = 612.0;
/// See [`PAGE_WIDTH`].
const PAGE_HEIGHT: f32 = 792.0;
/// The page margin on every side: 0.4 in.
const MARGIN: f32 = 28.8;
/// Both margins together. Its own constant so that [`CONTENT_WIDTH`] is one subtraction of a
/// rounded value: the layout does not move in the last bit (a fused multiply-subtract would).
const MARGINS: f32 = 2.0 * MARGIN;
/// The width between the margins.
pub(super) const CONTENT_WIDTH: f32 = PAGE_WIDTH - MARGINS;
/// The lowest a line may reach before the next page starts.
const BOTTOM: f32 = PAGE_HEIGHT - MARGIN;
/// The left column's width: 37 % of the content width.
const LEFT_WIDTH: f32 = 0.37 * CONTENT_WIDTH;
/// The distance of the views grid's left edge from the left margin: 42 % of the content width.
const VIEWS_OFFSET: f32 = 0.42 * CONTENT_WIDTH;
/// The views grid's left edge: the left column, then a 5 % gap.
const VIEWS_X: f32 = MARGIN + VIEWS_OFFSET;
/// The views grid's width: 58 % of the content width.
const VIEWS_WIDTH: f32 = 0.58 * CONTENT_WIDTH;
/// A thick rule (under the title and every block heading, the section underline).
const THICK: f32 = 2.5;
/// A thin rule (under the subtitle, the vertical rules of the data blocks).
const THIN: f32 = 1.0;
/// The views grid's lines.
const GRID: f32 = 1.2;
/// The height of one row of a data block or a section.
const ROW_PITCH: f32 = 13.9;
/// The extra height of every further text line of a wrapped section row.
const LINE_PITCH: f32 = 11.5;
/// Where a single-line row's baseline sits below the row's top.
const ROW_BASELINE: f32 = 10.4;
/// A shaded band's grey (`#d9d9d9`).
const SHADE: f32 = 217.0 / 255.0;
/// The font size of a section row.
const ROW_FONT: f32 = 10.0;
/// The smallest size an index list is shrunk to before it wraps.
const MIN_INDEX_FONT: f32 = 8.0;
/// The most lines the title may take, even at the print minimum.
const TITLE_MAX_LINES: usize = 3;
/// The height a section heading adds from its `y` to the top of the first row: 38.0 (the
/// heading's baseline) + 8.5 (the underline below it) + [`THICK`] / 2.
const HEADING_HEIGHT: f32 = 47.75;
/// The height a block heading adds from its `y` to the top of the block's first row: 22.0 (the
/// heading's baseline) + 5.0 (the rule below it) + [`THICK`] / 2.
const COMMENTS_HEADING: f32 = 28.25;
/// A section row's code column: its centre, from the left margin.
const CODE_CENTRE: f32 = 15.8;
/// The code column's width.
const CODE_WIDTH: f32 = 31.0;
/// The angle column's right edge, from the left margin.
const ANGLE_RIGHT: f32 = 68.5;
/// The index column's left edge, from the left margin.
const INDEX_LEFT: f32 = 78.4;
/// The instruction column's left edge, from the left margin: 51.7 % of the content width.
const INSTRUCTION_LEFT: f32 = 0.517 * CONTENT_WIDTH;
/// The index column's width, a small gap before the instruction column.
const INDEX_WIDTH: f32 = INSTRUCTION_LEFT - INDEX_LEFT - 6.0;
/// The instruction column's width.
const INSTRUCTION_WIDTH: f32 = CONTENT_WIDTH - INSTRUCTION_LEFT - 4.0;

/// The PDF of `layout` with the four line drawings `views_at` makes for the scale the page
/// places them at (in the template's grid order), measured and written with `typesetter`.
///
/// One typesetter fits the metadata and records every glyph on a measuring canvas.
/// The first page's rows determine the scale passed to `views_at`. The writing canvas
/// uses the same page breaks and the recorded glyph subsets, shaping nothing the
/// measuring pass did not. The bytes are a complete PDF 1.7 file.
/// Returns the bytes and the typesetter that holds the subsets and the missing characters.
///
/// # Errors
///
/// [`SheetError::Font`] when a compiled-in font cannot be opened or cut into a subset, or when
/// a glyph of the writing pass was not shown in the measuring pass; the error `views_at`
/// gives when the views cannot be drawn.
pub(super) fn sheet_pdf(
    layout: &SheetLayout,
    views_at: impl FnOnce(f32) -> Result<[VectorView; 4], SheetError>,
    typesetter: Typesetter,
) -> Result<(Vec<u8>, Typesetter), SheetError> {
    let (bytes, typesetter, _) = compose_sheet(layout, views_at, typesetter)?;
    Ok((bytes, typesetter))
}

/// [`sheet_pdf`] that also returns the typesetter's stats after the measuring pass, before
/// the subsets were cut: the tests check that the writing pass shapes no run of its own.
///
/// # Errors
///
/// See [`sheet_pdf`].
#[cfg(test)]
pub(super) fn sheet_pdf_measured(
    layout: &SheetLayout,
    views_at: impl FnOnce(f32) -> Result<[VectorView; 4], SheetError>,
    typesetter: Typesetter,
) -> Result<(Vec<u8>, Typesetter, CacheStats), SheetError> {
    compose_sheet(layout, views_at, typesetter)
}

/// The page contents of the sheet, one [`Content`] per page, text as glyph ids of the subsets.
///
/// # Errors
///
/// See [`sheet_pdf`].
#[cfg(test)]
pub(super) fn sheet_pages(
    layout: &SheetLayout,
    views: &[VectorView; 4],
) -> Result<Vec<Content>, SheetError> {
    let mut measure = Canvas::measuring(Typesetter::new()?);
    let column = Column::measure(&mut measure, layout);
    draw_sheet(&mut measure, layout, views, &column);
    let typesetter = measure.into_typesetter()?;
    let mut canvas = Canvas::with(typesetter.embed()?);
    draw_sheet(&mut canvas, layout, views, &column);
    Ok(canvas.into_parts()?.0)
}

/// The sheet measured once on `typesetter` and written once from it: the PDF bytes, the
/// typesetter that holds the subsets and the stats it had after the measuring pass.
///
/// # Errors
///
/// See [`sheet_pdf`].
fn compose_sheet(
    layout: &SheetLayout,
    views_at: impl FnOnce(f32) -> Result<[VectorView; 4], SheetError>,
    typesetter: Typesetter,
) -> Result<(Vec<u8>, Typesetter, CacheStats), SheetError> {
    let mut measure = Canvas::measuring(typesetter);
    let column = Column::measure(&mut measure, layout);
    let views = views_at(grid_scale(column.grid_bottom()))?;
    draw_sheet(&mut measure, layout, &views, &column);
    let typesetter = measure.into_typesetter()?;
    let measured = typesetter.stats();
    let mut canvas = Canvas::with(typesetter.embed()?);
    draw_sheet(&mut canvas, layout, &views, &column);
    let (pages, typesetter) = canvas.into_parts()?;
    let embedded = typesetter
        .embedded()
        .ok_or_else(|| SheetError::Font("the sheet's fonts were not cut".to_string()))?;
    Ok((write_pdf(pages, embedded), typesetter, measured))
}

/// Keep the grid on the first page. After the last metadata row, leave room for
/// the views' note before starting the comments and cutting instructions.
fn draw_sheet(canvas: &mut Canvas, layout: &SheetLayout, views: &[VectorView; 4], column: &Column) {
    column.draw_first(canvas);
    draw_views(canvas, views, column.grid_bottom());
    let bottom = column.draw_continuations(canvas);
    let note_bottom = draw_unlabelled_note(canvas, views, bottom);
    let mut comments = layout.details.comments.clone();
    if column.title_cut() {
        let heading = layout.heading();
        comments.insert(0, format!("Title: {heading}"));
    }
    let mut y = draw_comments(canvas, &comments, note_bottom);
    y = draw_section(canvas, "Pavilion", &layout.pavilion_lines(), y);
    draw_section(canvas, "Crown", &layout.crown_lines(), y);
}

/// The file around `pages`: catalog, page tree, the two embedded fonts, one page and one content
/// stream per page.
fn write_pdf(pages: Vec<Content>, embedded: &Embedded) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let tree_id = Ref::new(2);
    let ids: Vec<(Ref, Ref)> = (0..pages.len())
        .map(|index| {
            let first = i32::try_from(index)
                .unwrap_or(i32::MAX / 4)
                .saturating_mul(2)
                .saturating_add(embed::FIRST_PAGE_REF);
            (Ref::new(first), Ref::new(first + 1))
        })
        .collect();

    pdf.catalog(catalog_id).pages(tree_id);
    pdf.pages(tree_id)
        .kids(ids.iter().map(|&(page, _)| page))
        .count(i32::try_from(ids.len()).unwrap_or(i32::MAX));
    embed::write_fonts(&mut pdf, embedded);
    for (content, &(page_id, content_id)) in pages.into_iter().zip(&ids) {
        let mut page = pdf.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, PAGE_WIDTH, PAGE_HEIGHT));
        page.parent(tree_id);
        page.contents(content_id);
        page.resources()
            .fonts()
            .pair(
                Name(Font::Regular.resource()),
                embed::font_ref(Font::Regular),
            )
            .pair(Name(Font::Bold.resource()), embed::font_ref(Font::Bold));
        page.finish();
        let bytes = content.finish();
        pdf.stream(content_id, &bytes).finish();
    }
    pdf.finish()
}

/// The pages being drawn. Every coordinate is in points from the page's top-left corner, `y`
/// down, as the template is measured; [`Canvas::flip`] turns it into PDF space. A measuring
/// canvas records the glyphs and positions of the text and writes no operators; a writing
/// canvas writes the page content streams.
struct Canvas {
    /// The finished pages.
    done: Vec<Content>,
    /// The page being drawn.
    content: Content,
    /// Measures the text and writes it.
    typesetter: Typesetter,
    /// The first text the typesetter refused to write; the drawing goes on and
    /// [`Canvas::into_parts`] reports it.
    error: Option<SheetError>,
    /// Whether operators are written: `false` on a measuring canvas, which writes none.
    writes: bool,
}

impl Canvas {
    /// A writing canvas with a fresh typesetter: the first pass of a drawing measured on a
    /// canvas of its own.
    #[cfg(test)]
    fn new() -> Result<Self, SheetError> {
        Ok(Self::with(Typesetter::new()?))
    }

    /// A measuring canvas with `typesetter`: it records the glyphs the text shows and the
    /// positions they are set at, and writes no operators.
    fn measuring(typesetter: Typesetter) -> Self {
        Self::with_typesetter(typesetter, false)
    }

    /// A canvas that writes with `typesetter`, whose subsets are cut ([`Typesetter::embed`]).
    fn with(typesetter: Typesetter) -> Self {
        Self::with_typesetter(typesetter, true)
    }

    /// A canvas with `typesetter` that writes operators when `writes` is set.
    fn with_typesetter(typesetter: Typesetter, writes: bool) -> Self {
        Self {
            done: Vec::new(),
            content: Content::new(),
            typesetter,
            error: None,
            writes,
        }
    }

    /// The typesetter of a measuring canvas, after the measuring pass.
    ///
    /// # Errors
    ///
    /// The first error of [`Typesetter::show`]: a sheet with a text missing is not returned.
    fn into_typesetter(self) -> Result<Typesetter, SheetError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        Ok(self.typesetter)
    }

    /// The page's content stream being written, or `None` on a measuring canvas, which writes
    /// no operators.
    const fn stream(&mut self) -> Option<&mut Content> {
        if self.writes {
            Some(&mut self.content)
        } else {
            None
        }
    }

    /// Every page, the one being drawn last, and the typesetter.
    ///
    /// # Errors
    ///
    /// The first error of [`Typesetter::show`]: a sheet with a text missing is not returned.
    fn into_parts(self) -> Result<(Vec<Content>, Typesetter), SheetError> {
        let Self {
            mut done,
            content,
            typesetter,
            error,
            ..
        } = self;
        if let Some(error) = error {
            return Err(error);
        }
        done.push(content);
        Ok((done, typesetter))
    }

    /// The width of `text` in `font` at `size` points.
    fn width(&mut self, text: &str, font: Font, size: f32) -> f32 {
        self.typesetter.width(text, font, size)
    }

    /// Starts a new page; a measuring canvas writes no operator and starts none.
    fn new_page(&mut self) {
        if self.writes {
            let page = std::mem::replace(&mut self.content, Content::new());
            self.done.push(page);
        }
    }

    /// A top-down `y` as PDF's bottom-up one.
    const fn flip(y: f32) -> f32 {
        PAGE_HEIGHT - y
    }

    /// `text` in `font` at `size` points, its baseline starting at `(x, baseline)`.
    fn text(&mut self, font: Font, size: f32, x: f32, baseline: f32, text: &str) {
        let at = (x, Self::flip(baseline));
        if let Err(error) = self
            .typesetter
            .show(&mut self.content, font, size, at, text)
        {
            self.error.get_or_insert(error);
        }
    }

    /// `text` centred on `centre`.
    fn text_centred(&mut self, font: Font, size: f32, centre: f32, baseline: f32, text: &str) {
        let width = self.width(text, font, size);
        self.text(font, size, centre - width / 2.0, baseline, text);
    }

    /// `text` ending at `right`.
    fn text_right(&mut self, font: Font, size: f32, right: f32, baseline: f32, text: &str) {
        let width = self.width(text, font, size);
        self.text(font, size, right - width, baseline, text);
    }

    /// A straight line from `from` to `to`, `width` points wide.
    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32) {
        let Some(stream) = self.stream() else {
            return;
        };
        stream.set_line_width(width);
        stream.move_to(from.0, Self::flip(from.1));
        stream.line_to(to.0, Self::flip(to.1));
        stream.stroke();
    }

    /// A horizontal rule from `x0` to `x1` centred on `y`.
    fn rule(&mut self, x0: f32, x1: f32, y: f32, width: f32) {
        self.line((x0, y), (x1, y), width);
    }

    /// A rectangle with its top-left corner at `(x, y)`, `width` wide and `height` tall,
    /// stroked as one closed path `line` points wide.
    fn frame(&mut self, x: f32, y: f32, width: f32, height: f32, line: f32) {
        let Some(stream) = self.stream() else {
            return;
        };
        stream.set_line_width(line);
        stream.rect(x, Self::flip(y + height), width, height);
        stream.stroke();
    }

    /// A grey rectangle with its top-left corner at `(x, y)`.
    fn shade(&mut self, x: f32, y: f32, width: f32, height: f32) {
        let Some(stream) = self.stream() else {
            return;
        };
        stream.set_fill_gray(SHADE);
        stream.rect(x, Self::flip(y + height), width, height);
        stream.fill_nonzero();
        stream.set_fill_gray(0.0);
    }
}

/// A block heading of the left column (`Facet Data`): bold 12 pt, centred over `width` from
/// `x0`, with a thick rule under it. Returns the top of the block's first row.
fn block_heading(canvas: &mut Canvas, heading: &str, x0: f32, width: f32, y: f32) -> f32 {
    let baseline = y + 22.0;
    canvas.text_centred(Font::Bold, 12.0, x0 + width / 2.0, baseline, heading);
    let rule = baseline + 5.0;
    canvas.rule(x0, x0 + width, rule, THICK);
    y + COMMENTS_HEADING
}

/// Comments: the heading over the left column's width, then every comment line wrapped and
/// centred across the page. The heading keeps with the first comment line: when it would
/// stand at the foot of a page without it, a new page starts first (unless the heading already
/// stands at the top of one). Returns where the next block starts; nothing is drawn without
/// comments.
fn draw_comments(canvas: &mut Canvas, comments: &[String], mut y: f32) -> f32 {
    const SIZE: f32 = 9.0;
    const PITCH: f32 = 10.8;
    // Leave room for descenders below the last baseline on a page.
    const LIMIT: f32 = BOTTOM - 1.0;
    if comments.is_empty() {
        return y;
    }
    if y > MARGIN && y + COMMENTS_HEADING + PITCH > LIMIT {
        canvas.new_page();
        y = MARGIN;
    }
    y = block_heading(canvas, "Comments", MARGIN, LEFT_WIDTH, y);
    for comment in comments {
        for line in wrap(canvas, comment, Font::Regular, SIZE, CONTENT_WIDTH) {
            if y + PITCH > LIMIT {
                canvas.new_page();
                y = MARGIN;
            }
            canvas.text_centred(Font::Regular, SIZE, PAGE_WIDTH / 2.0, y + 9.0, &line);
            y += PITCH;
        }
    }
    y
}
