//! The Optimize tab's Vary Anchored Tiers tick follows the design epoch.

use super::super::VaryTick;

#[test]
fn a_new_or_template_design_returns_a_touched_vary_tick_to_the_designs_default() {
    let mut tick = VaryTick::default();
    assert!(
        tick.enter(1),
        "the first design starts the tick from its default"
    );
    assert!(
        tick.value(true, false),
        "an untouched tick takes the design's default"
    );
    assert!(
        !VaryTick::default().value(false, true),
        "an untouched tick takes a design default of off"
    );
    tick.touch();
    assert!(tick.touched());
    assert!(
        !tick.value(true, false),
        "the cutter's untick outlives edits to the same design"
    );
    assert!(!tick.enter(1), "an edit within one design is no new design");
    assert!(
        !tick.value(true, false),
        "the cutter's choice still stands after an edit"
    );
    assert!(
        tick.enter(2),
        "a new or template design is a new design epoch"
    );
    assert!(!tick.touched());
    assert!(
        tick.value(true, false),
        "a new design returns the tick to its default again"
    );
    tick.touch();
    assert!(
        tick.value(false, true),
        "a touched tick keeps the value the cutter set"
    );
}
