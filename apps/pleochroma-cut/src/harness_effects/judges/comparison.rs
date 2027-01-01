//! Whether the Compare window or the pane of the main window shows a finished comparison.

/// What the Compare window shows at one moment.
#[derive(Clone, Copy, Debug)]
pub struct ComparisonShown<'a> {
    pub figure_rows: usize,
    pub before_width: u32,
    pub after_width: u32,
    pub status: &'a str,
}

impl ComparisonShown<'_> {
    /// Why this is not a finished comparison; `None` when it is one.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let missing = if self.figure_rows == 0 {
            "no figure rows"
        } else if self.before_width == 0 {
            "no picture of the before side"
        } else if self.after_width == 0 {
            "no picture of the after side"
        } else {
            return None;
        };
        Some(format!("{missing} (status {:?})", self.status))
    }
}

/// What the comparison pane of the main window shows at one moment. A side it does not have
/// (no original to compare with, no candidate yet) needs no picture.
#[derive(Clone, Copy, Debug)]
pub struct PaneShown<'a> {
    pub is_open: bool,
    pub before_width: u32,
    pub before_unavailable: bool,
    pub after_width: u32,
    pub after_waiting: bool,
    pub status: &'a str,
}

impl PaneShown<'_> {
    /// Why the pane shows no result; `None` when it does.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let missing = if !self.is_open {
            "no comparison"
        } else if self.before_width == 0 && !self.before_unavailable {
            "no picture of the before side"
        } else if self.after_width == 0 && !self.after_waiting {
            "no picture of the after side"
        } else {
            return None;
        };
        Some(format!("{missing} (status {:?})", self.status))
    }
}

#[cfg(test)]
mod tests {
    use super::{ComparisonShown, PaneShown};

    #[test]
    fn a_pane_counts_only_with_a_picture_of_every_side_it_has() {
        let full = PaneShown {
            is_open: true,
            before_width: 8,
            before_unavailable: false,
            after_width: 8,
            after_waiting: false,
            status: "Solid",
        };
        let cases = [
            (full, None),
            (
                PaneShown {
                    after_width: 0,
                    after_waiting: true,
                    ..full
                },
                None,
            ),
            (
                PaneShown {
                    before_width: 0,
                    before_unavailable: true,
                    ..full
                },
                None,
            ),
            (
                PaneShown {
                    is_open: false,
                    ..full
                },
                Some("no comparison (status \"Solid\")"),
            ),
            (
                PaneShown {
                    before_width: 0,
                    ..full
                },
                Some("no picture of the before side (status \"Solid\")"),
            ),
            (
                PaneShown {
                    after_width: 0,
                    ..full
                },
                Some("no picture of the after side (status \"Solid\")"),
            ),
        ];
        for (shown, expected) in cases {
            assert_eq!(shown.problem().as_deref(), expected, "{shown:?}");
        }
    }

    /// One window and the sentence it gets.
    struct Case {
        shown: ComparisonShown<'static>,
        expected: Option<&'static str>,
    }

    const fn case(
        figure_rows: usize,
        before_width: u32,
        after_width: u32,
        status: &'static str,
        expected: Option<&'static str>,
    ) -> Case {
        Case {
            shown: ComparisonShown {
                figure_rows,
                before_width,
                after_width,
                status,
            },
            expected,
        }
    }

    #[test]
    fn a_comparison_counts_only_with_figures_and_both_pictures() {
        let refused = "The comparison could not be started. Open it again to retry.";
        let cases = [
            case(6, 640, 640, "Solid", None),
            case(1, 1, 1, "", None),
            case(0, 640, 640, "Solid", Some("no figure rows (status \"Solid\")")),
            case(
                6,
                0,
                640,
                "Solid",
                Some("no picture of the before side (status \"Solid\")"),
            ),
            case(
                6,
                640,
                0,
                "Solid",
                Some("no picture of the after side (status \"Solid\")"),
            ),
            case(
                0,
                0,
                0,
                refused,
                Some(
                    "no figure rows (status \"The comparison could not be started. Open it again \
                     to retry.\")",
                ),
            ),
        ];
        for Case { shown, expected } in cases {
            assert_eq!(shown.problem().as_deref(), expected, "{shown:?}");
        }
    }
}
