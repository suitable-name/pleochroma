//! Walks of the lessons in `viewing/planner.rs`.

use super::{Sim, event, guide_named, read, viewing_events as events, walk};
use crate::guide::{InspectorTab, StartingState};

#[test]
fn model_the_rough_opens_the_planner_then_shapes_looks_cuts_and_undoes() {
    walk(
        "library-planner-model-rough",
        vec![
            event(events::ROUGH_PLANNER_OPENED),
            event(events::ROUGH_SHAPE_CHOSEN),
            event(events::ROUGH_VIEW_MOVED),
            event(events::ROUGH_CUT_FROM_VIEW),
            event(events::ROUGH_MODEL_UNDONE),
            read(),
        ],
    );
}

#[test]
fn the_results_are_planned_then_picked_opened_and_found_in_the_library() {
    walk(
        "library-planner-results",
        vec![
            event(events::ROUGH_PLAN_FINISHED),
            event(events::ROUGH_RESULT_SELECTED),
            event(events::ROUGH_DESIGN_SELECTED),
            event(events::ROUGH_CUT_PLAN_OPENED),
            read(),
            event(events::ROUGH_SHOWN_IN_LIBRARY),
        ],
    );
}

#[test]
fn a_plan_is_saved_opened_and_exported() {
    walk(
        "library-planner-saved-plans",
        vec![
            event(events::ROUGH_PLAN_FINISHED),
            event(events::ROUGH_PLAN_SAVED),
            event(events::ROUGH_SAVED_PLAN_OPENED),
            event(events::ROUGH_PLAN_EXPORTED),
            read(),
        ],
    );
}

#[test]
fn a_planned_stone_is_opened_and_its_piece_is_found_on_the_preform_tab() {
    let guide = guide_named("library-planner-open-in-editor");
    assert_eq!(guide.steps.len(), 4);
    let mut sim = Sim::start(&guide.starting_state);

    assert!(!sim.met(&guide.steps[0].goal));
    sim.fire(events::ROUGH_PLAN_FINISHED);
    assert!(sim.met(&guide.steps[0].goal));

    sim.events.clear();
    assert!(!sim.met(&guide.steps[1].goal));
    sim.fire(events::ROUGH_STONE_OPENED);
    assert!(sim.met(&guide.steps[1].goal));

    let preform = &guide.steps[2].goal;
    sim.events.clear();
    assert!(!sim.met(preform), "the inspector tab is unknown");
    sim.reports.inspector_tab = Some(InspectorTab::Tier);
    assert!(!sim.met(preform), "another tab is not the Preform tab");
    sim.reports.inspector_tab = Some(InspectorTab::Preform);
    assert!(sim.met(preform));

    assert!(
        guide.steps[3].is_manual(),
        "the last step is a reading step"
    );
}

#[test]
fn an_event_belongs_to_its_own_step() {
    let guide = guide_named("library-planner-results");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::ROUGH_PLAN_FINISHED);
    for step in guide.steps.iter().take(3 + 1).skip(1) {
        assert!(
            !sim.met(&step.goal),
            "a finished plan is not a result picked, a design picked or a Cut Plan opened"
        );
    }
    let saved = guide_named("library-planner-saved-plans");
    let mut sim = Sim::start(&saved.starting_state);
    sim.fire(events::ROUGH_PLAN_SAVED);
    assert!(
        !sim.met(&saved.steps[2].goal),
        "saving a plan is not opening one"
    );
    assert!(
        !sim.met(&saved.steps[3].goal),
        "saving a plan is not exporting one"
    );
}

#[test]
fn the_planner_lessons_start_from_the_open_design_and_name_no_outline() {
    for id in [
        "library-planner-model-rough",
        "library-planner-results",
        "library-planner-saved-plans",
        "library-planner-open-in-editor",
    ] {
        let guide = guide_named(id);
        assert_eq!(guide.starting_state, StartingState::CurrentDesign, "{id}");
        for step in &guide.steps {
            // The planner is a window of its own: only the editor's Preform tab can be outlined.
            assert!(
                step.highlight_target.is_empty() || step.highlight_target == "preform_tab",
                "{id}, {:?}: {:?} cannot be drawn in the planner window",
                step.title,
                step.highlight_target
            );
        }
    }
}

#[test]
fn the_saved_plan_steps_send_the_learner_to_the_plan_menu() {
    let guide = guide_named("library-planner-saved-plans");
    let open = &guide.steps[2];
    assert!(
        open.actions
            .iter()
            .any(|action| action.contains("... button") && action.contains("and choose Open")),
        "{:?}: {:#?}",
        open.title,
        open.actions
    );
    let share = &guide.steps[3];
    assert!(
        share
            .actions
            .iter()
            .any(|action| action.contains("... button") && action.contains("and choose Export")),
        "{:?}: {:#?}",
        share.title,
        share.actions
    );
    assert!(
        share.why.contains("Import..., under the list"),
        "{:?}: {}",
        share.title,
        share.why
    );
    for step in &guide.steps {
        let texts = [&step.title, &step.intro, &step.check, &step.why]
            .into_iter()
            .chain(step.actions.iter());
        for text in texts {
            assert!(
                !text.contains(
                    "Save 2 Starred... in the footer under the cards. Save All... in the same place"
                ),
                "{:?}: {text}",
                step.title
            );
            assert!(
                !text.contains("Ctrl+S does the same as Save Starred"),
                "{:?}: {text}",
                step.title
            );
        }
    }
}

#[test]
fn the_scan_step_names_the_tile_and_the_unit_box_the_planner_shows() {
    let guide = guide_named("library-planner-model-rough");
    let scan = &guide.steps[5];
    assert_eq!(scan.title, "Roughs from a Scan");
    let scan_actions = scan.actions.join(" ");
    assert!(
        scan_actions.contains("3D Scan"),
        "the tile is named 3D Scan: {scan_actions}"
    );
    assert!(
        scan_actions.contains("File units"),
        "the unit box is named File units: {scan_actions}"
    );
    assert!(
        !scan_actions.contains("Mesh"),
        "the lesson names no control that does not exist: {scan_actions}"
    );
    let cut = &guide.steps[3];
    assert_eq!(cut.title, "Cut in the Picture");
    let cut_actions = cut.actions.join(" ");
    assert!(
        cut_actions.contains("Click a face \u{2014} Esc cancels"),
        "the banner is quoted as the planner shows it: {cut_actions}"
    );
    assert!(
        !cut_actions.contains("click rough face"),
        "the lesson quotes no hint that no longer exists: {cut_actions}"
    );
}

#[test]
fn the_results_lesson_names_no_layout_library_link() {
    let guide = guide_named("library-planner-results");
    for step in &guide.steps {
        let texts = [&step.title, &step.intro, &step.check, &step.why]
            .into_iter()
            .chain(step.actions.iter());
        for text in texts {
            assert!(
                !text.contains("Result in Library"),
                "{:?}: {text}",
                step.title
            );
        }
    }
    let numbers = guide
        .steps
        .iter()
        .find(|step| step.title == "Read the Numbers")
        .expect("the results lesson reads the numbers");
    let actions = numbers.actions.join(" ");
    assert!(
        actions.contains("All figures"),
        "the figures open with All figures: {actions}"
    );
}

#[test]
fn the_planner_lessons_quote_the_visible_labels() {
    let planner_lessons = [
        "library-planner-model-rough",
        "library-planner-results",
        "library-planner-saved-plans",
        "library-planner-open-in-editor",
    ];
    for id in planner_lessons {
        let guide = guide_named(id);
        for step in &guide.steps {
            let texts = [&step.title, &step.intro, &step.check, &step.why]
                .into_iter()
                .chain(step.actions.iter());
            for text in texts {
                for phrase in [
                    "(mm)",
                    "Designs (Up To)",
                    "under SHAPE",
                    "above the cut list",
                ] {
                    assert!(
                        !text.contains(phrase),
                        "{id}, {:?} quotes a label the planner does not show ({phrase}): {text}",
                        step.title
                    );
                }
            }
        }
    }
    let results = guide_named("library-planner-results");
    let plan = &results.steps[0];
    assert_eq!(plan.title, "Plan a Layout");
    let plan_actions = plan.actions.join(" ");
    assert!(
        plan_actions.contains("Type a size in Rough X, Rough Y and Rough Z (in millimeters)"),
        "{plan_actions}"
    );
    assert!(
        plan_actions.contains("Use the arrows beside Designs, up to to choose 1 per layout"),
        "{plan_actions}"
    );
    let model = guide_named("library-planner-model-rough");
    let shape = &model.steps[1];
    assert_eq!(shape.title, "Choose a Shape");
    let shape_actions = shape.actions.join(" ");
    assert!(
        shape_actions.contains(
            "Click Cylinder. Diameter and Length take the place of the three box sizes, and an Axis choice appears."
        ),
        "{shape_actions}"
    );
    assert!(
        shape_actions.contains("Type 12 in Diameter and type 20 in Length (millimeters)"),
        "{shape_actions}"
    );
    let cut = &model.steps[3];
    assert_eq!(cut.title, "Cut in the Picture");
    assert!(cut.check.contains("under Shape Cuts"), "{}", cut.check);
    let undo = &model.steps[4];
    assert_eq!(undo.title, "Take the Cut Back");
    let undo_actions = undo.actions.join(" ");
    assert!(
        undo_actions.contains("Click the Undo arrow in the planner's header, beside New Rough"),
        "{undo_actions}"
    );
    assert!(
        undo_actions.contains("Click the Redo arrow beside it"),
        "{undo_actions}"
    );
    assert!(
        undo.why
            .contains("New Rough in the header starts again with an empty block."),
        "{}",
        undo.why
    );
}

#[test]
fn the_undo_lesson_names_new_rough() {
    let model = guide_named("library-planner-model-rough");
    let undo = &model.steps[4];
    assert_eq!(undo.title, "Take the Cut Back");
    assert!(
        undo.why.contains("opening a saved plan or New Rough."),
        "{}",
        undo.why
    );
    assert!(!undo.why.contains("or New."), "{}", undo.why);
}

#[test]
fn the_result_lessons_say_what_to_do_with_one_layout() {
    let results = guide_named("library-planner-results");
    let plan = &results.steps[0];
    assert!(
        plan.check.contains(
            "Layout cards appear in the column on the right, up to ten; a small library or a narrow filter can give just one."
        ),
        "{}",
        plan.check
    );
    let pick = &results.steps[1];
    assert_eq!(pick.title, "Pick a Layout");
    let pick_actions = pick.actions.join(" ");
    assert!(
        pick_actions.contains("Click a card that is not outlined, if there is more than one."),
        "{pick_actions}"
    );
    assert!(
        pick_actions
            .contains("with one card, click Rough above the picture, then the card's header"),
        "{pick_actions}"
    );
    let saved = guide_named("library-planner-saved-plans");
    let star = &saved.steps[1];
    assert_eq!(star.title, "Star and Save");
    let star_actions = star.actions.join(" ");
    assert!(
        star_actions.contains("layout 2, if there is one"),
        "{star_actions}"
    );
    assert!(
        star_actions.contains("It counts the stars"),
        "the save button is read from its stars, not assumed: {star_actions}"
    );
    for step in results.steps.iter().chain(saved.steps.iter()) {
        let texts = [&step.title, &step.intro, &step.check, &step.why]
            .into_iter()
            .chain(step.actions.iter());
        for text in texts {
            assert!(!text.contains("Save 2 Starred"), "{:?}: {text}", step.title);
        }
    }
}

#[test]
fn the_editor_hand_off_names_the_layout_button_and_the_row_menu() {
    let guide = guide_named("library-planner-open-in-editor");
    let hand_off = &guide.steps[1];
    assert_eq!(hand_off.title, "Open a Stone in the Editor");
    let actions = hand_off.actions.join(" ");
    assert!(
        actions.contains("Open in Editor opens the layout's first design"),
        "{actions}"
    );
    assert!(actions.contains("choose Open in Editor"), "{actions}");
    assert!(
        !actions.contains("on a design row of layout 1"),
        "{actions}"
    );
    assert!(
        hand_off
            .intro
            .contains("A layout can hand a stone to the editor"),
        "{}",
        hand_off.intro
    );
}
