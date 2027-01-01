//! `FixedTestFont` breaks a text only at its own line breaks. So a test shows with a text of
//! several lines that its surroundings grow with it, and reads from the source that it wraps.

use pleochroma_cut_test_support::app_source::source;

/// Whether the text `element` of the Slint file `path` wraps at its words.
pub fn wraps_at_words(path: &str, element: &str) -> bool {
    let file = source(path);
    let code = file.code();
    code.split_once(&format!("{element} := Text {{"))
        .or_else(|| code.split_once(&format!("{element} := LiveText {{")))
        .and_then(|(_, rest)| rest.split_once('}'))
        .is_some_and(|(body, _)| body.contains("wrap: word-wrap"))
}
