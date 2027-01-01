//! The History tab's list as plain data: which rows there are, in which order, and the
//! words on each. No Slint types, so the tests cover it directly.

use pleochroma_editor::HistoryEntryRef;

/// What the "Start" row is called.
const START_TITLE: &str = "Start";

/// What the "Start" row says about itself while the history has dropped no step.
const START_DETAIL: &str = "The design as it was opened or created";

/// What the "Start" row says once older steps have dropped out of the history.
const OLDEST_DETAIL: &str = "The oldest design the history still keeps";

/// Stands in for a step whose description is empty (never expected).
const UNNAMED_STEP: &str = "Change";

/// What the quieter second line of a row says, without the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Detail {
    /// A step of this number.
    Step(usize),
    /// A step of this number that was undone (it is ahead of the current one).
    Undone(usize),
    /// The "Start" row of a history that has dropped nothing.
    Start,
    /// The "Start" row once older steps have dropped out.
    OldestKept,
}

impl Detail {
    /// The sentence on the row.
    #[must_use]
    pub(super) fn text(self) -> String {
        match self {
            Self::Step(number) => format!("Step {number}"),
            Self::Undone(number) => format!("Step {number}, undone"),
            Self::Start => START_DETAIL.to_owned(),
            Self::OldestKept => OLDEST_DETAIL.to_owned(),
        }
    }

    /// Whether the row's step was undone.
    #[must_use]
    pub(super) const fn undone(self) -> bool {
        matches!(self, Self::Undone(_))
    }

    /// Whether this is the "Start" row.
    #[must_use]
    pub(super) const fn start(self) -> bool {
        matches!(self, Self::Start | Self::OldestKept)
    }
}

/// One row of the list: the Slint-free twin of `HistoryRowData`, its words borrowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RowView<'a> {
    /// The step the row goes to: 0 for "Start".
    pub(super) position: usize,
    /// What the step did.
    pub(super) title: &'a str,
    /// The quieter second line.
    pub(super) detail: Detail,
    /// The design stands at this step.
    pub(super) current: bool,
}

/// The rows for `entries` (oldest first) with the design at step `position`: newest step
/// first, "Start" last.
///
/// `start_moved` says that the history has dropped steps, so "Start" is not the design that
/// was opened or created any more.
#[must_use]
pub(super) fn build_rows<'a>(
    entries: &[HistoryEntryRef<'a>],
    position: usize,
    start_moved: bool,
) -> Vec<RowView<'a>> {
    let mut rows: Vec<RowView<'a>> = entries
        .iter()
        .rev()
        .map(|entry| step_row(entry, position))
        .collect();
    rows.push(RowView {
        position: 0,
        title: START_TITLE,
        detail: if start_moved {
            Detail::OldestKept
        } else {
            Detail::Start
        },
        current: position == 0,
    });
    rows
}

/// One step's row.
fn step_row<'a>(entry: &HistoryEntryRef<'a>, position: usize) -> RowView<'a> {
    let title = if entry.label.trim().is_empty() {
        UNNAMED_STEP
    } else {
        entry.label
    };
    let detail = if entry.undone {
        Detail::Undone(entry.position)
    } else {
        Detail::Step(entry.position)
    };
    RowView {
        position: entry.position,
        title,
        detail,
        current: !entry.undone && entry.position == position,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(position: usize, label: &str, undone: bool) -> HistoryEntryRef<'_> {
        HistoryEntryRef {
            label,
            position,
            revision: position as u64,
            undone,
        }
    }

    fn positions(rows: &[RowView<'_>]) -> Vec<usize> {
        rows.iter().map(|row| row.position).collect()
    }

    #[test]
    fn an_untouched_design_lists_only_the_start_row_and_it_is_current() {
        let rows = build_rows(&[], 0, false);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Start");
        assert!(rows[0].detail.start() && rows[0].current && !rows[0].detail.undone());
        assert_eq!(rows[0].detail.text(), "The design as it was opened or created");
    }

    #[test]
    fn rows_run_newest_first_and_end_with_start() {
        let entries = [
            entry(1, "Add tier T", false),
            entry(2, "Add tier P1", false),
            entry(3, "Set P1 angle", false),
        ];
        let rows = build_rows(&entries, 3, false);
        assert_eq!(positions(&rows), vec![3, 2, 1, 0]);
        assert_eq!(rows[0].title, "Set P1 angle");
        assert!(rows.last().unwrap().detail.start());
    }

    #[test]
    fn exactly_one_row_is_current_and_undone_steps_are_marked() {
        let entries = [
            entry(1, "Add tier T", false),
            entry(2, "Add tier P1", true),
            entry(3, "Set P1 angle", true),
        ];
        let rows = build_rows(&entries, 1, false);
        assert_eq!(rows.iter().filter(|row| row.current).count(), 1);
        let current = rows.iter().find(|row| row.current).unwrap();
        assert_eq!(current.position, 1);
        assert_eq!(
            rows.iter()
                .filter(|row| row.detail.undone())
                .map(|row| row.position)
                .collect::<Vec<_>>(),
            vec![3, 2]
        );
        assert!(
            !rows.last().unwrap().current,
            "Start is not current at step 1"
        );
    }

    #[test]
    fn the_details_say_the_step_number_and_whether_it_was_undone() {
        let entries = [entry(1, "Add tier T", false), entry(2, "Add tier P1", true)];
        let rows = build_rows(&entries, 1, false);
        assert_eq!(rows[0].detail.text(), "Step 2, undone");
        assert_eq!(rows[1].detail.text(), "Step 1");
    }

    #[test]
    fn going_all_the_way_back_makes_start_current_and_every_step_undone() {
        let entries = [entry(1, "Add tier T", true), entry(2, "Add tier P1", true)];
        let rows = build_rows(&entries, 0, false);
        assert!(rows.last().unwrap().current);
        assert!(rows[..2].iter().all(|row| row.detail.undone() && !row.current));
    }

    #[test]
    fn an_empty_description_gets_a_plain_name() {
        let rows = build_rows(&[entry(1, "  ", false)], 1, false);
        assert_eq!(rows[0].title, "Change");
    }

    #[test]
    fn each_detail_has_its_sentence_and_its_flags() {
        for (detail, text, undone, start) in [
            (Detail::Step(3), "Step 3", false, false),
            (Detail::Undone(5), "Step 5, undone", true, false),
            (
                Detail::Start,
                "The design as it was opened or created",
                false,
                true,
            ),
            (
                Detail::OldestKept,
                "The oldest design the history still keeps",
                false,
                true,
            ),
        ] {
            assert_eq!(detail.text(), text);
            assert_eq!(detail.undone(), undone, "{text}");
            assert_eq!(detail.start(), start, "{text}");
        }
        let entries = [entry(1, "  ", false)];
        for (moved, last) in [(false, Detail::Start), (true, Detail::OldestKept)] {
            let rows = build_rows(&entries, 1, moved);
            assert_eq!(rows[0].title, "Change");
            assert_eq!(rows[1].detail, last, "{moved}");
        }
    }
}
