//! The steps of a "Build this design" lesson: one per flat tier (or per group of alike tiers
//! in a large design), a cheater offset step after a tier that has one, one per concave tier,
//! and the start, solve, compare and closing steps.

use super::{
    COMPARE_STEP_TITLE, DIALOG_GEARS, ExactReason, LARGE_DESIGN_TIERS, MAX_TIERS_PER_STEP, Meets,
    PlannedTier, REBUILD_ANGLE_TOL_DEG, REBUILD_MAST_REL_TOL, SOLVE_STEP_TITLE, START_STEP_TITLE,
    TIER_STEP, TIER_STEP_EXACT, TierFacts, TierRecipe, concave_step::concave_step,
    edge_steps::cheater_step, reference_copy,
};
use crate::guide::{
    ALL_GROUPS, CMD_COMPARE, Goal, Group, GuideStep, GuideText, NEW_DESIGN_CREATED, Perform,
    TierEntry,
    build_text::{
        GirdlePlace, Role, block_label, girdle_why, indices_expansion, indices_phrase, number_text,
    },
    solving_events::COMPARE_OPENED,
};
use pleochroma_cut_core::{
    Design, FreshDesignSpec, PreformShape, design::TierRef, is_legacy_123_abc,
};

/// What Next types into the Tier form for one tier of the lesson: the recipe's own fields.
fn tier_entry(recipe: &TierRecipe) -> TierEntry {
    TierEntry::add(
        &recipe.angle,
        recipe.constraint_kind,
        &recipe.constraint_text,
        &recipe.name,
        &recipe.indices,
    )
}

/// One step's worth of the lesson's body.
pub(super) enum Piece {
    /// These flat tiers (positions in the plan).
    Tiers(Vec<usize>),
    /// The cheater offset of the flat tier at this position in the plan, right after the
    /// step that adds the tier.
    Cheater(usize),
    /// This concave tier: its position in the target's concave list, and how many concave
    /// tiers the lesson has added once it is in.
    Concave { index: usize, number: usize },
}

/// Splits the lesson into steps: one per flat tier (or per group of up to
/// [`MAX_TIERS_PER_STEP`] alike, in a large design), a [`Piece::Cheater`] step right after a
/// tier that has a cheater offset, and one per concave tier, in cutting order.
pub(super) fn lesson_pieces(target: &Design, plan: &[PlannedTier]) -> Vec<Piece> {
    let group = plan.len() > LARGE_DESIGN_TIERS;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut next_flat = 0;
    let mut concave_seen = 0;
    for tier in target.cutting_order() {
        match tier {
            TierRef::Concave(index) => {
                concave_seen += 1;
                pieces.push(Piece::Concave {
                    index,
                    number: concave_seen,
                });
            }
            TierRef::Flat(_) => {
                let at = next_flat;
                next_flat += 1;
                if group
                    && let Some(Piece::Tiers(last)) = pieces.last_mut()
                    && last.len() < MAX_TIERS_PER_STEP
                    && last.first().is_some_and(|&first| {
                        plan[first].block == plan[at].block && plan[first].role == plan[at].role
                    })
                {
                    last.push(at);
                } else {
                    pieces.push(Piece::Tiers(vec![at]));
                }
                if plan[at].cheater_offset_deg.is_some() {
                    pieces.push(Piece::Cheater(at));
                }
            }
        }
    }
    pieces
}

/// The body steps, in cutting order.
pub(super) fn lesson_steps(target: &Design, plan: &[PlannedTier]) -> Vec<GuideStep> {
    let gear = target.meta.gear_teeth_abs();
    let concave_codes = target.tier_codes().concave;
    lesson_pieces(target, plan)
        .iter()
        .map(|piece| match piece {
            Piece::Tiers(positions) if positions.len() == 1 => tier_step(plan, positions[0], gear),
            Piece::Tiers(positions) => group_step(plan, positions, gear),
            Piece::Cheater(at) => {
                cheater_step(&plan[*at], plan[*at].cheater_offset_deg.unwrap_or(0.0))
            }
            Piece::Concave { index, number } => {
                let code = concave_codes
                    .get(*index)
                    .map_or("", |label| label.code.as_str());
                concave_step(&target.concave_tiers[*index], code, *number)
            }
        })
        .collect()
}

/// Whether the Girdle Facet Preset (90°, Scale = 1) fills in this tier: a girdle at exactly
/// 90 degrees that states its depth.
fn girdle_preset_fits(planned: &PlannedTier) -> bool {
    planned.role == Role::Girdle
        && planned.meets.is_exact()
        && (planned.angle_deg - 90.0).abs() < 1e-9
}

/// A form label followed by the value the learner types. Only the value is literal.
pub(super) fn entry(label: &str, value: impl Into<String>) -> GuideText {
    GuideText::from(label)
        .then(": ")
        .then(GuideText::literal(value))
}

/// The Angle field's action line.
fn angle_line(planned: &PlannedTier) -> GuideText {
    let line = entry("[[Angle]] (deg)", &planned.recipe.angle);
    if planned.angle_deg == 0.0 && planned.angle_deg.is_sign_negative() {
        line.then(" (minus zero: the minus sign makes this the culet, not the table)")
    } else if girdle_preset_fits(planned) {
        line.then(
            " (or click [[Girdle Facet Preset (90\u{b0}, Scale = 1)]], which also sets [[Meets]])",
        )
    } else {
        line
    }
}

/// The sentence on what the Girdle Facet Preset fills in, when it fits `planned`.
fn girdle_preset_note(planned: &PlannedTier) -> Option<GuideText> {
    if !girdle_preset_fits(planned) {
        return None;
    }
    let one = planned
        .recipe
        .constraint_text
        .parse::<f64>()
        .is_ok_and(|value| (value - 1.0).abs() < 1e-9);
    Some(if one {
        GuideText::from(
            "Girdle Facet Preset (90\u{b0}, Scale = 1) fills in Angle 90 and Meets: Scale with \
             Scale Value 1, so with it only Name and Indices are left to type.",
        )
    } else {
        GuideText::from(
            "Girdle Facet Preset (90\u{b0}, Scale = 1) fills in Angle 90 and Meets: Scale with \
             Scale Value 1; change the Scale Value to ",
        )
        .then(GuideText::literal(&planned.recipe.constraint_text))
        .then(" to match this design.")
    })
}

/// The sentence that says why a step shows the Advanced controls, when `needed`.
const fn advanced_note(needed: bool) -> &'static str {
    if needed {
        " This step shows the Advanced controls because the Simple interface leaves Scale out \
         of the Meets choices."
    } else {
        ""
    }
}

/// Keep each facet name separate from the punctuation of a list or sentence.
fn facet_list(names: &[String], last_separator: &str) -> GuideText {
    let mut list = GuideText::default();
    for (index, name) in names.iter().enumerate() {
        if index != 0 {
            list.push(if index + 1 == names.len() {
                last_separator
            } else {
                ", "
            });
        }
        list.push(GuideText::literal(name));
    }
    list
}

/// What to type after "Meets:".
///
/// The segment the tier form shows for the kind and, when the kind has one, the label and
/// value of its field. The vertex segment takes no value.
fn meets_text(planned: &PlannedTier) -> GuideText {
    let kind = planned.meets.kind();
    let segment = format!("[[{}]]", kind.segment());
    let field = kind.value_field().unwrap_or_default();
    match &planned.meets {
        Meets::Exact(_) => GuideText::from(format!("{segment} \u{2014} [[{field}]]: "))
            .then(GuideText::literal(&planned.recipe.constraint_text)),
        Meets::Named(names) => GuideText::from(format!("{segment} \u{2014} [[{field}]]: "))
            .then(facet_list(names, ", ")),
        Meets::Unspecified => GuideText::from(segment),
    }
}

/// What to type after "Indices:".
fn indices_line(planned: &PlannedTier, gear: u32) -> GuideText {
    if planned.indices_text.blank {
        return GuideText::from("leave blank");
    }
    let typed = &planned.indices_text.typed;
    let mut line = GuideText::literal(typed);
    if let Some(expansion) = indices_expansion(typed, &planned.indices, gear) {
        line.push(" (that is ");
        line.push(GuideText::literal(expansion));
        line.push(")");
    }
    line
}

/// The goal of a tier step: the tier is in the design.
fn tier_goal(planned: &PlannedTier) -> Goal {
    Goal::TierMatches {
        name: planned.recipe.name.clone(),
        angle_deg: planned.angle_deg,
        tol_deg: REBUILD_ANGLE_TOL_DEG,
        indices: Some(if planned.indices_text.blank {
            Vec::new()
        } else {
            planned.indices.clone()
        }),
        constraint_kind: Some(planned.meets.kind()),
    }
}

/// The facets of a named meet in a sentence: `the P1 facets`, `P1 and G1`, `P1, P2 and G1`.
fn meeting_facets(names: &[String]) -> GuideText {
    match names {
        [] => GuideText::from("its neighbors"),
        [only] => GuideText::from("the ")
            .then(GuideText::literal(only))
            .then(" facets"),
        _ => facet_list(names, " and "),
    }
}

/// The sentence on why a tier states its meets the way it does.
pub(super) fn meets_reason(planned: &PlannedTier) -> GuideText {
    let reason = match &planned.meets {
        Meets::Exact(ExactReason::Anchor) => format!(
            "This is the first {} tier, so it sets that block's size: state its depth with \
             Meets: Scale. The editor needs one such anchor in every block it solves.",
            block_label(planned.block)
        ),
        Meets::Exact(ExactReason::NoMeetPoint) => {
            "On the stone cut so far no corner lies where this tier ends, so there is no meet \
             point to name: state its depth directly with Meets: Scale."
                .to_owned()
        }
        Meets::Exact(ExactReason::NoMeetInfo) => {
            "The original does not say which facets this tier meets, so state its depth \
             directly with Meets: Scale."
                .to_owned()
        }
        Meets::Exact(ExactReason::MeetsLater) => {
            "The facets the original meets are cut later in the lesson, so state this depth \
             directly with Meets: Scale."
                .to_owned()
        }
        Meets::Exact(ExactReason::Missed(percent)) => format!(
            "Meeting its neighbors would put this tier about {percent:.1} percent away from \
             the original, so state its depth directly with Meets: Scale."
        ),
        Meets::Exact(ExactReason::Unplaced) => {
            "The editor could not cut this tier to a meet in the lesson's check, so state its \
             depth directly with Meets: Scale."
                .to_owned()
        }
        Meets::Exact(ExactReason::AfterMissed) => {
            "A tier cut before this one could not be placed by its meet, so this depth is \
             stated directly with Meets: Scale as well."
                .to_owned()
        }
        Meets::Exact(ExactReason::Everything) => {
            "Meeting facets does not reproduce this design reliably, so every depth is stated \
             directly with Meets: Scale."
                .to_owned()
        }
        Meets::Exact(ExactReason::TooLarge) => {
            "This is a large design, so every depth after the anchors is stated directly with \
             Meets: Scale. That keeps the lesson quick to check."
                .to_owned()
        }
        Meets::Named(names) => {
            return GuideText::from("Meets: Facets cuts this tier to the point where ")
                .then(meeting_facets(names))
                .then(" meet, so you do not have to look up its depth.");
        }
        Meets::Unspecified => {
            "Meets: Vertex lets the solver find the vertex this tier closes against, so you do \
             not have to look up its depth."
                .to_owned()
        }
    };
    reason.into()
}

/// What a step title calls a tier: its cutting-sheet code, then its name when that says more.
///
/// `P1 Pavilion Main` is code and name. A name that is old-style (`1`, `A`) or equal to the
/// code gives the code alone; with no code on record the title is the name alone.
pub(super) fn tier_label(planned: &PlannedTier) -> GuideText {
    let name = planned.recipe.name.trim();
    if planned.code.is_empty() {
        return GuideText::literal(name);
    }
    let code = GuideText::literal(&planned.code);
    if name.is_empty() || is_legacy_123_abc(name) || name.eq_ignore_ascii_case(&planned.code) {
        code
    } else {
        code.then(" ").then(GuideText::literal(name))
    }
}

/// The explanation under `plan[at]`'s step.
///
/// The girdle's sentence depends on where the tier stands in the lesson; the other roles
/// keep their own.
fn role_why(plan: &[PlannedTier], at: usize) -> &'static str {
    let planned = &plan[at];
    if planned.role == Role::Girdle {
        let place = if at == 0 {
            GirdlePlace::FirstOfLesson
        } else if plan[..at]
            .iter()
            .any(|earlier| earlier.role == Role::Girdle)
        {
            GirdlePlace::FurtherGirdleTier
        } else {
            GirdlePlace::FirstGirdleTier
        };
        girdle_why(place)
    } else {
        planned.role.why()
    }
}

/// The step that adds one flat tier.
fn tier_step(plan: &[PlannedTier], at: usize, gear: u32) -> GuideStep {
    let planned = &plan[at];
    let number = at + 1;
    let total = plan.len();
    let name = &planned.recipe.name;
    let actions = [
        GuideText::from("Click [[+ Add Tier]]."),
        angle_line(planned),
        GuideText::from("[[Meets]]: ").then(meets_text(planned)),
        entry("[[Name]]", name),
        GuideText::from("[[Indices]]: ").then(indices_line(planned, gear)),
        GuideText::from("Click [[Add This Tier]]."),
    ];
    let mut why = GuideText::from(role_why(plan, at))
        .then(" ")
        .then(meets_reason(planned));
    if let Some(note) = girdle_preset_note(planned) {
        why.push(" ");
        why.push(note);
    }
    GuideStep::new(
        GuideText::from("Add ")
            .then(tier_label(planned))
            .then(format!(" ({})", planned.role.label())),
        format!("Tier {number} of {total}. {}", planned.role.blurb()),
    )
    .actions(actions)
    .check(
        GuideText::from("a ")
            .then(GuideText::literal(name))
            .then(" row in the tier table."),
    )
    .why(why.then(advanced_note(planned.meets.is_exact())))
    .goal(
        tier_goal(planned),
        GuideText::from("tier ")
            .then(GuideText::literal(name))
            .then(" at ")
            .then(GuideText::literal(&planned.recipe.angle))
            .then(" with ")
            .then(indices_phrase(&planned.indices_text, &planned.indices)),
    )
    .perform(Perform::Tier(tier_entry(&planned.recipe)))
    .highlight("inspector_tier")
    .allow(if planned.meets.is_exact() {
        TIER_STEP_EXACT
    } else {
        TIER_STEP
    })
}

/// The step that adds several flat tiers of one kind, as a checklist.
fn group_step(plan: &[PlannedTier], positions: &[usize], gear: u32) -> GuideStep {
    let tiers: Vec<&PlannedTier> = positions.iter().map(|&at| &plan[at]).collect();
    let (Some(first), Some(last)) = (tiers.first(), tiers.last()) else {
        return GuideStep::new("Add tiers", "Add the tiers listed.");
    };
    let mut actions = vec![GuideText::from(
        "For each tier below: click [[+ Add Tier]], fill in the fields as listed, and \
         click [[Add This Tier]].",
    )];
    for planned in &tiers {
        actions.push(
            GuideText::literal(&planned.recipe.name)
                .then(": angle ")
                .then(GuideText::literal(&planned.recipe.angle))
                .then(", indices ")
                .then(indices_line(planned, gear))
                .then(", meets ")
                .then(meets_text(planned)),
        );
    }
    let first_name = &first.recipe.name;
    let last_name = &last.recipe.name;
    let names = GuideText::literal(first_name)
        .then(" to ")
        .then(GuideText::literal(last_name));
    // The title says which rows of the sheet the step covers, so it names the codes; the
    // names are in the checklist below.
    let first_code = if first.code.is_empty() {
        first_name
    } else {
        &first.code
    };
    let last_code = if last.code.is_empty() {
        last_name
    } else {
        &last.code
    };
    let anchors = tiers
        .iter()
        .any(|planned| matches!(planned.meets, Meets::Exact(ExactReason::Anchor)));
    let note = if anchors {
        format!(
            " The first tier of the {} sets that block's size, so it states its depth with \
             Meets: Scale.",
            block_label(first.block)
        )
    } else {
        String::new()
    };
    let needs_advanced = tiers.iter().any(|planned| planned.meets.is_exact());
    GuideStep::new(
        GuideText::from("Add ")
            .then(GuideText::literal(first_code))
            .then(" to ")
            .then(GuideText::literal(last_code))
            .then(format!(" ({})", first.role.plural())),
        format!(
            "Tiers {} to {} of {}. {}",
            positions[0] + 1,
            positions[positions.len() - 1] + 1,
            plan.len(),
            first.role.blurb()
        ),
    )
    .actions(actions)
    .check(
        GuideText::from("rows ")
            .then(names.clone())
            .then(" in the tier table."),
    )
    .why(format!(
        "{} This is a large design, so these {} tiers share one step.{note}{}",
        role_why(plan, positions[0]),
        tiers.len(),
        advanced_note(needs_advanced)
    ))
    .goal(
        Goal::All(tiers.iter().map(|planned| tier_goal(planned)).collect()),
        GuideText::from("tiers ").then(names),
    )
    .perform(Perform::Sequence(
        tiers
            .iter()
            .map(|planned| Perform::Tier(tier_entry(&planned.recipe)))
            .collect(),
    ))
    .highlight("inspector_tier")
    .allow(if needs_advanced {
        TIER_STEP_EXACT
    } else {
        TIER_STEP
    })
}

/// The first step: a new design with the original's gear, symmetry and preform (its sizes
/// rounded up to two decimals, [`lesson_preform`]: the text and what Next types agree).
pub(super) fn start_step(
    target: &Design,
    spec: &FreshDesignSpec,
    title: GuideText,
    step_count: usize,
) -> GuideStep {
    let meta = &target.meta;
    let gear = meta.gear_teeth_abs();
    let symmetry = meta.symmetry_order;
    let preform = &spec.preform;
    let shape = match &preform.shape {
        PreformShape::Block => "Block",
        PreformShape::Cylinder { .. } => "Cylinder",
        PreformShape::Planes(_) => "Planned piece",
    };
    let gear_line = if DIALOG_GEARS.contains(&gear) {
        format!("[[Index Gear]]: {gear}.")
    } else {
        format!("[[Index Gear]]: Custom, then Custom Teeth: {gear}.")
    };
    let mirror = if meta.mirror { "on" } else { "off" };
    let repeat = if symmetry > 0 && gear.is_multiple_of(symmetry) {
        format!(" put one repeat every {} teeth", gear / symmetry)
    } else {
        String::new()
    };
    let mirror_note = if meta.mirror {
        "Mirror on means each repeat is also mirrored."
    } else {
        "Mirror off means each repeat is cut once and not mirrored."
    };
    // The New Design form as the actions describe it: Empty, this preform, gear, symmetry and
    // mirror, no material.
    let create = Perform::NewDesign {
        template_index: 0,
        spec: Box::new(spec.clone()),
    };
    let mut step = GuideStep::new(
        START_STEP_TITLE,
        GuideText::from("This lesson rebuilds ").then(title).then(format!(
            " in {step_count} steps, one tier at a time in cutting order, and ends by comparing \
             your stone with the original."
        )),
    )
    .actions([
        "Choose [[File]] > [[New Design...]] in the command bar (or in the [[File]] menu at the top of the window).".to_owned(),
        "[[Start From]]: [[Empty]].".to_owned(),
        format!(
            "[[Preform]] Shape: {shape} \u{2014} Half-Width {}, Length / Width {}, Depth {}.",
            number_text(preform.half_width, 2),
            number_text(preform.length_over_width, 2),
            number_text(preform.depth, 2)
        ),
        format!("{gear_line} Symmetry Order: {symmetry}. Mirror: {mirror}."),
        "Starting Material: (none).".to_owned(),
        "Click [[Create]].".to_owned(),
    ])
    .check("the preform in the viewport, with a \"no tiers yet\" hint above it.")
    .why(format!(
        "{gear} teeth with {symmetry}-fold symmetry{repeat}. {mirror_note} The preform is only \
         the rough the stone is cut from: every tier you add trims it, so its size matters \
         only in being bigger than the finished stone. The original stays untouched in the \
         library; you build in a new design."
    ))
    .goal(
        Goal::All(vec![
            Goal::Event(NEW_DESIGN_CREATED.to_owned()),
            Goal::FreshDesign {
                gear_teeth: gear,
                symmetry_order: symmetry,
                mirror: meta.mirror,
            },
        ]),
        format!("a new design with {gear} teeth and {symmetry}-fold symmetry"),
    )
    .highlight("new_design_dialog")
    .allow(&[Group::NewDesign]);
    step.perform = Some(create);
    step
}

/// The step that solves the rebuilt design.
pub(super) fn solve_step() -> GuideStep {
    GuideStep::new(
        SOLVE_STEP_TITLE,
        "Solve computes every tier's depth and checks that the result is a closed stone.",
    )
    .actions([
        "Click [[Solve]] on the command bar (or press F5).",
        "Read the status strip at the bottom of the Tiers tab.",
    ])
    .check("the status strip reports \"Closed solid\" and the stone's volume.")
    .why(
        "If auto-solve already finished, this step completes by itself. A message that a block \
         has no anchor, that there is no solid to draw or that a tier does not close the stone \
         says where to look: compare the angle, the indices and the Meets setting with the step \
         that added the tier.",
    )
    .goal(Goal::SolvedClosed, "a solve that closes")
    .perform(Perform::solve())
    .highlight("solve_button")
    .allow(&[
        Group::Solve,
        Group::TierForm,
        Group::TierTable,
        Group::History,
    ])
}

/// The step that compares the rebuild with the original.
pub(super) fn compare_step(target: &Design, facts: &TierFacts) -> GuideStep {
    let rebuilt = Goal::DesignRebuilt {
        target: Box::new(reference_copy(target, facts)),
        angle_tol_deg: REBUILD_ANGLE_TOL_DEG,
        mast_rel_tol: REBUILD_MAST_REL_TOL,
        target_masts: facts.masts.clone(),
    };
    let goal = Goal::All(vec![rebuilt, Goal::Event(COMPARE_OPENED.to_owned())]);
    GuideStep::new(
        COMPARE_STEP_TITLE,
        "Your stone is solved. The last check lines it up against the original design.",
    )
    .actions([
        "Click [[Compare...]] on the command bar. The original is held as the [[Baseline]], \
         so the button is ready as soon as this step opens.",
        "Read the table: every row should read Same.",
        "Click [[Compare Visually...]] to see the original and your stone side by side.",
    ])
    .check("the Compare to Baseline table with every row reading Same.")
    .why(
        "This step finishes once the table is open and every tier is cut as in the original \
         with every solved depth within about one percent of it. A row that reads Changed is \
         a tier whose angle, indices or depth differs; Added or Removed is a tier whose name \
         does not match the original's. Next opens the table for you; if the stone will not \
         match, Skip Step goes on without a match.",
    )
    .goal(
        goal,
        "a design that matches the original, and the comparison opened",
    )
    .perform(Perform::command(CMD_COMPARE))
    .allow(&[
        Group::Advanced,
        Group::Solve,
        Group::TierForm,
        Group::TierTable,
        Group::History,
    ])
}

/// The closing reading step.
pub(super) fn final_step(target: &Design, title: GuideText) -> GuideStep {
    let mut actions = vec![
        GuideText::from("Save your rebuild with Save (Ctrl+S), or keep editing."),
        GuideText::from("Open the original from the Library any time to look at it again."),
    ];
    if let Some(material) = target
        .material
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        actions.push(
            GuideText::from("The original is cut in ")
                .then(GuideText::literal(material))
                .then(": set [[Material]] to ")
                .then(GuideText::literal(material))
                .then(" in the Stone tab of the side panel (Ctrl+Alt+1) to see the same margins."),
        );
    }
    GuideStep::new(
        GuideText::from("Your rebuild of ").then(title),
        "A new design built tier by tier from the original's cutting sheet.",
    )
    .actions(actions)
    .why(
        "Every control is unlocked again. Change one angle and watch what moves, or run \
         [[Compare...]] again to see exactly what differs from the [[Baseline]].",
    )
    .allow(ALL_GROUPS)
}
