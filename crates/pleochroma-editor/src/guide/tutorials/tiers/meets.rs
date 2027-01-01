//! Meets and targets: named facets, millimetre targets, adopting imported meets, and pinning
//! a solved depth.

use super::{FORM, FORM_ADVANCED, TABLE_ADVANCED, check, meets_named, tier_called};
use crate::{
    adoption::adopt_all_targets,
    guide::{
        Goal, GoalContext, Group, Guide, GuideCategory, GuideStep, MeetKind, StartingState,
        goal::tier_has_meet_pick, tier_position,
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, TierTarget};

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![
        meets_named_facets(),
        meets_pick_the_corner(),
        meets_in_millimetres(),
        adopt_imported_meets(),
        pin_to_mast(),
    ]
}

const GIRDLE_WIDTH_MM: f64 = 6.5;

/// Whether the named tier has the requested millimeter target at the lesson's girdle width.
fn has_target(design: &Design, name: &str, expected: TierTarget) -> bool {
    if design.girdle_diameter_mm != Some(GIRDLE_WIDTH_MM) {
        return false;
    }

    let Some(actual) = tier_position(design, name).and_then(|at| design.tier_target(at)) else {
        return false;
    };
    match (actual, expected) {
        (TierTarget::DepthMm(actual), TierTarget::DepthMm(expected))
        | (TierTarget::TableWidthMm(actual), TierTarget::TableWidthMm(expected))
        | (TierTarget::GirdleThicknessMm(actual), TierTarget::GirdleThicknessMm(expected)) => {
            actual.is_finite() && (actual - expected).abs() < 1e-6
        }
        _ => false,
    }
}

/// Whether a tier has adopted the meet instruction its file stated.
fn is_adopted(tier: &ConstraintTier) -> bool {
    tier.imported_meet
        .as_ref()
        .is_some_and(|stated| *stated == tier.constraint)
}

/// How many tiers have adopted the imported meet their file stated.
fn adopted_count(design: &Design) -> usize {
    design.tiers.iter().filter(|tier| is_adopted(tier)).count()
}

/// The exact scale value the lesson's starting template gives the tier called `name`, read
/// from the same template the lesson starts from (`StartingState::Template` with card
/// `SOLVER_STONE`), so the lesson and its start cannot disagree.
fn starting_scale(name: &str) -> Option<f64> {
    let card = i32::try_from(SOLVER_STONE).ok()?;
    let tiers = crate::session::template_tiers(card)?;
    let tier = tiers
        .iter()
        .find(|tier| tier.name.trim().eq_ignore_ascii_case(name.trim()))?;
    match &tier.constraint {
        MeetConstraint::ScaleReference(value) => Some(*value),
        _ => None,
    }
}

/// Upper Girdle is pinned to an exact scale value other than the one the lesson's starting
/// template gave it: the template's own value, there at the start or restored by undoing the
/// meet, is not a pin.
fn pinned_to_solved_depth(ctx: &GoalContext<'_>) -> bool {
    tier_called(ctx.design, "Upper Girdle").is_some_and(|tier| {
        matches!(
            &tier.constraint,
            MeetConstraint::ScaleReference(value)
                if starting_scale("Upper Girdle").is_none_or(|start| (value - start).abs() > 1e-6)
        )
    })
}

/// The stone the Meets lessons start from: the Standard Round Brilliant (card 1).
///
/// The Rich Teaching Design would not do. Its pavilion has one tier, so naming a facet for it
/// leaves the pavilion without an exact scale value and the design stops solving. Its crown has
/// no star facets, so an unspecified vertex sinks the table onto the girdle's top edge and cuts
/// the crown away. The Standard keeps an exact scale value in every block after each step.
const SOLVER_STONE: usize = 1;

fn meets_named_facets() -> Guide {
    Guide::new(
        "tiers-meets-named-facets",
        "Meets: Named Facets",
        "Choose how a tier finds its depth: an unspecified vertex, named facets, or an exact scale value.",
        GuideCategory::AdvancedTiers,
    )
    .starting(StartingState::Template(SOLVER_STONE))
    .step(
        GuideStep::new(
            "Three ways to set a depth",
            "The Meets setting of a tier decides how its depth is found.",
        )
        .actions([
            "Unspecified Vertex: the tier closes against whatever vertex the solver finds.",
            "Named Facet(s): the tier closes against the facets you name.",
            "Exact Scale Value: you state the depth outright.",
        ])
        .why("To solve, each block of the stone (the crown, the pavilion and the girdle) needs an anchor: a tier set to Center Point, or given a depth or a girdle thickness (or, in the Advanced interface, given an exact scale value). The other tiers of that block can then meet facets or a vertex instead.")
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Meet a named facet",
            "Naming the facet a tier meets lets the solver find the depth for you.",
        )
        .actions([
            "Click the Upper Girdle row.",
            "Set Meets to Named Facet(s) (Facets segment).",
            "Facet Names: Lower Girdle, then press Enter.",
        ])
        .check("the detail line under Upper Girdle's indices reads meets Lower Girdle.")
        .why("Several names are separated by commas. The solver puts the depth where this tier's facets cut the named facets: here, where the upper girdle facets touch the lower girdle facets. The crown still has other tiers with an exact scale value, so the stone keeps solving.")
        .goal(
            check("Upper Girdle meets Lower Girdle", |ctx| {
                meets_named(ctx.design, "Upper Girdle", "Lower Girdle")
            }),
            "Upper Girdle meeting Lower Girdle",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Let the solver choose",
            "An unspecified vertex names nothing: the tier closes against whichever vertex the solver finds.",
        )
        .actions([
            "Click the Table row.",
            "Set Meets to Unspecified Vertex (Vertex segment); it applies at once.",
        ])
        .check("the Table row's detail line reads meet point.")
        .why("The solver cuts the table down to a vertex of the facets already there, and this crown, with its star facets, gives it one close to where the table was. Use it for a table you do not want to size by hand, and look at the result: on a crown of main facets only, with no star facets, the next vertex below the point where they meet is the girdle, so the table would sink there and cut the crown away. Undo (Ctrl+Z) brings the table back.")
        .goal(
            Goal::tier("Table", 0.0).with_meet(MeetKind::Unspecified),
            "Table on an unspecified vertex",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Rename a facet others meet",
            "Upper Girdle now meets Lower Girdle by name. See what happens when Lower Girdle changes its name.",
        )
        .actions([
            "Click the Lower Girdle row.",
            "Change Name to LG1 and press Enter.",
        ])
        .check("Upper Girdle's row now reads meets LG1.")
        .why("Renaming a tier updates every tier that meets it by name, in the same Undo step.")
        .goal(
            check("Upper Girdle meets LG1", |ctx| {
                tier_called(ctx.design, "LG1").is_some()
                    && meets_named(ctx.design, "Upper Girdle", "LG1")
            }),
            "Upper Girdle meeting LG1",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Names must stay unique",
            "A name is how other tiers find a tier, so two tiers may not share one.",
        )
        .actions([
            "A tier cannot be left unnamed while another tier meets it.",
            "Join several names with / to give one tier more than one name, for example P1/P2.",
        ])
        .why("Every control is unlocked again."),
    )
}

fn meets_pick_the_corner() -> Guide {
    Guide::new(
        "tiers-meets-pick-corner",
        "Meets: Pick the Corner",
        "When a tier could meet its facets in more than one corner, click the corner it is cut to.",
        GuideCategory::AdvancedTiers,
    )
    .starting(StartingState::Template(SOLVER_STONE))
    .step(
        GuideStep::new(
            "Leave the table to the solver",
            "Picking a corner works on a tier that finds its depth from other facets, so the table stops being an exact scale value first.",
        )
        .actions([
            "Click the Table row.",
            "Set Meets to Unspecified Vertex (Vertex segment); it applies at once.",
        ])
        .check("the Table row's detail line reads meet point, and the Tier tab shows a Meet Point row.")
        .why("The Meet Point row appears for a tier that meets a vertex or named facets. Without a pick, the solver takes the shallowest point where the tier's facets reach the others.")
        .goal(
            Goal::tier("Table", 0.0).with_meet(MeetKind::Unspecified),
            "Table on an unspecified vertex",
        )
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Corners to choose from",
            "A corner is a point of the stone where three facets meet. The table could be cut to any corner of the crown, not only the shallowest.",
        )
        .actions([
            "Meet Point: Chosen by the solver means no corner has been picked.",
            "[[Pick in View]] shows the stone as it is before the table is cut, with a ring on each corner the table can meet.",
        ])
        .why("Use a pick when the named facets meet in more than one corner and the solver's choice is not the one you cut.")
        .highlight("inspector_tier")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Pick the corner",
            "Clicking a ring cuts the tier to that corner and remembers which corner it is.",
        )
        .actions([
            "With the Table row selected, click [[Pick in View]] in the Meet Point row (or type M with the stone in focus).",
            "Click one of the rings on the stone. Esc leaves pick mode without changing anything.",
        ])
        .check("the Meet Point row names the tiers of the corner you clicked, and the stone is cut to it.")
        .why("The table now meets the facets of that corner by name, and the pick follows that corner when you change one of their angles.")
        .goal(
            check("Table is cut to a picked corner", |ctx| {
                tier_has_meet_pick(ctx.design, "Table")
            }),
            "Table cut to a picked corner",
        )
        .highlight("solid_viewport")
        .allow(FORM),
    )
    .step(
        GuideStep::new(
            "Forget a pick",
            "A pick is kept until you clear it or change what the tier meets.",
        )
        .actions([
            "Clear in the Meet Point row forgets the corner; the tier keeps its named facets and meets their shallowest point.",
            "Changing the Meets setting or the [[Facet Names]] of the tier forgets the pick too.",
            "Undo (Ctrl+Z) takes a pick or a clear back in one step.",
        ])
        .why("Every control is unlocked again."),
    )
}

fn meets_in_millimetres() -> Guide {
    Guide::new(
        "tiers-meets-mm-targets",
        "Meets in Millimeters",
        "State a depth, a girdle thickness or a table width in millimeters instead of scale units.",
        GuideCategory::AdvancedTiers,
    )
    .starting(StartingState::Template(5))
    .with_steps([
        girdle_width_step(),
        depth_target_step(),
        table_width_step(),
        girdle_thickness_step(),
        unreachable_target_step(),
    ])
}

fn girdle_width_step() -> GuideStep {
    GuideStep::new(
        "Give the stone a size",
        "Millimeter targets are converted through the girdle width, so the design needs one first.",
    )
    .actions([
        "Open the [[Preform]] tab in the inspector.",
        "Girdle Width (mm): 6.5, then press Enter (the value applies when you press Enter or leave the field).",
    ])
    .check("the Preform tab shows the yield figures after the next solve.")
    .why("The girdle width is the stone's real width. It turns the design's own units into millimeters; without it these targets cannot be solved.")
    .goal(
        check("girdle width is 6.5 mm", |ctx| {
            ctx.design.girdle_diameter_mm == Some(GIRDLE_WIDTH_MM)
        }),
        "a girdle width of 6.5 mm",
    )
    .highlight("preform_tab")
    .allow(&[Group::PreformTab, Group::History])
}

fn depth_target_step() -> GuideStep {
    GuideStep::new(
        "Cut to a depth",
        "Cut to Depth (mm) states how deep a facet's plane sits, measured along the mast in millimeters.",
    )
    .actions([
        "Open the [[Tiers]] tab and click the Pavilion Main row.",
        "Set Meets to Cut to Depth (mm) (Depth segment).",
        "Value (mm): 2.2, then press Enter.",
    ])
    .check("the Pavilion Main row's detail line reads 2.2 mm depth.")
    .why("The value is turned into a scale value just before each solve, so it follows the girdle width if you change it.")
    .goal(
        check("Pavilion Main has a depth target", |ctx| {
            has_target(ctx.design, "Pavilion Main", TierTarget::DepthMm(2.2))
        }),
        "a depth of 2.2 mm on Pavilion Main",
    )
    .highlight("inspector_tier")
    .allow(FORM_ADVANCED)
}

fn table_width_step() -> GuideStep {
    GuideStep::new(
        "Set the table width",
        "Table Width (mm) searches the tier's depth until the finished table is that wide.",
    )
    .actions([
        "Click the Table row.",
        "Set Meets to Table Width (mm) (Table segment).",
        "Value (mm): 3.2, then press Enter.",
    ])
    .check("the Table row's detail line reads table 3.2 mm.")
    .why("This costs several solves rather than one, so the status strip may take a moment to settle.")
    .goal(
        check("Table has a width target", |ctx| {
            has_target(ctx.design, "Table", TierTarget::TableWidthMm(3.2))
        }),
        "a width of 3.2 mm on Table",
    )
    .highlight("inspector_tier")
    .allow(FORM_ADVANCED)
}

fn girdle_thickness_step() -> GuideStep {
    GuideStep::new(
        "Set the girdle thickness",
        "Girdle Thickness (mm) searches the tier's depth until the girdle is that thick at its girdle line.",
    )
    .actions([
        "Click the Girdle row.",
        "Set Meets to Girdle Thickness (mm) (Girdle segment).",
        "Value (mm): 0.3, then press Enter.",
    ])
    .check("the Girdle row's detail line reads girdle 0.3 mm.")
    .why("Put it on the tier that makes the girdle: the girdle row itself.")
    .goal(
        check("Girdle has a thickness target", |ctx| {
            has_target(ctx.design, "Girdle", TierTarget::GirdleThicknessMm(0.3))
        }),
        "a thickness of 0.3 mm on Girdle",
    )
    .highlight("inspector_tier")
    .allow(FORM_ADVANCED)
}

fn unreachable_target_step() -> GuideStep {
    GuideStep::new(
        "When a target cannot be met",
        "A search needs a width it can reach. A table wider than the stone, for instance, has no answer.",
    )
    .actions([
        "If the status strip says a target could not be bracketed, widen or remove it.",
        "If it says a girdle thickness is out of reach, put the thickness on the girdle row.",
        "Pick another kind in Meets to remove a target: [[Facets]], [[Vertex]] or [[Center Point]], or [[Scale]] in the Advanced interface.",
    ])
    .why("Every control is unlocked again.")
}

fn adopt_imported_meets() -> Guide {
    Guide::new(
        "tiers-adopt-imported-meets",
        "Adopt Imported Meets",
        "Switch the tiers of an imported design from pinned depths to the meets its file stated.",
        GuideCategory::AdvancedTiers,
    )
    .starting(StartingState::RequiresOpenDesign)
    .step(
        GuideStep::new(
            "Open an imported design",
            "Adopt works on a design imported from a GemCad .asc file. Import pins every tier to its depth and keeps the file's own meet instruction aside.",
        )
        .actions([
            "Open a .asc file with [[File]] > [[Open]], or load an imported design from the library.",
            "Open the [[Actions for Tier]] menu (the \u{2026} button) at the end of a tier row, or right-click the row: it offers [[Adopt]]. In the Tier tab, a cyan line starting File says stands under Solved.",
        ])
        .check("Adopt in the \u{2026} menu of a tier row.")
        .why("A design you built yourself has nothing to adopt, and this lesson needs at least two tiers that offer Adopt. The Advanced interface shows Adopt; Simple hides it. To leave the lesson, close the guide with the x at the top of this panel.")
        .goal(
            check("Adopt All would switch two or more tiers", |ctx| {
                adopt_all_targets(ctx.design, None).len() >= 2
            }),
            "an imported design with meets to adopt",
        )
        .highlight("tier_table")
        .allow(&[
            Group::FileOps,
            Group::TierTable,
            Group::Advanced,
            Group::History,
        ]),
    )
    .step(
        GuideStep::new(
            "Adopt one tier",
            "Adopt switches a tier from a fixed number to the instruction its file stated.",
        )
        .actions(["Open the [[Actions for Tier]] menu (the \u{2026} button) of one row of the tier table and click [[Adopt]]."])
        .check("that row's detail line changes from a pinned scale value to a meet, and its menu no longer offers Adopt.")
        .why("A tier that meets other facets can be moved by Solve and Optimize; a pinned tier cannot. A message says how far the meet lands from the pinned depth: a file's meet text and its depth do not always agree. The Advanced interface shows Adopt; Simple hides it.")
        .goal(
            check("one tier adopted and more left", |ctx| {
                adopted_count(ctx.design) >= 1 && !adopt_all_targets(ctx.design, None).is_empty()
            }),
            "one tier adopted",
        )
        .highlight("tier_table")
        .allow(TABLE_ADVANCED),
    )
    .step(
        GuideStep::new(
            "Adopt the rest at once",
            "Adopt All does every remaining tier in one go.",
        )
        .actions(["Open the [[Tier Table Menu]] above the tier table and click [[Adopt All]]."])
        .check("no row's \u{2026} menu offers Adopt any more.")
        .why("The Advanced interface shows Adopt All. A single Ctrl+Z restores all the pinned values. The solver needs one fixed depth in each block, so one tier in each stays pinned. The message names those tiers, and their rows no longer offer Adopt.")
        .goal(
            check("every imported meet adopted", |ctx| {
                adopted_count(ctx.design) >= 2 && adopt_all_targets(ctx.design, None).is_empty()
            }),
            "every imported meet adopted",
        )
        .highlight("tier_table")
        .allow(TABLE_ADVANCED),
    )
    .step(
        GuideStep::new(
            "Adopt and Pin",
            "Adopt and Pin are opposites: Adopt trades a pinned depth for a meet, Pin trades a meet for a pinned depth.",
        )
        .actions([
            "Adopt Sel. in the multi-select bar adopts only the ticked tiers.",
            "Continue with Pin to Mast.",
        ])
        .why("Every control is unlocked again."),
    )
}

fn pin_to_mast() -> Guide {
    Guide::new(
        "tiers-pin-to-mast",
        "Pin to Mast",
        "Freeze the depth the solver found for a tier as an exact scale value.",
        GuideCategory::AdvancedTiers,
    )
    .starting(StartingState::Template(SOLVER_STONE))
    .step(
        GuideStep::new(
            "Let the solver decide a depth",
            "Pin needs a tier whose depth the solver decides, so first make Upper Girdle meet the lower girdle.",
        )
        .actions([
            "Click the Upper Girdle row.",
            "Set Meets to Named Facet(s) (Facets segment).",
            "Facet Names: Lower Girdle, then press Enter.",
        ])
        .check("the Upper Girdle row's detail line reads meets Lower Girdle.")
        .why("The stone keeps solving because the crown still has other tiers with an exact scale value.")
        .goal(
            Goal::tier("Upper Girdle", 41.0).with_meet(MeetKind::Named),
            "Upper Girdle meeting a named facet",
        )
        .highlight("inspector_tier")
        .allow(FORM_ADVANCED),
    )
    .step(
        GuideStep::new(
            "Pin the solved depth",
            "Pin takes the depth the solver found and writes it back as an exact scale value.",
        )
        .actions([
            "Wait until the status strip says the stone is solved.",
            "Open the [[Actions for Tier]] menu (the \u{2026} button) at the end of the Upper Girdle row and click [[Pin]].",
        ])
        .check("the row's detail line shows a pinned scale value, and its menu no longer offers Pin.")
        .why("Pin a tier before Optimize to hold it where it is while the other tiers move. The menu offers no Pin while a tier is unsolved or already pinned. The Advanced interface shows Pin; Simple hides it.")
        .goal(
            check(
                "Upper Girdle pinned to a solved depth",
                pinned_to_solved_depth,
            ),
            "Upper Girdle pinned to its solved depth",
        )
        .highlight("tier_table")
        .allow(TABLE_ADVANCED),
    )
    .step(
        GuideStep::new(
            "Pin and Adopt",
            "Pin turns a meet into a number. Adopt turns an imported number back into a meet.",
        )
        .actions([
            "Press Ctrl+Z to undo the pin and meet the lower girdle again.",
            "Use Adopt on an imported design to switch to the meets its file stated.",
        ])
        .why("Every control is unlocked again."),
    )
}
