//! How each tutorial step was completed, and whether a lesson was demonstrated.
//!
//! A step counts when the app's own controls did what it asks, or when its text announces that
//! it can finish by itself. A step the harness has no route for, or whose route did not
//! complete it, is skipped: the lesson can still be walked to its end, but it is not a strict
//! completion.

/// Who completed a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    /// A control was pressed for it.
    ByControls,
    /// Its goal held although nothing was pressed for it.
    ByItself {
        /// The lesson's text says that the step can finish by itself.
        announced: bool,
    },
}

/// How a step was completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepOrigin {
    /// Through the app's own controls and handlers.
    Demonstrated,
    /// The goal was met before anybody acted.
    AlreadyMet {
        /// The lesson's text says that the step can finish by itself.
        announced: bool,
    },
    /// The harness has no way to drive it.
    Unsupported,
    /// It did not complete, or completing it recorded a finding.
    Failed,
}

impl StepOrigin {
    /// The origin of a step from what happened while it was driven.
    #[must_use]
    pub const fn of(unsupported: bool, failed: bool, done: Done) -> Self {
        if unsupported {
            Self::Unsupported
        } else if failed {
            Self::Failed
        } else {
            match done {
                Done::ByControls => Self::Demonstrated,
                Done::ByItself { announced } => Self::AlreadyMet { announced },
            }
        }
    }
}

/// The note of a strict completion in which `by_itself` steps finished by themselves.
#[must_use]
pub const fn completion_note(by_itself: usize) -> &'static str {
    if by_itself == 0 {
        "strict completion, every step demonstrated"
    } else {
        "strict completion, every step demonstrated or finished by itself as its text says"
    }
}

/// A step's identity: the lesson, the geometry it is walked on and its position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepKey {
    /// The guide id.
    pub lesson: String,
    /// The design the lesson is walked on.
    pub geometry: String,
    /// The step, from 0.
    pub step: usize,
}

/// What was observed for one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepResult {
    /// Which step.
    pub key: StepKey,
    /// How it was completed.
    pub origin: StepOrigin,
}

/// The steps a request for a lesson of `steps` steps asks for.
#[must_use]
pub fn lesson_manifest(lesson: &str, geometry: &str, steps: usize) -> Vec<StepKey> {
    (0..steps)
        .map(|step| StepKey {
            lesson: lesson.to_owned(),
            geometry: geometry.to_owned(),
            step,
        })
        .collect()
}

/// Why a requested lesson is not a strict completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepProblem {
    /// A requested step could not be driven.
    Unsupported,
    /// A requested step failed.
    Failed,
    /// A requested step was done before anybody acted.
    AlreadyMet,
    /// A requested step was never observed.
    Missing,
    /// A requested step was observed more than once.
    Repeated,
    /// A step nobody asked for (another lesson or geometry) was observed.
    NotRequested,
    /// The request names no step at all.
    Empty,
}

/// Every problem of `observed` against `requested`; empty only for a strict completion.
#[must_use]
pub fn strict_problems(
    requested: &[StepKey],
    observed: &[StepResult],
) -> Vec<(StepProblem, Option<StepKey>)> {
    if requested.is_empty() {
        return vec![(StepProblem::Empty, None)];
    }
    let mut problems = Vec::new();
    for key in requested {
        let mut seen = observed.iter().filter(|result| result.key == *key);
        let problem = match (seen.next(), seen.next()) {
            (None, _) => Some(StepProblem::Missing),
            (Some(_), Some(_)) => Some(StepProblem::Repeated),
            (Some(only), None) => match only.origin {
                StepOrigin::Demonstrated | StepOrigin::AlreadyMet { announced: true } => None,
                StepOrigin::AlreadyMet { announced: false } => Some(StepProblem::AlreadyMet),
                StepOrigin::Unsupported => Some(StepProblem::Unsupported),
                StepOrigin::Failed => Some(StepProblem::Failed),
            },
        };
        if let Some(problem) = problem {
            problems.push((problem, Some(key.clone())));
        }
    }
    problems.extend(
        observed
            .iter()
            .filter(|result| !requested.contains(&result.key))
            .map(|result| (StepProblem::NotRequested, Some(result.key.clone()))),
    );
    problems
}

#[cfg(test)]
mod tests;
