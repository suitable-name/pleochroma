//! The Paths names and run form values expected by the web lesson.

use super::{check_labels, check_web_lesson};
use pleochroma_editor::{
    explore_view::{RunSize, TiltRating},
    guide::Platform,
};

#[test]
fn the_paths_lesson_uses_the_reviewed_web_controls() {
    let labels = RunSize::ALL.map(RunSize::label);
    assert_eq!(labels, ["Quick", "Standard", "Thorough"]);
    check_labels(Platform::Web, &labels);
    let tilts = [TiltRating::Narrow.label(), TiltRating::Wide.label()];
    assert_eq!(tilts, ["±30°", "±90° (all tilts)"]);
    check_labels(Platform::Web, &tilts);
    check_web_lesson(
        "optimizing-explore-paths",
        &[
            "Optimize",
            "Paths",
            "Look at This Design",
            "Quick",
            "Explore Paths",
            "Preview",
            "Back to Paths",
            "More",
            "All Paths",
            "Apply",
            "Undo",
        ],
    );
}
