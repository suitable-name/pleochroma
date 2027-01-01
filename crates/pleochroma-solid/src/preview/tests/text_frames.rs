//! The texts a frame could not draw reach its status line.

use super::{PreviewPipeline, desktop_job, replan};
use crate::{
    diagram2d::DiagramFrame,
    preview::text_status::{
        refused_size, size_refused_sentence, text_sentence, with_text_sentence,
    },
    raster::TextStatus,
};

fn failed(reason: &str) -> TextStatus {
    TextStatus {
        error: Some(reason.to_string()),
        skipped_glyphs: 0,
    }
}

/// A frame whose fonts did not open says why on the status line (the seam is the status the
/// rasterizer and the diagram frame report, which a damaged font file fills with the reason),
/// alone when the frame had no other word to say and after it otherwise.
///
/// Fails when the sentence leaves the reason out, or the composed line drops it.
#[test]
fn a_failed_font_open_shows_its_reason_in_the_status() {
    let solid = failed("the font file is damaged");
    let sentence = text_sentence(Some(&solid), None).expect("a sentence for a failed open");
    assert!(sentence.contains("the font file is damaged"), "{sentence}");
    assert_eq!(
        with_text_sentence(String::new(), Some(sentence.clone())),
        sentence,
        "nothing else to say: the sentence is the line"
    );
    let line = with_text_sentence(
        "Facet planes do not close the stone.".into(),
        Some(sentence),
    );
    assert!(
        line.starts_with("Facet planes") && line.contains("the font file is damaged"),
        "{line}"
    );
    // The diagram's failure is read the same way as the solid raster's.
    let diagram = failed("no glyphs");
    assert!(
        text_sentence(None, Some(&diagram)).is_some_and(|text| text.contains("no glyphs")),
        "the diagram frame's status"
    );
}

/// Glyphs left out are counted over both sources, with the right number word, and a frame whose
/// texts all drew has no sentence and an untouched status.
///
/// Fails when the count is dropped, or a good frame gets a sentence.
#[test]
fn skipped_glyphs_are_counted_and_a_good_frame_says_nothing() {
    let one = TextStatus {
        error: None,
        skipped_glyphs: 1,
    };
    let two = TextStatus {
        error: None,
        skipped_glyphs: 2,
    };
    let single = text_sentence(Some(&one), None).expect("one glyph left out");
    assert!(single.starts_with("1 letter "), "{single}");
    let both = text_sentence(Some(&one), Some(&two)).expect("three glyphs left out");
    assert!(both.starts_with("3 letters "), "{both}");

    let good = TextStatus::default();
    assert_eq!(text_sentence(Some(&good), Some(&good)), None);
    assert_eq!(text_sentence(None, None), None);
    assert_eq!(with_text_sentence("kept".into(), None), "kept");
}

/// A diagram frame that recorded a refused size gives the status line its sentence even when
/// the draw call returned nothing; a good frame and no frame say nothing.
///
/// Fails when `DiagramFrame::size_refused` is not read after the frame (the status stays empty
/// for an empty `0 x 0` picture).
#[test]
fn a_diagram_frame_that_refused_its_size_says_so_on_the_status_line() {
    let mut refused = DiagramFrame::default();
    assert!(refused.reset(20_000, 20_000, [0; 4]).is_err());
    let error = refused_size(None, Some(&refused)).expect("the frame's own record");
    let sentence = size_refused_sentence(error);
    assert!(
        sentence.contains("cannot be drawn") && sentence.contains("20000"),
        "{sentence}"
    );

    let mut good = DiagramFrame::default();
    good.reset(8, 8, [0; 4]).expect("a small size");
    assert_eq!(refused_size(None, Some(&good)), None);
    assert_eq!(refused_size(None, None), None);
}

/// A real frame with working fonts adds nothing to its status: the first frame of a closed
/// design has an empty line.
///
/// Fails when a frame that drew every text gets a text sentence.
#[test]
fn a_frame_whose_texts_all_drew_has_no_text_sentence() {
    let mut pipeline = PreviewPipeline::new();
    let frame = replan(&mut pipeline, desktop_job(0, (160, 120), -1));
    assert!(
        !frame.status.contains("labels"),
        "a closed design's frame: {:?}",
        frame.status
    );
}
