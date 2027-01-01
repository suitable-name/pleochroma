//! The slot that holds the typesetter of a rasterizer or a diagram frame: opened on first use, kept across resizes,
//! empty in a copy, and honest about a font that did not open.

use crate::text::{TextError, Typesetter};
use pleochroma_text::CacheStats;

/// What the texts of the last frame came to ([`super::SolidRasterizer::text_status`],
/// [`crate::diagram2d::DiagramFrame::text_status`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextStatus {
    /// Why the fonts did not open, when they did not: the frame has none of its texts. `None`
    /// when the texts are drawn (or no text was asked for yet).
    pub error: Option<String>,
    /// How many glyphs of the last frame were left out because their bitmap would be too large
    /// to rasterize. Nonzero means a text of the frame is missing letters.
    pub skipped_glyphs: usize,
}

/// Where a slot gets its fonts from: the way of opening a typesetter.
///
/// [`Typesetter::new`] by default; a render request carries another one ([`TextSlot::set_source`]) so a font that
/// cannot open can be handed in without a global.
pub type FontSource = fn() -> Result<Typesetter, TextError>;

/// The typesetter of a rasterizer with the error that kept it from opening.
///
/// A copy of the slot is empty (the caches of a typesetter are not copied, and the copy opens
/// its own on its first text) and keeps the font source.
#[derive(Debug)]
pub struct TextSlot {
    /// How the typesetter is opened on first use.
    source: FontSource,
    typesetter: Option<Typesetter>,
    /// The reason the fonts did not open. Kept: the frames that follow draw no text and say why
    /// instead of opening the fonts again for every text.
    error: Option<String>,
    /// The skipped-glyph count of the typesetter when the frame began.
    skipped_at_start: usize,
}

impl Default for TextSlot {
    fn default() -> Self {
        Self {
            source: Typesetter::new,
            typesetter: None,
            error: None,
            skipped_at_start: 0,
        }
    }
}

impl Clone for TextSlot {
    fn clone(&self) -> Self {
        Self {
            source: self.source,
            ..Self::default()
        }
    }
}

impl TextSlot {
    /// Sets how the fonts are opened, for the next open: a typesetter already open or a failure
    /// already kept stays as it is.
    pub const fn set_source(&mut self, source: FontSource) {
        self.source = source;
    }

    /// Marks the start of a frame: its skipped glyphs are counted from here.
    pub fn begin_frame(&mut self) {
        self.skipped_at_start = self
            .typesetter
            .as_ref()
            .map_or(0, Typesetter::skipped_glyphs);
    }

    /// The typesetter, opened on first use; `None` when the fonts do not open
    /// ([`Self::status`] says why).
    pub fn get(&mut self) -> Option<&mut Typesetter> {
        self.get_with(self.source)
    }

    /// [`Self::get`] with the way of opening given, so a test can hand in a failure.
    pub fn get_with(
        &mut self,
        open: impl FnOnce() -> Result<Typesetter, TextError>,
    ) -> Option<&mut Typesetter> {
        if self.typesetter.is_none() && self.error.is_none() {
            match open() {
                Ok(typesetter) => self.typesetter = Some(typesetter),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        self.typesetter.as_mut()
    }

    /// The typesetter taken out for a draw that lends it on (opened on first use); `None`
    /// when the fonts do not open. [`Self::put`] gives it back.
    pub fn take(&mut self) -> Option<Typesetter> {
        self.get()?;
        self.typesetter.take()
    }

    /// Gives back a typesetter taken with [`Self::take`].
    pub fn put(&mut self, typesetter: Typesetter) {
        self.typesetter = Some(typesetter);
    }

    /// The work the typesetter has done so far; none before the first text.
    pub fn stats(&self) -> CacheStats {
        self.typesetter
            .as_ref()
            .map_or_else(CacheStats::default, Typesetter::stats)
    }

    /// The status of the frame that began with [`Self::begin_frame`].
    pub fn status(&self) -> TextStatus {
        let skipped = self
            .typesetter
            .as_ref()
            .map_or(0, Typesetter::skipped_glyphs);
        TextStatus {
            error: self.error.clone(),
            skipped_glyphs: skipped.saturating_sub(self.skipped_at_start),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TextError, TextSlot, Typesetter};

    /// A font that does not open is kept as the status: no typesetter, the reason in the
    /// status, and no second try for every text. Fails when the open's error is thrown away.
    #[test]
    fn a_font_that_does_not_open_is_in_the_status_and_not_tried_again() {
        let mut slot = TextSlot::default();
        let first = slot.get_with(|| Err(TextError::Font("damaged".to_string())));
        assert!(first.is_none());
        let status = slot.status();
        assert!(
            status
                .error
                .as_deref()
                .is_some_and(|text| text.contains("damaged")),
            "{status:?}"
        );
        let mut tried = false;
        let again = slot.get_with(|| {
            tried = true;
            Typesetter::new()
        });
        assert!(again.is_none() && !tried, "the failed open is not repeated");
        assert_eq!(slot.clone().status().error, None, "a copy is empty");
    }

    /// A slot that opens has no error and counts a frame's skipped glyphs from its start.
    #[test]
    fn the_skipped_glyphs_are_counted_from_the_start_of_the_frame() {
        let mut slot = TextSlot::default();
        let text = slot.get().expect("the fonts open");
        let huge = text.shape_sized("H", crate::text::Weight::Bold, 3000.0);
        let mut pixels = vec![0_u8; 16 * 16 * 4];
        text.draw(&huge, &mut pixels, (16, 16), (0.0, 8.0), [255; 3], None);
        assert_eq!(slot.status().skipped_glyphs, 1);
        slot.begin_frame();
        assert_eq!(
            slot.status().skipped_glyphs,
            0,
            "a new frame starts at zero"
        );
        assert_eq!(slot.status().error, None);
    }
}
