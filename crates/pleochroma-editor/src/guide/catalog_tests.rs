//! The registry: ids, validity of every built-in guide, the worked example built from the
//! shared `STEPS`, and the catalogue of generated guides.

use super::{
    EVENTS, Goal, GoalContext, Guide, GuideCatalog, GuideCategory, GuideStep, HIGHLIGHT_TARGETS,
    MANUAL, NEW_DESIGN_CREATED, Perform, STEPS, StartingState, UiFact, WELCOME_TOUR_ID,
    WORKED_EXAMPLE_ID, WebLibrary, goal_from_completion, goal_met, is_valid_guide_id,
    lesson_start_spec,
    start::started_session,
    static_guides,
    tests::{design_with, tier},
    worked_example_guide,
};
use crate::EditorSession;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, FreshDesignSpec};

#[test]
fn built_in_guide_ids_are_unique_and_well_formed() {
    let guides = static_guides();
    for (index, guide) in guides.iter().enumerate() {
        assert!(is_valid_guide_id(&guide.id), "{:?}", guide.id);
        assert!(
            guides[..index].iter().all(|other| other.id != guide.id),
            "two built-in guides share the id {:?}",
            guide.id
        );
    }
    assert!(guides.iter().any(|guide| guide.id == WORKED_EXAMPLE_ID));
    assert!(guides.iter().any(|guide| guide.id == WELCOME_TOUR_ID));
}

#[test]
fn every_built_in_guide_is_fit_to_run() {
    for guide in static_guides() {
        assert_eq!(guide.problem(), None, "guide {:?}", guide.id);
    }
}

/// The editor's web contract mirrors the facts the browser reports: view modes, inspector
/// tabs, the History tab's view, the Optimize tab's view, whether the library list is narrowed,
/// whether the Rough Planner's rough has a Crystal Axis, whether the Deep Solve button is
/// usable, the Optimize weights, the interface mode, High Contrast and Larger Handles. Every
/// alternative of an `Any` goal must satisfy that contract.
fn unsupported_web_report(goal: &Goal) -> Option<&Goal> {
    match goal {
        Goal::All(goals) | Goal::Any(goals) => goals.iter().find_map(unsupported_web_report),
        Goal::Ui(
            UiFact::HistoryView(_)
            | UiFact::OptimizeView(_)
            | UiFact::LibraryNarrowed(_)
            | UiFact::RoughAxisKnown(_)
            | UiFact::DeepSolveAvailable(_)
            | UiFact::OptimizeAim(_)
            | UiFact::Interface(_)
            | UiFact::HighContrast(_)
            | UiFact::LargerHandles(_),
        )
        | Goal::InspectorTab(_)
        | Goal::Manual
        | Goal::Event(_)
        | Goal::TierMatches { .. }
        | Goal::TierExists(_)
        | Goal::TierCountAtLeast(_)
        | Goal::Material(_)
        | Goal::SolvedClosed
        | Goal::YieldApplied
        | Goal::FreshDesign { .. }
        | Goal::ConcaveTierMatches { .. }
        | Goal::GearIndexOffset(_)
        | Goal::CheaterOffset { .. }
        | Goal::DesignRebuilt { .. }
        | Goal::Check { .. } => None,
        Goal::ViewMode(mode) => (!(0..=5).contains(mode)).then_some(goal),
    }
}

#[test]
fn a_web_step_never_waits_for_a_fact_the_web_cannot_report() {
    let catalog = GuideCatalog::new();
    for library in [WebLibrary::Available, WebLibrary::Unavailable] {
        let guides = catalog.web_guides(library);
        let mut has_view = false;
        let mut has_tab = false;
        for guide in &guides {
            for step in &guide.steps {
                if let Some(goal) = unsupported_web_report(&step.goal) {
                    panic!(
                        "{library:?}, {}, {:?} needs an unsupported report {goal:?}",
                        guide.id, step.title
                    );
                }
                has_view |= matches!(step.goal, Goal::ViewMode(_));
                has_tab |= matches!(step.goal, Goal::InspectorTab(_));
            }
        }
        assert!(has_view, "no view modes checked for {library:?}");
        assert!(has_tab, "no inspector tabs checked for {library:?}");
    }
}

/// Every `UiFact` and every view mode of 0 to 5 has a web report, so a nested goal's only
/// unsupported alternative is a view mode the browser has no tab for; the search still finds
/// it behind an `Any` and does not count the alternative as false.
#[test]
fn a_nested_web_goal_reports_an_unsupported_alternative() {
    let goal = Goal::All(vec![
        Goal::SolvedClosed,
        Goal::Any(vec![Goal::ViewMode(3), Goal::ViewMode(9)]),
    ]);
    assert!(matches!(
        unsupported_web_report(&goal),
        Some(Goal::ViewMode(9))
    ));
}

#[test]
fn the_lists_of_known_names_have_no_duplicates() {
    for list in [HIGHLIGHT_TARGETS, EVENTS] {
        for (index, name) in list.iter().enumerate() {
            assert!(!list[..index].contains(name), "{name:?} is listed twice");
        }
    }
    assert!(
        HIGHLIGHT_TARGETS.contains(&""),
        "no outline is a valid choice"
    );
    assert!(EVENTS.contains(&NEW_DESIGN_CREATED));
}

#[test]
fn guide_ids_are_lower_case_words_joined_by_hyphens() {
    for good in ["welcome-tour", "a", "build-12", "new-design-walkthrough"] {
        assert!(is_valid_guide_id(good), "{good}");
    }
    for bad in ["", "Welcome", "a b", "-a", "a-", "a--b", "a_b", "caf\u{e9}"] {
        assert!(!is_valid_guide_id(bad), "{bad:?}");
    }
}

#[test]
fn the_worked_example_is_the_shared_steps_word_for_word() {
    let guide = worked_example_guide();
    assert_eq!(guide.id, "new-design-walkthrough");
    assert_eq!(guide.category, GuideCategory::GettingStarted);
    assert_eq!(guide.steps.len(), STEPS.len());
    for (built, shared) in guide.steps.iter().zip(STEPS) {
        assert_eq!(built.title, shared.title);
        assert_eq!(built.intro, shared.intro);
        assert_eq!(built.check, shared.check);
        assert_eq!(built.why, shared.why);
        assert_eq!(built.waiting, shared.waiting);
        assert_eq!(built.highlight_target, shared.highlight_target);
        assert_eq!(built.allow, shared.allow);
        assert_eq!(
            built.actions.iter().map(String::as_str).collect::<Vec<_>>(),
            shared.actions
        );
        assert_eq!(built.is_manual(), shared.completion == MANUAL);
    }
}

#[test]
fn every_shared_completion_key_becomes_a_real_goal() {
    for step in STEPS {
        assert!(
            goal_from_completion(step.completion).is_some(),
            "{:?} has the unmapped key {:?}",
            step.title,
            step.completion
        );
    }
    assert!(goal_from_completion("tier_named:X9").is_none());
    assert!(goal_from_completion("no_such_goal").is_none());
}

#[test]
fn the_new_design_step_needs_the_event_and_the_empty_96_tooth_blank() {
    let guide = worked_example_guide();
    let first = &guide.steps[0];
    let blank = design_with(&[]);
    let seen = [NEW_DESIGN_CREATED.to_owned()];
    assert!(
        !goal_met(&first.goal, &GoalContext::new(&blank)),
        "the blank does not complete the step without the event"
    );
    assert!(
        goal_met(&first.goal, &GoalContext::new(&blank).events(&seen)),
        "the event and the fresh empty blank complete the step"
    );
    let narrow = EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 64,
            ..lesson_start_spec(0)
        },
        0,
    );
    assert!(
        !goal_met(&first.goal, &GoalContext::new(&narrow.design).events(&seen)),
        "a 64-tooth fresh design does not complete the step"
    );
    let template = started_session(&StartingState::Template(1)).expect("a template start");
    assert_eq!(
        template.design.tiers.len(),
        8,
        "the Standard Round Brilliant"
    );
    assert!(
        !goal_met(
            &first.goal,
            &GoalContext::new(&template.design).events(&seen)
        ),
        "a template design does not complete the step"
    );
}

/// A tier that closes against whatever vertex the solver finds.
fn unspecified(mut tier: ConstraintTier) -> ConstraintTier {
    tier.constraint = MeetConstraint::MeetExisting;
    tier
}

#[test]
fn the_walkthroughs_tier_steps_need_an_exact_scale_value() {
    let guide = worked_example_guide();
    let table_step = &guide.steps[4];
    assert_eq!(table_step.title, "Add the table");
    let free_table = design_with(&[unspecified(tier("T", 0.0, &[]))]);
    assert!(
        !goal_met(&table_step.goal, &GoalContext::new(&free_table)),
        "an Unspecified Vertex table completes {}",
        table_step.title
    );
    let pinned = design_with(&[tier("T", 0.0, &[])]);
    assert!(
        goal_met(&table_step.goal, &GoalContext::new(&pinned)),
        "an exact scale value table completes {}",
        table_step.title
    );
}

#[test]
fn a_steps_completion_key_names_it_unless_it_is_a_reading_step() {
    let guide = worked_example_guide();
    let keys: Vec<String> = guide
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| step.completion_key(index))
        .collect();
    assert_eq!(keys[0], "goal:0");
    assert_eq!(keys[7], MANUAL, "Check the orbits is a reading step");
    assert_eq!(keys[9], MANUAL);
    // Every key is distinct among a guide's own steps, so a report for one step can never
    // complete another.
    let automatic: Vec<&String> = keys.iter().filter(|key| *key != MANUAL).collect();
    for (index, key) in automatic.iter().enumerate() {
        assert!(!automatic[..index].contains(key), "{key} is used twice");
    }
}

#[test]
fn the_worked_example_has_the_two_reading_steps_it_always_had() {
    let guide = worked_example_guide();
    let reading: Vec<&str> = guide
        .steps
        .iter()
        .filter(|step| step.is_manual())
        .map(|step| step.title.as_str())
        .collect();
    assert_eq!(reading, ["Check the orbits", "You have a working design"]);
}

fn small_guide(id: &str) -> Guide {
    Guide::new(
        id,
        "A Small Lesson",
        "Shows the catalog a generated guide.",
        GuideCategory::BuildThisDesign,
    )
    .step(
        GuideStep::new("Add the girdle", "Build the first tier.")
            .actions(["Click + Add Tier."])
            .check("a G1 row in the tier table.")
            .goal(Goal::tier("G1", 90.0), "tier G1 at 90.0")
            .highlight("tier_table"),
    )
}

#[test]
fn a_catalogue_starts_with_the_built_in_guides_only() {
    let catalog = GuideCatalog::new();
    assert_eq!(catalog.all().len(), static_guides().len());
    assert!(catalog.get(WORKED_EXAMPLE_ID).is_some());
    assert!(catalog.get("no-such-guide").is_none());
    assert!(!catalog.is_generated(WORKED_EXAMPLE_ID));
}

#[test]
fn a_generated_guide_joins_the_catalogue_and_a_second_one_with_its_id_replaces_it() {
    let mut catalog = GuideCatalog::new();
    let built_in = catalog.all().len();
    catalog
        .add_generated(small_guide("build-a"))
        .expect("fit to run");
    assert_eq!(catalog.all().len(), built_in + 1);
    assert!(catalog.is_generated("build-a"));

    let mut renamed = small_guide("build-a");
    renamed.title = "A rebuilt lesson".to_owned();
    catalog.add_generated(renamed).expect("fit to run");
    assert_eq!(
        catalog.all().len(),
        built_in + 1,
        "same id: replaced, not added"
    );
    assert_eq!(
        catalog.get("build-a").map(|g| g.title.as_str()),
        Some("A rebuilt lesson")
    );

    catalog
        .add_generated(small_guide("build-b"))
        .expect("fit to run");
    assert_eq!(catalog.all().len(), built_in + 2);
    // Built-in guides stay first.
    assert_eq!(catalog.all()[0].id, static_guides()[0].id);
}

/// A generated guide brings its own recipes: adding it to the catalogue never runs the
/// built-in recipe attachment, so a step whose goal alone implies a recipe keeps `None`,
/// while a recipe the guide came with stays exactly as given.
#[test]
fn a_generated_guide_keeps_its_own_recipes_and_gets_none_from_the_table() {
    let own = Perform::solve();
    let guide = small_guide("build-with-recipe").step(
        GuideStep::new("Solve it", "Press Solve.")
            .actions(["Click Solve."])
            .check("a closed stone.")
            .goal(Goal::SolvedClosed, "a solve that closes")
            .perform(own.clone()),
    );
    let mut catalog = GuideCatalog::new();
    catalog.add_generated(guide).expect("fit to run");
    let added = catalog
        .get("build-with-recipe")
        .expect("the generated guide is in the catalogue");
    assert_eq!(
        added.steps[0].perform, None,
        "the goal's own recipe is not attached to a generated guide"
    );
    assert_eq!(
        added.steps[1].perform,
        Some(own),
        "the recipe the guide brought stays"
    );
    // Built-in guides do get theirs when the catalogue is built.
    let built_in = catalog.get(WORKED_EXAMPLE_ID).expect("the worked example");
    assert!(
        built_in.steps.iter().any(|step| step.perform.is_some()),
        "the worked example carries recipes"
    );
    assert!(
        built_in.steps.iter().any(GuideStep::is_manual),
        "its reading steps keep none"
    );
}

#[test]
fn a_generated_guide_may_not_take_a_built_in_id() {
    let mut catalog = GuideCatalog::new();
    let before = catalog.all().len();
    let error = catalog
        .add_generated(small_guide(WORKED_EXAMPLE_ID))
        .expect_err("built-in id");
    assert!(error.contains(WORKED_EXAMPLE_ID), "{error}");
    assert_eq!(catalog.all().len(), before);
}

#[test]
fn a_malformed_generated_guide_is_refused_with_the_reason() {
    let mut catalog = GuideCatalog::new();
    let before = catalog.all().len();

    assert!(catalog.add_generated(small_guide("Not Valid")).is_err());

    let mut no_steps = small_guide("build-c");
    no_steps.steps.clear();
    assert!(catalog.add_generated(no_steps).is_err());

    let typo = Guide::new("build-d", "Lesson", "Has a typo.", GuideCategory::Tiers).step(
        GuideStep::new("Step", "Intro.")
            .actions(["Do it."])
            .check("it.")
            .goal(Goal::Event("typo_event".into()), "the typo")
            .highlight("tier_tabel"),
    );
    let error = catalog.add_generated(typo).expect_err("typo'd highlight");
    assert!(error.contains("tier_tabel"), "{error}");

    let silent = Guide::new(
        "build-e",
        "Lesson",
        "Never says what it waits for.",
        GuideCategory::Tiers,
    )
    .step(GuideStep::new("Step", "Intro.").goal(Goal::SolvedClosed, ""));
    assert!(catalog.add_generated(silent).is_err());

    assert_eq!(catalog.all().len(), before, "nothing malformed got in");
}

#[test]
fn a_guide_whose_steps_share_a_title_is_refused() {
    let twice = small_guide("build-f").step(
        GuideStep::new("Add the girdle", "Again.")
            .actions(["Click + Add Tier."])
            .check("another row.")
            .goal(Goal::tier("G2", 90.0), "tier G2"),
    );
    assert!(
        twice
            .problem()
            .is_some_and(|p| p.contains("Add the girdle"))
    );
}

/// Whether `text` tells the learner to use Back or the previous step. The guide panel's Back
/// button never leaves a lesson, so a first step must not send the learner to it; text about
/// another control (the help window's Back and Forward, a library button that starts with
/// Back) is not this.
fn asks_for_back(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "use back",
        "press back",
        "press the back",
        "click back",
        "click the back",
        "back to leave",
        "back button",
        "previous step",
    ]
    .into_iter()
    .any(|phrase| text.contains(phrase))
}

#[test]
fn no_first_step_sends_the_learner_back() {
    let mut offenders = Vec::new();
    for guide in static_guides() {
        let Some(first) = guide.steps.first() else {
            continue;
        };
        let mut fields = vec![
            first.intro.as_str(),
            first.check.as_str(),
            first.why.as_str(),
        ];
        fields.extend(first.actions.iter().map(String::as_str));
        for field in fields {
            if asks_for_back(field) {
                offenders.push(format!("{}: {field:?}", guide.id));
            }
        }
    }
    assert!(offenders.is_empty(), "{}", offenders.join("\n"));
}
