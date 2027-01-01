//! What a lesson step tells the learner to use is usable while that step runs.
//!
//! Every name a step's action lines mark has a place (`places`): the file that draws the
//! control, under its surface. The running page is then read: on each surface of `surfaces`
//! and in each menu of `menu`, the names found there are read during their step and again, in
//! the same state, with the guide closed. A control that accepts input only with the guide
//! closed is locked by the step that asks for it, however deep in the component tree the lock
//! sits. `operate` operates one control of each lockable group.

mod menu;
mod operate;
mod places;
mod reached;
mod surfaces;

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_editor::guide::{Group, Guide, GuideCatalog, GuideStep, StepField, WebLibrary};

/// Controls a step names without asking for them, and leaves locked or hidden on purpose:
/// `(lesson, step title, name, the group the step does not allow, why)`.
const MANUAL: &[(&str, &str, &str, Group, &str)] = &[
    (
        "solving-raw-text",
        "Edit the instructions as text",
        "Save .asc",
        Group::FileOps,
        "says which file the text box matches",
    ),
    (
        "prefs-interface-mode",
        "What Simple hides",
        "Export .gcs",
        Group::FileOps,
        "lists what Simple hides",
    ),
    (
        "prefs-interface-mode",
        "What Simple hides",
        "Adopt All",
        Group::TierTable,
        "lists what Simple hides",
    ),
    (
        "prefs-interface-mode",
        "What Simple hides",
        "Adopt Sel.",
        Group::TierTable,
        "lists what Simple hides",
    ),
    (
        "prefs-interface-mode",
        "What Simple hides",
        "Steps / Mirror",
        Group::TierTable,
        "lists what Simple hides",
    ),
    (
        "materials-best-blue-tanzanite",
        "Three directions, three colors",
        "Second Axis",
        Group::DesignSettings,
        "says what orienting the stone takes",
    ),
    (
        "materials-best-blue-tanzanite",
        "Three directions, three colors",
        "Best Blue Face-Up",
        Group::DesignSettings,
        "says what the color-named presets do",
    ),
    (
        "materials-best-blue-tanzanite",
        "Three directions, three colors",
        "Violet Face-Up",
        Group::DesignSettings,
        "says what the color-named presets do",
    ),
    (
        "materials-silk-sapphire",
        "Silk is a set of needles",
        "Silk Color",
        Group::DesignSettings,
        "says what silk is",
    ),
    (
        "materials-polish-quality",
        "Two kinds of softness",
        "Prepolish",
        Group::Advanced,
        "says what the grades are",
    ),
    (
        "materials-polish-quality",
        "Two kinds of softness",
        "Ground (Fine)",
        Group::Advanced,
        "says what the grades are",
    ),
    (
        "materials-polish-quality",
        "Two kinds of softness",
        "Ground (Coarse)",
        Group::Advanced,
        "says what the grades are",
    ),
    (
        "materials-opal-play-of-color",
        "Patches of flashing color",
        "Broad Flash",
        Group::DesignSettings,
        "says what the card offers",
    ),
    (
        "materials-opal-play-of-color",
        "Patches of flashing color",
        "Coverage",
        Group::DesignSettings,
        "says what the card offers",
    ),
];

/// Whether `name` is one a step may leave locked.
fn is_manual(lesson: &str, step: &str, name: &str) -> bool {
    MANUAL
        .iter()
        .any(|&(of, title, marked, _, _)| (of, title, marked) == (lesson, step, name))
}

/// An exception is needed only while its step names the control and locks its group.
#[test]
fn every_manual_exception_is_still_needed() {
    let guides = offered();
    for &(lesson, title, name, group, why) in MANUAL {
        let step = guides
            .iter()
            .filter(|guide| guide.id == lesson)
            .flat_map(|guide| guide.steps.iter())
            .find(|step| step.title == title);
        assert!(
            step.is_some_and(|step| named(step).contains(name) && !step.allow.contains(&group)),
            "{lesson} / {title:?}: [[{name}]] needs no exception any more ({why})"
        );
    }
}

/// The control names a step's action lines mark.
fn named(step: &GuideStep) -> BTreeSet<&str> {
    (0..step.actions.len())
        .flat_map(|at| step.field_control_names(StepField::Action(at)))
        .collect()
}

/// The lessons the browser offers once its library is there.
fn offered() -> Vec<Guide> {
    GuideCatalog::new().web_guides(WebLibrary::Available)
}

/// Every offered name with the first lesson and step that mark it.
fn offered_names(guides: &[Guide]) -> BTreeMap<&str, (&str, &str)> {
    let mut names = BTreeMap::new();
    for guide in guides {
        for step in &guide.steps {
            for name in named(step) {
                names
                    .entry(name)
                    .or_insert((guide.id.as_str(), step.title.as_str()));
            }
        }
    }
    names
}
