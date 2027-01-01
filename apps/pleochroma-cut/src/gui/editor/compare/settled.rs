//! Whether the live comparison shows the pictures of its present view, from plain values. The
//! screenshot run asks it instead of reading the status line.

use pleochroma_editor::compare_view::session::TracedProgress;

/// The pictures of a solved comparison.
pub(super) struct Pictures {
    /// The pair on screen is of the current view.
    pub(super) current: bool,
    /// The view is a traced one.
    pub(super) traced: bool,
    /// Where the traced pair stands.
    pub(super) progress: TracedProgress,
}

/// What the live comparison shows; `pictures` is `None` while the sides are being solved.
pub(super) struct Shown<'a> {
    /// Why the comparison will never be built.
    pub(super) failure: Option<&'a str>,
    /// Its pictures, once both sides are solved.
    pub(super) pictures: Option<Pictures>,
}

/// Why the comparison is not settled, or `None` when it is.
pub(super) fn unsettled_text(live: Option<&Shown<'_>>) -> Option<String> {
    let Some(shown) = live else {
        return Some("no comparison is open".to_owned());
    };
    if let Some(failure) = shown.failure {
        return Some(failure.to_owned());
    }
    let Some(pictures) = &shown.pictures else {
        return Some("the sides are still being solved".to_owned());
    };
    if !pictures.current {
        return Some("the pictures are of an older view".to_owned());
    }
    (pictures.traced && pictures.progress != TracedProgress::Done)
        .then(|| "the pictures are still being traced".to_owned())
}
