//! The pick-corner lesson's outline: the tier inspector for its first two steps and the
//! stone for the pick, with the tier form, the tier table and the history usable on the pick.

use super::{Group, GuideCatalog, WebLibrary};

/// The pick-corner lesson outlines the tier inspector for its first two steps and the stone
/// for the pick, and its pick step leaves the tier form, the tier table and the history
/// usable.
#[test]
fn the_pick_corner_lesson_outlines_the_inspector_and_the_stone() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("tiers-meets-pick-corner", WebLibrary::Unavailable)
        .expect("the pick corner lesson is offered on the web");
    assert_eq!(guide.steps.len(), 4);
    assert_eq!(guide.steps[0].highlight_target, "inspector_tier");
    assert_eq!(guide.steps[1].highlight_target, "inspector_tier");
    assert_eq!(guide.steps[2].highlight_target, "solid_viewport");
    for group in [Group::TierForm, Group::TierTable, Group::History] {
        assert!(
            guide.steps[2].allow.contains(&group),
            "the pick step leaves {group:?} usable"
        );
    }
}
