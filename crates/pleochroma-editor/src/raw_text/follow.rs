//! What the "Edit as Text" dialog does when the open design moves under it.

use crate::HistoryDesignId;

/// What the dialog knows when the design may have moved.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    /// The dialog is showing.
    pub open: bool,
    /// The design the text was written from; `None` before the first text.
    pub written: Option<&'a HistoryDesignId>,
    /// The text differs from what was written.
    pub edited: bool,
    /// The comparison is on screen.
    pub comparing: bool,
}

/// What the dialog does when the open design is another one or has another state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    /// Closed, or the text already is the design's.
    Nothing,
    /// Nobody edited the text: write it again.
    Rewrite,
    /// The text was edited: keep it and check it.
    Check {
        /// End the comparison: it is of another design.
        end_compare: bool,
    },
}

/// What the dialog does when the open design is `now`.
#[must_use]
pub fn follow_design(shown: &Shown<'_>, now: &HistoryDesignId) -> Follow {
    if !shown.open {
        return Follow::Nothing;
    }
    if shown.edited {
        let other = shown
            .written
            .is_some_and(|written| !written.same_document(now));
        Follow::Check {
            end_compare: shown.comparing && other,
        }
    } else if shown.written == Some(now) {
        Follow::Nothing
    } else {
        Follow::Rewrite
    }
}

/// What becomes of the answer of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareAnswer {
    /// The answer is the one the dialog waits for.
    Show,
    /// The dialog is closed, or another answer is wanted by now.
    Drop,
    /// The text in the box belongs to another design than the open one.
    OtherDesign,
}

/// What becomes of the answer of a comparison while the open design is `now`.
///
/// `wanted`: the dialog is open and still waits for this comparison.
#[must_use]
pub fn compare_answer(
    wanted: bool,
    written: Option<&HistoryDesignId>,
    now: &HistoryDesignId,
) -> CompareAnswer {
    match written {
        Some(written) if wanted => {
            if written.same_document(now) {
                CompareAnswer::Show
            } else {
                CompareAnswer::OtherDesign
            }
        }
        _ => CompareAnswer::Drop,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pleochroma_cut_core::{Design, History};

    use super::{CompareAnswer, Follow, Shown, compare_answer, follow_design};
    use crate::{EditorSession, HistoryDesignId, loading::design_from_asc_text};

    /// Five tiers on a 96-tooth gear, all pinned to their masts.
    const FIXTURE: &str = "GemCad 5.0\n\
        g 96 0.0\n\
        y 4 y\n\
        I 1.54\n\
        H Test stone\n\
        a 0 0.32 n Table\n\
        a 34.5 0.59 0 24 48 72 n C1\n\
        a 41 0.67 12 36 60 84 n C2\n\
        a -41 0.67 0 24 48 72 n P1\n\
        a -0 -0.88 n Culet\n";

    fn fixture_design() -> Design {
        design_from_asc_text("test.asc", FIXTURE, None)
            .expect("the fixture parses")
            .design
    }

    /// The identities of a design, of an edit of it, and of another document.
    struct Ids {
        a: HistoryDesignId,
        b: HistoryDesignId,
        undone: HistoryDesignId,
        x: HistoryDesignId,
    }

    fn ids() -> Ids {
        let mut one = EditorSession::with_history(fixture_design(), History::new());
        let a = one.current_design_id();
        one.set_tier_angle(1, 36.0, Duration::ZERO)
            .expect("the angle is set");
        let b = one.current_design_id();
        one.undo().expect("the edit is undone");
        let undone = one.current_design_id();
        let x = EditorSession::with_history(fixture_design(), History::new()).current_design_id();
        Ids { a, b, undone, x }
    }

    /// One row of the table of [`follow_design`].
    struct Row<'a> {
        shown: Shown<'a>,
        now: &'a HistoryDesignId,
        expected: Follow,
    }

    const fn row<'a>(
        shown: Shown<'a>,
        now: &'a HistoryDesignId,
        expected: Follow,
    ) -> Row<'a> {
        Row {
            shown,
            now,
            expected,
        }
    }

    const fn shown(
        open: bool,
        written: Option<&HistoryDesignId>,
        edited: bool,
        comparing: bool,
    ) -> Shown<'_> {
        Shown {
            open,
            written,
            edited,
            comparing,
        }
    }

    #[test]
    fn a_text_follows_the_design_only_while_nobody_edited_it() {
        let Ids { a, b, x, .. } = ids();
        let check = |end_compare| Follow::Check { end_compare };
        let at_a = Some(&a);
        let rows = [
            row(shown(false, at_a, true, true), &x, Follow::Nothing),
            row(shown(true, at_a, false, false), &a, Follow::Nothing),
            row(shown(true, at_a, false, true), &b, Follow::Rewrite),
            row(shown(true, at_a, false, false), &x, Follow::Rewrite),
            row(shown(true, None, false, false), &a, Follow::Rewrite),
            row(shown(true, at_a, true, true), &b, check(false)),
            row(shown(true, at_a, true, true), &x, check(true)),
            row(shown(true, at_a, true, false), &x, check(false)),
            row(shown(true, at_a, true, false), &a, check(false)),
        ];
        for (number, row) in rows.into_iter().enumerate() {
            assert_eq!(
                follow_design(&row.shown, row.now),
                row.expected,
                "row {number}"
            );
        }
    }

    #[test]
    fn an_answer_for_another_design_is_told_and_an_old_one_is_dropped() {
        let Ids { a, b, undone, x } = ids();
        let at_a = Some(&a);
        for (number, (wanted, written, now, expected)) in [
            (true, at_a, &a, CompareAnswer::Show),
            (true, at_a, &b, CompareAnswer::Show),
            (true, at_a, &undone, CompareAnswer::Show),
            (true, at_a, &x, CompareAnswer::OtherDesign),
            (false, at_a, &a, CompareAnswer::Drop),
            (false, at_a, &x, CompareAnswer::Drop),
            (true, None, &a, CompareAnswer::Drop),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                compare_answer(wanted, written, now),
                expected,
                "row {number}"
            );
        }
    }
}
