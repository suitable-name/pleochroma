//! What a step waits for, which steps a route serves, and whether a table of routes and the
//! lessons fit each other.
//!
//! Plain data with no window, so that a plain `cargo test` proves both checks on small tables.

use pleochroma_editor::guide::{Goal, Guide, UiFact};
use std::collections::BTreeSet;

/// What a step waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A UI event of `catalog::EVENTS`.
    Event(&'static str),
    /// A goal that is no event: a check's own label, else the goal's kind ([`goal_name`]).
    Goal(&'static str),
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Event(name) => write!(f, "event {name}"),
            Self::Goal(name) => write!(f, "goal {name}"),
        }
    }
}

/// The name a goal that is no event has in [`Key::Goal`].
#[must_use]
pub const fn goal_name(goal: &Goal) -> &'static str {
    match goal {
        Goal::Manual => "Manual",
        Goal::Event(_) => "Event",
        Goal::TierMatches { .. } => "TierMatches",
        Goal::TierExists(_) => "TierExists",
        Goal::TierCountAtLeast(_) => "TierCountAtLeast",
        Goal::Material(_) => "Material",
        Goal::SolvedClosed => "SolvedClosed",
        Goal::YieldApplied => "YieldApplied",
        Goal::ViewMode(_) => "ViewMode",
        Goal::InspectorTab(_) => "InspectorTab",
        Goal::Ui(UiFact::DeepSolveAvailable(_)) => "DeepSolveAvailable",
        Goal::Ui(UiFact::RoughAxisKnown(_)) => "RoughAxisKnown",
        Goal::Ui(_) => "Ui",
        Goal::FreshDesign { .. } => "FreshDesign",
        Goal::GearIndexOffset(_) => "GearIndexOffset",
        Goal::CheaterOffset { .. } => "CheaterOffset",
        Goal::ConcaveTierMatches { .. } => "ConcaveTierMatches",
        Goal::DesignRebuilt { .. } => "DesignRebuilt",
        Goal::Check { label, .. } => label,
        Goal::All(_) => "All",
        Goal::Any(_) => "Any",
    }
}

/// Adds the key of `goal`, or of each of its parts, to `keys`.
fn add_keys(goal: &Goal, events: &[&'static str], keys: &mut BTreeSet<(bool, &'static str)>) {
    match goal {
        Goal::Manual => {}
        Goal::All(parts) | Goal::Any(parts) => {
            for part in parts {
                add_keys(part, events, keys);
            }
        }
        // An event the catalogue does not know is kept under its own kind, which no route has.
        Goal::Event(name) => {
            let known = events.iter().copied().find(|event| event == name);
            keys.insert(known.map_or((false, "Event"), |event| (true, event)));
        }
        other => {
            keys.insert((false, goal_name(other)));
        }
    }
}

/// What `goal` waits for, each key once.
fn keys_of(goal: &Goal, events: &[&'static str]) -> Vec<Key> {
    let mut keys = BTreeSet::new();
    add_keys(goal, events, &mut keys);
    keys.into_iter()
        .map(|(is_event, name)| {
            if is_event {
                Key::Event(name)
            } else {
                Key::Goal(name)
            }
        })
        .collect()
}

/// The steps a route serves.
#[derive(Clone, Copy, Debug)]
pub enum Serves {
    /// Every step that waits for its key.
    Every,
    /// These steps only: lesson id and step title.
    Only(&'static [(&'static str, &'static str)]),
}

impl Serves {
    /// Whether the step `title` of the lesson `lesson` is served.
    #[must_use]
    pub fn step(self, lesson: &str, title: &str) -> bool {
        match self {
            Self::Every => true,
            Self::Only(steps) => steps
                .iter()
                .any(|&(own_lesson, own_title)| own_lesson == lesson && own_title == title),
        }
    }
}

/// What one route answers.
#[derive(Clone, Copy, Debug)]
pub struct Served {
    /// What it brings about.
    pub key: Key,
    /// The steps it does that for.
    pub serves: Serves,
}

/// A wait of a step without a recipe that has not exactly one route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unrouted {
    /// The lesson's id.
    pub lesson: String,
    /// The step's title.
    pub step: String,
    /// What the step waits for.
    pub key: Key,
    /// How many routes serve it.
    pub routes: usize,
}

impl std::fmt::Display for Unrouted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}, {:?}: {} has {} routes",
            self.lesson, self.step, self.key, self.routes
        )
    }
}

/// Every wait of a step without a recipe that has not exactly one route serving that step, in
/// the order of the guides. `events` is the catalogue's list of event names.
#[must_use]
pub fn unrouted(guides: &[Guide], events: &[&'static str], routes: &[Served]) -> Vec<Unrouted> {
    let mut found = Vec::new();
    for guide in guides {
        for step in guide.steps.iter().filter(|step| step.perform.is_none()) {
            for key in keys_of(&step.goal, events) {
                let count = routes
                    .iter()
                    .filter(|route| route.key == key && route.serves.step(&guide.id, &step.title))
                    .count();
                if count != 1 {
                    found.push(Unrouted {
                        lesson: guide.id.clone(),
                        step: step.title.clone(),
                        key,
                        routes: count,
                    });
                }
            }
        }
    }
    found
}

/// What is wrong with a route of `key` that lists the step `title` of `lesson`.
fn step_problem(
    guides: &[Guide],
    events: &[&'static str],
    key: Key,
    lesson: &str,
    title: &str,
) -> Option<String> {
    let listed = guides
        .iter()
        .find(|guide| guide.id == lesson)
        .and_then(|guide| guide.steps.iter().find(|step| step.title == title));
    let Some(step) = listed else {
        return Some(format!("{key}: the lesson {lesson:?} has no step {title:?}"));
    };
    if step.perform.is_some() {
        Some(format!("{key}: {lesson}, {title:?} has a recipe"))
    } else if keys_of(&step.goal, events).contains(&key) {
        None
    } else {
        Some(format!("{key}: {lesson}, {title:?} does not wait for it"))
    }
}

/// Every route that no step of `guides` without a recipe waits for, as a sentence.
#[must_use]
pub fn unused(guides: &[Guide], events: &[&'static str], routes: &[Served]) -> Vec<String> {
    let waited = |key: Key| {
        guides
            .iter()
            .flat_map(|guide| &guide.steps)
            .filter(|step| step.perform.is_none())
            .any(|step| keys_of(&step.goal, events).contains(&key))
    };
    let mut found = Vec::new();
    for route in routes {
        match route.serves {
            Serves::Every => {
                if !waited(route.key) {
                    found.push(format!(
                        "{}: no step without a recipe waits for it",
                        route.key
                    ));
                }
            }
            Serves::Only(steps) => found.extend(steps.iter().filter_map(|&(lesson, title)| {
                step_problem(guides, events, route.key, lesson, title)
            })),
        }
    }
    found
}
