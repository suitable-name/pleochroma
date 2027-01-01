//! The clusters of a shaped run are checked against the text before the sheet writes it.

use super::{Font, Typesetter, clusters, pairing};
use crate::cut_sheet::SheetError;
use pdf_writer::Content;
use pleochroma_text::{Run, TextRenderer, Weight};

/// The regular run of `text`, as data the tests can damage.
fn run_of(text: &str) -> Run {
    let shaped = TextRenderer::new()
        .expect("the fonts open")
        .shape(text, Weight::Regular, 10.0);
    Run::clone(&shaped)
}

/// What the first pass says of showing `run` as the shaping of `text`.
fn first_pass(text: &str, run: &Run) -> Result<(), SheetError> {
    let mut typesetter = Typesetter::new().expect("the fonts open");
    typesetter.show_run(&mut Content::new(), Font::Regular, (0.0, 0.0), text, run)
}

/// A cluster offset past the end of the text, one inside a character, and clusters that run
/// backwards are `SheetError::Font`, not an empty or a wrong cluster text that would put a
/// wrong `ToUnicode` entry or `ActualText` in the file. A run the shaper made is accepted.
///
/// Fails while `clusters` turns a bad offset into `0` or an empty text.
#[test]
fn a_bad_cluster_offset_is_a_font_error_and_not_a_wrong_cluster_text() {
    assert!(
        first_pass("ab", &run_of("ab")).is_ok(),
        "the shaper's own run"
    );
    let mut past_the_end = run_of("ab");
    past_the_end.glyphs[1].cluster = 99;
    let mut inside_a_character = run_of("ab");
    inside_a_character.glyphs[1].cluster = 1;
    let mut backwards = run_of("abcd");
    backwards.glyphs[0].cluster = 3;
    backwards.glyphs[1].cluster = 1;
    for (text, run, what) in [
        ("ab", past_the_end, "past the end"),
        ("\u{e9}b", inside_a_character, "inside a character"),
        ("abcd", backwards, "backwards"),
    ] {
        let failed = first_pass(text, &run);
        let Err(SheetError::Font(reason)) = failed else {
            panic!("a cluster offset {what} must be a font error: {failed:?}");
        };
        assert!(reason.contains("cluster offset"), "{what}: {reason}");
    }
}

/// A cluster of one glyph carries the cluster's whole text, as a ligature does; a cluster of
/// two glyphs for one character has no per-glyph pairing, so neither glyph is recorded with a
/// text and the run that shows them is written with its text as `ActualText` instead.
#[test]
fn a_one_glyph_cluster_carries_its_whole_text_and_an_unpaired_cluster_carries_none() {
    // One glyph for the two characters of a ligature.
    let mut ligature = run_of("A");
    assert_eq!(ligature.glyphs.len(), 1);
    ligature.glyphs[0].cluster = 0;
    let found = clusters("fi", &ligature.glyphs).expect("a cluster in the text");
    assert_eq!(found.len(), 1);
    assert_eq!(pairing(&found[0]), Some(vec!["fi".to_string()]));

    // Two glyphs that share one character.
    let mut shared = run_of("AB");
    assert_eq!(shared.glyphs.len(), 2);
    for glyph in &mut shared.glyphs {
        glyph.cluster = 0;
    }
    let found = clusters("m", &shared.glyphs).expect("a cluster in the text");
    assert_eq!(found.len(), 1);
    assert_eq!(pairing(&found[0]), None);

    let mut typesetter = Typesetter::new().expect("the fonts open");
    typesetter
        .show_run(&mut Content::new(), Font::Regular, (0.0, 0.0), "m", &shared)
        .expect("the first pass records");
    let typesetter = typesetter.embed().expect("the subsets are cut");
    let embedded = typesetter.embedded().expect("embedded");
    assert!(
        embedded.texts[0].is_empty(),
        "no glyph of an unpaired cluster has a text: {:?}",
        embedded.texts[0]
    );
}
