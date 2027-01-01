//! Checks of the solving lessons' prose: plain characters, controls the lessons name, the Stone
//! tab's material steps, and what each step tells the learner.

use super::{Sim, all_guides};
use crate::guide::{Goal, Group, GuideStep, StepField};

// The prose restriction covers Basic Latin and the degree sign. Drawn labels
// retain their punctuation, and interpolated names belong to the learner.
fn plain(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii() || c == '\u{b0}')
}

fn non_plain_field(step: &GuideStep) -> Option<StepField> {
    std::iter::once(StepField::Title)
        .chain(step.fields())
        .find(|&field| !plain(&step.outside_marks(field)))
}

#[test]
fn the_lessons_use_only_plain_characters() {
    let mut example = GuideStep::new("Compare", "Read.")
        .actions(["Click [[Compare...]] to open the comparison."]);
    assert_eq!(example.actions[0], "Click Compare... to open the comparison.");
    assert_eq!(non_plain_field(&example), None);
    assert!(example.set_text(StepField::Intro, "Read the value at 45\u{b0}."));
    assert_eq!(example.outside_marks(StepField::Intro), "Read the value at 45\u{b0}.");
    assert_eq!(non_plain_field(&example), None);

    for (field, label) in [
        (StepField::Intro, "R\u{e9}glage"),
        (StepField::Action(0), "Ma\u{f1}ana"),
        (StepField::Check, "Contr\u{f4}le"),
        (StepField::Why, "Gr\u{fc}n"),
        (StepField::Waiting, "\u{c5}ter"),
    ] {
        let visible = format!("Click {label} to open the panel.");
        assert!(example.set_text(field, visible.as_str()));
        assert_eq!(example.text(field), visible, "{field:?}");
        assert_eq!(non_plain_field(&example), Some(field));

        let marked = format!("Click [[{label}]] to open the panel.");
        assert!(example.set_text(field, marked.as_str()));
        assert_eq!(example.text(field), visible, "{field:?}");
        assert_eq!(example.field_control_names(field), [label], "{field:?}");
        assert_eq!(non_plain_field(&example), None, "{field:?}");
    }

    for guide in all_guides() {
        assert!(plain(&guide.title) && plain(&guide.summary), "{}", guide.id);
        for step in &guide.steps {
            assert_eq!(
                non_plain_field(step),
                None,
                "{} / {:?}",
                guide.id,
                step.title
            );
        }
    }
}

/// No solving lesson tells the learner to switch the interface: a step that names an
/// Advanced-only control allows `Group::Advanced`, so the guide shows the control for that step.
#[test]
fn no_solving_lesson_tells_the_learner_to_switch_the_interface() {
    for guide in all_guides() {
        for text in [&guide.title, &guide.summary] {
            for phrase in ["switch to Advanced", "Simple | Advanced"] {
                assert!(
                    !text.contains(phrase),
                    "{} names {phrase:?}: {text:?}",
                    guide.id
                );
            }
        }
        for step in &guide.steps {
            for field in step.fields() {
                let text = step.text(field);
                for phrase in ["switch to Advanced", "Simple | Advanced"] {
                    assert!(
                        !text.contains(phrase),
                        "{} / {:?} {field:?} names {phrase:?}: {text:?}",
                        guide.id,
                        step.title
                    );
                }
            }
        }
    }
}

/// The Stone tab's Material list writes the material at once, with no Apply button. So a step
/// that waits for a material sends the learner to the Stone tab (in its actions and look-for
/// line), keeps that tab's controls usable, outlines and opens the tab, and is met by the pick
/// itself. Its text must not mention the Apply Material or Design Settings wording.
#[test]
fn a_material_step_sends_the_learner_to_the_stone_tab() {
    let mut checked = 0;
    for guide in all_guides() {
        for step in &guide.steps {
            let Goal::Material(name) = &step.goal else {
                continue;
            };
            checked += 1;
            let at = format!("{}, {:?}", guide.id, step.title);
            assert!(
                step.actions
                    .iter()
                    .any(|action| action.contains("Stone tab of the side panel")),
                "{at}: the actions never send the learner to the Stone tab"
            );
            assert!(
                step.check.contains("Stone tab"),
                "{at}: the look-for line does not mention the Stone tab: {:?}",
                step.check
            );
            for line in step.actions.iter().chain([&step.check, &step.why]) {
                assert!(
                    !line.contains("Apply Material") && !line.contains("Design Settings"),
                    "{at}: stale wording about the old Design Settings material block: {line:?}"
                );
            }
            assert!(
                step.allow.contains(&Group::DesignSettings),
                "{at}: the Stone tab's material controls are locked"
            );
            assert_eq!(
                step.highlight_target, "stone_tab",
                "{at}: the step must outline (and open) the Stone tab"
            );
            let mut sim = Sim::start(&guide.starting_state);
            assert!(!sim.met(&step.goal), "{at}: already met");
            sim.set_material(name);
            assert!(sim.met(&step.goal), "{at}: the pick must finish it");
        }
    }
    assert!(
        checked >= 5,
        "the five Set Material steps were not all found"
    );
}

#[test]
fn every_step_of_every_lesson_says_what_it_does() {
    for guide in all_guides() {
        for step in &guide.steps {
            assert!(
                !step.intro.trim().is_empty(),
                "{}: {}",
                guide.id,
                step.title
            );
            if step.is_manual() {
                assert!(
                    !step.actions.is_empty(),
                    "{}: the reading step {:?} has nothing to read",
                    guide.id,
                    step.title
                );
            } else {
                assert!(
                    !step.check.trim().is_empty() || !step.actions.is_empty(),
                    "{}: the action step {:?} says nothing",
                    guide.id,
                    step.title
                );
            }
        }
    }
}

#[test]
fn the_solving_lessons_name_no_accessible_label_and_no_history() {
    let banned = [
        "Auto-Solve Off",
        "Auto-Solve 1 s",
        "Auto-Solve 300 ms",
        "the button reads Cancel Solve",
        "turns into Cancel Solve",
        "In the Tiers tab,",
        "Estimated time line above",
        "always did",
        "older rules",
    ];
    for guide in all_guides() {
        for step in &guide.steps {
            for field in std::iter::once(StepField::Title).chain(step.fields()) {
                let text = step.text(field);
                let hits: Vec<_> = banned.iter().filter(|p| text.contains(*p)).collect();
                assert!(
                    hits.is_empty(),
                    "{} {field:?} names {hits:?}: {text:?}",
                    guide.id
                );
            }
        }
    }
}

/// A menu label ending in three dots closes its sentence: no lesson adds a fourth period.
#[test]
fn an_ellipsis_at_the_end_of_a_sentence_is_not_followed_by_a_period() {
    for guide in all_guides() {
        for step in &guide.steps {
            for field in std::iter::once(StepField::Title).chain(step.fields()) {
                let text = step.text(field);
                assert!(
                    !text.contains("...."),
                    "{} / {:?} {field:?}: {text:?}",
                    guide.id,
                    step.title
                );
            }
        }
    }
}
