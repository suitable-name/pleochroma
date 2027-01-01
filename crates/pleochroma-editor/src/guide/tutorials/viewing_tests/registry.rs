//! Checks across all viewing lessons: the registration order against the browser's curriculum,
//! neighbouring steps that wait for the same UI event, and that no lesson tells the learner to
//! switch the interface.

use super::{IDS, viewing};
use crate::guide::{StepField, static_guides};
use std::collections::BTreeSet;

/// The lessons with a Path-Traced step, in browser order: each one's "Look at it in Path-Traced"
/// or picture lesson step. The optical diagnostics lesson looks at the traced picture too.
pub(super) const PATH_STEPS: &[&str] = &[
    "materials-best-blue-tanzanite",
    "materials-color-variants",
    "materials-labradorite-schiller",
    "materials-opal-play-of-color",
    "materials-orient-sapphire",
    "materials-polish-quality",
    "materials-scratch-direction",
    "materials-silk-sapphire",
    "materials-tourmaline-axis-in-table",
    "materials-zone-colors-from-variants",
    "viewing-ametrine",
    "viewing-color-pattern",
    "viewing-live-render",
    "viewing-optical-diagnostics",
    "viewing-stone-effects",
];

/// The lessons with a Ray-Traced step: the Solid picking lesson alone.
pub(super) const RAY_STEPS: &[&str] = &["viewing-solid-picking"];

/// The pairs of neighbouring steps that wait for the same event on purpose: a switch that is
/// turned one way and straight back. Lesson id and index of the second step.
const REPEATED_ON_PURPOSE: &[(&str, usize)] = &[
    // Switch the interface to the other half, then back.
    ("prefs-interface-mode", 2),
    // Switch snapping off, then back on.
    ("viewing-drag-handles", 6),
];

/// The modules register the lessons in `IDS` order, while the browser lists them by the
/// learning path of `guide::curriculum`: lessons sit at other places there, and `app-help-viewer`
/// comes first.
#[test]
fn the_registration_order_is_not_the_browser_order() {
    let registered: Vec<String> = viewing::guides()
        .into_iter()
        .map(|guide| guide.id)
        .collect();
    assert_eq!(
        registered, IDS,
        "the modules register the lessons in `IDS` order"
    );
    let catalogue = static_guides();
    let browser: Vec<&str> = catalogue
        .iter()
        .map(|guide| guide.id.as_str())
        .filter(|id| IDS.contains(id))
        .collect();
    assert_ne!(
        browser,
        registered.iter().map(String::as_str).collect::<Vec<_>>(),
        "the curriculum regroups the lessons"
    );
    assert_eq!(
        browser[0], "app-help-viewer",
        "Getting Started comes first in the browser"
    );
}

/// Neighbouring steps of a lesson never wait for the same event: a drag that still reports an
/// event must not finish the next step. Only the two switch-back pairs repeat on purpose, and
/// they still do.
#[test]
fn no_two_consecutive_steps_wait_for_the_same_event() {
    let mut repeated = BTreeSet::new();
    for guide in viewing::guides() {
        for (index, pair) in guide.steps.windows(2).enumerate() {
            let earlier = pair[0].goal.events();
            let later = pair[1].goal.events();
            let shared: Vec<&str> = later
                .iter()
                .copied()
                .filter(|name| earlier.contains(name))
                .collect();
            if shared.is_empty() {
                continue;
            }
            let at = index + 1;
            assert!(
                REPEATED_ON_PURPOSE.contains(&(guide.id.as_str(), at)),
                "{}, step {at} ({:?}) and the step before it both wait for {shared:?}",
                guide.id,
                pair[1].title
            );
            repeated.insert((guide.id.clone(), at));
        }
    }
    for (id, at) in REPEATED_ON_PURPOSE {
        assert!(
            repeated.contains(&((*id).to_owned(), *at)),
            "{id}, step {at} no longer waits for the same event as the step before it"
        );
    }
}

/// No viewing lesson tells the learner to switch the interface: a step that names an
/// Advanced-only control allows `Group::Advanced`, so the guide shows the control for that
/// step.
#[test]
fn no_viewing_lesson_tells_the_learner_to_switch_the_interface() {
    for guide in viewing::guides() {
        for text in [&guide.title, &guide.summary] {
            for phrase in ["switch to Advanced", "reads Simple"] {
                assert!(
                    !text.contains(phrase),
                    "{} names {phrase:?}: {text:?}",
                    guide.id
                );
            }
        }
        for step in &guide.steps {
            for field in std::iter::once(StepField::Title).chain(step.fields()) {
                let text = step.text(field);
                for phrase in ["switch to Advanced", "reads Simple"] {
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
