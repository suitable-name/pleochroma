//! One parsed weight of the family: the font plus the tables the other modules read.

use harfrust::{Font, ShaperFont};
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    charmap::Charmap,
    instance::{LocationRef, Size},
    metrics::{BoundingBox, GlyphMetrics},
    outline::{OutlineGlyph, OutlineGlyphCollection},
};

use crate::{TextError, Weight};

/// A weight of the family, opened once and kept for the life of the renderer.
///
/// All measures are in font units; callers scale them with `units_per_em`.
pub struct Face {
    font: FontRef<'static>,
    /// The same file as the shaper reads it; it keeps the layout tables it has parsed.
    shaper_font: Font,
    charmap: Charmap<'static>,
    glyph_metrics: GlyphMetrics<'static>,
    outlines: OutlineGlyphCollection<'static>,
    /// The font units per em square (never zero).
    pub units_per_em: f32,
    /// The ascent above the baseline, positive.
    pub ascent: f32,
    /// The descent below the baseline, positive.
    pub descent: f32,
    /// The height of the capital letters.
    pub cap_height: f32,
}

impl Face {
    /// Opens the compiled-in file of `weight`.
    ///
    /// # Errors
    ///
    /// [`TextError::Font`] if the file cannot be parsed or states zero units per em.
    pub fn new(weight: Weight) -> Result<Self, TextError> {
        let font = FontRef::new(weight.font_data())
            .map_err(|error| TextError::Font(format!("{weight:?}: {error}")))?;
        let metrics = font.metrics(Size::unscaled(), LocationRef::default());
        if metrics.units_per_em == 0 {
            return Err(TextError::Font(format!(
                "{weight:?}: the font states zero units per em"
            )));
        }
        let shaper_font = Font::new(weight.font_data(), 0).ok_or_else(|| {
            TextError::Font(format!("{weight:?}: the shaper cannot read the font"))
        })?;
        let units_per_em = f32::from(metrics.units_per_em);
        let ascent = metrics.ascent.max(0.0);
        let descent = (-metrics.descent).max(0.0);
        // The capital height of the font; a font without the value is measured by its ascent.
        let cap_height = metrics.cap_height.unwrap_or(ascent).max(0.0);
        Ok(Self {
            shaper_font,
            charmap: font.charmap(),
            glyph_metrics: font.glyph_metrics(Size::unscaled(), LocationRef::default()),
            outlines: font.outline_glyphs(),
            font,
            units_per_em,
            ascent,
            descent,
            cap_height,
        })
    }

    /// The font file, for the table readers of the subset code.
    #[must_use]
    pub const fn font(&self) -> &FontRef<'static> {
        &self.font
    }

    /// This face as the shaper takes it, in font units.
    #[must_use]
    pub fn shaper_font(&self) -> ShaperFont<'_, 'static> {
        ShaperFont::new(&self.shaper_font)
    }

    /// The glyph the font has for `letter`, `None` if it only has the missing-glyph box.
    #[must_use]
    pub fn glyph_of(&self, letter: char) -> Option<u16> {
        let glyph = self.charmap.map(letter)?.to_u32();
        if glyph == 0 {
            return None;
        }
        u16::try_from(glyph).ok()
    }

    /// The advance of `glyph` in font units, without kerning.
    #[must_use]
    pub fn nominal_advance(&self, glyph: u16) -> Option<f32> {
        self.glyph_metrics
            .advance_width(GlyphId::new(u32::from(glyph)))
    }

    /// The box of the outline of `glyph` in font units, `None` for a glyph without ink.
    #[must_use]
    pub fn bounds(&self, glyph: u16) -> Option<BoundingBox> {
        // Skrifa returns an empty box for a valid glyph without contours.
        // Discard it before the rasterizer adds its antialiasing margin.
        self.glyph_metrics
            .bounds(GlyphId::new(u32::from(glyph)))
            .filter(|b| b.x_max > b.x_min && b.y_max > b.y_min)
    }

    /// The outline of `glyph`, `None` for a glyph without one (a space).
    #[must_use]
    pub fn outline(&self, glyph: u16) -> Option<OutlineGlyph<'static>> {
        self.outlines.get(GlyphId::new(u32::from(glyph)))
    }
}
