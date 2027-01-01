//! Step content, locks and recipes for individual, grouped and concave tiers.

use super::{
    KEY, awkward_names, design_of, dialog_design, follow_to_the_end, guide_of, holds, imported_rbc,
    ladder, plan_of, rbc, rbc_with_groove, step_titled, titles, type_recipe,
};
use crate::{
    EditorSession,
    guide::{
        ALL_GROUPS, COMPARE_STEP_TITLE, EIGHT_FOLD_INDICES, Goal, GoalContext, Group,
        GuideCategory, LARGE_DESIGN_TIERS, MAX_TIERS_PER_STEP, MeetKind, NEW_DESIGN_CREATED,
        Perform, REBUILD_ANGLE_TOL_DEG, SOLVE_STEP_TITLE, START_STEP_TITLE, StartPlan,
        StartingState, TierRecipe, build_guide_id,
        build_text::{Role, infer_roles, teaching_names},
        build_this_design_guide, goal_met, lesson_preform, plan_start, static_guides,
        tests::tier,
    },
};
use pleochroma::geometry::meet_solver::{MeetConstraint, classify_blocks};
use pleochroma_cut_core::PreformSpec;

// ---------------------------------------------------------------------------------------
// The round brilliant lesson
// ---------------------------------------------------------------------------------------

#[test]
fn the_round_brilliant_is_taught_in_cutting_order() {
    let plan = plan_of(&rbc());
    assert_eq!(
        titles(&plan.guide),
        [
            "Start a new design",
            "Add G1 Girdle (girdle)",
            "Add P1 Pavilion Main (pavilion main)",
            "Add P2 Lower Girdle (pavilion break)",
            "Add Culet (culet)",
            "Add C1 Star (star)",
            "Add C2 Crown Main (crown main)",
            "Add C3 Upper Girdle (upper break)",
            "Add T Table (table)",
            "Solve and check",
            "Compare with the original",
            "Your rebuild of Standard Round Brilliant",
        ]
    );
    assert_eq!(plan.original_positions, [4, 5, 6, 7, 1, 2, 3, 0]);
    assert!(plan.guide.problem().is_none());
}

/// A step is titled with the code the finished sheet prints for the tier, then the tier's own
/// name when it says more: an old-style name (`1`, `A`, `G`) is the code alone.
#[test]
fn a_step_title_leads_with_the_tier_code() {
    let target = design_of(&[
        tier("A", 35.0, &EIGHT_FOLD_INDICES),
        tier("1", -41.0, &EIGHT_FOLD_INDICES),
        tier("G", 90.0, &EIGHT_FOLD_INDICES),
        tier("Table", 0.0, &[]),
    ]);
    let plan = plan_of(&target);
    // Cutting order: the pavilion section in stored order (1, G), then A, then the table.
    assert_eq!(plan.original_positions, [1, 2, 0, 3]);
    let step_titles = titles(&plan.guide);
    assert!(step_titles[1].starts_with("Add P1 ("), "{}", step_titles[1]);
    assert!(step_titles[2].starts_with("Add G1 ("), "{}", step_titles[2]);
    assert!(step_titles[3].starts_with("Add C1 ("), "{}", step_titles[3]);
    assert!(
        step_titles[4].starts_with("Add T Table ("),
        "{}",
        step_titles[4]
    );
    // The learner types the tier's own name where it says something...
    let table = &plan.guide.steps[4];
    assert!(table.actions.contains(&"Name: Table".to_owned()));
    assert_eq!(table.check, "a Table row in the tier table.");
    // ...and the code where the name is an old-style label, which the tier table shows as the
    // code anyway.
    let main = &plan.guide.steps[1];
    assert!(
        main.actions.contains(&"Name: P1".to_owned()),
        "{:?}",
        main.actions
    );
    assert_eq!(main.check, "a P1 row in the tier table.");
    let typed: Vec<&str> = plan
        .recipes
        .iter()
        .map(|recipe| recipe.name.as_str())
        .collect();
    assert_eq!(typed, ["P1", "G1", "C1", "Table"]);
}

#[test]
fn the_lesson_is_a_build_guide_under_the_designs_key() {
    let guide = guide_of(&rbc());
    assert_eq!(guide.id, format!("build:{KEY}"));
    assert_eq!(guide.id, build_guide_id(KEY));
    assert_eq!(guide.title, "Build Standard Round Brilliant");
    assert_eq!(guide.category, GuideCategory::BuildThisDesign);
    assert_eq!(guide.starting_state, StartingState::CurrentDesign);
    assert!(guide.summary.contains("8 tiers in cutting order"));
    assert_eq!(plan_start(&guide.starting_state, false), StartPlan::Begin);
}

#[test]
fn the_recipes_are_the_exact_form_entries_of_each_tier() {
    let recipes = plan_of(&rbc()).recipes;
    let recipe = |name: &str, angle: &str, indices: &str, text: &str| TierRecipe {
        name: name.to_owned(),
        angle: angle.to_owned(),
        indices: indices.to_owned(),
        constraint_kind: 2,
        constraint_text: text.to_owned(),
    };
    assert_eq!(recipes[0], recipe("Girdle", "90.0", "0 x16", "1.0"));
    assert_eq!(recipes[1], recipe("Pavilion Main", "-41.0", "0 x8", "0.67"));
    assert_eq!(
        recipes[2],
        recipe(
            "Lower Girdle",
            "-42.5",
            "95, 1, 11, 13, 23, 25, 35, 37, 47, 49, 59, 61, 71, 73, 83, 85",
            "0.68"
        )
    );
    assert_eq!(recipes[3], recipe("Culet", "-0", "", "0.88"));
    assert_eq!(recipes[4], recipe("Star", "15.0", "6 x8", "0.45"));
    assert_eq!(recipes[5], recipe("Crown Main", "34.5", "0 x8", "0.59"));
    assert_eq!(recipes[7], recipe("Table", "0.0", "", "0.32"));
}

#[test]
fn a_tier_step_lists_what_to_type_and_waits_for_the_tier() {
    let guide = guide_of(&rbc());
    let girdle = step_titled(&guide, "Add G1 Girdle (girdle)");
    assert!(girdle.intro.starts_with("Tier 1 of 8."));
    assert_eq!(girdle.actions[0], "Click + Add Tier.");
    assert_eq!(
        girdle.actions[1],
        "Angle (deg): 90.0 (or click Girdle Facet Preset (90\u{b0}, Scale = 1), which also sets Meets)"
    );
    assert_eq!(girdle.actions[2], "Meets: Scale \u{2014} Scale Value: 1.0");
    assert_eq!(girdle.actions[3], "Name: Girdle");
    assert!(
        girdle.actions[4].starts_with("Indices: 0 x16 (that is 0, 6, 12, 18"),
        "{}",
        girdle.actions[4]
    );
    assert_eq!(girdle.actions[5], "Click Add This Tier.");
    assert_eq!(girdle.check, "a Girdle row in the tier table.");
    assert_eq!(girdle.waiting, "tier Girdle at 90.0 with 16 indices");
    assert_eq!(girdle.highlight_target, "inspector_tier");
    assert_eq!(
        girdle.allow,
        [
            Group::TierForm,
            Group::TierTable,
            Group::Advanced,
            Group::History
        ],
        "a Scale segment step unlocks the Advanced controls, which show that Meets choice"
    );
    let Goal::TierMatches {
        name,
        angle_deg,
        tol_deg,
        indices,
        constraint_kind,
    } = &girdle.goal
    else {
        panic!("a tier step waits for its tier");
    };
    assert_eq!(name, "Girdle");
    assert_eq!(*angle_deg, 90.0);
    assert_eq!(*tol_deg, REBUILD_ANGLE_TOL_DEG);
    assert_eq!(indices.as_ref().map(Vec::len), Some(16));
    assert_eq!(*constraint_kind, Some(MeetKind::ExactScale));
}

#[test]
fn the_culet_is_typed_with_a_minus_zero_and_blank_indices() {
    let guide = guide_of(&rbc());
    let culet = step_titled(&guide, "Add Culet (culet)");
    assert!(culet.actions[1].starts_with("Angle (deg): -0 ("));
    assert!(culet.actions[1].contains("minus"));
    assert_eq!(culet.actions[4], "Indices: leave blank");
    assert_eq!(culet.waiting, "tier Culet at -0 with no indices");
    assert!(culet.why.contains("minus zero"));
    let table = step_titled(&guide, "Add T Table (table)");
    assert_eq!(table.actions[1], "Angle (deg): 0.0");
    assert_eq!(table.actions[4], "Indices: leave blank");
}

#[test]
fn the_culet_step_is_not_done_by_a_table() {
    let target = rbc();
    let plan = plan_of(&target);
    let step = step_titled(&plan.guide, "Add Culet (culet)");
    let mut session = dialog_design(&target);
    for recipe in &plan.recipes[..3] {
        type_recipe(&mut session, recipe);
    }
    assert!(!holds(&step.goal, &session.design));
    let mut table = plan.recipes[3].clone();
    assert_eq!(table.angle, "-0", "the recipe types the culet's minus zero");
    table.angle = "0".to_owned();
    type_recipe(&mut session, &table);
    let typed = session.design.tiers.last().expect("the tier was added");
    assert_eq!(typed.name, "Culet");
    assert!(
        !typed.angle_deg.is_sign_negative(),
        "typed as a table at +0"
    );
    assert!(
        !holds(&step.goal, &session.design),
        "a table named Culet at +0 is not the culet"
    );
}

#[test]
fn the_first_tier_of_each_block_explains_why_it_states_its_depth() {
    let guide = guide_of(&rbc());
    for title in [
        "Add G1 Girdle (girdle)",
        "Add P1 Pavilion Main (pavilion main)",
        "Add C1 Star (star)",
    ] {
        let why = &step_titled(&guide, title).why;
        assert!(why.contains("sets that block's size"), "{title}: {why}");
    }
    let other = &step_titled(&guide, "Add C2 Crown Main (crown main)").why;
    assert!(!other.contains("sets that block's size"));
    assert!(other.contains("no meet point to name"), "{other}");
}

#[test]
fn the_start_step_describes_the_new_design_dialog() {
    let guide = guide_of(&rbc());
    let start = &guide.steps[0];
    assert_eq!(start.title, START_STEP_TITLE);
    assert!(start.intro.contains("in 12 steps"), "{}", start.intro);
    assert_eq!(start.actions[1], "Start From: Empty.");
    assert_eq!(
        start.actions[2],
        "Preform Shape: Cylinder \u{2014} Half-Width 1.5, Length / Width 1.0, Depth 1.5."
    );
    assert_eq!(
        start.actions[3],
        "Index Gear: 96. Symmetry Order: 8. Mirror: on."
    );
    assert_eq!(start.highlight_target, "new_design_dialog");
    assert_eq!(start.allow, [Group::NewDesign]);
    assert_eq!(start.goal.events(), [NEW_DESIGN_CREATED]);
}

#[test]
fn the_start_step_names_a_custom_gear_and_the_mirror_setting() {
    let mut target = rbc();
    target.meta.gear_teeth = 100;
    target.meta.mirror = false;
    let guide = guide_of(&target);
    assert_eq!(
        guide.steps[0].actions[3],
        "Index Gear: Custom, then Custom Teeth: 100. Symmetry Order: 8. Mirror: off."
    );
    assert!(guide.steps[0].why.contains("Mirror off"));
}

#[test]
fn the_start_step_rounds_the_preform_up_to_two_decimals() {
    // A rough a little bigger than the stone's own, with sizes of many decimals.
    let mut target = rbc();
    target.preform = PreformSpec::cylinder(96, 1.5033, 1.0417, 1.512_345_678);
    let guide = guide_of(&target);
    let start = &guide.steps[0];
    assert_eq!(
        start.actions[2],
        "Preform Shape: Cylinder \u{2014} Half-Width 1.51, Length / Width 1.05, Depth 1.52."
    );
    // What Next types into the New Design dialog is the same short numbers.
    let Some(Perform::NewDesign { spec, .. }) = &start.perform else {
        panic!("the start step has no New Design recipe");
    };
    assert_eq!(spec.preform.half_width.to_string(), "1.51");
    assert_eq!(spec.preform.length_over_width.to_string(), "1.05");
    assert_eq!(spec.preform.depth.to_string(), "1.52");
    // A size with two decimals already, held with float noise, stays as it is.
    let exact = lesson_preform(&PreformSpec::block(1.35, 1.0, 0.84));
    assert_eq!(
        (exact.half_width, exact.length_over_width, exact.depth),
        (1.35, 1.0, 0.84)
    );
}

#[test]
fn the_start_step_wants_a_fresh_design_with_the_originals_gear() {
    let guide = guide_of(&rbc());
    let start = &guide.steps[0];
    let events = vec![NEW_DESIGN_CREATED.to_owned()];
    let fresh = EditorSession::fresh().design;
    assert!(goal_met(
        &start.goal,
        &GoalContext::new(&fresh).events(&events)
    ));
    let mut other_gear = rbc();
    other_gear.meta.gear_teeth = 80;
    other_gear.tiers.clear();
    assert!(!goal_met(
        &start.goal,
        &GoalContext::new(&other_gear).events(&events)
    ));
    // The tiers of the original are not a fresh start.
    assert!(!goal_met(
        &start.goal,
        &GoalContext::new(&rbc()).events(&events)
    ));
}

#[test]
fn the_solve_and_compare_steps_unlock_what_they_need() {
    let guide = guide_of(&rbc());
    let solve = step_titled(&guide, SOLVE_STEP_TITLE);
    assert_eq!(solve.highlight_target, "solve_button");
    assert!(solve.allow.contains(&Group::Solve));
    let compare = step_titled(&guide, COMPARE_STEP_TITLE);
    assert!(compare.allow.contains(&Group::Advanced));
    assert!(compare.allow.contains(&Group::Solve));
    assert!(compare.goal.wants_solved_masts());
    assert!(!solve.goal.wants_solved_masts());
    assert!(
        compare.goal.watches_ui(),
        "the depths arrive after the design check, so the step is polled"
    );
    assert!(!solve.goal.watches_ui());
    let last = guide.steps.last().expect("a closing step");
    assert!(last.is_manual());
    assert_eq!(last.allow.as_slice(), ALL_GROUPS);
}

#[test]
fn the_closing_step_mentions_the_material_only_when_the_original_has_one() {
    let plain = guide_of(&rbc());
    assert_eq!(plain.steps.last().expect("last").actions.len(), 2);
    let mut target = rbc();
    target.material.name = Some("Diamond".to_owned());
    let guide = guide_of(&target);
    let actions = &guide.steps.last().expect("last").actions;
    assert_eq!(actions.len(), 3);
    assert!(actions[2].contains("cut in Diamond"));
}

#[test]
fn a_blank_title_reads_as_this_design() {
    let guide = build_this_design_guide(&rbc(), None, "   ", KEY).expect("a lesson");
    assert_eq!(guide.title, "Build this design");
    assert_eq!(
        guide.steps.last().expect("last").title,
        "Your rebuild of this design"
    );
}

// ---------------------------------------------------------------------------------------
// The Simple interface
// ---------------------------------------------------------------------------------------

/// Whether `goal` needs a tier whose Meets kind is "Exact Scale Value".
fn needs_exact_scale(goal: &Goal) -> bool {
    match goal {
        Goal::TierMatches {
            constraint_kind, ..
        } => *constraint_kind == Some(MeetKind::ExactScale),
        Goal::All(goals) | Goal::Any(goals) => goals.iter().any(needs_exact_scale),
        _ => false,
    }
}

/// Whether `goal` is the goal of a tier step: one tier, or a list of tiers.
fn is_tier_goal(goal: &Goal) -> bool {
    match goal {
        Goal::TierMatches { .. } => true,
        Goal::All(goals) => goals.iter().all(is_tier_goal),
        _ => false,
    }
}

/// Whether an action line tells the learner to choose the Meets segment "Scale" (the
/// exact scale value), which the Simple interface leaves out of the Meets choices of a new
/// tier.
fn names_the_exact_entry(action: &str) -> bool {
    let lower = action.to_ascii_lowercase();
    lower.contains("meets")
        && (lower.contains("exact scale value") || lower.contains("scale \u{2014} scale value"))
}

#[test]
fn a_build_step_that_asks_for_exact_scale_value_unlocks_the_advanced_controls() {
    let lessons = [
        guide_of(&rbc()),
        guide_of(&imported_rbc()),
        guide_of(&awkward_names()),
        guide_of(&ladder(22, 22)),
        guide_of(&rbc_with_groove()),
    ];
    for guide in &lessons {
        let mut exact_steps = 0;
        for step in guide.steps.iter().filter(|step| is_tier_goal(&step.goal)) {
            let exact = needs_exact_scale(&step.goal);
            assert_eq!(
                step.actions
                    .iter()
                    .any(|action| names_the_exact_entry(action)),
                exact,
                "{:?}: the text and the goal disagree about Exact Scale Value",
                step.title
            );
            assert_eq!(
                step.allow.contains(&Group::Advanced),
                exact,
                "{:?}: the Advanced controls are unlocked exactly when Exact Scale Value is asked for",
                step.title
            );
            assert_eq!(
                step.why.contains("shows the Advanced controls"),
                exact,
                "{:?}: the explanation says why the Advanced controls show",
                step.title
            );
            for group in [Group::TierForm, Group::TierTable, Group::History] {
                assert!(
                    step.allow.contains(&group),
                    "{:?} locks {group:?}",
                    step.title
                );
            }
            exact_steps += usize::from(exact);
        }
        assert!(
            exact_steps > 0,
            "{}: every lesson has its anchors",
            guide.id
        );
    }
}

/// Steps outside the Build lessons that tell the learner to pick "Exact Scale Value" and need
/// no Advanced unlock, with the reason.
const EXACT_ENTRY_ALREADY_LISTED: &[(&str, &str)] = &[
    // The Rich Teaching Design pins every depth, so its Table already uses the entry and
    // Simple mode lists it for that tier.
    ("tiers-arithmetic", "Calculate a scale value"),
];

/// Every step of every built-in tutorial and of generated Build lessons (the round brilliant,
/// an imported `.asc` design and a large design) that names the Meets entry "Exact scale
/// value" can be done in the Simple interface: it unlocks the Advanced group, or offers the
/// Girdle Facet Preset, which sets that entry itself, or is a listed step on a tier that
/// already uses it.
#[test]
fn every_step_that_names_the_exact_scale_entry_can_be_done_in_simple_mode() {
    let mut guides = static_guides();
    guides.extend([rbc(), imported_rbc(), ladder(22, 22)].iter().map(guide_of));
    let mut checked = 0;
    for guide in &guides {
        for step in &guide.steps {
            if !step
                .actions
                .iter()
                .any(|action| names_the_exact_entry(action))
            {
                continue;
            }
            checked += 1;
            let preset = step
                .actions
                .iter()
                .any(|action| action.contains("Girdle Facet Preset"));
            let listed =
                EXACT_ENTRY_ALREADY_LISTED.contains(&(guide.id.as_str(), step.title.as_str()));
            assert!(
                step.allow.contains(&Group::Advanced) || preset || listed,
                "{}, {:?}: Simple mode does not list Exact Scale Value, so this step needs the \
                 Advanced group, the Girdle Facet Preset, or a listed exception",
                guide.id,
                step.title
            );
        }
    }
    assert!(checked >= 4, "only {checked} steps name the entry");
}

#[test]
fn the_girdle_step_names_the_preset_that_fills_in_angle_and_meets() {
    let guide = guide_of(&rbc());
    let girdle = step_titled(&guide, "Add G1 Girdle (girdle)");
    assert!(girdle.actions[1].contains("Girdle Facet Preset"));
    assert!(
        girdle.actions[1].contains("Girdle Facet Preset (90\u{b0}, Scale = 1)"),
        "{}",
        girdle.actions[1]
    );
    assert!(
        girdle.why.contains(
            "Girdle Facet Preset (90\u{b0}, Scale = 1) fills in Angle 90 and Meets: Scale with \
                 Scale Value 1"
        ),
        "{}",
        girdle.why
    );
    assert!(girdle.why.contains("only Name and Indices are left"));
    let pavilion = step_titled(&guide, "Add P1 Pavilion Main (pavilion main)");
    assert!(
        pavilion
            .actions
            .iter()
            .chain([&pavilion.why])
            .all(|text| !text.contains("Girdle Facet Preset")),
        "only the girdle has a preset"
    );

    // A girdle whose scale value is not 1: the preset's value has to be changed to match.
    let mut wide = design_of(&[tier("G1", 90.0, &EIGHT_FOLD_INDICES)]);
    wide.tiers[0].constraint = MeetConstraint::ScaleReference(0.8);
    let guide = guide_of(&wide);
    let girdle = step_titled(&guide, "Add G1 (girdle)");
    assert!(
        girdle.why.contains("change the Scale Value to 0.8"),
        "{}",
        girdle.why
    );
}

// ---------------------------------------------------------------------------------------
// Large designs
// ---------------------------------------------------------------------------------------

#[test]
fn a_large_design_groups_alike_tiers_into_checklist_steps() {
    let plan = plan_of(&ladder(22, 22));
    assert!(plan.recipes.len() > LARGE_DESIGN_TIERS);
    assert_eq!(
        titles(&plan.guide),
        [
            "Start a new design",
            "Add G1 (girdle)",
            "Add P1 to P6 (pavilion facets)",
            "Add P7 to P12 (pavilion facets)",
            "Add P13 to P18 (pavilion facets)",
            "Add P19 to P22 (pavilion facets)",
            "Add C1 to C6 (crown facets)",
            "Add C7 to C12 (crown facets)",
            "Add C13 to C18 (crown facets)",
            "Add C19 to C22 (crown facets)",
            "Add T (table)",
            "Solve and check",
            "Compare with the original",
            "Your rebuild of Standard Round Brilliant",
        ]
    );
    assert!(plan.guide.steps[0].intro.contains("in 14 steps"));
    for step in &plan.guide.steps[2..=9] {
        assert!(
            matches!(&step.goal, Goal::All(goals) if (4..=6).contains(&goals.len())),
            "{}",
            step.title
        );
        assert!(step.actions.len() <= MAX_TIERS_PER_STEP + 1);
    }
}

#[test]
fn a_grouped_step_is_a_checklist_that_explains_the_anchor() {
    let guide = guide_of(&ladder(22, 22));
    let first = step_titled(&guide, "Add P1 to P6 (pavilion facets)");
    assert!(
        first.intro.starts_with("Tiers 2 to 7 of 46."),
        "{}",
        first.intro
    );
    assert_eq!(first.actions.len(), 7);
    assert!(
        first.actions[1].starts_with("P1: angle -30.0, indices 0 x4"),
        "{}",
        first.actions[1]
    );
    assert!(first.why.contains("these 6 tiers share one step"));
    assert!(first.why.contains("sets that block's size"));
    let second = step_titled(&guide, "Add P7 to P12 (pavilion facets)");
    assert!(!second.why.contains("sets that block's size"));
    let last = step_titled(&guide, "Add P19 to P22 (pavilion facets)");
    assert_eq!(last.actions.len(), 5);
    assert!(last.why.contains("these 4 tiers share one step"));
}

#[test]
fn a_grouped_step_waits_for_every_tier_in_it() {
    let target = ladder(22, 22);
    let plan = plan_of(&target);
    let step = step_titled(&plan.guide, "Add P1 to P6 (pavilion facets)");
    let mut session = dialog_design(&target);
    // The girdle first, then five of the six tiers: not done until the sixth.
    for recipe in &plan.recipes[..6] {
        type_recipe(&mut session, recipe);
    }
    assert!(!holds(&step.goal, &session.design));
    type_recipe(&mut session, &plan.recipes[6]);
    assert!(holds(&step.goal, &session.design));
}

// ---------------------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------------------

#[test]
fn names_the_form_cannot_take_are_replaced_by_unique_ones() {
    let target = awkward_names();
    let blocks = classify_blocks(&target.meet_tier_inputs());
    assert_eq!(
        teaching_names(&target, &blocks),
        ["P1", "P2", "C1", "C2", "P3", "T", "G1"]
    );
    let plan = plan_of(&target);
    let order: Vec<&str> = plan.recipes.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(order, ["P1", "P2", "P3", "G1", "C1", "C2", "T"]);
    assert_eq!(plan.original_positions, [0, 1, 4, 6, 2, 3, 5]);
}

/// An old-style label (`1`, `A`) is not what the tier table shows for a tier, so the lesson
/// types such a tier under its code; a name that says something stays.
#[test]
fn old_style_labels_are_taught_as_the_tiers_codes() {
    let target = design_of(&[
        tier("A", 35.0, &EIGHT_FOLD_INDICES),
        tier("1", -41.0, &EIGHT_FOLD_INDICES),
        tier("2", -43.0, &EIGHT_FOLD_INDICES),
        tier("G", 90.0, &EIGHT_FOLD_INDICES),
        tier("Star", 20.0, &EIGHT_FOLD_INDICES),
        tier("T", 0.0, &[]),
    ]);
    let blocks = classify_blocks(&target.meet_tier_inputs());
    assert_eq!(
        teaching_names(&target, &blocks),
        ["C1", "P1", "P2", "G1", "Star", "T"]
    );
    let plan = plan_of(&target);
    let typed: Vec<&str> = plan
        .recipes
        .iter()
        .map(|recipe| recipe.name.as_str())
        .collect();
    assert_eq!(typed, ["P1", "P2", "G1", "C1", "Star", "T"]);
    let second = step_titled(&plan.guide, "Add P2 (pavilion facet)");
    assert!(
        second.actions.contains(&"Name: P2".to_owned()),
        "{:?}",
        second.actions
    );
    assert_eq!(second.check, "a P2 row in the tier table.");
    follow_to_the_end(&target);
}

/// What the learner types is what the tier table shows: after every tier the rebuilt design
/// gives each tier that was typed under its code that same code.
#[test]
fn a_tier_typed_under_its_code_keeps_that_code_as_the_lesson_adds_tiers() {
    let target = design_of(&[
        tier("A", 35.0, &EIGHT_FOLD_INDICES),
        tier("1", -41.0, &EIGHT_FOLD_INDICES),
        tier("2", -43.0, &EIGHT_FOLD_INDICES),
        tier("G", 90.0, &EIGHT_FOLD_INDICES),
        tier("B", 20.0, &EIGHT_FOLD_INDICES),
        tier("T", 0.0, &[]),
    ]);
    let plan = plan_of(&target);
    let mut session = dialog_design(&target);
    for recipe in &plan.recipes {
        type_recipe(&mut session, recipe);
        let codes = session.design.tier_codes().flat;
        for (tier, label) in session.design.tiers.iter().zip(&codes) {
            assert_eq!(tier.name, label.code, "after adding {}", recipe.name);
        }
    }
    assert_eq!(session.design.tiers.len(), 6);
}

#[test]
fn roles_follow_the_names_and_then_the_index_counts() {
    let eight = EIGHT_FOLD_INDICES;
    let sixteen: Vec<f64> = (0..16).map(|k| f64::from(k).mul_add(6.0, 3.0)).collect();
    let design = design_of(&[
        tier("U", -0.0, &[]),
        tier("P1", -41.0, &eight),
        tier("P2", -42.5, &sixteen),
        tier("C1", 15.0, &eight),
        tier("C2", 34.5, &eight),
        tier("C3", 41.0, &sixteen),
        tier("T", 0.0, &[]),
        tier("G", 90.0, &eight),
    ]);
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let names = teaching_names(&design, &blocks);
    assert_eq!(
        infer_roles(&design.tiers, &names, &blocks),
        [
            Role::Culet,
            Role::PavilionMain,
            Role::PavilionBreak,
            Role::Star,
            Role::CrownMain,
            Role::UpperBreak,
            Role::Table,
            Role::Girdle,
        ]
    );
}

#[test]
fn a_concave_tier_has_its_own_step_between_the_pavilion_and_the_crown() {
    let plan = plan_of(&rbc_with_groove());
    let guide = &plan.guide;
    assert_eq!(plan.recipes.len(), 8, "only flat tiers have recipes");
    assert_eq!(guide.steps.len(), 13);
    let concave = &guide.steps[5];
    assert_eq!(
        concave.title, "Add P3 Groove (concave tier 1)",
        "the groove continues the P count of the two flat pavilion tiers"
    );
    assert_eq!(guide.steps[4].title, "Add Culet (culet)");
    assert_eq!(guide.steps[6].title, "Add C1 Star (star)");
    assert!(matches!(concave.goal, Goal::ConcaveTierMatches { .. }));
    assert_eq!(concave.highlight_target, "tier_table");
    // The menu the step names must be one the Simple interface shows too: the Add Tier
    // menu above the tier table, not the command bar's "+ Concave".
    assert_eq!(
        concave.actions[0],
        "Open the Add Tier menu above the tier table and click Concave Tier."
    );
    assert!(
        concave
            .actions
            .iter()
            .all(|action| !action.contains("command bar"))
    );
    assert!(concave.actions.contains(&"Name: Groove".to_owned()));
    assert!(concave.actions.contains(&"Indices: 0, 12".to_owned()));
    assert!(
        concave
            .actions
            .iter()
            .any(|action| action.starts_with("Tool: Cylinder ("))
    );
    assert!(concave.actions.contains(&"D/W: 0.25".to_owned()));
    assert!(
        concave
            .actions
            .contains(&"Turn (deg): 0; Position X: 0, Y: 0.15, Z: 0.03".to_owned())
    );
    assert!(
        concave
            .actions
            .contains(&"Stroke: Back and Forth (reciprocating)".to_owned())
    );
    assert!(concave.why.contains("cutting sheet"));
    let compare = step_titled(guide, COMPARE_STEP_TITLE);
    assert!(matches!(&compare.goal, Goal::All(goals) if goals.len() == 2));
}
