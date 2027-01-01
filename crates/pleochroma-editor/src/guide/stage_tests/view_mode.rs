//! The view mode a step starts from: a step that waits for a view mode other than Solid starts
//! from Solid, while a step whose goal is Solid is played from wherever the learner is.

use super::{Goal, GuideCatalog, stage_for};

/// Every step of every catalogue guide whose goal reads the view mode stages Solid; no other
/// step stages a view mode.
#[test]
fn a_step_that_waits_for_a_view_mode_starts_from_solid() {
    let catalog = GuideCatalog::new();
    let mut checked = 0;
    for guide in catalog.all() {
        for (index, step) in guide.steps.iter().enumerate() {
            let stage = stage_for(guide, index);
            let at = format!("{} / {:?}", guide.id, step.title);
            if step.goal.reads_view_mode() {
                checked += 1;
                assert_eq!(stage.solid_view_mode, Some(0), "{at}");
            } else {
                assert_eq!(stage.solid_view_mode, None, "{at}");
            }
        }
    }
    assert!(
        checked >= 15,
        "found only {checked} steps that wait for a view mode"
    );
}

/// The predicate reaches inside `All` and `Any` and is false for Solid itself: the keyboard
/// lesson's "And back" step needs no staging and starts wherever the learner is.
#[test]
fn a_view_mode_goal_reads_the_view_mode_only_for_modes_other_than_solid() {
    assert!(!Goal::ViewMode(0).reads_view_mode());
    assert!(Goal::ViewMode(1).reads_view_mode());
    assert!(Goal::ViewMode(3).reads_view_mode());
    assert!(Goal::All(vec![Goal::SolvedClosed, Goal::ViewMode(3)]).reads_view_mode());
    assert!(!Goal::All(vec![Goal::SolvedClosed, Goal::ViewMode(0)]).reads_view_mode());
    assert!(Goal::Any(vec![Goal::ViewMode(0), Goal::ViewMode(1)]).reads_view_mode());

    let catalog = GuideCatalog::new();
    let keyboard = catalog
        .get("app-keyboard-shortcuts")
        .expect("the keyboard lesson is in the catalogue");
    let (index, step) = keyboard
        .steps
        .iter()
        .enumerate()
        .find(|(_, step)| step.title == "And back")
        .expect("the keyboard lesson returns to Solid");
    assert!(matches!(step.goal, Goal::ViewMode(0)));
    assert!(!step.goal.reads_view_mode());
    assert_eq!(
        stage_for(keyboard, index).solid_view_mode,
        None,
        "a step whose goal is Solid needs no staging"
    );
}

/// The palette and keyboard lessons begin their view-mode exercise in Solid, so a view left
/// from an earlier lesson does not finish the step.
#[test]
fn the_view_mode_lessons_start_their_exercise_in_the_solid_view() {
    let catalog = GuideCatalog::new();
    for id in ["app-command-palette", "app-keyboard-shortcuts"] {
        let guide = catalog
            .get(id)
            .unwrap_or_else(|| panic!("missing lesson {id}"));
        assert_eq!(
            stage_for(guide, 1).solid_view_mode,
            Some(0),
            "{id}: the view-mode step starts from Solid"
        );
    }
}
