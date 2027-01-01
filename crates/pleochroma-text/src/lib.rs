//! The font and the text functions for text that Pleochroma draws itself.
//!
//! Text that is drawn into a picture or onto a printed sheet must look the same on every
//! computer, in the browser and on a phone, so it cannot use the fonts of the machine. This
//! crate carries one font family, Noto Sans, in two weights. The files are compiled into the
//! binary; [`Weight::font_data`] hands out their bytes.
//!
//! The family covers Latin with its extended ranges, Cyrillic and Greek, so a name with umlauts
//! or Cyrillic letters has glyphs. It holds no Arabic, Hebrew, Chinese or Japanese glyphs; the
//! crate shapes left-to-right text. A character without a glyph is drawn as the missing-glyph
//! box of the font, never as a blank and never as a question mark.
//!
//! # Use
//!
//! A [`TextRenderer`] is owned by the caller. [`TextRenderer::shape`] turns a text into a
//! [`Run`] (glyph ids with positions and the measures of the line, in the unit of the size:
//! pixels for pictures, points for a printed sheet), [`TextRenderer::draw`] blends a run into an
//! RGBA8 [`Canvas`], and [`TextRenderer::subset`] cuts the glyphs a document uses out of the
//! font. Measuring and drawing use the same shaped run, so a box sized from a run fits what is
//! drawn.
//!
//! The font files are under the SIL Open Font License 1.1, which allows shipping them with a
//! program and embedding them in a document, and asks that its text travels with them. The text
//! is [`LICENSE_TEXT`], so an app can show it with its other notices.

mod draw;
mod error;
mod face;
mod numeric;
mod raster;
mod renderer;
mod shape;
mod subset;

pub use draw::{Canvas, Clip};
pub use error::TextError;
pub use raster::MAX_BITMAP_SIDE;
pub use renderer::{CacheStats, DrawReport, MAX_CACHED_BITMAPS, MAX_CACHED_RUNS, TextRenderer};
pub use shape::{Glyph, MAX_SIZE, Rect, Run};
pub use subset::Subset;

/// The family name of the font, as its files state it.
pub const FAMILY: &str = "Noto Sans";

/// The version of the font files, as their name tables state it.
pub const FONT_VERSION: &str = "2.015";

/// The SIL Open Font License 1.1 with the copyright line of the font, as it came with the files.
pub const LICENSE_TEXT: &str = include_str!("../fonts/OFL.txt");

static REGULAR: &[u8] = include_bytes!("../fonts/NotoSans-Regular.ttf");
static BOLD: &[u8] = include_bytes!("../fonts/NotoSans-Bold.ttf");

/// One of the two weights of the family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    /// Noto Sans Regular (weight class 400).
    Regular,
    /// Noto Sans Bold (weight class 700).
    Bold,
}

impl Weight {
    /// Both weights, the lighter one first.
    pub const ALL: [Self; 2] = [Self::Regular, Self::Bold];

    /// The complete font file of this weight: TrueType outlines in an OpenType container.
    #[must_use]
    pub const fn font_data(self) -> &'static [u8] {
        match self {
            Self::Regular => REGULAR,
            Self::Bold => BOLD,
        }
    }

    /// The weight class the font file states for itself.
    #[must_use]
    pub const fn class(self) -> u16 {
        match self {
            Self::Regular => 400,
            Self::Bold => 700,
        }
    }

    /// The PostScript name of the font file, the name a document that embeds the font refers
    /// to it by.
    #[must_use]
    pub const fn postscript_name(self) -> &'static str {
        match self {
            Self::Regular => "NotoSans-Regular",
            Self::Bold => "NotoSans-Bold",
        }
    }
}

#[cfg(test)]
mod subset_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod web_face_tests;
