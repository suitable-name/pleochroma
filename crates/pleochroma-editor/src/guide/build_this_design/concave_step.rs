//! The step that adds one concave tier, and the form fields it prints.

use super::{REBUILD_ANGLE_TOL_DEG, step_builders::entry};
use crate::{
    guide::{Goal, GuideStep, GuideText, Perform, steps::TIER_STEP},
    loading::concave_tier_form_fields,
};
use pleochroma_cut_core::design::ConcaveTier;

/// The lesson trims the two text fields. Use the same full-precision form formatter
/// for the printed actions, the verification save and Next, including fractional indices.
pub(super) fn taught_concave(tier: &ConcaveTier) -> ConcaveTier {
    ConcaveTier {
        name: tier.name.trim().to_owned(),
        instructions: tier.instructions.trim().to_owned(),
        ..tier.clone()
    }
}

/// The step that adds one concave tier. `code` is the tier's code in the target's cutting
/// order (`P3`: it continues the count of the flat pavilion tiers), empty when none is on record.
pub(super) fn concave_step(tier: &ConcaveTier, code: &str, number: usize) -> GuideStep {
    let taught = taught_concave(tier);
    let fields = concave_tier_form_fields(&taught);
    let typed_name = fields.name.as_str();
    let name = if typed_name.is_empty() {
        GuideText::from("(no name)")
    } else {
        GuideText::literal(typed_name)
    };
    let label = if code.is_empty() || name.as_str().eq_ignore_ascii_case(code) {
        name.clone()
    } else {
        GuideText::literal(code).then(" ").then(name.clone())
    };
    let mut actions = vec![
        GuideText::from(
            "Open the [[Add Tier]] menu above the tier table and click [[Concave Tier]].",
        ),
        entry("[[Name]]", typed_name),
        entry("[[Angle]] (deg)", fields.angle_deg.as_str()),
        entry("[[Indices]]", fields.indices.as_str()),
    ];
    if !fields.instructions.is_empty() {
        actions.push(entry("Note", fields.instructions.as_str()));
    }
    actions.push(GuideText::from(format!(
        "Tool: {:?} ({})",
        tier.tool, fields.tool
    )));
    actions.push(
        entry("Turn (deg)", fields.tool_azimuth_deg.as_str())
            .then("; ")
            .then(entry("Position X", fields.x.as_str()))
            .then(", ")
            .then(entry("Y", fields.y.as_str()))
            .then(", ")
            .then(entry("Z", fields.z.as_str())),
    );
    actions.push(entry("D/W", fields.diameter_ratio.as_str()));
    if !fields.tool_angle_deg.is_empty() {
        actions.push(entry("Tool Angle (deg)", fields.tool_angle_deg.as_str()));
    }
    actions.push(GuideText::from(if fields.reciprocating {
        "Stroke: Back and Forth (reciprocating)"
    } else {
        "Stroke: One Way (plunge)"
    }));
    actions.push(GuideText::from("Click [[Add Concave Tier]]."));
    GuideStep::new(
        GuideText::from("Add ")
            .then(label)
            .then(format!(" (concave tier {number})")),
        "A concave tier is cut with a shaped tool instead of a flat lap.",
    )
    .actions(actions)
    .check(
        GuideText::from("a ")
            .then(name)
            .then(" row with a Tool badge in the tier table."),
    )
    .why(
        GuideText::from(
            "Concave tiers are cut after the flat facets of their section. On the cutting sheet \
             this one reads: ",
        )
        .then(GuideText::literal(tier.second_line_fields().join("  ")))
        .then("."),
    )
    .goal(
        Goal::ConcaveTierMatches {
            tier: Box::new(taught.clone()),
            tol_deg: REBUILD_ANGLE_TOL_DEG,
        },
        format!("concave tier {number} to match the original"),
    )
    .perform(Perform::AddConcaveTier(Box::new(taught)))
    .highlight("tier_table")
    .allow(TIER_STEP)
}
