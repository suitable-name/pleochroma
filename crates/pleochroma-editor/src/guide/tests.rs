//! The step content's own invariants, and the goal predicates behind the
//! automatic advance.

use super::{
    EIGHT_FOLD_INDICES, Goal, GoalContext, Group, HIGHLIGHT_TARGETS, MANUAL, NEW_DESIGN_CREATED,
    STEPS, Step, StepField, TierSave,
    build_this_design::plan_lesson_tier,
    goal_from_completion, goal_met, same_index_set, screen_text,
    steps::{TIER_STEP, TIER_STEP_EXACT},
    worked_example_guide,
};
use crate::{
    EditorSession,
    tier_save::TierFormInput,
    view_model::{rows::tier_items_stale, solid_status::status_text_and_is_problem},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, classify_blocks};
use pleochroma_cut_core::{
    ConstraintTier, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Design, Edit, ManufacturabilityWarning,
    Risk, check_manufacturability, critical_angle_deg, exceeds_preform, windowing_risk,
};

/// Every completion key a step may use: [`MANUAL`], [`NEW_DESIGN_CREATED`] (an
/// event), and the state goals [`goal_from_completion`] turns into goals. A typo in a
/// step's key would otherwise silently mean "never completes".
const COMPLETION_KEYS: &[&str] = &[
    MANUAL,
    NEW_DESIGN_CREATED,
    "tier_named:G1",
    "tier_named:P1",
    "tier_named:C1",
    "tier_named:T",
    "material:Diamond",
    "solved_closed",
    "yield_applied",
];

#[test]
fn every_step_uses_a_known_completion_key_and_a_recognized_highlight_target() {
    for step in STEPS {
        assert!(
            COMPLETION_KEYS.contains(&step.completion),
            "step {:?} has an unknown completion key {:?}",
            step.title,
            step.completion
        );
        assert!(
            HIGHLIGHT_TARGETS.contains(&step.highlight_target),
            "step {:?} has an unrecognized highlight_target {:?}",
            step.title,
            step.highlight_target
        );
    }
}

#[test]
fn every_action_step_says_what_to_do_and_what_it_waits_for() {
    for step in STEPS {
        assert_ne!(step.title, "");
        assert_ne!(step.intro, "");
        if step.completion != MANUAL {
            assert!(
                !step.actions.is_empty(),
                "step {:?} has no actions",
                step.title
            );
            assert_ne!(
                step.waiting, "",
                "step {:?} has no waiting text",
                step.title
            );
            assert_ne!(step.check, "", "step {:?} has no check line", step.title);
        }
        for action in step.actions {
            assert_ne!(*action, "", "step {:?} has a blank action line", step.title);
        }
    }
}

#[test]
fn step_titles_are_unique() {
    for (i, step) in STEPS.iter().enumerate() {
        for other in &STEPS[i + 1..] {
            assert_ne!(step.title, other.title, "duplicate guide step title");
        }
    }
}

/// The walkthrough as the manual's chapter 7 lays it out: ten steps, the two
/// reading steps (8, "Check the orbits", and 10, the closing note) wait for Next,
/// and the closing step locks nothing.
#[test]
fn the_walkthrough_is_ten_steps_and_ends_unlocked() {
    assert_eq!(STEPS.len(), 10);
    let manual: Vec<&str> = STEPS
        .iter()
        .filter(|step| step.completion == MANUAL)
        .map(|step| step.title)
        .collect();
    assert_eq!(manual, ["Check the orbits", "You have a working design"]);
    let last = STEPS.last().expect("ten steps");
    for group in [
        Group::NewDesign,
        Group::TierForm,
        Group::TierTable,
        Group::DesignSettings,
        Group::Solve,
        Group::PreformTab,
        Group::Advanced,
        Group::ViewTabs,
        Group::FileOps,
        Group::History,
    ] {
        assert!(last.allow.contains(&group), "closing step locks {group:?}");
    }
}

/// Each action step unlocks the control its own actions name.
#[test]
fn each_action_step_unlocks_its_own_control() {
    let unlocks = |completion: &str, group: Group| {
        STEPS
            .iter()
            .find(|step| step.completion == completion)
            .is_some_and(|step| step.allow.contains(&group))
    };
    assert!(unlocks(NEW_DESIGN_CREATED, Group::NewDesign));
    for tier in ["G1", "P1", "C1", "T"] {
        assert!(unlocks(&format!("tier_named:{tier}"), Group::TierForm));
    }
    assert!(unlocks("material:Diamond", Group::DesignSettings));
    assert!(unlocks("solved_closed", Group::Solve));
    assert!(unlocks("yield_applied", Group::PreformTab));
    // The first step must not leave file actions open: a Load Selected there would
    // replace the design the walkthrough is about to build.
    assert!(!unlocks(NEW_DESIGN_CREATED, Group::FileOps));
}

/// A tier with an exact-scale meet. The one place the guide tests build a
/// `ConstraintTier` literal (`goal_tests` and `catalog_tests` reuse it).
pub(super) fn tier(name: &str, angle_deg: f64, indices: &[f64]) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(1.0),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A fresh 96-tooth, 8-fold design (`EditorSession::fresh`) with `tiers` added by
/// `Edit::AddTier`, as the tier form adds them.
pub(super) fn design_with(tiers: &[ConstraintTier]) -> Design {
    let mut state = EditorSession::fresh();
    for (index, tier) in tiers.iter().enumerate() {
        state
            .apply(Edit::AddTier {
                index,
                tier: tier.clone(),
            })
            .expect("add tier");
    }
    state.design
}

/// The goal of the worked example's step whose shared [`STEPS`] entry completes on `key`.
fn walkthrough_goal(key: &str) -> Goal {
    let guide = worked_example_guide();
    let at = STEPS
        .iter()
        .position(|step| step.completion == key)
        .unwrap_or_else(|| panic!("no walkthrough step completes on {key:?}"));
    guide
        .steps
        .get(at)
        .unwrap_or_else(|| panic!("the worked example has no step {at}"))
        .goal
        .clone()
}

/// Whether the walkthrough step that completes on `key` is done in `design`, with the
/// editor's solve verdict `solved_closed`.
fn walkthrough_goal_met(key: &str, design: &Design, solved_closed: bool) -> bool {
    goal_met(
        &walkthrough_goal(key),
        &GoalContext::new(design).solved_closed(solved_closed),
    )
}

#[test]
fn tier_goals_need_the_right_name_angle_and_indices() {
    let good = design_with(&[tier("G1", 90.0, &EIGHT_FOLD_INDICES)]);
    assert!(walkthrough_goal_met("tier_named:G1", &good, false));
    let mut legacy = good.clone();
    legacy.tiers[0].name = " Girdle / g1 // ".to_owned();
    assert!(walkthrough_goal_met("tier_named:G1", &legacy, false));
    assert_eq!(legacy.tiers[0].name, " Girdle / g1 // ");
    // The classic mistake the step warns about: 0.0 instead of 90.0.
    assert!(!walkthrough_goal_met(
        "tier_named:G1",
        &design_with(&[tier("G1", 0.0, &EIGHT_FOLD_INDICES)]),
        false
    ));
    // One index short is not the girdle the step asked for.
    assert!(!walkthrough_goal_met(
        "tier_named:G1",
        &design_with(&[tier("G1", 90.0, &EIGHT_FOLD_INDICES[..7])]),
        false
    ));
    // Right tier, wrong name.
    assert!(!walkthrough_goal_met(
        "tier_named:G1",
        &design_with(&[tier("Girdle", 90.0, &EIGHT_FOLD_INDICES)]),
        false
    ));
    // A different step's tier does not complete this one.
    assert!(!walkthrough_goal_met("tier_named:P1", &good, false));
    assert!(walkthrough_goal_met(
        "tier_named:P1",
        &design_with(&[tier("P1", -40.0, &EIGHT_FOLD_INDICES)]),
        false
    ));
    assert!(walkthrough_goal_met(
        "tier_named:C1",
        &design_with(&[tier("C1", 34.5, &EIGHT_FOLD_INDICES)]),
        false
    ));
    assert!(walkthrough_goal_met(
        "tier_named:T",
        &design_with(&[tier("T", 0.0, &[])]),
        false
    ));
    assert!(!walkthrough_goal_met(
        "tier_named:T",
        &design_with(&[tier("T", 0.0, &[12.0])]),
        false
    ));
}

#[test]
fn index_sets_compare_as_gear_positions() {
    assert!(same_index_set(&[84.0, 0.0, 12.0], &[0.0, 12.0, 84.0], 96.0));
    assert!(same_index_set(&[96.0], &[0.0], 96.0));
    assert!(same_index_set(&[], &[], 96.0));
    assert!(same_index_set(&[0.0], &[], 96.0));
    assert!(!same_index_set(&[0.0, 12.0], &[0.0, 24.0], 96.0));
    assert!(!same_index_set(&[0.0, 0.0], &[0.0, 12.0], 96.0));
}

#[test]
fn material_solve_and_yield_goals_read_the_design() {
    let mut design = design_with(&[tier("G1", 90.0, &EIGHT_FOLD_INDICES)]);
    assert!(!walkthrough_goal_met("material:Diamond", &design, false));
    design.material.name = Some("Diamond".to_string());
    assert!(walkthrough_goal_met("material:Diamond", &design, false));

    assert!(walkthrough_goal_met("solved_closed", &design, true));
    assert!(!walkthrough_goal_met("solved_closed", &design, false));
    // A zero-tier design "solves" to its bare preform, which is not the stone.
    assert!(!walkthrough_goal_met(
        "solved_closed",
        &design_with(&[]),
        true
    ));

    assert!(!walkthrough_goal_met("yield_applied", &design, false));
    design.girdle_diameter_mm = Some(6.5);
    assert!(walkthrough_goal_met("yield_applied", &design, false));
}

/// Neither a reading step nor the new-design event can be completed by a design
/// predicate: the first only advances on Next, the second only through the UI's explicit
/// `notify` once a design is created, so a rejected form can never advance.
#[test]
fn manual_and_event_keys_never_complete_from_state() {
    let design = design_with(&[tier("G1", 90.0, &EIGHT_FOLD_INDICES)]);
    assert!(!walkthrough_goal_met(MANUAL, &design, true));
    assert!(!walkthrough_goal_met(NEW_DESIGN_CREATED, &design, true));
    assert!(goal_from_completion("tier_named:X9").is_none());
}

/// Pass the recipe's resolved fields unchanged to the same Save path as the typed walk.
pub(super) fn plan_recipe(design: &Design, save: &TierSave) -> Result<(usize, Edit), String> {
    plan_lesson_tier(
        design,
        TierFormInput {
            index: save.index,
            angle: &save.angle,
            constraint_kind: save.constraint_kind,
            constraint_text: &save.constraint_text,
            name: &save.name,
            indices: &save.indices,
        },
    )
}

/// Read the form fields directly from the lines the learner sees.
fn typed_tier(step: &Step) -> TierFormInput<'static> {
    let field = |prefix: &str| {
        step.actions
            .iter()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap_or_else(|| panic!("step {:?} has no {prefix:?} line", step.title))
    };
    // The girdle's line goes on to mention the preset.
    let angle = field("Angle (deg): ")
        .split_whitespace()
        .next()
        .expect("an angle");
    let meets = field("Meets: ");
    let (constraint_kind, constraint_text) = if meets == "Unspecified Vertex" {
        (0, "")
    } else if let Some(names) = meets.strip_prefix("Named Facet(s) \u{2014} ") {
        (1, names)
    } else {
        let scale = meets
            .strip_prefix("Exact Scale Value (Scale segment) \u{2014} ")
            .or_else(|| meets.strip_prefix("Exact Scale Value \u{2014} "))
            .unwrap_or_else(|| panic!("unknown Meets line: {meets:?}"));
        (2, scale)
    };
    TierFormInput {
        index: -1,
        angle,
        constraint_kind,
        constraint_text,
        name: field("Name: "),
        indices: match field("Indices: ") {
            "leave blank" => "",
            indices => indices,
        },
    }
}

/// The steps that add a tier, in order.
fn tier_steps() -> impl Iterator<Item = &'static Step> {
    STEPS
        .iter()
        .filter(|step| step.completion.starts_with("tier_named:"))
}

/// Save each step against the design left by the preceding step.
fn walkthrough_design() -> Design {
    let mut session = EditorSession::fresh();
    for step in tier_steps() {
        let input = typed_tier(step);
        if step.completion == "tier_named:P1" {
            assert_eq!(input.angle, "40.0");
        }
        let (_, edit) = plan_lesson_tier(&session.design, input)
            .unwrap_or_else(|error| panic!("step {:?}: {error}", step.title));
        session.apply(edit).expect("add the instructed tier");
        assert!(walkthrough_goal_met(
            step.completion,
            &session.design,
            false
        ));
    }
    session.design
}

/// The value of a tier that states its scale.
fn scale_of(tier: &ConstraintTier) -> f64 {
    let MeetConstraint::ScaleReference(value) = tier.constraint else {
        panic!("tier {:?} does not state a scale value", tier.name);
    };
    value
}

/// The walkthrough has to reach its own "Solve and check" step: the numbers it tells the
/// learner to type give a design that solves to a closed stone with a girdle band and a
/// table. The solver needs an exact scale value in each block (crown, pavilion and girdle),
/// so a design with a Named Facet(s) meet as the only crown and pavilion tiers never solves.
#[test]
fn the_walkthroughs_typed_values_solve_to_a_closed_stone_with_a_girdle_and_a_table() {
    let design = walkthrough_design();
    let tiers = &design.tiers;
    let names: Vec<&str> = tiers.iter().map(|tier| tier.name.as_str()).collect();
    assert_eq!(names, ["G1", "P1", "C1", "T"]);
    assert_eq!(tiers[1].angle_deg.to_bits(), (-40.0_f64).to_bits());

    // What the learner types is what each step's own goal asks for.
    for step in tier_steps() {
        assert!(
            walkthrough_goal_met(step.completion, &design, false),
            "the values typed in step {:?} do not meet its goal",
            step.title
        );
    }

    // Every block has an exact scale value of its own.
    let inputs = design.meet_tier_inputs();
    let blocks = classify_blocks(&inputs);
    for block in [Block::Crown, Block::Pavilion, Block::Girdle] {
        assert!(blocks.contains(&block), "no {block:?} tier");
        assert!(
            inputs.iter().zip(&blocks).any(|(input, &of)| {
                of == block && matches!(input.constraint, MeetConstraint::ScaleReference(_))
            }),
            "the {block:?} block has no exact scale value"
        );
    }
    let solved = design
        .solve()
        .expect("every block is anchored, so the design solves");

    // The Solve step's own verdict: a closed solid, not a problem.
    let (status, is_problem) = status_text_and_is_problem(&design);
    assert!(
        !is_problem && status.starts_with("Closed solid"),
        "{status}"
    );

    // The steps' own numbers: the pavilion step's culet depth, the crown step's girdle band
    // thickness and the table step's table width, each as the step's explanation states it.
    let proportions = design
        .stone_proportions(&solved)
        .expect("a closed solid has proportions");
    let band = proportions
        .girdle_thickness
        .expect("the girdle band has a thickness");
    assert!(band > 0.0, "the girdle band has no thickness");
    let crown_why = screen_text(step_with("tier_named:C1").why);
    assert!(
        crown_why.contains(&format!("about {band:.2} thick")),
        "the crown step says about {band:.2} thick: {crown_why}"
    );
    let table = proportions.table_percent.expect("a table facet");
    let table_why = screen_text(step_with("tier_named:T").why);
    assert!(
        table_why.contains(&format!("about {table:.0} percent")),
        "the table step says about {table:.0} percent: {table_why}"
    );
    let p1 = &tiers[1];
    let culet_depth = scale_of(p1) / p1.angle_deg.to_radians().cos();
    let pavilion_why = screen_text(step_with("tier_named:P1").why);
    assert!(
        pavilion_why.contains(&format!("about {culet_depth:.2}")),
        "the pavilion step says about {culet_depth:.2} below the center: {pavilion_why}"
    );

    // Every facet reaches the surface, and the blank the first step asks for is big enough:
    // no preform plane cuts the stone.
    let vanishing: Vec<String> =
        check_manufacturability(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2)
            .into_iter()
            .filter_map(|warning| match warning {
                ManufacturabilityWarning::VanishingFacet { tier_name, .. } => Some(tier_name),
                _ => None,
            })
            .collect();
    assert!(
        vanishing.is_empty(),
        "facets that never appear: {vanishing:?}"
    );
    assert!(
        exceeds_preform(&design, &solved).is_none(),
        "the stone is bigger than the blank"
    );
}

/// The table states its height: an Unspecified Vertex table on the crown's main facets alone
/// settles on the girdle's top edge, the next vertex below where they meet, and cuts the whole
/// crown away.
#[test]
fn an_unspecified_table_would_sink_to_the_girdle_and_cut_the_crown_away() {
    let mut design = walkthrough_design();
    let girdle = scale_of(&design.tiers[0]);
    let crown = scale_of(&design.tiers[2]);
    let table = scale_of(&design.tiers[3]);
    design.tiers[3].constraint = MeetConstraint::MeetExisting;
    let solved = design.solve().expect("the three blocks are still anchored");

    let crown_angle = design.tiers[2].angle_deg.to_radians();
    let girdle_top = girdle.mul_add(-crown_angle.sin(), crown) / crown_angle.cos();
    assert!(
        (solved[3].mast - girdle_top).abs() < 1e-6,
        "the table landed at {}, the girdle's top edge is at {girdle_top}",
        solved[3].mast
    );
    // The stated table is well above it.
    assert!(table > girdle_top + 0.2);
}

/// The Simple interface leaves "Exact Scale Value" out of the Meets list for a new tier, so
/// each of the four steps that ask for it unlocks the Advanced controls and says why. The
/// girdle step also names the preset that fills the entry in, but a learner who types the
/// girdle by hand needs the full list as much as the others do.
#[test]
fn the_steps_that_ask_for_an_exact_scale_value_can_be_done_in_the_simple_interface() {
    for step in tier_steps() {
        let asks = step
            .actions
            .iter()
            .any(|action| action.starts_with("Meets: Exact Scale Value"));
        assert!(asks, "step {:?} should state its scale value", step.title);
        assert!(
            step.allow.contains(&Group::Advanced),
            "step {:?} asks for Exact Scale Value, which Simple hides, and unlocks nothing \
             that shows it",
            step.title
        );
        assert!(
            step.why.contains("shows the Advanced controls"),
            "step {:?}: the explanation says why the Advanced controls show",
            step.title
        );
    }
    // The girdle step keeps the shortcut and says what the one click sets.
    let girdle = step_with("tier_named:G1");
    assert!(
        girdle.actions.iter().any(|action| {
            action.contains("Girdle Facet Preset") && action.contains("Exact Scale Value 1.0")
        }),
        "the girdle step names the preset and what it sets"
    );
}

/// The orbit step names Complete Orbit and the yield step names Specific Gravity Override,
/// both Advanced-only controls. Each unlocks the Advanced controls and says why, as the tier
/// steps that ask for an exact scale value do.
#[test]
fn the_orbit_and_yield_steps_show_the_advanced_controls_they_name() {
    let orbit = step_with(MANUAL);
    let yield_step = step_with("yield_applied");
    assert_eq!(orbit.title, "Check the orbits");
    assert_eq!(yield_step.title, "Yield and carat weight (optional)");
    for step in [orbit, yield_step] {
        assert!(
            step.allow.contains(&Group::Advanced),
            "step {:?} names an Advanced-only control and unlocks nothing that shows it",
            step.title
        );
        assert!(
            step.why.contains("shows the Advanced controls"),
            "step {:?}: the explanation says why the Advanced controls show",
            step.title
        );
    }
    assert!(orbit.why.contains("Complete Orbit"), "{}", orbit.why);
    assert!(
        yield_step
            .actions
            .iter()
            .any(|action| action.contains("Specific Gravity Override")),
        "{:?}",
        yield_step.actions
    );
}

/// The walkthrough calls the tier table by the name the desktop draws, and the optional step
/// is named for what it changes: the yield and carat weight, not a rendering it never touches.
/// The closing step quotes the manual's Chapter 8 heading as written.
#[test]
fn the_walkthrough_says_tier_table_and_names_its_optional_step_plainly() {
    let guide = worked_example_guide();
    for step in &guide.steps {
        for field in std::iter::once(StepField::Title).chain(step.fields()) {
            let text = screen_text(step.text(field));
            assert!(
                !text.contains("tier list"),
                "{:?} {field:?} says tier list: {text:?}",
                step.title
            );
        }
    }
    let optional = guide.steps.get(8).expect("the optional step");
    assert_eq!(optional.title, "Yield and carat weight (optional)");
    let closing = guide
        .steps
        .get(9)
        .and_then(|step| step.actions.iter().find(|line| line.contains("Chapter 8")))
        .expect("the closing step points to Chapter 8");
    assert!(
        closing.contains("Deep Solve, Optimize, Adopt, and Apply"),
        "{closing:?}"
    );
}

/// One definition of the two tier-step lock sets serves the walkthrough and the generated
/// lessons; the second is the first plus the Advanced controls.
#[test]
fn the_exact_scale_lock_set_is_the_plain_tier_lock_set_plus_advanced() {
    assert!(TIER_STEP_EXACT.contains(&Group::Advanced));
    assert!(!TIER_STEP.contains(&Group::Advanced));
    assert!(
        TIER_STEP_EXACT
            .iter()
            .filter(|group| **group != Group::Advanced)
            .eq(TIER_STEP.iter())
    );
}

/// The Solve step tells the learner to look at a tier's angle and Meets setting and offers the
/// Add Anchor button for a block with no anchor, so the tier form and the tier table must be
/// open on it.
#[test]
fn the_solve_step_leaves_open_what_its_explanation_sends_the_learner_to() {
    let solve = step_with("solved_closed");
    assert!(solve.allow.contains(&Group::Solve));
    assert!(solve.why.contains("tier form") && solve.why.contains("Add Anchor"));
    assert!(solve.allow.contains(&Group::TierForm));
    assert!(solve.allow.contains(&Group::TierTable));
}

/// The step that completes on `completion`.
fn step_with(completion: &str) -> &'static Step {
    STEPS
        .iter()
        .find(|step| step.completion == completion)
        .unwrap_or_else(|| panic!("no step completes on {completion:?}"))
}

/// What the learner sees in the margin mark at the right end of the P1 row: its text and the
/// color word its risk level draws in (`tier_table_row.slint`: green safe, amber marginal, red windows).
fn p1_margin_cell(design: &Design) -> (String, &'static str) {
    let rows = tier_items_stale(design, design.effective_refractive_index());
    let row = rows
        .iter()
        .find(|row| row.name == "P1")
        .expect("the walkthrough's design has a P1 row");
    let color = match row.risk_level {
        0 => "green",
        1 => "amber",
        2 => "red",
        other => panic!("risk level {other} draws no color"),
    };
    (row.margin_text.clone(), color)
}

/// The color word the windowing rule gives a margin.
const fn color_of(risk: Risk) -> &'static str {
    match risk {
        Risk::Safe => "green",
        Risk::Marginal => "amber",
        Risk::Windows => "red",
    }
}

/// The pavilion and material steps describe the P1 margin mark the tier table shows, whose
/// color follows the windowing rule. With no material the design uses its default index 1.54
/// (critical angle 40.5 degrees), and a -40 degree pavilion reads a few tenths of a degree
/// below it, in red; Diamond turns it green.
#[test]
fn the_pavilion_and_material_steps_describe_the_margin_the_tier_table_shows() {
    let mut design = walkthrough_design();
    let pavilion_angle = design.tiers[1].angle_deg;

    // Step 3's state: no material has been picked.
    let pavilion = step_with("tier_named:P1");
    let default_ri = design.effective_refractive_index();
    let (text, color) = p1_margin_cell(&design);
    assert_eq!(
        color,
        color_of(windowing_risk(pavilion_angle, default_ri)),
        "the row's color follows the windowing rule"
    );
    assert!(
        pavilion.check.contains(&text) && pavilion.check.contains(color),
        "step {:?} asks for a margin mark that does not read {text} in {color}: {}",
        pavilion.title,
        pavilion.check
    );
    assert!(
        !pavilion.check.contains("Safe"),
        "the first look at P1 is not Safe"
    );
    assert!(
        pavilion.why.contains(&format!("{default_ri}"))
            && pavilion
                .why
                .contains(&format!("{:.1} degrees", critical_angle_deg(default_ri))),
        "the explanation gives the default index and its critical angle: {}",
        pavilion.why
    );

    // Step 6's state: Diamond is applied.
    design.material.name = Some("Diamond".to_owned());
    let material = step_with("material:Diamond");
    let diamond_ri = design.effective_refractive_index();
    let (text, color) = p1_margin_cell(&design);
    assert_eq!(
        color,
        color_of(windowing_risk(pavilion_angle, diamond_ri)),
        "the row's color follows the windowing rule"
    );
    assert_eq!(color, "green", "Diamond makes the walkthrough's P1 Safe");
    assert!(
        material.check.contains(&text) && material.check.contains(color),
        "step {:?} asks for a margin mark that does not read {text} in {color}: {}",
        material.title,
        material.check
    );
    assert!(
        material
            .why
            .contains(&format!("{:.1} degrees", critical_angle_deg(diamond_ri)))
            && material
                .why
                .contains(&format!("{:.1} degrees", critical_angle_deg(default_ri))),
        "the explanation gives both critical angles: {}",
        material.why
    );
}
