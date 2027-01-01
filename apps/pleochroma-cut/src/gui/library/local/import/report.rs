//! What one pick of the Import surface has done so far, over all its runs.

use super::pipeline::Conflicts;
use pleochroma_editor::material_reference::text::count_text;
use std::{borrow::Cow, collections::HashSet};

mod summary;

pub(super) use summary::{elsewhere_sentence, name_preview, waiting_sentence};

/// The sentence about the places a scan could not look at, with a leading space. It counts
/// them and names the first few of `places`.
#[must_use]
pub(super) fn unread_sentence(places: &[String]) -> String {
    format!(
        " The folder could not be read completely: {} ({}).",
        count_text(places.len(), "place is missing", "places are missing"),
        name_preview(places, "; ")
    )
}

#[cfg(test)]
thread_local! {
    /// How often [`IdList::push`] asked its set, on this thread.
    static LOOKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Entry ids in the order they came, each once.
#[derive(Clone, Debug, Default)]
pub(super) struct IdList {
    order: Vec<i64>,
    seen: HashSet<i64>,
}

impl IdList {
    /// Adds `id` at the end; `false` when the list holds it already.
    pub(super) fn push(&mut self, id: i64) -> bool {
        #[cfg(test)]
        LOOKS.with(|looks| looks.set(looks.get() + 1));
        let new = self.seen.insert(id);
        if new {
            self.order.push(id);
        }
        new
    }

    /// The ids in the order they came.
    #[must_use]
    pub(super) fn as_slice(&self) -> &[i64] {
        &self.order
    }

    /// Whether the list holds `id`.
    #[must_use]
    pub(super) fn contains(&self, id: i64) -> bool {
        self.seen.contains(&id)
    }
}

/// What a pick has done so far, over all its runs.
#[derive(Clone, Debug, Default)]
pub(super) struct PickReport {
    imported: IdList,
    unchanged_ids: IdList,
    /// The files that could not be read, parsed or saved, with the reason.
    pub(super) failed: Vec<String>,
    /// The files that replaced the row of their own design.
    pub(super) updated: Vec<String>,
    /// The files stored under a numbered name.
    pub(super) renamed: Vec<String>,
    /// Converter and provenance notes.
    pub(super) notes: Vec<String>,
    /// Schedules left out because another schedule of the same design stands for it.
    pub(super) left_out: Vec<String>,
    /// Design files beside a schedule that are not design files.
    pub(super) invalid: Vec<String>,
    /// Places the scan could not read.
    pub(super) unread: Vec<String>,
    /// The files a cancelled run did not import.
    pub(super) not_reached: usize,
}

impl PickReport {
    /// Notes a file that was written as the design `id`.
    pub(super) fn record_written(&mut self, id: i64) {
        self.imported.push(id);
    }

    /// Notes a file whose design `id` the library held already.
    pub(super) fn record_unchanged(&mut self, id: i64) {
        self.unchanged_ids.push(id);
    }

    /// Whether a file of this pick stands for the row `id`: it was written or found unchanged.
    #[must_use]
    pub(super) fn claims(&self, id: i64) -> bool {
        self.imported.contains(id) || self.unchanged_ids.contains(id)
    }

    /// The cutter declined to import the files of `conflicts`: each one failed with its reason.
    pub(super) fn decline(&mut self, conflicts: &Conflicts) {
        for (file, change) in conflicts.plan.files.iter().zip(&conflicts.changes) {
            let reason = change
                .strip_prefix(file.name.as_str())
                .and_then(|rest| rest.strip_prefix(": "))
                .unwrap_or(change);
            self.failed.push(format!(
                "{} (its designs in the library changed: {reason})",
                file.name
            ));
        }
    }

    /// Whether at least one file or place failed. A summary that starts with "Imported" must
    /// not read as a success then.
    #[must_use]
    pub(super) const fn has_failures(&self) -> bool {
        !self.failed.is_empty() || !self.unread.is_empty() || !self.invalid.is_empty()
    }

    /// Whether a file updated the row of its design or was stored under a numbered name.
    #[must_use]
    pub(super) const fn had_collision(&self) -> bool {
        !self.updated.is_empty() || !self.renamed.is_empty()
    }

    /// Whether there are converter notes or left out schedules to read.
    #[must_use]
    pub(super) const fn had_notes(&self) -> bool {
        !self.notes.is_empty() || !self.left_out.is_empty()
    }

    /// Whether the pick was cancelled before its last file.
    #[must_use]
    pub(super) const fn was_cancelled(&self) -> bool {
        self.not_reached > 0
    }

    /// Whether an earlier run left anything to report.
    pub(super) fn has_content(&self) -> bool {
        !self.imported.as_slice().is_empty()
            || !self.unchanged_ids.as_slice().is_empty()
            || self.has_failures()
            || self.had_collision()
            || self.had_notes()
            || self.was_cancelled()
    }

    /// Whether the dialog stays open: there is something the cutter has to read.
    #[must_use]
    pub(super) fn needs_reading(&self) -> bool {
        self.has_failures()
            || self.had_collision()
            || self.had_notes()
            || self.was_cancelled()
            || self.imported.as_slice().is_empty()
    }

    /// The designs the pick wrote.
    #[must_use]
    pub(super) fn imported_ids(&self) -> &[i64] {
        self.imported.as_slice()
    }

    /// The designs the library held already and no run of the pick wrote.
    #[must_use]
    pub(super) fn unchanged_ids(&self) -> Vec<i64> {
        self.unchanged_ids
            .as_slice()
            .iter()
            .copied()
            .filter(|&id| !self.imported.contains(id))
            .collect()
    }

    /// The designs the list shows after a run: the imported ones; when none arrived, those the
    /// library already held, so a cutter who picks a known file still sees where it is.
    #[must_use]
    pub(super) fn shown_ids(&self) -> Cow<'_, [i64]> {
        if self.imported_ids().is_empty() {
            Cow::Owned(self.unchanged_ids())
        } else {
            Cow::Borrowed(self.imported_ids())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{IdList, LOOKS, PickReport, unread_sentence};

    #[test]
    fn the_missing_places_are_counted_and_capped() {
        let places = |count: usize| (0..count).map(|n| format!("p{n}")).collect::<Vec<_>>();
        let start = " The folder could not be read completely: ";
        for (count, rest) in [
            (1, "1 place is missing (p0)."),
            (2, "2 places are missing (p0; p1)."),
            (
                10,
                "10 places are missing (p0; p1; p2; p3; p4; p5; p6; p7; and 2 more).",
            ),
        ] {
            assert_eq!(unread_sentence(&places(count)), format!("{start}{rest}"));
        }
        let mut report = PickReport::default();
        report.record_written(1);
        report.unread = places(10);
        let said = report.summary();
        assert!(said.contains(&unread_sentence(&places(10))), "{said}");
    }

    /// A report with the designs `imported` and `unchanged`.
    fn run(report: &mut PickReport, imported: &[i64], unchanged: &[i64]) {
        for &id in imported {
            report.record_written(id);
        }
        for &id in unchanged {
            report.record_unchanged(id);
        }
    }

    #[test]
    fn a_report_needs_reading_for_each_kind_of_entry() {
        type Change = fn(&mut PickReport);
        fn one() -> String {
            "x".to_owned()
        }
        let rows: [(&str, Change, bool, bool); 11] = [
            ("nothing", |_| {}, false, false),
            ("failed", |r| r.failed.push(one()), true, true),
            ("unread", |r| r.unread.push(one()), true, true),
            ("invalid", |r| r.invalid.push(one()), true, true),
            ("updated", |r| r.updated.push(one()), true, false),
            ("renamed", |r| r.renamed.push(one()), true, false),
            ("notes", |r| r.notes.push(one()), true, false),
            ("left out", |r| r.left_out.push(one()), true, false),
            ("not reached", |r| r.not_reached = 2, true, false),
            ("three others", |r| run(r, &[], &[2, 3, 4]), false, false),
            ("no id", |r| *r = PickReport::default(), true, false),
        ];
        for (label, change, reading, failures) in rows {
            let mut report = PickReport::default();
            report.record_written(1);
            change(&mut report);
            assert_eq!(report.needs_reading(), reading, "{label}");
            assert_eq!(report.has_failures(), failures, "{label}");
            let said = report.summary();
            report.log(std::path::Path::new("folder"));
            assert_eq!(report.summary(), said, "{label}");
        }
        let mut unchanged = PickReport::default();
        unchanged.record_unchanged(1);
        assert!(unchanged.needs_reading());
        assert!(!unchanged.has_failures());
    }

    /// The report `change` makes of an empty one.
    fn report(change: impl FnOnce(&mut PickReport)) -> PickReport {
        let mut report = PickReport::default();
        change(&mut report);
        report
    }

    fn texts(values: &[&str]) -> Vec<String> {
        values.iter().map(|&value| value.to_owned()).collect()
    }

    const RENAMED: &str = "round.asc as round (2).asc";

    /// The rows of the counted designs and files, each with its whole summary.
    fn counted_rows() -> Vec<(PickReport, &'static str)> {
        vec![
            (report(|_| {}), "No design was imported."),
            (report(|r| run(r, &[1], &[])), "Imported 1 design."),
            (report(|r| run(r, &[1, 2, 3], &[])), "Imported 3 designs."),
            (
                report(|r| {
                    run(r, &[1], &[]);
                    r.updated = texts(&["a.asc"]);
                }),
                "Imported 1 design. 1 design was updated (a.asc).",
            ),
            (
                report(|r| {
                    run(r, &[1, 2], &[]);
                    r.updated = texts(&["a.asc", "b.asc"]);
                }),
                "Imported 2 designs. 2 designs were updated (a.asc, b.asc).",
            ),
            (
                report(|r| run(r, &[], &[1])),
                "No design was imported. 1 design was already in the library.",
            ),
            (
                report(|r| (1..=497).for_each(|id| r.record_unchanged(id))),
                "No design was imported. 497 designs were already in the library.",
            ),
            (
                report(|r| {
                    run(r, &[1], &[]);
                    r.renamed = texts(&[RENAMED]);
                }),
                "Imported 1 design. 1 file shares a name with a different design and was stored \
                 under a numbered name (round.asc as round (2).asc).",
            ),
            (
                report(|r| {
                    run(r, &[1], &[]);
                    r.renamed = texts(&[RENAMED, "a.asc as a (2).asc"]);
                }),
                "Imported 1 design. 2 files share a name with a different design and were stored \
                 under a numbered name (round.asc as round (2).asc, a.asc as a (2).asc).",
            ),
            (
                report(|r| r.failed = texts(&["bad.asc (parse error: x)"])),
                "No design was imported. 1 file was not imported (bad.asc (parse error: x)).",
            ),
            (
                report(|r| r.failed = texts(&["a (x)", "b (y)"])),
                "No design was imported. 2 files were not imported (a (x); b (y)).",
            ),
        ]
    }

    /// The rows of the lists behind the counts, and one report that holds everything.
    fn listed_rows() -> Vec<(PickReport, &'static str)> {
        let many: Vec<String> = (0..300).map(|n| format!("f{n}")).collect();
        vec![
            (
                report(|r| r.notes = texts(&["n1", "n2"])),
                "No design was imported. Notes: n1 | n2.",
            ),
            (
                report(|r| r.left_out = texts(&["l1", "l2"])),
                "No design was imported. Left out: l1 | l2.",
            ),
            (
                report(|r| r.invalid = texts(&["a.psdd beside a.asc"])),
                "No design was imported. 1 design file is not valid and was not attached \
                 (a.psdd beside a.asc).",
            ),
            (
                report(|r| r.invalid = texts(&["a", "b"])),
                "No design was imported. 2 design files are not valid and were not attached \
                 (a; b).",
            ),
            (
                report(|r| r.unread = texts(&["p"])),
                "No design was imported. The folder could not be read completely: 1 place is \
                 missing (p).",
            ),
            (
                report(|r| r.unread = texts(&["p", "q"])),
                "No design was imported. The folder could not be read completely: 2 places are \
                 missing (p; q).",
            ),
            (
                report(|r| r.failed = many),
                "No design was imported. 300 files were not imported (f0; f1; f2; f3; f4; f5; \
                 f6; f7; and 292 more).",
            ),
            (
                report(|r| {
                    run(r, &[1], &[2]);
                    r.updated = texts(&["a.asc"]);
                    r.renamed = texts(&[RENAMED]);
                    r.failed = texts(&["bad.asc (parse error: x)"]);
                    r.notes = texts(&["n1"]);
                    r.left_out = texts(&["l1"]);
                    r.invalid = texts(&["a.psdd beside a.asc"]);
                    r.unread = texts(&["p"]);
                    r.not_reached = 1;
                }),
                "Imported 1 design. 1 design was updated (a.asc). 1 design was already in the \
                 library. 1 file shares a name with a different design and was stored under a \
                 numbered name (round.asc as round (2).asc). 1 file was not imported (bad.asc \
                 (parse error: x)). Notes: n1. Left out: l1. 1 design file is not valid and was \
                 not attached (a.psdd beside a.asc). The folder could not be read completely: 1 \
                 place is missing (p). Cancelled: 1 file was not imported.",
            ),
        ]
    }

    #[test]
    fn the_summary_counts_and_names_in_whole_sentences() {
        for (report, expected) in counted_rows().into_iter().chain(listed_rows()) {
            assert_eq!(report.summary(), expected);
            for old in ["(s)", "catalog", "entry", "row", "  "] {
                assert!(!expected.contains(old), "{old}: {expected}");
            }
        }
    }

    #[test]
    fn ids_are_kept_once_in_the_order_they_came() {
        let mut list = IdList::default();
        let added = [3, 5, 5, 7, 3].map(|id| list.push(id));
        assert_eq!(added, [true, true, false, true, false]);
        assert_eq!(list.as_slice(), [3, 5, 7]);
        assert!(list.contains(5));
        assert!(!list.contains(4));

        let mut empty = IdList::default();
        assert_eq!(empty.as_slice(), [] as [i64; 0]);
        assert!(empty.push(i64::MIN));
    }

    #[test]
    fn an_id_that_was_unchanged_and_is_written_later_counts_as_imported() {
        let mut report = PickReport::default();
        run(&mut report, &[], &[5, 6]);
        run(&mut report, &[5], &[]);
        assert_eq!(report.unchanged_ids(), [6]);
        assert_eq!(report.imported_ids(), [5]);
        assert_eq!(*report.shown_ids(), [5]);

        let mut known = PickReport::default();
        run(&mut known, &[], &[6]);
        assert_eq!(*known.shown_ids(), [6]);
    }

    #[test]
    fn the_list_shows_what_arrived_or_else_what_was_there() {
        let mut report = PickReport::default();
        assert_eq!(*report.shown_ids(), [] as [i64; 0]);
        run(&mut report, &[], &[7]);
        assert_eq!(*report.shown_ids(), [7]);
        run(&mut report, &[3, 5], &[]);
        assert_eq!(*report.shown_ids(), [3, 5]);
    }

    #[test]
    fn a_hundred_thousand_ids_need_one_look_each() {
        LOOKS.with(|looks| looks.set(0));
        let mut list = IdList::default();
        for _ in 0..2 {
            for id in 0..100_000 {
                list.push(id);
            }
        }
        assert_eq!(list.as_slice().len(), 100_000);
        assert_eq!(LOOKS.with(std::cell::Cell::get), 200_000);
    }
}
