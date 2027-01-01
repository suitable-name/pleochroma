//! The text of the pictures: the size table and the [`Typesetter`] that shapes, measures and
//! draws it.
//!
//! Every text the Solid raster and the 2D diagram draw (facet labels, tooth numbers, panel
//! captions, the orientation marker) goes through here and through `pleochroma-text`, so a
//! name with umlauts or Cyrillic letters has glyphs, and measuring and drawing use the same
//! shaped run.
//!
//! # The size table
//!
//! A text has a [`TextRole`]; each role has one size in logical pixels
//! ([`TextRole::logical_size`]). The size in the picture is that value times the display scale
//! factor of the frame ([`size_px`]), and never so small that a capital letter is under
//! [`MIN_CAP_HEIGHT_PX`] device pixels high. A text that does not fit at its size follows the
//! placement rules of its picture (a leader, or no label); it is never drawn smaller.

use crate::stroke::{ceil_to_i32, round_to_i32};
use pleochroma_text::{CacheStats, Canvas, Clip, DrawReport, TextRenderer};
pub use pleochroma_text::{Rect, Run, TextError, Weight};
use std::{fmt, sync::Arc};

/// The smallest cap height, in device pixels, any text of a picture is drawn with.
pub const MIN_CAP_HEIGHT_PX: f32 = 7.0;

/// The largest display scale factor a size is computed for; a larger one counts as this.
pub const MAX_DISPLAY_SCALE: f32 = 16.0;

/// The size at which the proportions of the font are read.
const PROBE_SIZE: f32 = 1000.0;

/// What a text in a picture is for. Each role has one size and one weight in the table
/// ([`Self::logical_size`], [`Self::weight`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextRole {
    /// A facet's name drawn directly on the facet.
    FacetLabel,
    /// A facet's name at the end of a leader line.
    LeaderLabel,
    /// A tooth number at a long tick of the index wheel.
    ToothNumber,
    /// The caption under a diagram panel.
    PanelCaption,
    /// The number at the tip of the orientation marker's reference line.
    MarkerTip,
    /// The `CROWN` / `PAVILION` caption of the orientation marker.
    SideCaption,
}

impl TextRole {
    /// Every role, in table order.
    pub const ALL: [Self; 6] = [
        Self::FacetLabel,
        Self::LeaderLabel,
        Self::ToothNumber,
        Self::PanelCaption,
        Self::MarkerTip,
        Self::SideCaption,
    ];

    /// The size (the em) of the role in logical pixels, before the display scale factor.
    ///
    /// The labels and tooth numbers are 11 px: capitals 7.9 px high, the smallest size that
    /// keeps a three-character tier code legible on a facet at scale factor 1. The panel
    /// caption and the side caption are 13 px (9.3 px capitals), so they read as titles next
    /// to the labels. The marker tip is a single number at the end of a thin line and is 14 px
    /// (10 px capitals) to stay legible at video resolution.
    #[must_use]
    pub const fn logical_size(self) -> f32 {
        match self {
            Self::FacetLabel | Self::LeaderLabel | Self::ToothNumber => 11.0,
            Self::PanelCaption | Self::SideCaption => 13.0,
            Self::MarkerTip => 14.0,
        }
    }

    /// The weight of the role: the names and captions are bold, which keeps thin strokes from
    /// vanishing on a shaded facet; the tooth numbers are regular, as they sit on the dark
    /// background beside thin ticks.
    #[must_use]
    pub const fn weight(self) -> Weight {
        match self {
            Self::ToothNumber => Weight::Regular,
            Self::FacetLabel
            | Self::LeaderLabel
            | Self::PanelCaption
            | Self::MarkerTip
            | Self::SideCaption => Weight::Bold,
        }
    }
}

/// The proportions of the family, as fractions of the em.
///
/// Read from the fonts by
/// [`Typesetter::new`] and kept in the typesetter ([`Typesetter::metrics`]). Every size and
/// height of the table is worked out from them, so the numbers always are the ones of the font
/// that draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextMetrics {
    /// The height of the capital letters (the smaller of the two weights).
    cap_height: f32,
    /// The depth of the font below the baseline (the larger of the two weights).
    descent: f32,
}

impl TextMetrics {
    /// Reads the proportions from a shaped capital in both weights of `renderer`.
    ///
    /// # Errors
    ///
    /// [`TextError::Font`] when a weight has no capital `H` or states no height for it.
    pub fn read(renderer: &mut TextRenderer) -> Result<Self, TextError> {
        let mut cap_height = f32::MAX;
        let mut descent = 0.0_f32;
        for weight in Weight::ALL {
            let run = renderer.shape("H", weight, PROBE_SIZE);
            if run.is_empty() {
                return Err(TextError::Font(format!(
                    "{weight:?}: the font has no capital H to read its proportions from"
                )));
            }
            cap_height = cap_height.min(run.cap_height / PROBE_SIZE);
            descent = descent.max(run.descent / PROBE_SIZE);
        }
        if cap_height > 0.0 {
            Ok(Self {
                cap_height,
                descent,
            })
        } else {
            Err(TextError::Font(
                "the font states no height for its capital letters".to_string(),
            ))
        }
    }

    /// The height of a capital letter as a fraction of the size (the em), the smaller of the
    /// two weights: a text drawn at size `s` has capitals at least `s *` this high.
    #[must_use]
    pub const fn cap_height_ratio(self) -> f32 {
        self.cap_height
    }

    /// The depth of the font below the baseline as a fraction of the size, the larger of the
    /// two weights.
    #[must_use]
    pub const fn descent_ratio(self) -> f32 {
        self.descent
    }

    /// The size, in device pixels, `role` is drawn at under the display scale factor `scale`:
    /// the table value times the factor, raised where a capital would be under
    /// [`MIN_CAP_HEIGHT_PX`] high.
    #[must_use]
    pub fn size_px(self, role: TextRole, scale: f32) -> f32 {
        let wanted = role.logical_size() * sane_scale(scale);
        wanted.max(MIN_CAP_HEIGHT_PX / self.cap_height)
    }

    /// The height of the capital letters of `role` in device pixels under the display scale
    /// factor `scale`.
    #[must_use]
    pub fn cap_height_px(self, role: TextRole, scale: f32) -> f32 {
        self.size_px(role, scale) * self.cap_height
    }

    /// The [`CaptionBand`] of a panel caption under the display scale factor `scale`.
    #[must_use]
    pub fn caption_band(self, scale: f32) -> CaptionBand {
        let size = self.size_px(TextRole::PanelCaption, scale);
        CaptionBand {
            cap: size * self.cap_height,
            row: size * (self.cap_height + self.descent),
        }
    }
}

/// A display scale factor made usable: not a number, zero or negative counts as `1`, a huge one
/// as [`MAX_DISPLAY_SCALE`].
#[must_use]
pub fn sane_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale.min(MAX_DISPLAY_SCALE)
    } else {
        1.0
    }
}

/// `value` rounded up to a whole number of pixels: not a number or negative is `0`, a huge
/// value saturates. For a picture that sizes its own texts ([`Typesetter::shape_sized`]).
#[must_use]
pub fn ceil_pixels(value: f32) -> u32 {
    u32::try_from(ceil_to_i32(value)).unwrap_or(0)
}

/// `value` rounded to the nearest whole pixel (halves away from zero), saturating; not a number
/// is `0`.
#[must_use]
pub fn round_pixels(value: f32) -> i32 {
    round_to_i32(value)
}

/// The row a panel caption occupies under the display scale factor `scale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaptionBand {
    /// The height of the capital letters: the baseline lies this far below the top of the row.
    pub cap: f32,
    /// The height of the row: the capitals plus the depth below the baseline, so a caption
    /// with descenders stays inside it.
    pub row: f32,
}

/// The box of every pixel a draw of `run` can change, relative to the pen start.
///
/// The pen start is on the baseline. It is the box of the ink, grown by one pixel on every side (the origin of each glyph is
/// snapped to a whole pixel, which moves it by at most half a pixel, and anti-aliasing touches
/// the next pixel), and at least as high as the capital letters, so a run of lower-case letters
/// takes the same rows as one of capitals. A run without ink has an empty box at the pen start.
#[must_use]
pub fn drawn_box(run: &Run) -> Rect {
    if run.ink.width() <= 0.0 || run.ink.height() <= 0.0 {
        return Rect::default();
    }
    Rect {
        left: run.ink.left - 1.0,
        top: run.ink.top.min(-run.cap_height) - 1.0,
        right: run.ink.right + 1.0,
        bottom: run.ink.bottom.max(0.0) + 1.0,
    }
}

/// Whether `run` has any ink: a space, an empty text or a size that cannot be shaped has none.
#[must_use]
pub fn has_ink(run: &Run) -> bool {
    run.ink.width() > 0.0 && run.ink.height() > 0.0
}

/// The pen start that puts the middle of the [`drawn_box`] of `run` at (`cx`, `cy`).
///
/// It is on the baseline, in whole pixels. For capitals and digits that is the ink centred
/// horizontally and the capital letters centred vertically.
#[must_use]
pub fn centred_pen(run: &Run, cx: f32, cy: f32) -> (f32, f32) {
    let local = drawn_box(run);
    let middle = (
        f32::midpoint(local.left, local.right),
        f32::midpoint(local.top, local.bottom),
    );
    ((cx - middle.0).round(), (cy - middle.1).round())
}

/// The box of [`drawn_box`] for a run whose pen starts at `pen`, as `(left, top, right,
/// bottom)`.
#[must_use]
pub fn box_at(run: &Run, pen: (f32, f32)) -> (f32, f32, f32, f32) {
    let local = drawn_box(run);
    (
        pen.0 + local.left,
        pen.1 + local.top,
        pen.0 + local.right,
        pen.1 + local.bottom,
    )
}

/// The shaper and drawer of the pictures: one [`TextRenderer`] with its caches.
///
/// A rasterizer and a diagram each keep one for as long as they draw, so a frame that draws the
/// same texts as the last one shapes and rasterizes nothing ([`Self::stats`]). Cloning gives a
/// fresh one with empty caches.
pub struct Typesetter {
    renderer: TextRenderer,
    /// The proportions of the fonts, read when the typesetter was made.
    metrics: TextMetrics,
    /// How many glyphs [`Self::draw`] left out because their bitmap is too large.
    skipped: usize,
}

impl Typesetter {
    /// A typesetter with empty caches. It reads the proportions of the fonts now and keeps them
    /// ([`Self::metrics`]).
    ///
    /// # Errors
    ///
    /// [`TextError`] when the compiled-in fonts cannot be opened, or have no capital `H` to read
    /// the proportions from (the tests of `pleochroma-text` rule both out). Nothing is drawn
    /// without the font, and the caller learns why.
    pub fn new() -> Result<Self, TextError> {
        Self::from_renderer(TextRenderer::new())
    }

    /// [`Self::new`] with the result of opening the fonts given, so a test can hand in a
    /// failure the compiled-in files cannot give.
    fn from_renderer(renderer: Result<TextRenderer, TextError>) -> Result<Self, TextError> {
        let mut renderer = renderer?;
        let metrics = TextMetrics::read(&mut renderer)?;
        Ok(Self {
            renderer,
            metrics,
            skipped: 0,
        })
    }

    /// A typesetter with the same fonts and empty caches, for a picture that is drawn on
    /// another thread or after a copy of its owner.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn fresh(&self) -> Result<Self, TextError> {
        Self::new()
    }

    /// The proportions of the fonts, the source of every size and height of the size table.
    #[must_use]
    pub const fn metrics(&self) -> TextMetrics {
        self.metrics
    }

    /// How much shaping and rasterizing was done so far. A frame that changes no text leaves
    /// both counters where they were.
    #[must_use]
    pub const fn stats(&self) -> CacheStats {
        self.renderer.stats()
    }

    /// How many glyphs [`Self::draw`] has left out so far because their bitmap would be larger
    /// than `pleochroma-text` rasterizes (above about 1,500 px per em). A picture that must not
    /// lose a glyph treats a nonzero count as a failure.
    #[must_use]
    pub const fn skipped_glyphs(&self) -> usize {
        self.skipped
    }

    /// Shapes `text` for `role` under the display scale factor `scale`.
    pub fn shape(&mut self, text: &str, role: TextRole, scale: f32) -> Arc<Run> {
        self.shape_sized(text, role.weight(), self.metrics.size_px(role, scale))
    }

    /// Shapes `text` at an exact size of `size` pixels in `weight`, outside the role table: for
    /// a picture that sets its own sizes (the captions of an exported video, sized by the
    /// frame's height). The caller owns the legibility floor ([`MIN_CAP_HEIGHT_PX`],
    /// [`TextMetrics::cap_height_ratio`]).
    pub fn shape_sized(&mut self, text: &str, weight: Weight, size: f32) -> Arc<Run> {
        self.renderer.shape(text, weight, size)
    }

    /// Draws `run` into the RGBA8 `pixels` of a `width` x `height` picture with its pen start at
    /// `pen` (the baseline), in `color`, anti-aliased over what is there.
    ///
    /// Only pixels inside `clip` (inclusive edges, as the panels carry them; `None` for the
    /// whole picture) change. Every pixel that changes lies inside [`box_at`] of the run.
    ///
    /// The report says how many glyphs were drawn and how many were left out for being too
    /// large; the left-out ones are also added to [`Self::skipped_glyphs`], so a caller that
    /// ignores the report can still ask at the end of the picture.
    pub fn draw(
        &mut self,
        run: &Run,
        pixels: &mut [u8],
        (width, height): (u32, u32),
        pen: (f32, f32),
        color: [u8; 3],
        clip: Option<(i32, i32, i32, i32)>,
    ) -> DrawReport {
        let Some(mut canvas) = Canvas::new(pixels, width, height) else {
            return DrawReport::default();
        };
        let clip = clip.map_or(Clip::ALL, |(left, top, right, bottom)| {
            Clip::new(left, top, right.saturating_add(1), bottom.saturating_add(1))
        });
        let report = self.renderer.draw(
            run,
            &mut canvas,
            pen.0,
            pen.1,
            [color[0], color[1], color[2], 255],
            clip,
        );
        self.skipped = self.skipped.saturating_add(report.skipped);
        report
    }
}

impl fmt::Debug for Typesetter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Typesetter")
            .field("stats", &self.stats())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MIN_CAP_HEIGHT_PX, TextMetrics, TextRole, Typesetter, Weight, box_at, centred_pen, has_ink,
        sane_scale,
    };
    use pleochroma_text::{TextError, TextRenderer};

    /// Every pixel a draw changes lies inside the box [`box_at`] returns, and the draw leaves
    /// ink: `Ä1`, `Грань` and `P1` (the regression test of the blank cells of the pixel font and
    /// of the width estimates).
    #[test]
    fn a_label_draws_ink_inside_the_box_that_measures_it() {
        let mut text = Typesetter::new().expect("the fonts open");
        for label in ["Ä1", "Грань", "P1", "Привет", "Ö 12"] {
            for scale in [1.0, 1.5, 2.0] {
                let run = text.shape(label, TextRole::FacetLabel, scale);
                assert!(has_ink(&run), "{label} has no ink at {scale}");
                let (width, height) = (200_u32, 80_u32);
                let mut pixels = vec![0_u8; 200 * 80 * 4];
                let pen = centred_pen(&run, 100.0, 40.0);
                text.draw(
                    &run,
                    &mut pixels,
                    (width, height),
                    pen,
                    [255, 255, 255],
                    None,
                );
                let (left, top, right, bottom) = box_at(&run, pen);
                let mut inked = 0_u32;
                let (chunks, _) = pixels.as_chunks::<4>();
                for (index, pixel) in chunks.iter().enumerate() {
                    if pixel[3] == 0 {
                        continue;
                    }
                    inked += 1;
                    let x = f32::from(u16::try_from(index % 200).unwrap_or(u16::MAX));
                    let y = f32::from(u16::try_from(index / 200).unwrap_or(u16::MAX));
                    assert!(
                        x >= left.floor()
                            && x < right.ceil()
                            && y >= top.floor()
                            && y < bottom.ceil(),
                        "{label} at {scale}: pixel ({x}, {y}) outside ({left}, {top}, {right}, {bottom})"
                    );
                }
                assert!(inked > 10, "{label} at {scale} drew {inked} pixels");
            }
        }
    }

    /// The cap height of a label is the table value times the scale factor within one pixel
    /// and never under 7 pixels.
    #[test]
    fn the_cap_height_follows_the_table_and_the_floor() {
        let mut text = Typesetter::new().expect("the fonts open");
        let metrics = text.metrics();
        for role in TextRole::ALL {
            for scale in [0.5, 1.0, 1.5, 2.0, 3.0] {
                let cap = metrics.cap_height_px(role, scale);
                assert!(
                    cap >= MIN_CAP_HEIGHT_PX - 1e-3,
                    "{role:?} at {scale}: {cap}"
                );
                let wanted = role.logical_size() * scale * metrics.cap_height_ratio();
                if wanted >= MIN_CAP_HEIGHT_PX {
                    assert!(
                        (cap - wanted).abs() <= 1.0,
                        "{role:?} at {scale}: {cap} against {wanted}"
                    );
                }
            }
        }
        // The size drawn is the size of the run.
        let run = text.shape("H", TextRole::FacetLabel, 2.0);
        assert!((run.size - metrics.size_px(TextRole::FacetLabel, 2.0)).abs() < 1e-4);
        assert!((run.cap_height - metrics.cap_height_px(TextRole::FacetLabel, 2.0)).abs() < 0.05);
    }

    /// A typesetter whose fonts do not open is an error the caller gets, not a typesetter that
    /// shapes empty runs and draws nothing. (The compiled-in fonts cannot be made to fail, so the
    /// failure is handed in at the seam [`Typesetter::from_renderer`].) Fails when the result of
    /// the open is thrown away with `.ok()`.
    #[test]
    fn a_typesetter_without_fonts_is_an_error_and_not_a_silent_one() {
        let failed = Typesetter::from_renderer(Err(TextError::Font("damaged".to_string())));
        let Err(TextError::Font(reason)) = &failed else {
            panic!("the failure must reach the caller: {:?}", failed.is_ok());
        };
        assert!(reason.contains("damaged"), "{reason}");
        assert!(Typesetter::from_renderer(TextRenderer::new()).is_ok());
    }

    /// The proportions are the font's: the cap height is the smaller capital `H` of the two
    /// weights, the descent the larger, both read from shaped runs, and the sizes of the table
    /// follow them. Fails when the numbers are constants that do not come from the fonts: the
    /// check shapes the capital itself in both weights and compares.
    #[test]
    fn the_proportions_come_from_the_fonts() {
        let text = Typesetter::new().expect("the fonts open");
        let mut renderer = TextRenderer::new().expect("the fonts open");
        let mut cap = f32::MAX;
        let mut descent = 0.0_f32;
        for weight in Weight::ALL {
            let run = renderer.shape("H", weight, 1000.0);
            cap = cap.min(run.cap_height / 1000.0);
            descent = descent.max(run.descent / 1000.0);
        }
        let metrics = text.metrics();
        assert!((metrics.cap_height_ratio() - cap).abs() < 1e-6);
        assert!((metrics.descent_ratio() - descent).abs() < 1e-6);
        assert!(cap > 0.5 && cap < 0.9 && descent > 0.1 && descent < 0.5);
        // The floor is worked out from the font's capital, not from a remembered number.
        let floor = MIN_CAP_HEIGHT_PX / cap;
        assert!((metrics.size_px(TextRole::FacetLabel, 0.1) - floor).abs() < 1e-4);
        let band = metrics.caption_band(1.0);
        let size = metrics.size_px(TextRole::PanelCaption, 1.0);
        assert!(size.mul_add(-cap, band.cap).abs() < 1e-4);
        assert!(size.mul_add(-(cap + descent), band.row).abs() < 1e-4);
        assert_eq!(TextMetrics::read(&mut renderer).expect("readable"), metrics);
    }

    /// A glyph too large to be drawn is counted and surfaced, not lost without a trace: the
    /// report of the draw and the typesetter's running count both say so. Fails when the report
    /// of the text crate's draw is dropped.
    #[test]
    fn a_glyph_left_out_for_its_size_is_reported() {
        let mut text = Typesetter::new().expect("the fonts open");
        let (width, height) = (64_u32, 64_u32);
        let mut pixels = vec![0_u8; 64 * 64 * 4];
        let small = text.shape_sized("H", Weight::Bold, 20.0);
        let report = text.draw(
            &small,
            &mut pixels,
            (width, height),
            (8.0, 40.0),
            [255; 3],
            None,
        );
        assert_eq!((report.drawn, report.skipped), (1, 0));
        assert_eq!(text.skipped_glyphs(), 0);
        let huge = text.shape_sized("HH", Weight::Bold, 3000.0);
        let report = text.draw(
            &huge,
            &mut pixels,
            (width, height),
            (8.0, 40.0),
            [255; 3],
            None,
        );
        assert_eq!((report.drawn, report.skipped), (0, 2));
        assert_eq!(text.skipped_glyphs(), 2);
    }

    /// A scale that is not a number, zero or negative counts as `1`.
    #[test]
    fn an_unusable_scale_counts_as_one() {
        for scale in [f32::NAN, 0.0, -2.0, f32::INFINITY, f32::NEG_INFINITY] {
            assert!((sane_scale(scale) - 1.0).abs() < 1e-6, "{scale}");
        }
        assert!((sane_scale(1.5) - 1.5).abs() < 1e-6);
        assert!((sane_scale(1000.0) - super::MAX_DISPLAY_SCALE).abs() < 1e-6);
    }

    /// A second frame that asks for the same texts shapes and rasterizes nothing.
    #[test]
    fn the_same_texts_a_second_time_cost_nothing() {
        let mut text = Typesetter::new().expect("the fonts open");
        let mut pixels = vec![0_u8; 120 * 40 * 4];
        let frame = |text: &mut Typesetter, pixels: &mut [u8]| {
            for label in ["Ä1", "Грань", "P1"] {
                let run = text.shape(label, TextRole::FacetLabel, 1.0);
                let pen = centred_pen(&run, 60.0, 20.0);
                text.draw(&run, pixels, (120, 40), pen, [10, 20, 30], None);
            }
        };
        frame(&mut text, &mut pixels);
        let first = text.stats();
        assert!(first.shaped_runs >= 3 && first.rasterized_glyphs > 0);
        frame(&mut text, &mut pixels);
        assert_eq!(text.stats(), first, "the second frame did work");
    }
}
