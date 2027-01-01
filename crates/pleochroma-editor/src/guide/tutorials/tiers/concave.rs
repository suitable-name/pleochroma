//! The concave tools: a cylinder and a cone in the first lesson, a sphere, a disc and the
//! plunging motion in the second.

use super::{FORM, check};
use crate::guide::{Guide, GuideCategory, GuideStep, StartingState, concave_position};
use pleochroma_cut_core::{
    Design,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![cylinder_and_cone(), sphere_and_disc()]
}

/// The concave tier called `name` (case and surrounding spaces do not matter).
fn concave_called<'a>(design: &'a Design, name: &str) -> Option<&'a ConcaveTier> {
    concave_position(design, name).and_then(|at| design.concave_tiers.get(at))
}

/// Whether the concave tier called `name` has `tool` as its tool and `angle_deg` as its facet
/// angle.
fn concave_is(design: &Design, name: &str, tool: ConcaveTool, angle_deg: f64) -> bool {
    concave_called(design, name)
        .is_some_and(|tier| tier.tool == tool && (tier.angle_deg - angle_deg).abs() < 1e-6)
}

/// Whether the concave tier called `name` has `motion` as its motion.
fn concave_moves(design: &Design, name: &str, motion: ToolMotion) -> bool {
    concave_called(design, name).is_some_and(|tier| tier.motion == motion)
}

fn cylinder_and_cone() -> Guide {
    Guide::new(
        "tiers-concave-cylinder-cone",
        "Concave Tiers: Cylinder and Cone",
        "Cut a groove with a cylinder and a bevel with a cone, using the concave tier form.",
        GuideCategory::AdvancedTiers,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "A tier cut with a tool",
            "A concave tier is ground with a shaped tool instead of a flat lap, so it leaves a groove, a bowl or a dimple.",
        )
        .actions([
            "It is written on two lines: the facet line (name, angle, indices) and the tool line (tool, Turn, D/W, Position).",
            "The concave form is in the Tier tab; Concave Tier in the Add Tier menu above the tier table opens it blank, in the [[Simple]] and the [[Advanced]] interface alike.",
        ])
        .why("Concave rows come after the flat ones in the table, and nothing can meet a concave tier by name.")
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Add a cylinder groove",
            "A cylinder leaves a straight groove, like a mandrel pressed along the stone.",
        )
        .actions([
            "Open the [[Add Tier]] menu above the tier table and click [[Concave Tier]].",
            "Name: Groove",
            "Angle: -42",
            "Indices: 0, 24, 48, 72",
            "Tool: click the [[Cylinder]] tile",
            "D/W: 0.25",
            "Stroke: Back and Forth (Reciprocating).",
            "Click [[Add Concave Tier]].",
        ])
        .check("a Groove row whose detail line, under its indices, reads Concave tool.")
        .why("D/W is the tool's diameter over the girdle width, so 0.25 is a tool a quarter as wide as the stone. Turn and the Position fields (X / Y / Z) may stay blank: blank means 0.")
        .goal(
            check("a cylinder tier Groove at -42 degrees, reciprocating", |ctx| {
                concave_is(ctx.design, "Groove", ConcaveTool::Cylinder, -42.0)
                    && concave_moves(ctx.design, "Groove", ToolMotion::Reciprocating)
            }),
            "a cylinder concave tier called Groove at -42.0",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Add a cone",
            "A cone and a disc need one more number: the included angle of the tool.",
        )
        .actions([
            "Open the [[Add Tier]] menu above the tier table and click [[Concave Tier]].",
            "Name: Bevel",
            "Angle: -44",
            "Indices: 6, 30, 54, 78",
            "Tool: click the [[Cone]] tile",
            "Tool Angle: 60",
            "D/W: 0.3",
            "Click [[Add Concave Tier]].",
        ])
        .check("a Bevel row next to Groove, and Tool Angle enabled for as long as Cone is the tool.")
        .why("The Tool Angle field is enabled for a cone and a disc only, and it must lie between 0 and 180 degrees. A cylinder, circle or sphere has no angle to give.")
        .goal(
            check("a cone tier Bevel at -44 degrees with a 60 degree tool", |ctx| {
                concave_is(ctx.design, "Bevel", ConcaveTool::Cone, -44.0)
                    && concave_called(ctx.design, "Bevel")
                        .is_some_and(|tier| tier.tool_angle_deg == Some(60.0))
            }),
            "a cone concave tier called Bevel with a 60.0 degree tool",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Edit what you cut",
            "A concave tier is edited in the inspector, not in the table.",
        )
        .actions([
            "Click the Groove row: the concave form loads it.",
            "Change a field, then click [[Save Concave Tier]].",
            "The angle cell in the table is read-only for a concave row.",
        ])
        .why("A concave tier moves only among the concave rows, can be duplicated with Ctrl+D, and removing one never asks \"Remove Anyway?\" Every control is unlocked again."),
    )
}

fn sphere_and_disc() -> Guide {
    sphere_and_disc_late(sphere_and_disc_early())
}

fn sphere_and_disc_early() -> Guide {
    Guide::new(
        "tiers-concave-sphere-disc",
        "Concave Tiers: Sphere, Disc and Plunge",
        "Cut a dimple with a sphere and a groove with a disc, and choose whether the tool is stroked or plunged.",
        GuideCategory::AdvancedTiers,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "Two more tools",
            "A sphere leaves a round dimple; a disc is a wheel with a V-shaped rim.",
        )
        .actions([
            "A sphere has no angle, so its Tool Angle field stays disabled.",
            "A disc needs a tool angle, just like a cone.",
            "Stroke says whether the tool is stroked back and forth (Back and Forth) or pressed straight in (One Way).",
        ])
        .why("The form opens with Stroke on One Way, so a new tier is plunged unless you pick Back and Forth.")
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Add a sphere dimple",
            "A dimple is pressed straight in, so leave Stroke on One Way.",
        )
        .actions([
            "Open the [[Add Tier]] menu above the tier table and click [[Concave Tier]].",
            "Name: Dimple",
            "Angle: -42",
            "Indices: 0, 24, 48, 72",
            "Tool: click the [[Sphere]] tile",
            "D/W: 0.2",
            "Stroke: One Way (plunge).",
            "Click [[Add Concave Tier]].",
        ])
        .check("a Dimple row in the table, and the Tool Angle field grayed out while Sphere is chosen.")
        .why("A sphere with a tool angle is refused: the form names the field it is about, in red.")
        .goal(
            check("a sphere tier Dimple at -42 degrees, plunged", |ctx| {
                concave_is(ctx.design, "Dimple", ConcaveTool::Sphere, -42.0)
                    && concave_moves(ctx.design, "Dimple", ToolMotion::Plunge)
            }),
            "a sphere concave tier called Dimple at -42.0, plunged",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Add a disc",
            "A disc is stroked across the stone, so set Stroke to Back and Forth this time.",
        )
        .actions([
            "Open the [[Add Tier]] menu above the tier table and click [[Concave Tier]].",
            "Name: Wheel",
            "Angle: -44",
            "Indices: 12, 36, 60, 84",
            "Tool: click the [[Disc]] tile",
            "Tool Angle: 90",
            "D/W: 0.3",
            "Stroke: Back and Forth.",
            "Click [[Add Concave Tier]].",
        ])
        .check("a Wheel row in the table.")
        .why("D/W is the tool's diameter over the girdle width, so 0.3 is a wheel a little under a third of the stone wide. D/W may be larger than 1, up to 10, though a wheel wider than the stone cuts clean through it.")
        .goal(
            check("a disc tier Wheel at -44 degrees with a 90 degree tool, reciprocating", |ctx| {
                concave_is(ctx.design, "Wheel", ConcaveTool::Disc, -44.0)
                    && concave_moves(ctx.design, "Wheel", ToolMotion::Reciprocating)
                    && concave_called(ctx.design, "Wheel")
                        .is_some_and(|tier| tier.tool_angle_deg == Some(90.0))
            }),
            "a disc concave tier called Wheel with a 90.0 degree tool, reciprocating",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
}

fn sphere_and_disc_late(guide: Guide) -> Guide {
    guide
    .step(
        GuideStep::new(
            "Switch a tool to plunge",
            "Changing the motion of a tier you already added is a Save, not a new tier.",
        )
        .actions([
            "Click the Wheel row.",
            "Set Stroke to One Way.",
            "Click [[Save Concave Tier]].",
        ])
        .check("the tool line of Wheel reads plunge when you hover its Tool badge.")
        .goal(
            check("Wheel is plunged", |ctx| {
                concave_moves(ctx.design, "Wheel", ToolMotion::Plunge)
            }),
            "Wheel switched to plunge",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "What the tool line says",
            "The cutting sheet prints each concave tier as two lines in one band.",
        )
        .actions([
            "The second line holds the tool code, theta, X / Y / Z, D/W, the tool angle (for a cone or disc) and the motion.",
            "Open [[Cut Mode]] to see the same two lines while you cut.",
        ])
        .why("Every control is unlocked again."),
    )
}
