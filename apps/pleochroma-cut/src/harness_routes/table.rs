//! Which route answers which wait.
//!
//! A route serves the steps its row names: every step that waits for its key, or, with
//! [`Route::for_steps`], only the steps listed by lesson id and step title. Two routes may have
//! the same key when their steps differ. The checks of this table against the lessons are in
//! `harness_lessons::waits`.

use super::{
    cutting, files, library, lighting, materials, operator::Operator, planner, preferences, render,
    solving, stone,
};
use crate::harness_lessons::waits::Served;
pub use crate::harness_lessons::waits::{Key, Serves, goal_name};

/// The step a route is run for.
#[derive(Clone, Copy, Debug)]
pub struct Step<'a> {
    /// The lesson's id.
    pub lesson: &'a str,
    /// The step's title.
    pub title: &'a str,
}

/// A route: acts through the operator and checks the effect its own controls have. Whether the
/// guide shows the step done is the harness' check.
pub type Run = fn(&mut dyn Operator, Step<'_>) -> Result<(), String>;

/// One route of the table.
#[derive(Clone, Copy, Debug)]
pub struct Route {
    /// What it brings about.
    pub key: Key,
    /// The steps it does that for.
    pub serves: Serves,
    /// The route.
    pub run: Run,
}

impl Route {
    /// The route for the steps `steps` (lesson id and step title) only.
    pub(super) const fn for_steps(mut self, steps: &'static [(&'static str, &'static str)]) -> Self {
        self.serves = Serves::Only(steps);
        self
    }
}

/// A route of a UI event, for every step that waits for it.
pub(super) const fn event(name: &'static str, run: Run) -> Route {
    Route {
        key: Key::Event(name),
        serves: Serves::Every,
        run,
    }
}

/// A route of a goal that is no event, for every step that waits for it.
pub(super) const fn goal(name: &'static str, run: Run) -> Route {
    Route {
        key: Key::Goal(name),
        serves: Serves::Every,
        run,
    }
}

/// The routes of every group; a group is filled in its own file.
pub const GROUPS: &[&[Route]] = &[
    library::ROUTES,
    files::ROUTES,
    cutting::ROUTES,
    solving::ROUTES,
    planner::ROUTES,
    stone::ROUTES,
    lighting::ROUTES,
    materials::ROUTES,
    render::ROUTES,
    preferences::ROUTES,
];

/// What every route of the table answers, for the checks against the lessons.
#[must_use]
pub fn served() -> Vec<Served> {
    GROUPS
        .iter()
        .copied()
        .flatten()
        .map(|route| Served {
            key: route.key,
            serves: route.serves,
        })
        .collect()
}

/// The route for `key` that serves `step`.
#[must_use]
pub fn route(key: Key, step: Step<'_>) -> Option<&'static Route> {
    GROUPS
        .iter()
        .copied()
        .flatten()
        .find(|route| route.key == key && route.serves.step(step.lesson, step.title))
}

/// The route for the UI event `name` that serves `step`.
#[must_use]
pub fn event_route(name: &str, step: Step<'_>) -> Option<&'static Route> {
    GROUPS
        .iter()
        .copied()
        .flatten()
        .find(|route| {
            matches!(route.key, Key::Event(own) if own == name)
                && route.serves.step(step.lesson, step.title)
        })
}
