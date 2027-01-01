//! What a walk through a lesson must see to count.

use std::time::Duration;

/// The finding of a library design that did not open before its lesson: the lesson would be
/// compared with the design before it. `None` when it opened.
#[must_use]
pub fn entry_problem(scope: &str, opened: bool, limit: Duration) -> Option<String> {
    (!opened).then(|| {
        format!("{scope}: the clicked design did not open in the editor within {limit:?}")
    })
}

/// The scenario names of a run: `tutorial:<id>` per built-in lesson, then each library lesson's own name.
#[must_use]
pub fn lesson_names(tutorials: &[String], builds: &[String]) -> Vec<String> {
    tutorials
        .iter()
        .map(|id| format!("tutorial:{id}"))
        .chain(builds.iter().cloned())
        .collect()
}

/// Why a library lesson had nothing to build: of `tried` designs only `usable` have an .asc file.
#[must_use]
pub fn too_few_designs(usable: usize, tried: usize) -> String {
    format!(
        "the connected library has only {usable} design(s) with an .asc file among the first \
         {tried} tried"
    )
}

/// What a press of the guide driver was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressFor {
    /// The step's goal: the panel's button on a step with a recipe, and the presses of a route.
    Goal,
    /// The next step: Next, Finish or Skip Step.
    Advance,
}

/// Whether the press did its work: the guide showed the goal met, or it moved on.
#[must_use]
pub const fn press_worked(press: PressFor, met: bool, advanced: bool) -> bool {
    match press {
        PressFor::Goal => met,
        PressFor::Advance => advanced,
    }
}

#[cfg(test)]
mod tests {
    use super::{PressFor, entry_problem, lesson_names, press_worked, too_few_designs};
    use std::{collections::BTreeSet, time::Duration};

    #[test]
    fn a_design_that_does_not_open_is_a_finding() {
        let limit = Duration::from_millis(200);
        assert_eq!(entry_problem("build:A", true, limit), None);
        assert_eq!(
            entry_problem("build:A", false, limit).as_deref(),
            Some("build:A: the clicked design did not open in the editor within 200ms")
        );
    }

    #[test]
    fn any_number_of_lessons_gets_a_name() {
        let ids: Vec<String> = (0..200).map(|n| format!("lesson-{n}")).collect();
        let builds: Vec<String> = (1..=12).map(|n| format!("build:db#{n}")).collect();
        let names = lesson_names(&ids, &builds);
        assert_eq!(names.len(), 212);
        assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), 212);
        let at = |n: usize| names.get(n).map(String::as_str);
        assert_eq!(at(0), Some("tutorial:lesson-0"));
        assert_eq!(at(199), Some("tutorial:lesson-199"));
        assert_eq!(at(200), Some("build:db#1"));
        assert_eq!(at(211), Some("build:db#12"));

        assert_eq!(lesson_names(&[], &[]), [] as [String; 0]);
        assert_eq!(
            lesson_names(&["welcome-tour".to_owned()], &[]),
            ["tutorial:welcome-tour"]
        );
    }

    #[test]
    fn a_library_with_too_few_designs_says_how_many() {
        assert_eq!(
            too_few_designs(3, 120),
            "the connected library has only 3 design(s) with an .asc file among the first 120 tried"
        );
        assert_eq!(
            too_few_designs(0, 5),
            "the connected library has only 0 design(s) with an .asc file among the first 5 tried"
        );
    }

    #[test]
    fn a_press_is_judged_by_what_it_was_for() {
        for (press, met, advanced, expected) in [
            (PressFor::Goal, true, true, true),
            (PressFor::Goal, true, false, true),
            (PressFor::Goal, false, true, false),
            (PressFor::Goal, false, false, false),
            (PressFor::Advance, true, true, true),
            (PressFor::Advance, true, false, false),
            (PressFor::Advance, false, true, true),
            (PressFor::Advance, false, false, false),
        ] {
            assert_eq!(
                press_worked(press, met, advanced),
                expected,
                "{press:?} {met} {advanced}"
            );
        }
    }
}
