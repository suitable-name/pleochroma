//! Walks of the lessons in `viewing/app.rs`.

use super::{Sim, act, event, guide_named, read, viewing_events as events, walk};
use crate::{
    commands::{
        rules::Check,
        state::{CommandState, Fact},
    },
    guide::StepField,
};

#[test]
fn the_palette_lesson_quotes_the_diagram_reason() {
    let state = CommandState::ready().with(Fact::DiagramView, true);
    let reason = Check::NotDiagramView
        .verdict(&state)
        .expect_err("the Diagram view blocks the command");
    let guide = guide_named("app-command-palette");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Dim rows explain themselves")
        .expect("the step");
    let action = step.actions.first().expect("the first action");
    assert!(action.contains(reason.as_ref()), "{action:?}: {reason:?}");
    assert_eq!(
        step.field_control_names(StepField::Action(0)),
        ["Toggle Slice Mode"]
    );
}

#[test]
fn the_interface_switch_is_used_twice() {
    walk(
        "prefs-interface-mode",
        vec![
            read(),
            event(events::INTERFACE_MODE_CHANGED),
            event(events::INTERFACE_MODE_CHANGED),
            read(),
        ],
    );
}

#[test]
fn each_preference_waits_for_its_own_switch() {
    walk(
        "prefs-high-contrast",
        vec![
            read(),
            act(|sim| {
                sim.fire(events::HIGH_CONTRAST_CHANGED);
                sim.fire(events::PREFERENCES_CLOSED);
            }),
            read(),
        ],
    );
    walk(
        "prefs-interface-scale",
        vec![
            read(),
            act(|sim| {
                sim.fire(events::UI_SCALE_CHANGED);
                sim.fire(events::PREFERENCES_CLOSED);
            }),
            read(),
        ],
    );
    walk(
        "prefs-larger-handles",
        vec![
            read(),
            act(|sim| {
                sim.set_fact(|f| f.larger_handles = Some(true));
                sim.fire(events::PREFERENCES_CLOSED);
            }),
            event(events::FACET_PICKED),
            read(),
        ],
    );
}

/// Flipping a switch in Preferences is not enough: the dialog has to be closed with Done first.
#[test]
fn a_switch_alone_does_not_finish_while_preferences_are_open() {
    for (id, switch) in [
        ("prefs-high-contrast", events::HIGH_CONTRAST_CHANGED),
        ("prefs-interface-scale", events::UI_SCALE_CHANGED),
    ] {
        let guide = guide_named(id);
        let step = &guide.steps[1];
        let mut sim = Sim::start(&guide.starting_state);
        sim.fire(switch);
        assert!(
            !sim.met(&step.goal),
            "{id}: the switch alone leaves Preferences open"
        );
        sim.fire(events::PREFERENCES_CLOSED);
        assert!(
            sim.met(&step.goal),
            "{id}: closing Preferences finishes the step"
        );
    }
}

#[test]
fn a_preference_is_not_met_by_another_preference() {
    let lessons = [
        ("prefs-high-contrast", events::HIGH_CONTRAST_CHANGED),
        ("prefs-interface-scale", events::UI_SCALE_CHANGED),
        ("prefs-larger-handles", events::PREFERENCES_CLOSED),
    ];
    for (id, own) in lessons {
        let guide = guide_named(id);
        for (_, other) in lessons.iter().filter(|(_, other)| *other != own) {
            let mut sim = Sim::start(&guide.starting_state);
            if id == "prefs-larger-handles" {
                sim.set_fact(|f| f.larger_handles = Some(true));
            }
            sim.fire(other);
            assert!(
                !sim.met(&guide.steps[1].goal),
                "{id} must not be finished by {other}"
            );
        }
    }
}

/// Switching Larger Handles off closes the dialog and reports the old switch event, but the step
/// waits for the switch to be on.
#[test]
fn switching_larger_handles_off_does_not_finish_the_step() {
    let guide = guide_named("prefs-larger-handles");
    let step = &guide.steps[1];
    assert_eq!(step.title, "Switch it on");
    let mut off = Sim::start(&guide.starting_state);
    off.set_fact(|f| f.larger_handles = Some(false));
    off.fire("large_handles_changed");
    off.fire(events::PREFERENCES_CLOSED);
    assert!(
        !off.met(&step.goal),
        "a switch that was turned off does not finish the step"
    );
    let mut open = Sim::start(&guide.starting_state);
    open.set_fact(|f| f.larger_handles = Some(true));
    assert!(!open.met(&step.goal), "the dialog is still open");
    open.fire(events::PREFERENCES_CLOSED);
    assert!(
        open.met(&step.goal),
        "the switch is on and the dialog has closed"
    );
}

/// A click on a facet of the tier that is already selected raises a facet pick without a
/// selection change, so "Select a facet" waits for the facet pick.
#[test]
fn a_click_on_the_selected_tier_finishes_select_a_facet() {
    let guide = guide_named("prefs-larger-handles");
    let step = &guide.steps[2];
    assert_eq!(step.title, "Select a facet");
    assert!(
        step.check.contains("show at the larger size"),
        "the check states the handles' size: {:?}",
        step.check
    );
    assert!(
        !step.check.contains("bigger than before"),
        "the check no longer claims the handles grew: {:?}",
        step.check
    );
    let mut picked = Sim::start(&guide.starting_state);
    picked.fire(events::FACET_PICKED);
    assert!(
        picked.met(&step.goal),
        "a click on a facet completes the step"
    );
    let mut selected = Sim::start(&guide.starting_state);
    selected.fire(events::TIER_SELECTED);
    assert!(
        !selected.met(&step.goal),
        "a row click in the table is not a facet click"
    );
}

/// A Solid view on entry (the staged view mode) finishes neither view-mode step: the palette
/// lesson still needs the command, the keyboard lesson still needs the Diagram view.
#[test]
fn the_palette_step_is_not_met_by_a_diagram_view_left_from_before() {
    for id in ["app-command-palette", "app-keyboard-shortcuts"] {
        let guide = guide_named(id);
        let step = &guide.steps[1];
        let mut sim = Sim::start(&guide.starting_state);
        sim.show(0);
        assert!(
            !sim.met(&step.goal),
            "{id}: a Solid view on entry must leave {:?} to the learner",
            step.title
        );
    }
    // A Diagram view left from an earlier lesson would finish the keyboard step by itself.
    let keyboard = guide_named("app-keyboard-shortcuts");
    let mut left = Sim::start(&keyboard.starting_state);
    left.show(3);
    assert!(
        left.met(&keyboard.steps[1].goal),
        "the Diagram view left from before finishes the keyboard step"
    );
}

#[test]
fn the_palette_lesson_needs_the_palette_and_the_result() {
    walk(
        "app-command-palette",
        vec![
            read(),
            act(|sim| {
                sim.fire(events::PALETTE_OPENED);
                sim.show(3);
            }),
            read(),
        ],
    );
}

#[test]
fn the_palette_step_is_not_met_by_either_half_alone() {
    let guide = guide_named("app-command-palette");
    let step = &guide.steps[1];

    // The key 4 reaches the Diagram view without the palette.
    let mut by_key = Sim::start(&guide.starting_state);
    by_key.show(3);
    assert!(!by_key.met(&step.goal), "the key 4 is not the palette");

    // The palette opened and closed again without running the command.
    let mut opened_only = Sim::start(&guide.starting_state);
    opened_only.fire(events::PALETTE_OPENED);
    assert!(
        !opened_only.met(&step.goal),
        "opening the palette is not running Diagram View"
    );
}

#[test]
fn the_keyboard_lesson_switches_the_view_folds_the_panel_and_opens_the_list() {
    walk(
        "app-keyboard-shortcuts",
        vec![
            read(),
            act(|sim| sim.show(3)),
            act(|sim| sim.show(0)),
            // Ctrl+E folds the side panel: nothing on screen reports it, so Next ends the step.
            read(),
            event(events::SHORTCUTS_OPENED),
            read(),
        ],
    );
}

#[test]
fn the_help_lesson_opens_the_manual_and_a_context_page() {
    walk(
        "app-help-viewer",
        vec![
            read(),
            event(events::HELP_OPENED),
            event(events::CONTEXT_HELP_OPENED),
            read(),
        ],
    );
}

/// The manual step and the context help step are different: opening the manual alone leaves
/// "Help for this screen" to the learner.
#[test]
fn the_context_step_is_not_met_by_the_manual() {
    let guide = guide_named("app-help-viewer");
    let step = &guide.steps[2];
    assert_eq!(step.title, "Help for this screen");
    let mut manual_only = Sim::start(&guide.starting_state);
    manual_only.fire(events::HELP_OPENED);
    assert!(
        !manual_only.met(&step.goal),
        "the manual opening does not finish the context help step"
    );
    manual_only.fire(events::CONTEXT_HELP_OPENED);
    assert!(manual_only.met(&step.goal));
}

#[test]
fn the_glossary_lesson_opens_the_glossary() {
    walk(
        "app-glossary",
        vec![read(), event(events::GLOSSARY_SEARCHED), read()],
    );
    let guide = guide_named("app-glossary");
    assert!(
        !events::ALL.contains(&"glossary_opened"),
        "opening the glossary alone reports no event"
    );
    let mut opened_only = Sim::start(&guide.starting_state);
    opened_only.fire("glossary_opened");
    assert!(
        !opened_only.met(&guide.steps[1].goal),
        "an open glossary has no word searched"
    );
}

#[test]
fn the_help_and_glossary_events_are_different() {
    let guide = guide_named("app-glossary");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::HELP_OPENED);
    assert!(
        !sim.met(&guide.steps[1].goal),
        "the manual is not the glossary"
    );
}

/// Lesson text describes what the program does now, never what it did at another time.
#[test]
fn the_viewing_app_lessons_carry_no_history_wording() {
    let ids = [
        "prefs-interface-mode",
        "prefs-high-contrast",
        "prefs-interface-scale",
        "prefs-larger-handles",
        "app-command-palette",
        "app-keyboard-shortcuts",
        "app-help-viewer",
        "app-glossary",
        "planning-override-orientation",
    ];
    let mut checked = 0;
    for id in ids {
        let guide = guide_named(id);
        let texts = [&guide.title, &guide.summary]
            .into_iter()
            .chain(guide.steps.iter().flat_map(|step| {
                [
                    &step.title,
                    &step.intro,
                    &step.check,
                    &step.why,
                    &step.waiting,
                ]
                .into_iter()
                .chain(step.actions.iter())
            }));
        for text in texts {
            checked += 1;
            for phrase in [
                "before the switch existed",
                "as it always was",
                "no longer",
                "now the",
            ] {
                assert!(
                    !text.contains(phrase),
                    "{id} carries history wording {phrase:?}: {text:?}"
                );
            }
        }
    }
    assert!(checked >= 80, "only {checked} texts checked");
}

/// The palette lists the commands of the page on screen; the palette and keyboard lessons say
/// so instead of claiming it lists every action of the program.
#[test]
fn the_palette_is_said_to_list_the_page_on_screen() {
    let palette = guide_named("app-command-palette");
    assert!(
        palette.steps[0].intro.contains("page you are on"),
        "the palette step says which actions the palette lists: {:?}",
        palette.steps[0].intro
    );
    for id in ["app-command-palette", "app-keyboard-shortcuts"] {
        let guide = guide_named(id);
        for step in &guide.steps {
            for text in [&step.title, &step.intro, &step.check, &step.why]
                .into_iter()
                .chain(step.actions.iter())
                .chain(std::iter::once(&step.waiting))
            {
                for phrase in [
                    "every action of the program",
                    "finds everything",
                    "the actions of every page",
                ] {
                    assert!(!text.contains(phrase), "{id} / {:?}: {text:?}", step.title);
                }
            }
        }
    }
}

/// The combined Solid and Path-Traced view has one name in lesson text: Solid and Path-Traced.
#[test]
fn the_combined_view_has_one_name() {
    let mut checked = 0;
    for guide in crate::guide::static_guides() {
        for step in &guide.steps {
            for text in [&step.title, &step.intro, &step.check, &step.why]
                .into_iter()
                .chain(step.actions.iter())
                .chain(std::iter::once(&step.waiting))
            {
                checked += 1;
                for old in ["Solid with Path-Traced", "Solid + Path-Traced"] {
                    assert!(
                        !text.contains(old),
                        "{} / {:?} still says {old:?}: {text:?}",
                        guide.id,
                        step.title
                    );
                }
            }
        }
    }
    assert!(checked > 500, "only {checked} texts checked");
    let keyboard = guide_named("app-keyboard-shortcuts");
    assert!(
        keyboard.steps[2].intro.contains("Solid and Path-Traced"),
        "the keyboard lesson names the combined view: {:?}",
        keyboard.steps[2].intro
    );
}
