//! The developer documents of the alpha tools, compared with the program.

use pleochroma_cut_test_support::{app_source::source, markdown::Page};

/// The how-to for locating inclusions from photos, as one line.
fn locating() -> String {
    Page::open("docs/alpha/locating-inclusions-from-photos.md")
        .flat()
        .to_owned()
}

/// The text about the photos states what the purple line over them is.
#[test]
fn the_guide_names_the_purple_line() {
    let page = locating();
    let sentence = "A purple line is the crystal axis of the rough. It shows once the axis is \
                    known and the mesh is aligned.";
    assert!(page.contains(sentence), "{page}");
}

/// The text on locating says when the mesh has to be aligned to the rig again.
#[test]
fn the_guide_says_when_to_align_again() {
    let page = locating();
    let sentence = "Adding or removing inclusions does not touch the alignment.";
    assert!(page.contains(sentence), "{page}");
}

/// The text on locating says what Escape does with the window's contents.
#[test]
fn the_guide_says_what_escape_does() {
    let page = locating();
    let sentence = "Escape closes the window. Its photos and marks stay until the planner is closed.";
    assert!(page.contains(sentence), "{page}");
}

/// The text on locating says that a changed rig needs a new alignment.
#[test]
fn the_guide_says_to_align_again_after_a_new_calibration() {
    let page = locating();
    let sentence = "After the rig was changed or calibrated again, align the mesh once more; \
                    the outlines are kept.";
    assert!(page.contains(sentence), "{page}");
}

/// The text on locating says that the rig window asks before work is lost.
#[test]
fn the_guide_says_that_the_window_asks() {
    let page = locating();
    for sentence in [
        "Opening another rig drops them; the window asks first.",
        "asks before it deletes a rig",
    ] {
        assert!(page.contains(sentence), "{page}");
    }
}

/// The Name field and the text on locating say that a save over another rig asks first.
#[test]
fn the_hint_of_the_name_says_that_a_question_comes() {
    let window = source("ui/rig_window.slint").code_and_strings();
    let hint = "Under the name of another stored rig you are asked before that rig is replaced.";
    assert!(window.contains(hint));
    let page = locating();
    let sentence = "Saving under the name of another rig asks before it replaces that one.";
    assert!(page.contains(sentence), "{page}");
    let gone = "Saving under an existing name replaces that rig.";
    assert!(!window.contains(gone));
    assert!(!page.contains(gone), "{page}");
}

/// The text on locating says which photos work.
#[test]
fn the_guide_describes_which_photos_work() {
    let page = locating();
    let sentence = "or as a reduced copy of the same shape. A cropped or turned photo is refused.";
    assert!(page.contains(sentence), "{page}");
    for gone in ["must have the size its view says", "the same size as the rig says"] {
        assert!(!page.contains(gone), "{page}");
    }
}
