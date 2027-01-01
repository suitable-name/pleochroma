//! Following a "Build this design" lesson in a real editor session, and judging the finished
//! rebuild on its own solved depths.

use super::{dialog_design, holds, plan_of, step_titled, type_recipe};
use crate::{
    EditorSession,
    guide::{
        BuildPlan, COMPARE_STEP_TITLE, Goal, GoalContext, Guide, MAX_TIERS_PER_STEP,
        NEW_DESIGN_CREATED, Perform, SOLVE_STEP_TITLE, goal_met, reference_design,
        solving_events::COMPARE_OPENED,
    },
    loading::{concave_tier_form_fields, parse_concave_tier_form},
    tier_save::{concave_name_clash, concave_tier_add_edit},
};
use pleochroma_cut_core::{Design, Edit, design::ConcaveTier};

/// The desktop fills the form from Perform, then parses it and checks the name on Save.
/// Applying the edit alone would allow duplicate names for undo and replay.
pub(super) fn concave_add(design: &Design, tier: &ConcaveTier) -> Result<Edit, String> {
    let fields = concave_tier_form_fields(tier);
    let parsed = parse_concave_tier_form(&fields, design.meta.gear_teeth)
        .map_err(|error| error.to_string())?;
    if let Some(clash) = concave_name_clash(design, None, &parsed.name) {
        return Err(clash.message);
    }
    Ok(concave_tier_add_edit(design, parsed))
}

/// Plays the lesson from its first step: every step waits until its effect is in, and is done
/// once it is. Returns the finished session.
///
/// A tier step types the next recipe until its goal holds. A concave step fills the desktop
/// form from [`Perform::AddConcaveTier`] and checks the name against the tiers already saved.
/// The gear index offset and cheater offset steps use the text of their own perform.
pub fn follow_lesson(target: &Design, plan: &BuildPlan) -> EditorSession {
    let steps = &plan.guide.steps;
    let mut session = dialog_design(target);
    let events = vec![NEW_DESIGN_CREATED.to_owned()];
    let start = &steps[0];
    assert!(
        !goal_met(&start.goal, &GoalContext::new(&session.design)),
        "the start step waits for the New Design event"
    );
    assert!(
        goal_met(
            &start.goal,
            &GoalContext::new(&session.design).events(&events)
        ),
        "a design the dialog made for the original's gear completes the start step"
    );
    let mut recipes = plan.recipes.iter();
    for step in &steps[1..steps.len() - 3] {
        assert!(
            !holds(&step.goal, &session.design),
            "{:?} must wait for its effect",
            step.title
        );
        match &step.goal {
            Goal::ConcaveTierMatches { .. } => {
                let Some(Perform::AddConcaveTier(tier)) = step.perform.as_ref() else {
                    panic!("{:?} has no concave tier recipe", step.title);
                };
                let edit = concave_add(&session.design, tier)
                    .unwrap_or_else(|error| panic!("the form refused {}: {error}", tier.name));
                session.apply(edit).expect("add the concave tier");
            }
            Goal::GearIndexOffset(offset) => {
                let Some(Perform::GearIndexOffset(text)) = step.perform.as_ref() else {
                    panic!("{:?} has no index offset recipe", step.title);
                };
                assert_eq!(text.parse::<f64>().ok(), Some(*offset));
                session
                    .apply(Edit::SetGearIndexOffset { teeth: *offset })
                    .expect("set the index offset");
            }
            Goal::CheaterOffset {
                tier: name,
                offset_deg,
            } => {
                let at = session
                    .design
                    .tiers
                    .iter()
                    .position(|tier| tier.name.eq_ignore_ascii_case(name.trim()))
                    .unwrap_or_else(|| panic!("no tier called {name:?}"));
                let Some(Perform::CheaterOffset { tier, text }) = step.perform.as_ref() else {
                    panic!("{:?} has no cheater offset recipe", step.title);
                };
                assert_eq!(tier, name);
                assert_eq!(text.parse::<f64>().ok(), Some(*offset_deg));
                session
                    .apply(Edit::SetCheaterOffset {
                        index: at,
                        offset_deg: Some(*offset_deg),
                    })
                    .expect("set the cheater offset");
            }
            _ => {
                let mut added = 0;
                while !holds(&step.goal, &session.design) {
                    let recipe = recipes
                        .next()
                        .unwrap_or_else(|| panic!("{:?} never completes", step.title));
                    type_recipe(&mut session, recipe);
                    added += 1;
                }
                assert!(
                    added <= MAX_TIERS_PER_STEP,
                    "{:?} takes {added} tiers",
                    step.title
                );
            }
        }
        assert!(
            holds(&step.goal, &session.design),
            "{:?} is done once its effect is in",
            step.title
        );
    }
    assert!(recipes.next().is_none(), "every recipe belongs to a step");
    session
}

/// The solved depths of `design`'s flat tiers, in its own tier order: the editor's own solve of
/// the rebuild, never the original's depths.
pub fn own_masts(design: &Design) -> Vec<f64> {
    let analysis = crate::retarget::validity::analyze(design, false)
        .expect("the rebuild solves to a closed stone");
    analysis.solved.iter().map(|tier| tier.mast).collect()
}

/// The solved depth of every tier of `design` the lesson's original has under the same name:
/// the original's own depths. Only for the tests that check the compare goal against the
/// original on purpose, like the missing-concave-tier check; a faithful rebuild is judged with
/// its own solved depths ([`own_masts`]).
pub fn masts_from_original(guide: &Guide, design: &Design) -> Vec<f64> {
    let original = reference_design(guide).expect("a build lesson holds its original");
    design
        .tiers
        .iter()
        .map(|tier| {
            let at = original
                .design
                .tiers
                .iter()
                .position(|candidate| candidate.name == tier.name)
                .unwrap_or_else(|| panic!("the original has no tier {:?}", tier.name));
            original.masts[at]
        })
        .collect()
}

/// The compare step holds for `design` solved to its own closed depths with the table opened,
/// and not before it is solved.
pub fn assert_compare_met(plan: &BuildPlan, design: &Design) {
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let masts = own_masts(design);
    let opened = [COMPARE_OPENED.to_owned()];
    let ctx = GoalContext::new(design)
        .solved_closed(true)
        .solved_masts(&masts);
    assert!(
        goal_met(&compare.goal, &ctx.events(&opened)),
        "a faithful rebuild completes the compare step"
    );
    assert!(
        !goal_met(&compare.goal, &GoalContext::new(design).events(&opened)),
        "the compare step waits for the solve"
    );
}

/// Follows the lesson for `target` through the solve and compare steps. The rebuild is solved
/// by its own depths: a lesson whose taught meets do not reproduce the stone fails the compare
/// check.
pub fn follow_to_the_end(target: &Design) {
    let plan = plan_of(target);
    follow_through_compare(target, &plan);
}

/// Walk a specific generated plan so tests can also inspect the tiers the forms saved.
pub(super) fn follow_through_compare(target: &Design, plan: &BuildPlan) -> EditorSession {
    let session = follow_lesson(target, plan);
    assert_eq!(session.design.tiers.len(), target.tiers.len());
    assert_eq!(
        session.design.concave_tiers.len(),
        target.concave_tiers.len()
    );
    let solve = step_titled(&plan.guide, SOLVE_STEP_TITLE);
    assert!(!holds(&solve.goal, &session.design));
    assert!(goal_met(
        &solve.goal,
        &GoalContext::new(&session.design).solved_closed(true)
    ));
    assert_compare_met(plan, &session.design);
    session
}

/// The rebuild of `plan`, typed tier by tier and then solved, has the original's depths.
pub fn assert_rebuild_solves_to_the_original(target: &Design, plan: &BuildPlan) {
    let session = follow_lesson(target, plan);
    let solved = session.design.solve().expect("the lesson's design solves");
    let masts: Vec<f64> = solved.iter().map(|tier| tier.mast).collect();
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let ctx = GoalContext::new(&session.design)
        .solved_closed(true)
        .solved_masts(&masts);
    let opened = [COMPARE_OPENED.to_owned()];
    assert!(
        goal_met(&compare.goal, &ctx.events(&opened)),
        "the lesson's meets and depths reproduce the original"
    );
}
