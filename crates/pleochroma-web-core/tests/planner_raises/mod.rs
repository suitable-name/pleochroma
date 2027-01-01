//! Browser-raised lesson hooks read from the web sources: the Rough Planner raises the open
//! event when the screen opens, the finished event when a plan installs its layouts, and the
//! save, open, export and stone-opened events of its saved-plans and open-in-editor lessons;
//! the Explore Paths lesson raises its four events and outlines its three targets.

use pleochroma_editor::guide::{
    GuideCatalog, WebLibrary,
    solving_events::{PATHS_APPLIED, PATHS_FINISHED, PATHS_PREVIEWED, PATHS_SENSED},
    viewing_events::{
        ROUGH_AXIS_SET, ROUGH_CUT_FROM_VIEW, ROUGH_CUT_PLAN_OPENED, ROUGH_DESIGN_SELECTED,
        ROUGH_MODEL_UNDONE, ROUGH_PLAN_EXPORTED, ROUGH_PLAN_FINISHED, ROUGH_PLAN_SAVED,
        ROUGH_PLANNER_OPENED, ROUGH_RESULT_SELECTED, ROUGH_SAVED_PLAN_OPENED, ROUGH_SHAPE_CHOSEN,
        ROUGH_SHOWN_IN_LIBRARY, ROUGH_STONE_LOCKED, ROUGH_STONE_OPENED, ROUGH_STONE_REASON_GIVEN,
        ROUGH_VIEW_MOVED,
    },
};

use super::{
    common::{sources, web_app},
    is_raised,
};

/// Opening the Rough Planner and finishing a plan are raised under `apps/pleochroma-web/src`.
#[test]
fn the_planner_raises_its_open_and_finish_events() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let slint = sources(&app, "ui", "slint");
    for name in [ROUGH_PLANNER_OPENED, ROUGH_PLAN_FINISHED] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing under apps/pleochroma-web/src raises {name}"
        );
    }
}

/// Moving the 3D view and cutting from it are raised under `apps/pleochroma-web/src`. Fails
/// when the view's raise of either is removed.
#[test]
fn the_planner_raises_its_view_events() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let slint = sources(&app, "ui", "slint");
    for name in [ROUGH_VIEW_MOVED, ROUGH_CUT_FROM_VIEW] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing under apps/pleochroma-web/src raises the view event {name}"
        );
    }
}

/// The events the model, results and orientation lessons wait for are raised under
/// `apps/pleochroma-web/src`. Fails when the raise of one of them is removed.
#[test]
fn the_planner_raises_its_model_result_and_axis_events() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let slint = sources(&app, "ui", "slint");
    for name in [
        ROUGH_SHAPE_CHOSEN,
        ROUGH_MODEL_UNDONE,
        ROUGH_RESULT_SELECTED,
        ROUGH_DESIGN_SELECTED,
        ROUGH_CUT_PLAN_OPENED,
        ROUGH_SHOWN_IN_LIBRARY,
        ROUGH_AXIS_SET,
        ROUGH_STONE_REASON_GIVEN,
        ROUGH_STONE_LOCKED,
    ] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing under apps/pleochroma-web/src raises the lesson event {name}"
        );
    }
}

/// Opening a planned stone in the editor is raised under `apps/pleochroma-web/src` by the
/// Rough Planner's hand-off.
#[test]
fn the_planner_raises_the_stone_opened_event() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let slint = sources(&app, "ui", "slint");
    assert!(
        is_raised(ROUGH_STONE_OPENED, &rust, &slint, &[]),
        "nothing under apps/pleochroma-web/src raises {ROUGH_STONE_OPENED}"
    );
}

/// The saved-plans lesson waits for saving, opening and exporting a plan, and the
/// open-in-editor lesson waits for opening a planned stone; each event is raised under
/// `apps/pleochroma-web/src`.
#[test]
fn the_saved_plans_and_open_in_editor_lessons_wait_for_their_raised_events() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let slint = sources(&app, "ui", "slint");
    let (waited, _) = super::offered_hooks();
    for (event, lesson) in [
        (ROUGH_PLAN_SAVED, "library-planner-saved-plans"),
        (ROUGH_SAVED_PLAN_OPENED, "library-planner-saved-plans"),
        (ROUGH_PLAN_EXPORTED, "library-planner-saved-plans"),
        (ROUGH_STONE_OPENED, "library-planner-open-in-editor"),
    ] {
        assert!(
            waited.iter().any(|(name, _)| name == event),
            "the offered lessons wait for no {event}"
        );
        assert!(
            is_raised(event, &rust, &slint, &[]),
            "nothing under apps/pleochroma-web/src raises {event}"
        );
        let guide = GuideCatalog::new()
            .web_guide(lesson, WebLibrary::Available)
            .unwrap_or_else(|| panic!("{lesson} is offered with the library"));
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.goal.events().contains(&event)),
            "{lesson} waits for no {event}"
        );
    }
}

/// The Explore Paths lesson's four events and three targets are raised and drawn under
/// `apps/pleochroma-web`, and the offered lessons wait for and outline them.
#[test]
fn the_paths_lesson_raises_its_events_and_draws_its_targets() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let slint = sources(&app, "ui", "slint");
    let events = [PATHS_SENSED, PATHS_FINISHED, PATHS_PREVIEWED, PATHS_APPLIED];
    let (waited, targets) = super::offered_hooks();
    for event in events {
        assert!(
            is_raised(event, &rust, &slint, &[]),
            "nothing under apps/pleochroma-web/src raises {event}"
        );
        assert!(
            waited.iter().any(|(name, _)| name == event),
            "the offered lessons wait for no {event}"
        );
    }
    for target in ["paths_mode", "paths_explore_button", "paths_gallery"] {
        assert!(
            super::is_drawn(target, &slint),
            "no component of apps/pleochroma-web/ui draws an outline for {target}"
        );
        assert!(
            targets.iter().any(|(name, _)| name == target),
            "the offered lessons outline no {target}"
        );
    }
}
