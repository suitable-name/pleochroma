//! An overlay of a figure lesson whose `from` line no longer is the catalogue's is reported.

use super::super::overlay::{GuideOverlay, StepOverlay, adapt_with_overlays};
use crate::guide::{GuideCatalog, screen_text};

/// Fails when a `from` line that names the card by a title the catalogue does not use is
/// applied without a report, or when the current line is reported.
#[test]
fn a_stale_from_line_of_a_figure_lesson_is_reported() {
    const CURRENT: &str =
        "Two more numbers stand under the figures card over the picture once a stone has an axis.";
    const OUTDATED: &str =
        "Two more numbers join the figures card over the picture once a stone has an axis.";
    const REPLACED: &str = "Two more figures join the metrics.";

    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .get("materials-orient-sapphire")
        .expect("the sapphire lesson exists");
    for (from, stale) in [(CURRENT, false), (OUTDATED, true)] {
        let overlay = GuideOverlay::new("materials-orient-sapphire")
            .step(StepOverlay::of("Read the Doubling").line(from, REPLACED));
        let (adapted, problems) = adapt_with_overlays(guide, [&overlay]);
        assert_eq!(!problems.is_empty(), stale, "{from:?}: {problems:#?}");
        let step = adapted
            .steps
            .iter()
            .find(|step| step.title == "Read the Doubling")
            .expect("the lesson reads the Doubling");
        let expected = if stale { CURRENT } else { REPLACED };
        assert_eq!(step.intro, screen_text(expected));
    }
}
