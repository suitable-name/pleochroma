//! Lessons whose original has solve inputs of its own: a cheater offset, a gear index offset
//! or a concave tier, followed through every body step and compared.

use super::{
    COMPARE_OPENED, COMPARE_STEP_TITLE, GoalContext, design_of, dialog_design, follow_lesson,
    holds, plan_of, rbc, rbc_with_a_table_meet, rbc_with_groove, step_titled, titles,
};
use crate::guide::{BuildPlan, Goal, Group, Perform, goal_met};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, design::ConcaveTool};

/// Whether the compare step holds for `design` solved to its own closed depths, the table
/// opened. A design that does not solve to a closed stone does not match.
fn compare_holds(plan: &BuildPlan, design: &Design) -> bool {
    let Ok(analysis) = crate::retarget::validity::analyze(design, false) else {
        return false;
    };
    let masts: Vec<f64> = analysis.solved.iter().map(|tier| tier.mast).collect();
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let opened = [COMPARE_OPENED.to_owned()];
    goal_met(
        &compare.goal,
        &GoalContext::new(design)
            .solved_closed(true)
            .solved_masts(&masts)
            .events(&opened),
    )
}

fn depth_tier(name: &str, angle_deg: f64, indices: &[f64], mast: f64) -> ConstraintTier {
    ConstraintTier {
        name: name.to_owned(),
        angle_deg,
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

#[test]
fn a_lesson_with_a_cheater_offset_teaches_it_and_compares_it() {
    let mut target = rbc();
    let at = target
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the round brilliant has a pavilion main");
    target.cheater_offsets_deg.insert(at, 1.5);
    let plan = plan_of(&target);
    let step_titles = titles(&plan.guide);
    let p1 = step_titles
        .iter()
        .position(|title| *title == "Add P1 Pavilion Main (pavilion main)")
        .expect("the P1 step");
    assert_eq!(
        step_titles[p1 + 1],
        "Turn P1 Pavilion Main by its cheater offset",
        "{step_titles:?}"
    );
    let cheater = &plan.guide.steps[p1 + 1];
    assert!(
        cheater
            .actions
            .contains(&"Cheater Offset (deg): 1.5".to_owned())
    );
    assert!(
        cheater
            .actions
            .contains(&"Pick the row called Pavilion Main in the tier table.".to_owned()),
        "{:?}",
        cheater.actions
    );
    assert_eq!(
        cheater.perform,
        Some(Perform::CheaterOffset {
            tier: "Pavilion Main".to_owned(),
            text: "1.5".to_owned(),
        })
    );
    assert_eq!(
        cheater.goal.problem(),
        None,
        "the cheater goal is a valid goal"
    );

    let followed = follow_lesson(&target, &plan);
    assert!(holds(&cheater.goal, &followed.design));
    assert!(compare_holds(&plan, &followed.design));

    // The same lesson with the offset cleared does not match the original.
    let mut cleared = follow_lesson(&target, &plan);
    let row = cleared
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the lesson adds Pavilion Main");
    cleared
        .apply(Edit::SetCheaterOffset {
            index: row,
            offset_deg: None,
        })
        .expect("clear the cheater offset");
    assert!(!holds(&cheater.goal, &cleared.design));
    assert!(!compare_holds(&plan, &cleared.design));
}

#[test]
fn a_concave_tier_with_the_wrong_tool_does_not_complete_its_step_or_the_lesson() {
    let target = rbc_with_groove();
    let plan = plan_of(&target);
    let concave = plan
        .guide
        .steps
        .iter()
        .find(|step| matches!(step.goal, Goal::ConcaveTierMatches { .. }))
        .expect("the lesson has a concave step");
    let taught = follow_lesson(&target, &plan);
    assert!(holds(&concave.goal, &taught.design));
    assert!(compare_holds(&plan, &taught.design));

    let mut wrong = follow_lesson(&target, &plan);
    wrong.design.concave_tiers[0].tool = ConcaveTool::Sphere;
    assert!(!holds(&concave.goal, &wrong.design));
    assert!(!compare_holds(&plan, &wrong.design));
}

#[test]
fn a_lesson_with_a_gear_index_offset_sets_the_index_offset() {
    let mut target = rbc();
    target.meta.gear_index_offset = 2.5;
    let plan = plan_of(&target);
    assert_eq!(titles(&plan.guide)[1], "Set the gear index offset");
    let step = &plan.guide.steps[1];
    assert!(
        step.actions
            .iter()
            .any(|action| action == "Index offset: 2.5 teeth"),
        "{:?}",
        step.actions
    );
    assert_eq!(
        step.perform,
        Some(Perform::GearIndexOffset("2.5".to_owned()))
    );
    assert!(step.allow.contains(&Group::Advanced));

    let fresh = dialog_design(&target);
    assert!(
        !holds(&step.goal, &fresh.design),
        "a fresh design has no index offset yet"
    );
    let mut set = dialog_design(&target);
    set.apply(Edit::SetGearIndexOffset { teeth: 2.5 })
        .expect("set the index offset");
    assert!(holds(&step.goal, &set.design));

    let followed = follow_lesson(&target, &plan);
    assert!(compare_holds(&plan, &followed.design));

    // The compare goal is unmet at offset 0.
    let mut zeroed = follow_lesson(&target, &plan);
    zeroed
        .apply(Edit::SetGearIndexOffset { teeth: 0.0 })
        .expect("clear the index offset");
    assert!(!compare_holds(&plan, &zeroed.design));
}

#[test]
fn a_seven_fold_mirrored_design_on_a_96_gear_can_be_followed_to_the_end() {
    let step = 96.0 / 7.0;
    let base = step / 4.0;
    let mut seven: Vec<f64> = (0..7).map(|k| f64::from(k).mul_add(step, base)).collect();
    let mirrored: Vec<f64> = seven
        .iter()
        .rev()
        .map(|&position| 96.0 - position)
        .collect();
    seven.extend(mirrored);
    let mut target = design_of(&[
        depth_tier("Girdle", 90.0, &seven, 1.0),
        depth_tier("Pavilion Main", -41.0, &seven, 0.67),
        depth_tier("Lower Girdle", -42.5, &seven, 0.68),
        depth_tier("Star", 15.0, &seven, 0.45),
        depth_tier("Crown Main", 34.5, &seven, 0.59),
        depth_tier("Table", 0.0, &[], 0.32),
    ]);
    target.meta.symmetry_order = 7;
    target.meta.mirror = true;
    let plan = plan_of(&target);
    let session = follow_lesson(&target, &plan);
    assert_eq!(session.design.tiers.len(), 6);
    let solved = session.design.solve().expect("the rebuild solves");
    let masts: Vec<f64> = solved.iter().map(|tier| tier.mast).collect();
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let ctx = GoalContext::new(&session.design)
        .solved_closed(true)
        .solved_masts(&masts);
    let opened = [COMPARE_OPENED.to_owned()];
    assert!(goal_met(&compare.goal, &ctx.events(&opened)));
}

#[test]
fn a_lesson_with_a_wrong_meet_fails_the_follow_check() {
    let target = rbc_with_a_table_meet();
    let mut plan = plan_of(&target);
    let table = plan
        .recipes
        .iter_mut()
        .find(|recipe| recipe.name == "Table")
        .expect("the lesson has a table");
    assert_eq!(table.constraint_kind, 1);
    assert_eq!(table.constraint_text, "Star, Crown Main");
    // A wrong facet name: the stars alone do not meet the crown mains at the table's depth.
    table.constraint_text = "Star".to_owned();
    let session = follow_lesson(&target, &plan);
    let typed_table = session
        .design
        .tiers
        .iter()
        .find(|tier| tier.name == "Table")
        .expect("the lesson adds the table");
    assert!(
        matches!(
            &typed_table.constraint,
            MeetConstraint::MeetNamed(names) if names.len() == 1 && names[0] == "Star"
        ),
        "{:?}",
        typed_table.constraint
    );
    assert!(
        !compare_holds(&plan, &session.design),
        "a wrong facet name does not reproduce the original's table"
    );
}
