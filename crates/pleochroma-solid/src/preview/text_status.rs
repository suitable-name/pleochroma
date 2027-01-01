//! What the texts of a frame came to, as a sentence for the status line the preview already
//! shows: the fonts that did not open and the glyphs that were left out.

use crate::{
    diagram2d::DiagramFrame,
    pick::PickBufferError,
    raster::{FrameSizeError, TextStatus},
};

/// The status line of a frame whose size a raster refused: the user sees why nothing is
/// drawn instead of a blank picture.
#[must_use]
pub fn size_refused_sentence(error: FrameSizeError) -> String {
    format!("The preview cannot be drawn: {error}. Make the window or the render size smaller.")
}

/// The status line of a frame whose pick buffer did not match its size: the picture is drawn,
/// but clicking and hovering find no facet, and the user is told.
#[must_use]
pub fn pick_mismatch_sentence(error: PickBufferError) -> String {
    format!("Facets cannot be picked in this frame: {error}.")
}

/// The size refusal of a frame: the one a raster reported while drawing (`drawn`), else the one
/// the diagram frame itself recorded ([`DiagramFrame::size_refused`], read after every diagram
/// frame so a refusal the draw call did not return is still said).
#[must_use]
pub fn refused_size(
    drawn: Option<FrameSizeError>,
    diagram: Option<&DiagramFrame>,
) -> Option<FrameSizeError> {
    drawn.or_else(|| diagram.and_then(DiagramFrame::size_refused))
}

/// The sentence for the texts of one frame, from the status of the solid raster (`solid`, when it
/// ran) and of the diagram (`diagram`, when one was drawn); `None` when every text was drawn.
///
/// A font that did not open says why (the frame has none of its labels); glyphs left out for
/// being too large say how many. The two sources are added up, and the first error wins.
#[must_use]
pub fn text_sentence(solid: Option<&TextStatus>, diagram: Option<&TextStatus>) -> Option<String> {
    let both = [solid, diagram].into_iter().flatten();
    let error = both.clone().find_map(|status| status.error.as_deref());
    let skipped: usize = both.map(|status| status.skipped_glyphs).sum();
    if let Some(error) = error {
        return Some(format!(
            "The labels cannot be drawn: {error}. The picture is shown without them."
        ));
    }
    (skipped > 0).then(|| {
        let letters = if skipped == 1 { "letter" } else { "letters" };
        format!("{skipped} {letters} of the labels were too large to draw and are left out.")
    })
}

/// `status` with the texts' sentence after it: the status alone when every text was drawn, the
/// sentence alone when the status is empty.
#[must_use]
pub fn with_text_sentence(status: String, sentence: Option<String>) -> String {
    match sentence {
        None => status,
        Some(sentence) if status.is_empty() => sentence,
        Some(sentence) => format!("{status} {sentence}"),
    }
}
