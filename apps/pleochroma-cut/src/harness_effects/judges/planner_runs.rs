//! What the Rough Planner must show after a step to count, over plain values.

use crate::{harness_effects::PlanEnd, plan_limit::MAX_LIMIT_SECS};

/// The planner when the wait after Plan is over.
#[derive(Clone, Copy, Debug)]
pub struct PlanAnswer<'a> {
    /// The replace question is open, so nothing was planned.
    pub asked: bool,
    /// A run is still in progress.
    pub running: bool,
    /// The stage line.
    pub stage: &'a str,
    /// The error line.
    pub error: &'a str,
    /// The number of layouts listed.
    pub layouts: usize,
    /// The summary line.
    pub summary: &'a str,
}

/// Whether Plan gave new layouts.
///
/// # Errors
///
/// What the window shows instead.
pub fn plan_answer(seen: &PlanAnswer<'_>) -> Result<(), String> {
    if seen.asked {
        Err("Plan asked first, because the layouts on screen are not saved".to_owned())
    } else if seen.running {
        Err(format!("still running after 60 s: {}", seen.stage))
    } else if !seen.error.is_empty() {
        Err(seen.error.to_owned())
    } else if seen.layouts == 0 {
        Err(format!("no layout: {}", seen.summary))
    } else {
        Ok(())
    }
}

/// What is wrong with the first save of a plan under a new name; `None` when it added one plan.
#[must_use]
pub fn first_save_problem(asked: bool, before: usize, after: usize) -> Option<String> {
    if asked {
        Some("the first save under a new name asked to replace a saved plan".to_owned())
    } else {
        (after != before + 1).then(|| {
            format!("the list holds {after} saved plan(s) after the save, {before} before")
        })
    }
}

/// Whether `shown` can stand on screen before the plan with the layouts `than` is opened.
///
/// # Errors
///
/// Why an open that does nothing would not be noticed.
pub fn other_layouts(shown: &str, than: &str) -> Result<(), String> {
    if shown.is_empty() {
        Err("the plan has no layout to compare".to_owned())
    } else if shown == than {
        Err("both plans show the same layouts, so an open that does nothing would pass".to_owned())
    } else {
        Ok(())
    }
}

/// The planner after an open or an import over unsaved layouts.
#[derive(Clone, Copy, Debug)]
pub struct OpenedPlan<'a> {
    /// The replace question came up.
    pub asked: bool,
    /// The banner of the opened plan.
    pub banner: &'a str,
    /// The error line.
    pub error: &'a str,
}

/// What is wrong with an open or an import; `None` when the plan was opened.
#[must_use]
pub fn opened_problem(seen: &OpenedPlan<'_>) -> Option<String> {
    if !seen.asked {
        Some("the open did not ask about the unsaved layouts".to_owned())
    } else if !seen.error.is_empty() {
        Some(format!("the planner reported {:?}", seen.error))
    } else {
        seen.banner
            .is_empty()
            .then(|| "the opened plan shows no banner".to_owned())
    }
}

/// What is wrong with the layouts `shown` by an opened plan in which `saved` were stored.
#[must_use]
pub fn content_problem(shown: &str, saved: &str) -> Option<String> {
    if shown.is_empty() {
        Some("the opened plan shows no layout".to_owned())
    } else {
        (shown != saved)
            .then(|| "the plan opens with other layouts than those saved in it".to_owned())
    }
}

/// A field after a text was typed into it.
#[derive(Clone, Copy, Debug)]
pub struct TypedField<'a> {
    /// The accessible label of the field.
    pub label: &'a str,
    /// What the model held before.
    pub before: &'a str,
    /// What was typed.
    pub typed: &'a str,
    /// What the model holds now.
    pub model: &'a str,
    /// What the window shows follows the new text.
    pub effect: bool,
}

/// What is wrong with a typed field; `None` when the planner holds the new text and follows it.
#[must_use]
pub fn typed_problem(seen: &TypedField<'_>) -> Option<String> {
    let TypedField {
        label,
        before,
        typed,
        model,
        effect,
    } = *seen;
    if before == typed {
        Some(format!(
            "{label:?} already held {typed:?}, so typing it proves nothing"
        ))
    } else if model != typed {
        Some(format!(
            "{label:?} reads {typed:?}, but the planner holds {model:?}"
        ))
    } else {
        (!effect).then(|| format!("{label:?} was typed, but the window does not follow it"))
    }
}

/// The row of the import report that says a hole was filled; `findings` holds the text of each
/// row and whether it has a place.
///
/// # Errors
///
/// That no row names a filled hole, or that its row has no place to show.
pub fn placed_repair(findings: &[(String, bool)]) -> Result<usize, String> {
    let (at, has_place) = findings
        .iter()
        .enumerate()
        .find_map(|(at, (text, has_place))| {
            text.starts_with("Filled 1 hole")
                .then_some((at, *has_place))
        })
        .ok_or_else(|| format!("the import report names no filled hole: {findings:?}"))?;
    if has_place {
        Ok(at)
    } else {
        Err("the filled hole has no place to show".to_owned())
    }
}

/// The planner after a cancelled run; the two texts are the layouts on screen.
#[derive(Clone, Copy, Debug)]
pub struct CancelledPlan<'a> {
    /// How the run ended; `None` while none ended.
    pub ended: Option<PlanEnd>,
    /// The layouts before the run.
    pub before: &'a str,
    /// The layouts after it.
    pub after: &'a str,
    /// The error line.
    pub error: &'a str,
}

/// What is wrong with a cancel; `None` when it left the plan before as it was.
#[must_use]
pub fn cancel_problem(seen: &CancelledPlan<'_>) -> Option<String> {
    if seen.before.is_empty() {
        Some("there was no layout before the run".to_owned())
    } else if seen.ended != Some(PlanEnd::Cancelled) {
        Some(format!(
            "the run ended as {:?}, not as cancelled",
            seen.ended
        ))
    } else if !seen.error.is_empty() {
        Some(format!("the cancel left the error {:?}", seen.error))
    } else {
        (seen.before != seen.after)
            .then(|| "the cancel changed the layouts of the plan before".to_owned())
    }
}

/// The planner right after "Plan Again with More Time", while the new run is held.
#[derive(Clone, Copy, Debug)]
pub struct MoreTime<'a> {
    /// The time limit field before the press.
    pub limit_before: &'a str,
    /// The time limit field after it.
    pub limit_after: &'a str,
    /// A run is in progress.
    pub running: bool,
    /// The mark of the stopped plan is on.
    pub stopped: bool,
}

/// What is wrong with "Plan Again with More Time"; `None` when the longer run started.
#[must_use]
pub fn more_time_problem(seen: &MoreTime<'_>) -> Option<String> {
    let Some(before) = seen.limit_before.parse::<u32>().ok().filter(|&secs| secs > 0) else {
        return Some(format!(
            "the limit {:?} is no number above 0",
            seen.limit_before
        ));
    };
    let wanted = before.saturating_mul(2).min(MAX_LIMIT_SECS);
    if seen.limit_after != wanted.to_string() {
        Some(format!(
            "the limit went from {} to {:?}, expected {wanted}",
            seen.limit_before, seen.limit_after
        ))
    } else if !seen.running {
        Some("no plan runs after the press".to_owned())
    } else {
        seen.stopped
            .then(|| "the mark of the stopped plan is still on".to_owned())
    }
}

/// The number of pictures asked for in the view's report: the `m` of `frame n of m`.
///
/// `None` when the report names no such number.
#[must_use]
pub fn frames_asked(report: &str) -> Option<u64> {
    report
        .split_once(" of ")?
        .1
        .split(',')
        .next()?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_report_says_how_many_pictures_were_asked_for() {
        for (report, expected) in [
            (
                "scene model #3, frame 4 of 7, area (640.0, 480.0), building false",
                Some(7),
            ),
            ("scene none, frame 0 of 0, area (0.0, 0.0)", Some(0)),
            ("scene none", None),
            ("", None),
            ("frame 4 of x", None),
        ] {
            assert_eq!(frames_asked(report), expected, "{report}");
        }
    }

    const fn answer<'a>(
        asked: bool,
        running: bool,
        stage: &'a str,
        error: &'a str,
        layouts: usize,
        summary: &'a str,
    ) -> PlanAnswer<'a> {
        PlanAnswer {
            asked,
            running,
            stage,
            error,
            layouts,
            summary,
        }
    }

    #[test]
    fn a_plan_counts_only_with_new_layouts() {
        const NO_DESIGNS: &str = "The library has no designs yet.";
        for (seen, expected) in [
            (answer(false, false, "", "", 3, "3 layouts"), Ok(())),
            (
                answer(true, false, "", "", 3, "3 layouts"),
                Err("Plan asked first, because the layouts on screen are not saved"),
            ),
            (
                answer(false, true, "Searching...", "", 3, ""),
                Err("still running after 60 s: Searching..."),
            ),
            (
                answer(false, false, "", NO_DESIGNS, 0, ""),
                Err(NO_DESIGNS),
            ),
            (answer(false, false, "", "Bad size", 3, ""), Err("Bad size")),
            (
                answer(false, false, "", "", 0, "Nothing fits."),
                Err("no layout: Nothing fits."),
            ),
        ] {
            assert_eq!(
                plan_answer(&seen),
                expected.map_err(str::to_owned),
                "{seen:?}"
            );
        }
    }

    #[test]
    fn a_first_save_adds_one_plan_and_asks_nothing() {
        const ASKED: &str = "the first save under a new name asked to replace a saved plan";
        for (asked, before, after, expected) in [
            (false, 0, 1, None),
            (false, 2, 3, None),
            (true, 0, 0, Some(ASKED)),
            (true, 0, 1, Some(ASKED)),
            (
                false,
                0,
                0,
                Some("the list holds 0 saved plan(s) after the save, 0 before"),
            ),
            (
                false,
                1,
                3,
                Some("the list holds 3 saved plan(s) after the save, 1 before"),
            ),
        ] {
            assert_eq!(
                first_save_problem(asked, before, after),
                expected.map(str::to_owned),
                "{asked} {before} {after}"
            );
        }
    }

    #[test]
    fn an_open_counts_only_over_other_layouts_and_with_a_banner() {
        for (shown, than, expected) in [
            ("1|2.5", "1|3.0", Ok(())),
            ("", "1|3.0", Err("the plan has no layout to compare")),
            (
                "1|3.0",
                "1|3.0",
                Err("both plans show the same layouts, so an open that does nothing would pass"),
            ),
        ] {
            assert_eq!(
                other_layouts(shown, than),
                expected.map_err(str::to_owned),
                "{shown} {than}"
            );
        }
        for (asked, banner, error, expected) in [
            (true, "Saved plan", "", None),
            (
                false,
                "Saved plan",
                "",
                Some("the open did not ask about the unsaved layouts"),
            ),
            (
                true,
                "",
                "The saved plan cannot be opened",
                Some(r#"the planner reported "The saved plan cannot be opened""#),
            ),
            (true, "", "", Some("the opened plan shows no banner")),
        ] {
            let seen = OpenedPlan {
                asked,
                banner,
                error,
            };
            assert_eq!(
                opened_problem(&seen),
                expected.map(str::to_owned),
                "{seen:?}"
            );
        }
        for (shown, saved, expected) in [
            ("1|3.0", "1|3.0", None),
            ("", "1|3.0", Some("the opened plan shows no layout")),
            (
                "1|2.5",
                "1|3.0",
                Some("the plan opens with other layouts than those saved in it"),
            ),
        ] {
            assert_eq!(
                content_problem(shown, saved),
                expected.map(str::to_owned),
                "{shown} {saved}"
            );
        }
    }

    #[test]
    fn an_import_that_stored_but_did_not_open_is_a_problem() {
        let seen = OpenedPlan {
            asked: true,
            banner: "",
            error: "p.psrd could not be opened",
        };
        assert_eq!(
            opened_problem(&seen),
            Some(r#"the planner reported "p.psrd could not be opened""#.to_owned())
        );
        assert_eq!(
            content_problem("26x20|1", "40x30|2"),
            Some("the plan opens with other layouts than those saved in it".to_owned())
        );
    }

    #[test]
    fn a_field_counts_only_when_the_planner_holds_the_new_text() {
        for (before, typed, model, effect, expected) in [
            ("40", "41", "41", true, None),
            (
                "40",
                "40",
                "40",
                true,
                Some(r#""Rough X (mm)" already held "40", so typing it proves nothing"#),
            ),
            (
                "40",
                "41",
                "40",
                true,
                Some(r#""Rough X (mm)" reads "41", but the planner holds "40""#),
            ),
            (
                "40",
                "41",
                "41",
                false,
                Some(r#""Rough X (mm)" was typed, but the window does not follow it"#),
            ),
        ] {
            let seen = TypedField {
                label: "Rough X (mm)",
                before,
                typed,
                model,
                effect,
            };
            assert_eq!(
                typed_problem(&seen),
                expected.map(str::to_owned),
                "{seen:?}"
            );
        }
    }

    #[test]
    fn the_repair_is_the_filled_hole_with_a_place() {
        let row = |text: &str, has_place: bool| (text.to_owned(), has_place);
        let filled = "Filled 1 hole, 1.4 mm across";
        assert_eq!(
            placed_repair(&[row("The scan is large", false), row(filled, true)]),
            Ok(1)
        );
        assert_eq!(
            placed_repair(&[]),
            Err("the import report names no filled hole: []".to_owned())
        );
        let other = placed_repair(&[row("The mesh surface has a hole", false)]);
        assert!(
            other
                .as_ref()
                .is_err_and(|why| why.starts_with("the import report names no filled hole")),
            "{other:?}"
        );
        assert_eq!(
            placed_repair(&[row(filled, false)]),
            Err("the filled hole has no place to show".to_owned())
        );
    }

    #[test]
    fn a_cancel_keeps_the_layouts_and_more_time_doubles_the_limit() {
        const CHANGED: &str = "the cancel changed the layouts of the plan before";
        let cancelled = Some(PlanEnd::Cancelled);
        for (ended, before, after, error, expected) in [
            (cancelled, "a", "a", "", None),
            (cancelled, "", "", "", Some("there was no layout before the run")),
            (
                Some(PlanEnd::Finished),
                "a",
                "a",
                "",
                Some("the run ended as Some(Finished), not as cancelled"),
            ),
            (
                None,
                "a",
                "a",
                "",
                Some("the run ended as None, not as cancelled"),
            ),
            (
                cancelled,
                "a",
                "a",
                "x",
                Some(r#"the cancel left the error "x""#),
            ),
            (cancelled, "a", "", "", Some(CHANGED)),
            (cancelled, "a", "b", "", Some(CHANGED)),
        ] {
            let seen = CancelledPlan {
                ended,
                before,
                after,
                error,
            };
            assert_eq!(
                cancel_problem(&seen),
                expected.map(str::to_owned),
                "{seen:?}"
            );
        }
        the_longer_limit_is_judged();
    }

    /// The cases of "Plan Again with More Time".
    fn the_longer_limit_is_judged() {
        for (limit_before, limit_after, running, stopped, expected) in [
            ("120", "240", true, false, None),
            ("43200", "86400", true, false, None),
            ("43201", "86400", true, false, None),
            (
                "",
                "240",
                true,
                false,
                Some(r#"the limit "" is no number above 0"#),
            ),
            (
                "0",
                "240",
                true,
                false,
                Some(r#"the limit "0" is no number above 0"#),
            ),
            (
                "abc",
                "240",
                true,
                false,
                Some(r#"the limit "abc" is no number above 0"#),
            ),
            (
                "120",
                "120",
                true,
                false,
                Some(r#"the limit went from 120 to "120", expected 240"#),
            ),
            (
                "120",
                "240",
                false,
                false,
                Some("no plan runs after the press"),
            ),
            (
                "120",
                "240",
                true,
                true,
                Some("the mark of the stopped plan is still on"),
            ),
        ] {
            let seen = MoreTime {
                limit_before,
                limit_after,
                running,
                stopped,
            };
            assert_eq!(
                more_time_problem(&seen),
                expected.map(str::to_owned),
                "{seen:?}"
            );
        }
    }
}
