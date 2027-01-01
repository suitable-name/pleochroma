//! What the routes of `harness_routes` decide with: plain functions, without a window, so the
//! crate's own tests judge them.

use pleochroma_cut_core::SurfaceGrade;

pub mod reading;
pub mod solving;

/// How far outside the kept range a listed index may read and still count as inside it.
const RI_ROUNDING: f32 = 1e-3;

/// The callback a click on a facet ends in, in the Diagram (`diagram`) or the Solid view.
#[must_use]
pub const fn facet_callback(diagram: bool) -> &'static str {
    if diagram {
        "SolidPreviewModel.diagram_facet_click"
    } else {
        "SolidPreviewModel.facet_click"
    }
}

/// What one click on a design card of the Rough Planner did to the selected design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardClick {
    /// Another design is selected now.
    Selected,
    /// The selected design was clicked and no design is selected now.
    Cleared,
    /// The selection did not change.
    Ignored,
}

/// What a click did: `before` and `after` are `RoughPlanModel.selected_group`; -1 is no design.
#[must_use]
pub const fn card_click(before: i32, after: i32) -> CardClick {
    if before == after {
        CardClick::Ignored
    } else if after >= 0 {
        CardClick::Selected
    } else {
        CardClick::Cleared
    }
}

/// The error of a click that changed nothing.
#[must_use]
pub fn ignored_click(before: i32) -> String {
    let still = if before < 0 {
        "no design is selected".to_owned()
    } else {
        format!("design {} is still selected", before + 1)
    };
    format!("the click on a design card changed no selection ({still})")
}

/// One kind of input that the test hands do not pass on to the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mute {
    /// A press of a control whose label starts with this text: reported as made.
    Press(&'static str),
    /// The same press, reported as an error: the route must not need it.
    Forbidden(&'static str),
    /// Clicks at a point.
    Clicks,
    /// Pointer moves, so a drag stays where it began.
    Moves,
}

impl Mute {
    /// The answer of a swallowed press of the control `label`; `None`: press it.
    #[must_use]
    pub fn press(self, label: &str) -> Option<Result<(), String>> {
        match self {
            Self::Press(start) if label.starts_with(start) => Some(Ok(())),
            Self::Forbidden(start) if label.starts_with(start) => Some(Err(format!(
                "the route pressed {label:?}, which it must not need"
            ))),
            Self::Press(_) | Self::Forbidden(_) | Self::Clicks | Self::Moves => None,
        }
    }
}

/// The end of a wait for a reported success: a report wins over a refusal.
///
/// # Errors
///
/// Nothing was reported; the error names `what` and the refusal, or says that the time ran out.
pub fn report_verdict(what: &str, reported: bool, refused: Option<&str>) -> Result<(), String> {
    match refused {
        _ if reported => Ok(()),
        Some(reason) => Err(format!("{what}: {reason}")),
        None => Err(format!("{what}: nothing was reported in time")),
    }
}

/// The first error or warning among `messages`, each its kind and its text.
#[must_use]
pub fn first_refusal<'a>(
    messages: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<&'a str> {
    messages
        .into_iter()
        .find(|&(kind, _)| matches!(kind, "error" | "warning"))
        .map(|(_, text)| text)
}

/// The text of an error note (level 3) that was not there before; a note is its text and its
/// level.
#[must_use]
pub fn note_refusal<'a>(before: (&str, i32), now: (&'a str, i32)) -> Option<&'a str> {
    (now.1 == 3 && now != before).then_some(now.0)
}

/// Whether the search asked for after `request` has been shown and no newer one is on its way.
#[must_use]
pub const fn search_shown(request: i32, asked: i32, landed: i32) -> bool {
    asked != request && landed == asked
}

/// What the list still lacks to be the list of the kept range `min..=max`.
///
/// # Errors
///
/// No search was asked for, it did not land, or a listed index lies outside the range.
pub fn range_applied(
    request: i32,
    asked: i32,
    landed: i32,
    indices: &[f32],
    min: f32,
    max: f32,
) -> Result<(), &'static str> {
    let kept = min - RI_ROUNDING..=max + RI_ROUNDING;
    if asked == request {
        Err("the drag started no search")
    } else if !search_shown(request, asked, landed) {
        Err("the search of the range did not land")
    } else if indices.iter().any(|index| !kept.contains(index)) {
        Err("the list did not follow the Refractive Index range")
    } else {
        Ok(())
    }
}

/// What a File menu item does with the file the dialog names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// It writes the file.
    Writes,
    /// It reads the file.
    Reads,
}

/// Whether the press of a File menu item was taken.
///
/// It was when the dialog consumed its queued answer, or, for a write, when the file is there or
/// the app asks about writing it. A file that is read is
/// there from the start and says nothing.
#[must_use]
pub const fn press_taken(access: Access, consumed: bool, exists: bool, asks: bool) -> bool {
    consumed || (matches!(access, Access::Writes) && (exists || asks))
}

/// Where `grade` is in the list on screen, whose entries are `names`.
///
/// # Errors
///
/// No entry has the label of the grade.
pub fn grade_row(names: &[String], grade: SurfaceGrade) -> Result<i32, String> {
    let label = grade.label();
    names
        .iter()
        .position(|name| name == label)
        .and_then(|at| i32::try_from(at).ok())
        .ok_or_else(|| format!("the Surface Finish list has no {label:?}: {names:?}"))
}

#[cfg(test)]
mod tests {
    use super::{
        Access, CardClick, Mute, SurfaceGrade, card_click, facet_callback, first_refusal,
        grade_row, ignored_click, note_refusal, press_taken, range_applied, report_verdict,
        search_shown,
    };

    #[test]
    fn a_facet_click_credits_the_view_it_was_made_in() {
        assert_eq!(facet_callback(true), "SolidPreviewModel.diagram_facet_click");
        assert_eq!(facet_callback(false), "SolidPreviewModel.facet_click");
    }

    #[test]
    fn a_report_wins_and_a_refusal_carries_its_reason() {
        assert_eq!(report_verdict("Import", true, None), Ok(()));
        assert_eq!(
            report_verdict("Import", true, Some("one file was skipped")),
            Ok(())
        );
        assert_eq!(
            report_verdict("Import", false, Some("Nothing could be imported.")),
            Err("Import: Nothing could be imported.".to_owned())
        );
        assert_eq!(
            report_verdict("Import", false, None),
            Err("Import: nothing was reported in time".to_owned())
        );
    }

    #[test]
    fn only_an_error_or_a_warning_refuses() {
        assert_eq!(first_refusal([]), None);
        assert_eq!(first_refusal([("info", "a"), ("success", "b")]), None);
        assert_eq!(
            first_refusal([("success", "b"), ("warning", "c"), ("error", "d")]),
            Some("c")
        );
        assert_eq!(first_refusal([("error", "d")]), Some("d"));
    }

    #[test]
    fn an_old_error_note_is_no_refusal() {
        let none = "The rough has no length direction to fit. Model the rough first.";
        assert_eq!(note_refusal(("", 0), (none, 3)), Some(none));
        assert_eq!(note_refusal((none, 3), (none, 3)), None);
        assert_eq!(note_refusal(("Not a number.", 3), (none, 3)), Some(none));
        assert_eq!(note_refusal(("", 0), ("A good fit.", 1)), None);
        assert_eq!(note_refusal(("", 0), ("", 0)), None);
    }

    #[test]
    fn a_list_from_before_the_drag_is_not_the_answer() {
        type Case<'a> = (i32, i32, i32, &'a [f32], Result<(), &'a str>);
        let no_search = Err("the drag started no search");
        let not_landed = Err("the search of the range did not land");
        let outside = Err("the list did not follow the Refractive Index range");
        let cases: [Case<'_>; 11] = [
            (7, 7, 7, &[1.76], no_search),
            (7, 8, 7, &[1.76], not_landed),
            (7, 9, 8, &[1.76], not_landed),
            (7, 8, 8, &[1.76], Ok(())),
            (7, 8, 8, &[], Ok(())),
            (7, 8, 8, &[1.4], outside),
            (7, 8, 8, &[1.76, 2.1], outside),
            (7, 8, 8, &[1.4995, 2.0005], Ok(())),
            (7, 8, 8, &[2.002], outside),
            (7, 8, 8, &[1.498], outside),
            (7, 8, 8, &[1.5, 2.0], Ok(())),
        ];
        for (request, asked, landed, indices, expected) in cases {
            let answer = range_applied(request, asked, landed, indices, 1.5, 2.0);
            assert_eq!(answer, expected, "{request} {asked} {landed} {indices:?}");
        }
    }

    #[test]
    fn a_newer_search_on_its_way_is_not_shown_yet() {
        for (request, asked, landed, shown) in [
            (7, 7, 7, false),
            (7, 8, 7, false),
            (7, 9, 8, false),
            (7, 8, 8, true),
            (i32::MAX, i32::MIN, i32::MIN, true),
        ] {
            assert_eq!(
                search_shown(request, asked, landed),
                shown,
                "{request} {asked} {landed}"
            );
        }
    }

    #[test]
    fn a_file_that_is_read_does_not_prove_the_press() {
        for (access, consumed, exists, asks, taken) in [
            (Access::Writes, true, false, false, true),
            (Access::Writes, false, true, false, true),
            (Access::Writes, false, false, true, true),
            (Access::Writes, false, false, false, false),
            (Access::Reads, true, true, false, true),
            (Access::Reads, false, true, false, false),
            (Access::Reads, false, true, true, false),
        ] {
            assert_eq!(
                press_taken(access, consumed, exists, asks),
                taken,
                "{access:?} {consumed} {exists} {asks}"
            );
        }
    }

    #[test]
    fn a_grade_is_found_by_its_label() {
        let names: Vec<String> = SurfaceGrade::ALL
            .iter()
            .map(|grade| grade.label().to_owned())
            .collect();
        for (row, grade) in (0..).zip(SurfaceGrade::ALL) {
            assert_eq!(grade_row(&names, grade), Ok(row), "{grade:?}");
        }
        let mut longer = names;
        longer.insert(0, "Factory".to_owned());
        assert_eq!(grade_row(&longer, SurfaceGrade::Commercial), Ok(4));
        let short = ["Ideal".to_owned(), "Mirror".to_owned()];
        assert_eq!(
            grade_row(&short, SurfaceGrade::Prepolish),
            Err("the Surface Finish list has no \"Prepolish\": [\"Ideal\", \"Mirror\"]".to_owned())
        );
        let empty = grade_row(&[], SurfaceGrade::Prepolish);
        assert!(
            empty.as_ref().is_err_and(|why| why.ends_with(": []")),
            "{empty:?}"
        );
    }

    #[test]
    fn a_click_is_judged_by_what_it_changed() {
        assert_eq!(card_click(-1, 0), CardClick::Selected);
        assert_eq!(card_click(0, 1), CardClick::Selected);
        assert_eq!(card_click(0, -1), CardClick::Cleared);
        assert_eq!(card_click(0, 0), CardClick::Ignored);
        assert_eq!(card_click(-1, -1), CardClick::Ignored);
        assert_eq!(
            ignored_click(0),
            "the click on a design card changed no selection (design 1 is still selected)"
        );
        assert_eq!(
            ignored_click(-1),
            "the click on a design card changed no selection (no design is selected)"
        );
    }

    #[test]
    fn a_muted_press_is_swallowed_or_refused() {
        let solve = Mute::Forbidden("Auto-Solve 1 s");
        assert_eq!(Mute::Press("Use ").press("Use 42.00°"), Some(Ok(())));
        assert_eq!(Mute::Press("Use ").press("Close"), None);
        assert_eq!(
            solve.press("Auto-Solve 1 s"),
            Some(Err(
                "the route pressed \"Auto-Solve 1 s\", which it must not need".to_owned()
            ))
        );
        assert_eq!(solve.press("Auto-Solve Off"), None);
        assert_eq!(Mute::Clicks.press("Use "), None);
        assert_eq!(Mute::Moves.press("Use "), None);
    }
}
