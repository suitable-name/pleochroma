//! The steps that set a solve input the original has: the gear index offset and a tier's
//! cheater offset.

use super::{
    PlannedTier,
    step_builders::{entry, tier_label},
};
use crate::guide::{Goal, Group, GuideStep, GuideText, Perform, steps::TIER_STEP_EXACT};
use pleochroma_cut_core::Design;

/// The step that sets the gear index offset, right after the start step, when the original
/// has one.
pub(super) fn index_offset_step(target: &Design) -> GuideStep {
    let offset = target.meta.gear_index_offset;
    let text = format!("{offset}");
    GuideStep::new(
        "Set the gear index offset",
        "The original was cut with the gear index offset set: the wheel's zero tooth sits at \
         that offset.",
    )
    .actions([
        GuideText::from("Open [[Design Settings]] (the design summary line above the tier table)."),
        entry("[[Index offset]]", text.clone()).then(" teeth"),
        GuideText::from("Press Enter."),
    ])
    .check("the index offset in Design Settings reads the original's value.")
    .why(format!(
        "The wheel's zero tooth is set like the original's machine, so every facet sits at the \
         original's azimuth. This step shows the Advanced controls because the Index offset \
         row is among them. The value is {text} teeth."
    ))
    .goal(
        Goal::GearIndexOffset(offset),
        format!("the index offset set to {text} teeth"),
    )
    .perform(Perform::GearIndexOffset(text))
    .highlight("design_settings")
    .allow(&[Group::DesignSettings, Group::Advanced, Group::History])
}

/// The step that turns a tier by the cheater offset the original has on it, right after the
/// tier's own step.
pub(super) fn cheater_step(planned: &PlannedTier, offset_deg: f64) -> GuideStep {
    let name = planned.recipe.name.clone();
    let text = format!("{offset_deg}");
    GuideStep::new(
        GuideText::from("Turn ")
            .then(tier_label(planned))
            .then(" by its cheater offset"),
        "A cheater offset turns a tier's facets around the stone without moving its index \
         positions.",
    )
    .actions([
        GuideText::from("Pick the row called ")
            .then(GuideText::literal(&name))
            .then(" in the tier table."),
        entry("[[Cheater Offset (deg)]]", text.clone()),
        GuideText::from("Press Enter."),
    ])
    .check(
        GuideText::from("the ")
            .then(GuideText::literal(&name))
            .then(format!(" row turned by {offset_deg} degrees.")),
    )
    .why(
        "A cheater offset turns the facets of this tier a few degrees off the index wheel, as \
         the original was cut. This step shows the Advanced controls because the Cheater \
         Offset field is Advanced only.",
    )
    .goal(
        Goal::CheaterOffset {
            tier: name.clone(),
            offset_deg,
        },
        GuideText::from("tier ")
            .then(GuideText::literal(&name))
            .then(format!(
                " turned by its cheater offset of {offset_deg} degrees"
            )),
    )
    .perform(Perform::CheaterOffset { tier: name, text })
    .highlight("inspector_tier")
    .allow(TIER_STEP_EXACT)
}
