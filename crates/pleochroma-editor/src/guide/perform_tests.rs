//! Plays the recipes Next performs in a real [`EditorSession`].
//!
//! A recipe is data, so the only way to know Next really finishes a step is to carry it out.
//! [`Sim`] does what the desktop does for each [`Perform`] (see `sim.rs`), and the walk here is
//! strict: a step's goal must not already hold before anything is done, a recipe must play and
//! its step's goal must hold afterwards, and a step with no recipe either has a hand move here
//! or is listed in [`skip_only::SKIP_ONLY`], where the walk stops. A step in neither place fails
//! the walk, as does a recipe part the simulation cannot play.
//!
//! The walks cover the worked example, a "Build this design" lesson (plain and with a concave
//! tier) and every static tutorial. `the_skip_only_steps_are_exactly_these` holds the list of
//! steps that only skip against the guides themselves.

mod sim;
mod skip_only;
mod tiers;
mod validation;

use super::{
    CMD_ADOPT_ALL, CMD_COMPARE, CMD_DELETE, CMD_DUPLICATE, CMD_MOVE_DOWN, CMD_MOVE_UP,
    CMD_SNAPSHOT, CMD_SOLVE, CMD_UNDO, COMPARE_STEP_TITLE, Goal, GoalContext, Guide, HistoryView,
    InspectorTab, MeetKind, OptimizeView, PERFORM_COMMANDS, Perform, StartingState, TierEntry,
    UiFact, WORKED_EXAMPLE_ID, build_this_design_plan, concave_position, default_perform,
    goal::tier_has_meet_pick,
    goal_met,
    perform_table::{self, Action},
    resolve_tier, static_guides, tier_position,
};
use crate::EditorSession;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta, TierTarget,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};
use sim::Sim;
use std::collections::BTreeSet;

/// The library key (a UUID) the fixture lessons are made for.
const KEY: &str = "5f0e7a52-1c3d-4c1e-9a55-0d6f3c2b7e11";

/// The title the fixture lessons are made for.
const TITLE: &str = "Standard Round Brilliant";

/// A hand move: the guide id, the step title and what the learner does outside the editor.
type HandMove = (&'static str, &'static str, fn(&mut EditorSession));

/// A step the simulation cannot perform, set up by hand as the learner sets it up outside the
/// editor: the guide id, the step title and the hand move. The step's goal must hold after the
/// hand move.
const HAND_MOVES: &[HandMove] = &[(
    "tiers-adopt-imported-meets",
    "Open an imported design",
    crate::guide::tutorials::lesson_fixtures::make_imported,
)];

/// Where a walk of a guide ended.
struct Walked {
    /// How many steps had their recipe played and their goal checked.
    verified: usize,
    /// Why the walk stopped before the last step, `None` when it reached it.
    stopped: Option<String>,
}

/// Plays the guide's steps in order: each action step must not be done yet, gets its recipe (or
/// its hand move), and its goal must hold afterwards. A step listed in [`skip_only::SKIP_ONLY`]
/// stops the walk.
///
/// # Errors
///
/// A sentence naming the step whose goal already held, whose recipe was refused or could not
/// be played, or whose recipe or hand move left its goal unmet.
fn walk(guide: &Guide) -> Result<Walked, String> {
    let Some(mut sim) = Sim::start(&guide.starting_state) else {
        return Ok(Walked {
            verified: 0,
            stopped: Some("it cannot create its starting design".to_owned()),
        });
    };
    walk_from(guide, &mut sim)
}

fn walk_from(guide: &Guide, sim: &mut Sim) -> Result<Walked, String> {
    let stopped = |verified: usize, why: String| {
        Ok(Walked {
            verified,
            stopped: Some(why),
        })
    };
    let mut verified = 0;
    for step in &guide.steps {
        if step.is_manual() {
            continue;
        }
        sim.events.clear();
        if sim.met(&step.goal) {
            return Err(format!(
                "{}, {:?}: the goal holds before the recipe runs",
                guide.id, step.title
            ));
        }
        if step.goal.wants_solved_masts() {
            return stopped(
                verified,
                format!("{:?} is judged on solved depths", step.title),
            );
        }
        let Some(perform) = &step.perform else {
            if let Some((_, _, hand_move)) = HAND_MOVES
                .iter()
                .find(|(id, title, _)| *id == guide.id.as_str() && *title == step.title.as_str())
            {
                hand_move(&mut sim.session);
                sim.solved = false;
                if !sim.met(&step.goal) {
                    return Err(format!(
                        "{}, {:?}: the goal ({}) does not hold after the hand move",
                        guide.id, step.title, step.waiting
                    ));
                }
                continue;
            }
            if !guide.id.starts_with("tiers-")
                && skip_only::SKIP_ONLY.contains(&(guide.id.as_str(), step.title.as_str()))
            {
                return stopped(verified, format!("{:?} only skips", step.title));
            }
            return Err(format!(
                "{}, {:?}: the step has no recipe and is not listed as skip only",
                guide.id, step.title
            ));
        };
        match sim.play(perform) {
            Ok(true) => {}
            Ok(false) => {
                return Err(format!(
                    "{}, {:?}: the recipe has a part this simulation cannot play",
                    guide.id, step.title
                ));
            }
            Err(message) => {
                return Err(format!(
                    "{}, {:?}: the recipe is refused: {message}",
                    guide.id, step.title
                ));
            }
        }
        if !sim.met(&step.goal) {
            return Err(format!(
                "{}, {:?}: the goal ({}) does not hold after the recipe",
                guide.id, step.title, step.waiting
            ));
        }
        verified += 1;
    }
    Ok(Walked {
        verified,
        stopped: None,
    })
}

/// The built-in guide with this id.
fn guide_named(id: &str) -> Guide {
    static_guides()
        .into_iter()
        .find(|guide| guide.id == id)
        .unwrap_or_else(|| panic!("there is no guide called {id:?}"))
}

/// The recipe of the step with this title in the built-in guide with this id.
fn perform_of(id: &str, title: &str) -> Option<Perform> {
    guide_named(id)
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("{id} has no step {title:?}"))
        .perform
        .clone()
}

/// The standard round brilliant, every tier pinned.
fn rbc() -> Design {
    Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// A concave tier on the pavilion side.
fn groove() -> ConcaveTier {
    let mut tier = perform_table::groove(
        "Groove",
        -42.0,
        &[0.0, 12.0],
        ConcaveTool::Cylinder,
        None,
        0.25,
        ToolMotion::Reciprocating,
    );
    tier.displacement = [0.0, 0.15, 0.03];
    tier
}

fn build_guide(design: &Design) -> Guide {
    build_this_design_plan(design, None, TITLE, KEY)
        .expect("a lesson for this design")
        .guide
}

#[test]
fn every_recipe_is_fit_to_run() {
    for guide in static_guides() {
        assert_eq!(guide.problem(), None, "{}", guide.id);
        for step in &guide.steps {
            if step.is_manual() {
                assert!(
                    step.perform.is_none(),
                    "{}, {:?} is a reading step",
                    guide.id,
                    step.title
                );
            }
            if let Some(perform) = &step.perform {
                assert_eq!(perform.problem(), None, "{}, {:?}", guide.id, step.title);
            }
        }
    }
}

#[test]
fn the_recipe_table_names_real_steps_once() {
    let guides = static_guides();
    let mut seen = BTreeSet::new();
    for entry in perform_table::entries() {
        assert!(
            seen.insert((entry.guide, entry.step)),
            "{} / {:?} is listed twice",
            entry.guide,
            entry.step
        );
        let guide = guides
            .iter()
            .find(|guide| guide.id == entry.guide)
            .unwrap_or_else(|| {
                panic!(
                    "the table names a guide that does not exist: {}",
                    entry.guide
                )
            });
        let step = guide
            .steps
            .iter()
            .find(|step| step.title == entry.step)
            .unwrap_or_else(|| panic!("{} has no step {:?}", entry.guide, entry.step));
        assert!(
            !step.is_manual(),
            "{} / {:?} is a reading step",
            entry.guide,
            entry.step
        );
        match entry.action {
            Action::Do(perform) => assert_eq!(
                step.perform,
                Some(perform),
                "{} / {:?} did not get its listed recipe",
                entry.guide,
                entry.step
            ),
            Action::SkipOnly => assert_eq!(
                step.perform, None,
                "{} / {:?} is listed as skip-only",
                entry.guide, entry.step
            ),
        }
    }
}

/// No recipe can pick a trial, so the step that wants one as the Baseline only skips, while the
/// steps that want the design on screen keep the recipe their event implies.
#[test]
fn a_baseline_from_a_trial_is_not_set_from_the_design_on_screen() {
    assert_eq!(
        perform_of("solving-trials", "Make a trial the Baseline"),
        None
    );
    for id in ["solving-snapshot-compare", "solving-raw-text"] {
        assert_eq!(
            perform_of(id, "Set a Baseline"),
            Some(Perform::command(CMD_SNAPSHOT)),
            "{id}"
        );
    }
}

#[test]
fn the_command_list_has_every_named_command() {
    for id in [
        CMD_SOLVE,
        CMD_UNDO,
        CMD_DUPLICATE,
        CMD_DELETE,
        CMD_MOVE_UP,
        CMD_MOVE_DOWN,
        CMD_ADOPT_ALL,
        CMD_COMPARE,
    ] {
        assert!(PERFORM_COMMANDS.contains(&id), "{id}");
    }
    let unique: BTreeSet<&&str> = PERFORM_COMMANDS.iter().collect();
    assert_eq!(
        unique.len(),
        PERFORM_COMMANDS.len(),
        "a command is listed twice"
    );
}

#[test]
fn a_goal_that_says_everything_implies_its_recipe() {
    assert_eq!(
        default_perform(&Goal::Material("Diamond".to_owned())),
        Some(Perform::Material("Diamond".to_owned()))
    );
    assert_eq!(
        default_perform(&Goal::ViewMode(1)),
        Some(Perform::ViewMode(1))
    );
    assert_eq!(
        default_perform(&Goal::InspectorTab(InspectorTab::Optimize)),
        Some(Perform::InspectorTab(InspectorTab::Optimize))
    );
    assert_eq!(
        default_perform(&Goal::Ui(UiFact::HistoryView(HistoryView::Trials))),
        Some(Perform::HistoryView(HistoryView::Trials))
    );
    assert_eq!(
        default_perform(&Goal::Ui(UiFact::OptimizeView(OptimizeView::Tune))),
        Some(Perform::OptimizeView(OptimizeView::Tune))
    );
    assert_eq!(
        default_perform(&Goal::All(vec![
            Goal::InspectorTab(InspectorTab::Optimize),
            Goal::Ui(UiFact::OptimizeView(OptimizeView::Tune)),
        ])),
        Some(
            Perform::InspectorTab(InspectorTab::Optimize)
                .then(Perform::OptimizeView(OptimizeView::Tune))
        )
    );
    assert_eq!(default_perform(&Goal::SolvedClosed), Some(Perform::solve()));
    assert_eq!(
        default_perform(&Goal::Event("solve_requested".to_owned())),
        Some(Perform::solve())
    );
    assert_eq!(
        default_perform(&Goal::tier("Crown Main", 36.0)),
        Some(Perform::Tier(TierEntry::of("Crown Main").angle("36")))
    );
    assert!(matches!(
        default_perform(&Goal::FreshDesign {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
        }),
        Some(Perform::NewDesign { .. })
    ));
    assert_eq!(
        default_perform(&Goal::GearIndexOffset(2.5)),
        Some(Perform::GearIndexOffset("2.5".to_owned()))
    );
    assert_eq!(
        default_perform(&Goal::CheaterOffset {
            tier: "P1".to_owned(),
            offset_deg: 1.5,
        }),
        Some(Perform::CheaterOffset {
            tier: "P1".to_owned(),
            text: "1.5".to_owned(),
        })
    );
    let groove = groove();
    assert_eq!(
        default_perform(&Goal::ConcaveTierMatches {
            tier: Box::new(groove.clone()),
            tol_deg: 0.02,
        }),
        Some(Perform::AddConcaveTier(Box::new(groove)))
    );
}

#[test]
fn a_goal_that_leaves_values_open_implies_no_recipe() {
    assert_eq!(default_perform(&Goal::Manual), None);
    assert_eq!(default_perform(&Goal::YieldApplied), None);
    assert_eq!(default_perform(&Goal::TierExists("Table".to_owned())), None);
    assert_eq!(
        default_perform(&Goal::tier("P1", -41.0).with_meet(MeetKind::Unspecified)),
        Some(Perform::Tier(TierEntry::of("P1").angle("41").meets(0, "")))
    );
    assert_eq!(
        default_perform(&Goal::tier("G1", 90.0).with_meet(MeetKind::ExactScale)),
        None
    );
    assert_eq!(
        default_perform(&Goal::tier("P1", -41.0).with_meet(MeetKind::Named)),
        None
    );
    assert_eq!(
        default_perform(&Goal::Event("tier_selected".to_owned())),
        None
    );
}

/// F1 and Help for This Screen open the manual at the context page through a recipe of its own;
/// opening the contents page is a different command.
#[test]
fn context_help_has_its_own_recipe() {
    let goal = Goal::Event(super::viewing_events::CONTEXT_HELP_OPENED.to_owned());
    let recipe = default_perform(&goal);
    assert_eq!(recipe, Some(Perform::command("help.context")));
    assert_eq!(recipe.as_ref().and_then(Perform::problem), None);
}

#[test]
fn a_tier_recipe_is_one_undo_step() {
    let mut sim = Sim::start(&StartingState::NewEmpty).expect("an empty start");
    let before = sim.session.design.tiers.len();
    let added = Perform::add_tier("90", 2, "1", "G1", "0:12:96");
    assert!(sim.play(&added).expect("the tier is added"));
    assert_eq!(sim.session.design.tiers.len(), before + 1);
    assert!(sim.play(&Perform::undo()).expect("the tier is taken back"));
    assert_eq!(sim.session.design.tiers.len(), before);
}

#[test]
fn a_refused_entry_changes_nothing_and_says_why() {
    let mut sim = Sim::start(&StartingState::NewEmpty).expect("an empty start");
    let bad_indices = Perform::add_tier("90", 2, "1", "G1", "0, 12, 500");
    assert!(
        sim.play(&bad_indices).is_err(),
        "an index off the gear is refused"
    );
    assert_eq!(
        sim.session.design.tiers,
        [] as [pleochroma_cut_core::ConstraintTier; 0]
    );
    let missing = Perform::Tier(TierEntry::of("Nothing").angle("41"));
    assert!(sim.play(&missing).is_err(), "there is no such row to edit");
}

#[test]
fn the_worked_example_is_performed_up_to_its_optional_yield_step() {
    let guide = guide_named(WORKED_EXAMPLE_ID);
    let walked = walk(&guide).unwrap_or_else(|message| panic!("{message}"));
    // The new design, four tiers, the material and the solve.
    assert_eq!(walked.verified, 7);
    let stopped = walked.stopped.expect("the optional yield step only skips");
    assert!(stopped.contains("Yield and carat weight"), "{stopped}");
}

#[test]
fn a_build_lesson_is_performed_up_to_the_compare() {
    let guide = build_guide(&rbc());
    let walked = walk(&guide).unwrap_or_else(|message| panic!("{message}"));
    let stopped = walked
        .stopped
        .expect("the compare step is judged on depths");
    assert!(stopped.contains(COMPARE_STEP_TITLE), "{stopped}");
    // Every step but the compare and the closing one.
    assert_eq!(walked.verified, guide.steps.len() - 2);
    let compare = guide
        .steps
        .iter()
        .find(|step| step.title == COMPARE_STEP_TITLE)
        .expect("a compare step");
    assert_eq!(compare.perform, Some(Perform::command(CMD_COMPARE)));
}

#[test]
fn a_build_lesson_with_a_concave_tier_is_performed_too() {
    let mut design = rbc();
    design.concave_tiers.push(groove());
    let guide = build_guide(&design);
    assert!(
        guide
            .steps
            .iter()
            .any(|step| matches!(step.perform, Some(Perform::AddConcaveTier(_)))),
        "the concave step has a recipe"
    );
    let walked = walk(&guide).unwrap_or_else(|message| panic!("{message}"));
    assert_eq!(walked.verified, guide.steps.len() - 2);
}

#[test]
fn every_tutorial_is_performed_to_its_end() {
    let mut failures = Vec::new();
    for guide in static_guides() {
        let hand_moves: Vec<&str> = HAND_MOVES
            .iter()
            .filter(|(id, _, _)| *id == guide.id.as_str())
            .map(|(_, title, _)| *title)
            .collect();
        let mut expected_verified = 0;
        let mut expected_stop = None;
        for step in &guide.steps {
            if step.is_manual() {
                continue;
            }
            if hand_moves.contains(&step.title.as_str()) {
                continue;
            }
            if skip_only::SKIP_ONLY.contains(&(guide.id.as_str(), step.title.as_str())) {
                expected_stop = Some(format!("{:?} only skips", step.title));
                break;
            }
            expected_verified += 1;
        }
        match walk(&guide) {
            Ok(walked) => {
                if walked.verified != expected_verified || walked.stopped != expected_stop {
                    failures.push(format!(
                        "{}: walked {} steps, stopped at {:?}; expected {} steps, stopped at {:?}",
                        guide.id, walked.verified, walked.stopped, expected_verified, expected_stop
                    ));
                }
            }
            Err(message) => failures.push(message),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The steps that only skip, exactly: every action step of the static guides without a recipe is
/// listed in [`skip_only::SKIP_ONLY`] with a reason, once, in sorted order, and nothing else is
/// listed.
#[test]
fn the_skip_only_steps_are_exactly_these() {
    assert!(
        skip_only::SKIP_ONLY
            .windows(2)
            .all(|pair| pair[0] < pair[1]),
        "SKIP_ONLY is sorted and names no step twice"
    );
    let mut found: Vec<(String, String)> = Vec::new();
    for guide in static_guides() {
        for step in &guide.steps {
            if !step.is_manual() && step.perform.is_none() {
                found.push((guide.id.clone(), step.title.clone()));
            }
        }
    }
    found.sort();
    let listed: Vec<(String, String)> = skip_only::SKIP_ONLY
        .iter()
        .map(|(id, title)| ((*id).to_owned(), (*title).to_owned()))
        .collect();
    assert_eq!(
        found, listed,
        "the action steps without a recipe and SKIP_ONLY disagree"
    );
}

#[test]
fn a_goal_met_before_its_recipe_fails_the_walk() {
    let mut guide = guide_named("tiers-add-a-tier");
    guide.starting_state = StartingState::Template(5);
    guide.steps.truncate(2);
    let step = &mut guide.steps[1];
    step.goal = Goal::TierExists("Table".to_owned());
    assert!(step.perform.is_some(), "the step has a recipe to skip");
    let title = step.title.clone();
    let Err(message) = walk(&guide) else {
        panic!("a goal that holds before its recipe fails the walk");
    };
    assert!(message.contains("holds before"), "{message}");
    assert!(message.contains(title.as_str()), "{message}");
}

#[test]
fn adopt_all_is_played_by_the_simulation() {
    let guide = guide_named("tiers-adopt-imported-meets");
    let mut sim = Sim::start(&guide.starting_state).expect("a Rich Teaching start");
    crate::guide::tutorials::lesson_fixtures::make_imported(&mut sim.session);
    sim.solved = false;
    let goal = &guide.steps[2].goal;
    assert!(!sim.met(goal), "nothing is adopted yet");
    assert!(
        sim.play(&Perform::command(CMD_ADOPT_ALL))
            .expect("Adopt All is played")
    );
    assert!(sim.met(goal), "Adopt All finishes the adopt step");
    let adopted = sim
        .session
        .design
        .tiers
        .iter()
        .filter(|tier| {
            tier.imported_meet
                .as_ref()
                .is_some_and(|stated| *stated == tier.constraint)
        })
        .count();
    assert_eq!(
        adopted, 2,
        "Crown Main and Star adopted; Pavilion Main stays its block's fixed depth"
    );
}

#[test]
fn an_edit_recipe_resubmits_a_share_target_as_the_form_shows_it() {
    let mut sim = Sim::start(&StartingState::Template(5)).expect("a Rich Teaching start");
    let row = sim.row("Girdle").expect("the Girdle row");
    sim.apply(Edit::SetTierTarget {
        index: row,
        target: Some(TierTarget::GirdleThicknessRatio(0.02345)),
    })
    .expect("the target applies");
    let save = resolve_tier(&sim.session.design, &TierEntry::of("Girdle").rename("G2"))
        .expect("the row resolves as the form shows it");
    assert_eq!(save.constraint_kind, 4);
    assert_eq!(save.constraint_text, "2.345%");
    assert_eq!(save.name, "G2");
    assert!(
        sim.play(&Perform::Tier(TierEntry::of("Girdle").rename("G2")))
            .expect("the edit plays")
    );
    let row = sim.row("G2").expect("the tier is renamed");
    assert!(
        matches!(
            sim.session.design.tier_target(row),
            Some(TierTarget::GirdleThicknessRatio(ratio)) if (ratio - 0.02345).abs() < 1e-12
        ),
        "the resubmitted form keeps the share target"
    );
}

#[test]
fn a_center_point_row_resolves_to_kind_six() {
    let mut sim = Sim::start(&StartingState::Template(5)).expect("a Rich Teaching start");
    let row = sim.row("Crown Main").expect("the Crown Main row");
    sim.apply(Edit::SetTierTarget {
        index: row,
        target: Some(TierTarget::CenterPoint),
    })
    .expect("the target applies");
    let save = resolve_tier(
        &sim.session.design,
        &TierEntry::of("Crown Main").rename("Crown"),
    )
    .expect("the row resolves as the form shows it");
    assert_eq!(
        (save.constraint_kind, save.constraint_text.as_str()),
        (6, "")
    );
    assert_eq!(save.name, "Crown");
    assert!(
        sim.play(&Perform::Tier(TierEntry::of("Crown Main").rename("Crown")))
            .expect("the edit plays")
    );
    let row = sim.row("Crown").expect("the tier is renamed");
    assert!(matches!(
        sim.session.design.tier_target(row),
        Some(TierTarget::CenterPoint)
    ));
}

#[test]
fn ray_traced_view_recipe_is_valid_and_unknown_modes_remain_invalid() {
    assert_eq!(Perform::ViewMode(3).problem(), None, "Diagram");
    assert_eq!(Perform::ViewMode(4).problem(), None);
    assert_eq!(Perform::ViewMode(5).problem(), None, "Solid + Ray-Traced");
    for mode in [-1, 6, 9] {
        let recipe = Perform::ViewMode(mode);
        let message = Some(format!("view mode {mode} does not exist"));
        assert_eq!(recipe.problem(), message);
        assert_eq!(Perform::solve().then(recipe).problem(), message);
        validation::assert_no_default_perform(&Goal::ViewMode(mode));
    }
    assert_eq!(
        default_perform(&Goal::ViewMode(4)),
        Some(Perform::ViewMode(4))
    );
    assert_eq!(
        default_perform(&Goal::ViewMode(5)),
        Some(Perform::ViewMode(5))
    );
}

/// The Note and Cheater Offset fields clear on a blank entry and read a sum, as the Tier form's
/// fields do.
#[test]
fn a_cheater_offset_and_a_note_are_read_like_the_fields_read_them() {
    let mut sim = Sim::start(&StartingState::Template(5)).expect("a Rich Teaching start");
    let crown = sim.row("Crown Main").expect("the Crown Main row");
    let offset = Perform::CheaterOffset {
        tier: "Crown Main".to_owned(),
        text: "12+0.5".to_owned(),
    };
    assert!(sim.play(&offset).expect("the sum applies"));
    assert_eq!(sim.session.design.cheater_offset_deg(crown), Some(12.5));
    let cleared = Perform::CheaterOffset {
        tier: "Crown Main".to_owned(),
        text: String::new(),
    };
    assert!(sim.play(&cleared).expect("the blank clears the offset"));
    assert_eq!(sim.session.design.cheater_offset_deg(crown), None);

    let pavilion = sim.row("Pavilion Main").expect("the Pavilion Main row");
    let note = Perform::TierNote {
        tier: "Pavilion Main".to_owned(),
        text: "check the meet here".to_owned(),
    };
    assert!(sim.play(&note).expect("the note applies"));
    assert_eq!(
        sim.session.design.tier_note(pavilion),
        Some("check the meet here")
    );
    let cleared = Perform::TierNote {
        tier: "Pavilion Main".to_owned(),
        text: "  ".to_owned(),
    };
    assert!(sim.play(&cleared).expect("a blank note clears the note"));
    assert_eq!(sim.session.design.tier_note(pavilion), None);
}

/// One tier-name rule (any `/`-separated name, ignoring case and surrounding spaces) serves the
/// goals, the tiers lessons and the recipes alike.
#[test]
fn one_name_lookup_serves_goals_lessons_and_recipes() {
    let mut sim = Sim::start(&StartingState::Template(5)).expect("a Rich Teaching start");
    sim.session.design.tiers[0].name = "P1/P2".to_owned();
    let mut concave = groove();
    concave.name = " groove ".to_owned();
    sim.session.design.concave_tiers.push(concave);
    let design = &sim.session.design;
    assert_eq!(tier_position(design, " p2 "), Some(0));
    assert_eq!(concave_position(design, " GROOVE "), Some(0));
    let context = GoalContext::new(design);
    assert!(goal_met(&Goal::TierExists(" p2 ".into()), &context));
    let saved = resolve_tier(design, &TierEntry::of(" p2 ").rename("X"))
        .expect("the recipe finds the tier by the same names");
    assert_eq!((saved.index, saved.name.as_str()), (0, "X"));
    let cylinder = guide_named("tiers-concave-cylinder-cone");
    let add_groove = cylinder
        .steps
        .iter()
        .find(|step| step.title == "Add a cylinder groove")
        .expect("the groove step");
    assert!(goal_met(&add_groove.goal, &context));

    let notes = guide_named("tiers-tier-notes");
    let mut sim = Sim::start(&StartingState::Template(5)).expect("a Rich Teaching start");
    let pavilion = sim
        .session
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the template has a Pavilion Main tier");
    sim.session.design.tiers[pavilion].name = " pavilion main ".to_owned();
    let note = Perform::TierNote {
        tier: " pavilion main ".to_owned(),
        text: "check the meet here".to_owned(),
    };
    assert!(sim.play(&note).expect("the note applies"));
    let add_note = notes
        .steps
        .iter()
        .find(|step| step.title == "Add a note")
        .expect("the note step");
    assert!(
        goal_met(&add_note.goal, &GoalContext::new(&sim.session.design)),
        "the lesson's lookup finds the tier by the trimmed name"
    );

    let mut sim =
        Sim::start(&StartingState::Template(1)).expect("a Standard Round Brilliant start");
    let meets = Perform::Tier(TierEntry::of("Table").meets(0, ""));
    assert!(sim.play(&meets).expect("Table meets the solver"));
    let pick = Perform::PickMeetCorner("Table".to_owned());
    assert!(sim.play(&pick).expect("a corner is picked"));
    assert!(tier_has_meet_pick(&sim.session.design, " table "));
    assert!(!tier_has_meet_pick(&sim.session.design, " no such tier "));
}
