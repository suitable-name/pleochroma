//! The renderer: the parsed fonts and the bounded caches of shaped runs and glyph bitmaps.

use std::{collections::HashMap, sync::Arc};

use crate::{
    TextError, Weight,
    draw::{Canvas, Clip, blit, snap},
    face::Face,
    raster::{GlyphBitmap, rasterize},
    shape::{Run, shape_text, size_is_valid},
};

/// The most shaped runs the cache holds; when a new run would exceed it the cache is emptied.
pub const MAX_CACHED_RUNS: usize = 2048;

/// The most glyph bitmaps the cache holds; when a new one would exceed it the cache is emptied.
pub const MAX_CACHED_BITMAPS: usize = 8192;

/// A text longer than this many bytes is shaped every time and not kept in the cache, so one
/// very long text cannot fill it.
const MAX_CACHED_TEXT_BYTES: usize = 256;

/// How much work the renderer did, to check that a repeated frame costs none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheStats {
    /// How many runs were shaped (a cache hit does not count).
    pub shaped_runs: u64,
    /// How many glyph bitmaps were rasterized (a cache hit does not count).
    pub rasterized_glyphs: u64,
}

/// What [`TextRenderer::draw`] did with the glyphs of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DrawReport {
    /// How many glyphs were blended into the picture (a glyph without ink, like a space, is
    /// neither drawn nor skipped).
    pub drawn: usize,
    /// How many glyphs were left out because their bitmap would be larger than
    /// [`crate::MAX_BITMAP_SIDE`] pixels on a side. A caller that must not lose a glyph treats
    /// a nonzero count as a failure.
    pub skipped: usize,
}

/// The cache key of a run before the text: weight and the bits of the size.
type RunClass = (Weight, u32);

/// The cache key of a glyph bitmap.
type BitmapKey = (Weight, u16, u32);

/// Shapes and draws text with the compiled-in family.
///
/// The value is owned by the caller and holds no global state. It keeps the parsed fonts and
/// two bounded caches, so a frame that draws the same labels as the last one neither shapes
/// nor rasterizes. Keep one renderer for as long as pictures are made.
pub struct TextRenderer {
    regular: Face,
    bold: Face,
    runs: HashMap<RunClass, HashMap<String, Arc<Run>>>,
    run_count: usize,
    bitmaps: HashMap<BitmapKey, Arc<GlyphBitmap>>,
    stats: CacheStats,
}

impl TextRenderer {
    /// Opens both weights.
    ///
    /// # Errors
    ///
    /// [`TextError::Font`] if a compiled-in font file cannot be read, which the tests of the
    /// crate rule out.
    pub fn new() -> Result<Self, TextError> {
        Ok(Self {
            regular: Face::new(Weight::Regular)?,
            bold: Face::new(Weight::Bold)?,
            runs: HashMap::new(),
            run_count: 0,
            bitmaps: HashMap::new(),
            stats: CacheStats::default(),
        })
    }

    /// The face of `weight`.
    pub(crate) const fn face(&self, weight: Weight) -> &Face {
        match weight {
            Weight::Regular => &self.regular,
            Weight::Bold => &self.bold,
        }
    }

    /// What the renderer has done so far.
    #[must_use]
    pub const fn stats(&self) -> CacheStats {
        self.stats
    }

    /// Whether the family has a glyph of its own for `letter` in both weights. A character
    /// without one is drawn as the missing-glyph box of the font.
    #[must_use]
    pub fn has_glyph(&self, letter: char) -> bool {
        self.regular.glyph_of(letter).is_some() && self.bold.glyph_of(letter).is_some()
    }

    /// Shapes `text` in `weight` at `size` (pixels for pictures, points for the sheet).
    ///
    /// The font's kerning and mark positioning are applied, so a precomposed letter and a base
    /// letter with a combining mark give the same picture. A character without a glyph becomes
    /// the missing-glyph box. An empty text, and a size that is zero, negative, not a number or
    /// larger than [`crate::MAX_SIZE`], give an empty run. The result is cached: the same
    /// arguments return the same run without shaping.
    pub fn shape(&mut self, text: &str, weight: Weight, size: f32) -> Arc<Run> {
        if text.is_empty() || !size_is_valid(size) {
            return Arc::new(Run::empty(weight, size));
        }
        let class = (weight, size.to_bits());
        if let Some(run) = self.runs.get(&class).and_then(|texts| texts.get(text)) {
            return Arc::clone(run);
        }
        let run = Arc::new(shape_text(self.face(weight), weight, text, size));
        self.stats.shaped_runs = self.stats.shaped_runs.saturating_add(1);
        if text.len() <= MAX_CACHED_TEXT_BYTES {
            if self.run_count >= MAX_CACHED_RUNS {
                self.runs.clear();
                self.run_count = 0;
            }
            self.runs
                .entry(class)
                .or_default()
                .insert(text.to_owned(), Arc::clone(&run));
            self.run_count += 1;
        }
        run
    }

    /// Draws `run` into `canvas` with its pen start at (`x`, `y`), `y` being the baseline.
    ///
    /// `color` is RGBA with straight alpha and is blended over the pixels with the coverage of
    /// the glyphs (anti-aliased). Only pixels inside `clip` and inside the picture change.
    ///
    /// Positions are snapped: the origin of every glyph, `x` plus the glyph position and `y`,
    /// is rounded to the nearest whole pixel (halves toward positive infinity), and the glyph
    /// is drawn from a bitmap rasterized for a whole-pixel origin. The same input therefore
    /// always gives the same pixels. A glyph needing a bitmap of more than
    /// [`crate::MAX_BITMAP_SIDE`] pixels on a side is not drawn; the returned [`DrawReport`]
    /// counts it in `skipped`.
    pub fn draw(
        &mut self,
        run: &Run,
        canvas: &mut Canvas<'_>,
        x: f32,
        y: f32,
        color: [u8; 4],
        clip: Clip,
    ) -> DrawReport {
        let mut report = DrawReport::default();
        if run.is_empty() || !size_is_valid(run.size) {
            return report;
        }
        let baseline = snap(y);
        for glyph in &run.glyphs {
            let bitmap = self.bitmap(run.weight, glyph.id, run.size);
            if bitmap.too_large {
                report.skipped += 1;
            }
            if bitmap.width == 0 {
                continue;
            }
            report.drawn += 1;
            blit(
                canvas,
                &bitmap,
                snap(x + glyph.x),
                baseline_of(baseline, glyph.y),
                color,
                clip,
            );
        }
        report
    }

    /// The coverage bitmap of `glyph` at `size`, from the cache or rasterized now.
    fn bitmap(&mut self, weight: Weight, glyph: u16, size: f32) -> Arc<GlyphBitmap> {
        let key = (weight, glyph, size.to_bits());
        if let Some(bitmap) = self.bitmaps.get(&key) {
            return Arc::clone(bitmap);
        }
        let bitmap = Arc::new(rasterize(self.face(weight), glyph, size));
        self.stats.rasterized_glyphs = self.stats.rasterized_glyphs.saturating_add(1);
        if self.bitmaps.len() >= MAX_CACHED_BITMAPS {
            self.bitmaps.clear();
        }
        self.bitmaps.insert(key, Arc::clone(&bitmap));
        bitmap
    }
}

/// The pixel row of a glyph origin: the snapped baseline plus the glyph's own vertical offset,
/// snapped by the same rule.
fn baseline_of(baseline: i32, offset: f32) -> i32 {
    baseline.saturating_add(snap(offset))
}
