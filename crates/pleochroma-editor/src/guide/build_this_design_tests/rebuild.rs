//! Checking the original against a rebuild and choosing its meets.

use super::{
    assert_compare_met, assert_rebuild_solves_to_the_original, awkward_names, follow_lesson,
    follow_to_the_end, guide_of, holds, imported, imported_rbc, ladder, masts_from_original,
    plan_of, rbc, rbc_with_a_table_meet, rbc_with_groove, step_titled,
};
use crate::guide::{
    BuildPlan, COMPARE_STEP_TITLE, Goal, GoalContext, Group, MeetKind, TierRecipe, goal_met,
    is_compare_step, original_label, reference_design, solving_events::COMPARE_OPENED,
    worked_example_guide,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::Design;
use pleochroma_vault::test_designs::{self, TestDesign};

// ---------------------------------------------------------------------------------------
// The compare step
// ---------------------------------------------------------------------------------------

#[test]
fn the_compare_step_judges_the_cut_and_the_solved_depths() {
    let target = rbc();
    let plan = plan_of(&target);
    let session = follow_lesson(&target, &plan);
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let solved = session.design.solve().expect("the rebuilt design solves");
    let masts: Vec<f64> = solved.iter().map(|tier| tier.mast).collect();
    let judge = |masts: &[f64]| {
        let events = [COMPARE_OPENED.to_owned()];
        goal_met(
            &compare.goal,
            &GoalContext::new(&session.design)
                .solved_closed(true)
                .solved_masts(masts)
                .events(&events),
        )
    };
    assert!(judge(&masts), "the solved rebuild matches");
    let mut near = masts.clone();
    near[0] *= 1.005;
    assert!(judge(&near), "half a percent is within the tolerance");
    let mut far = masts;
    far[0] *= 1.03;
    assert!(!judge(&far), "three percent is not");
    assert!(
        !goal_met(&compare.goal, &GoalContext::new(&session.design)),
        "an unsolved design never matches"
    );
}

#[test]
fn a_wrong_angle_or_meets_kind_does_not_complete_the_tier_step() {
    let target = rbc();
    let plan = plan_of(&target);
    let mut session = follow_lesson(&target, &plan);
    let step = step_titled(&plan.guide, "Add P1 Pavilion Main (pavilion main)");
    let at = session
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the tier is in");
    assert!(holds(&step.goal, &session.design));
    session.design.tiers[at].angle_deg -= 0.5;
    assert!(!holds(&step.goal, &session.design), "half a degree off");
    assert_compare_unmet(&plan, &session.design);
    session.design.tiers[at].angle_deg += 0.5;
    session.design.tiers[at].constraint = MeetConstraint::MeetExisting;
    assert!(!holds(&step.goal, &session.design), "another Meets kind");
}

/// The compare step does not hold for `design` even when it is solved.
fn assert_compare_unmet(plan: &BuildPlan, design: &Design) {
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let masts = vec![1.0; design.tiers.len()];
    let ctx = GoalContext::new(design)
        .solved_closed(true)
        .solved_masts(&masts);
    let opened = [COMPARE_OPENED.to_owned()];
    assert!(!goal_met(&compare.goal, &ctx.events(&opened)));
}

#[test]
fn a_missing_concave_tier_keeps_the_compare_step_open() {
    let target = rbc_with_groove();
    let plan = plan_of(&target);
    let mut session = follow_lesson(&target, &plan);
    assert_compare_met(&plan, &session.design);
    session.design.concave_tiers.clear();
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let masts = masts_from_original(&plan.guide, &session.design);
    let ctx = GoalContext::new(&session.design)
        .solved_closed(true)
        .solved_masts(&masts);
    let opened = [COMPARE_OPENED.to_owned()];
    assert!(!goal_met(&compare.goal, &ctx.events(&opened)));
}

#[test]
fn the_original_is_held_by_the_lesson_with_the_lesson_names_and_pinned_depths() {
    let guide = guide_of(&awkward_names());
    let original = reference_design(&guide).expect("the lesson holds its original");
    let names: Vec<&str> = original
        .design
        .tiers
        .iter()
        .map(|tier| tier.name.as_str())
        .collect();
    assert_eq!(names, ["P1", "P2", "C1", "C2", "P3", "T", "G1"]);
    assert_eq!(original.masts.len(), 7);
    assert!(original.design.tiers.iter().all(|tier| matches!(
        tier.constraint,
        MeetConstraint::ScaleReference(_)
    ) && tier.imported_meet.is_none()));
}

#[test]
fn only_a_build_lesson_has_an_original_and_a_compare_step() {
    let guide = guide_of(&rbc());
    assert!(reference_design(&worked_example_guide()).is_none());
    assert!(is_compare_step(&guide, 10));
    for index in [0, 1, 9, 11, 99] {
        assert!(!is_compare_step(&guide, index), "step {index}");
    }
    assert!(!is_compare_step(&worked_example_guide(), 10));
    assert_eq!(original_label(&guide), "Original: Standard Round Brilliant");
}

// ---------------------------------------------------------------------------------------
// Meets
// ---------------------------------------------------------------------------------------

#[test]
fn an_imported_lesson_states_the_anchors_and_names_only_earlier_tiers() {
    let plan = plan_of(&imported_rbc());
    let kind = |name: &str| {
        plan.recipes
            .iter()
            .find(|recipe| recipe.name == name)
            .unwrap_or_else(|| panic!("no recipe {name}"))
            .constraint_kind
    };
    for anchor in ["Girdle", "Pavilion Main", "Star"] {
        assert_eq!(kind(anchor), 2, "{anchor} anchors its block");
    }
    for (at, recipe) in plan.recipes.iter().enumerate() {
        if recipe.constraint_kind != 1 {
            continue;
        }
        for named in recipe.constraint_text.split(',').map(str::trim) {
            assert!(
                plan.recipes[..at]
                    .iter()
                    .any(|earlier| earlier.name == named),
                "{} names {named}, which is not cut before it",
                recipe.name
            );
        }
    }
    // Each step names the Meets segment the tier form shows, then the label of its field.
    for step in &plan.guide.steps {
        let Some(line) = step.actions.get(2) else {
            continue;
        };
        if !line.starts_with("Meets: ") {
            continue;
        }
        assert!(
            line.starts_with("Meets: Scale \u{2014} Scale Value: ")
                || line.starts_with("Meets: Facets \u{2014} Facet Names: ")
                || line == "Meets: Vertex",
            "{}: {line}",
            step.title
        );
    }
}

#[test]
fn an_imported_lesson_solves_to_the_originals_depths() {
    let target = imported_rbc();
    let plan = plan_of(&target);
    let session = follow_lesson(&target, &plan);
    let solved = session.design.solve().expect("the lesson's design solves");
    let masts: Vec<f64> = solved.iter().map(|tier| tier.mast).collect();
    let compare = step_titled(&plan.guide, COMPARE_STEP_TITLE);
    let ctx = GoalContext::new(&session.design)
        .solved_closed(true)
        .solved_masts(&masts);
    let opened = [COMPARE_OPENED.to_owned()];
    assert!(
        goal_met(&compare.goal, &ctx.events(&opened)),
        "whatever mix of meets the lesson teaches reproduces the original's depths"
    );
}

#[test]
fn a_meet_with_a_tier_cut_later_is_stated_as_an_exact_depth() {
    let mut target = rbc();
    for tier in &mut target.tiers {
        if tier.name == "Crown Main" {
            tier.imported_meet = Some(MeetConstraint::MeetNamed(vec!["Table".to_owned()]));
        }
    }
    let plan = plan_of(&target);
    let step = step_titled(&plan.guide, "Add C2 Crown Main (crown main)");
    assert!(step.why.contains("cut later in the lesson"), "{}", step.why);
    assert_eq!(step.actions[2], "Meets: Scale \u{2014} Scale Value: 0.59");
}

/// A tier the original pins to a depth that is a meet is taught by naming the facets it meets:
/// the table of this brilliant ends where the stars and the crown mains meet.
#[test]
fn a_tier_that_ends_on_a_corner_names_the_facets_that_form_it() {
    let plan = plan_of(&rbc_with_a_table_meet());
    assert_eq!(
        plan.recipes[7],
        TierRecipe {
            name: "Table".to_owned(),
            angle: "0.0".to_owned(),
            indices: String::new(),
            constraint_kind: 1,
            constraint_text: "Star, Crown Main".to_owned(),
        }
    );
    let table = step_titled(&plan.guide, "Add T Table (table)");
    assert_eq!(
        table.actions[2],
        "Meets: Facets \u{2014} Facet Names: Star, Crown Main"
    );
    assert!(
        table
            .why
            .contains("Meets: Facets cuts this tier to the point where Star and Crown Main meet"),
        "{}",
        table.why
    );
    assert!(
        matches!(
            &table.goal,
            Goal::TierMatches {
                constraint_kind: Some(MeetKind::Named),
                ..
            }
        ),
        "the step waits for a tier that names its facets"
    );
    assert_eq!(
        table.allow,
        [Group::TierForm, Group::TierTable, Group::History],
        "naming facets needs no Advanced controls"
    );
    // The anchors, and the tiers that end on no corner, still state their depth.
    assert!(
        plan.recipes[..7]
            .iter()
            .all(|recipe| recipe.constraint_kind == 2)
    );
    let main = step_titled(&plan.guide, "Add C2 Crown Main (crown main)");
    assert!(main.why.contains("no meet point to name"), "{}", main.why);
}

#[test]
fn a_lesson_with_a_named_meet_solves_to_the_originals_depths() {
    let target = rbc_with_a_table_meet();
    follow_to_the_end(&target);
    assert_rebuild_solves_to_the_original(&target, &plan_of(&target));
}

/// How many tiers of `plan` name the facets they meet, and the Meets entry of every tier, one
/// to a line, for a message.
fn named_meets(plan: &BuildPlan) -> (usize, String) {
    let named = plan
        .recipes
        .iter()
        .filter(|recipe| recipe.constraint_kind == 1)
        .count();
    let lines: Vec<String> = plan
        .recipes
        .iter()
        .map(|recipe| match recipe.constraint_kind {
            0 => format!("{}: unspecified vertex", recipe.name),
            1 => format!("{}: meets {}", recipe.name, recipe.constraint_text),
            _ => format!("{}: depth {}", recipe.name, recipe.constraint_text),
        })
        .collect();
    (named, lines.join("\n"))
}

/// Round Trichecker-12 names its tiers 1, 2, A, B and C and records no meets. The lesson types
/// them under their codes, states the depth of the first tier of each block, and cuts a crown
/// tier after the first to a meet point.
#[test]
fn a_real_design_with_old_style_names_is_taught_under_its_codes() {
    let Some(asc) = test_designs::asc(TestDesign::RoundTrichecker12) else {
        return;
    };
    let target = imported(&asc);
    let plan = plan_of(&target);
    let typed: Vec<&str> = plan
        .recipes
        .iter()
        .map(|recipe| recipe.name.as_str())
        .collect();
    assert_eq!(typed, ["P1", "G1", "C1", "C2", "C3"]);
    let (named, lines) = named_meets(&plan);
    println!("Round Trichecker-12, {named} of 5 tiers by named facets:\n{lines}");
    for anchor in &plan.recipes[..3] {
        assert_eq!(
            anchor.constraint_kind, 2,
            "{} anchors its block:\n{lines}",
            anchor.name
        );
    }
    assert!(named >= 1, "no tier names the facets it meets:\n{lines}");
    assert_rebuild_solves_to_the_original(&target, &plan);
}

/// For Fun is a meet-point design: its file reads "Meet P1, P2, G1" tier after tier. The lesson
/// asks for a depth where a size is set and names facets for most of the other tiers.
#[test]
fn a_real_meet_point_design_is_taught_mostly_by_naming_facets() {
    let Some(asc) = test_designs::asc(TestDesign::ForFun) else {
        return;
    };
    let target = imported(&asc);
    let plan = plan_of(&target);
    assert_eq!(plan.recipes.len(), 28);
    let (named, lines) = named_meets(&plan);
    println!("For Fun, {named} of 28 tiers by named facets:\n{lines}");
    assert!(
        named >= 14,
        "only {named} of 28 tiers name the facets they meet:\n{lines}"
    );
    assert_eq!(
        plan.recipes[27].name, "T",
        "the table, U in the file, is typed under its code:\n{lines}"
    );
    assert_rebuild_solves_to_the_original(&target, &plan);
}

#[test]
fn a_design_of_many_tiers_states_every_depth_directly() {
    let mut target = ladder(30, 30);
    for tier in &mut target.tiers {
        tier.imported_meet = Some(MeetConstraint::MeetExisting);
    }
    let plan = plan_of(&target);
    assert_eq!(plan.recipes.len(), 62);
    assert!(
        plan.recipes
            .iter()
            .all(|recipe| recipe.constraint_kind == 2)
    );
    follow_to_the_end(&target);
}
