//! What the windows, the Color Pattern zone, a waiting export and a closed dialog must show.

/// Why the windows of `(label, open)` were not all open: `None` when they all were.
#[must_use]
pub fn not_open(windows: &[(&str, bool)]) -> Option<String> {
    if windows.is_empty() {
        return Some("no window was opened".to_owned());
    }
    let missing = labels(windows, false);
    (!missing.is_empty()).then(|| format!("not open: {missing}"))
}

/// Which windows of `(label, open)` are still open after the main window closed.
#[must_use]
pub fn left_open(windows: &[(&str, bool)]) -> Option<String> {
    let left = labels(windows, true);
    (!left.is_empty()).then(|| format!("still open after the main window closed: {left}"))
}

/// The labels of the windows that are open (`true`) or shut (`false`), joined with commas.
fn labels(windows: &[(&str, bool)], open: bool) -> String {
    windows
        .iter()
        .filter(|(_, is_open)| *is_open == open)
        .map(|(label, _)| *label)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The color controls of the selected zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneColorShown {
    /// Whether the one-color notice is up.
    pub notice: bool,
    /// How many color tiles the zone shows.
    pub tiles: usize,
    /// Whether Undo is offered.
    pub can_undo: bool,
}

/// What is wrong with the zone; `converted` says whether it should have the two colors by now.
#[must_use]
pub fn convert_problem(converted: bool, seen: ZoneColorShown) -> Option<String> {
    let wanted = ZoneColorShown {
        notice: !converted,
        tiles: if converted { 2 } else { 1 },
        can_undo: converted,
    };
    (seen != wanted).then(|| format!("expected {wanted:?}, the window shows {seen:?}"))
}

/// An export after its question was answered and its held trace came back.
#[derive(Clone, Copy, Debug)]
pub struct WaitAnswered<'a> {
    /// Whether the answer lets the sheet be written.
    pub writes: bool,
    /// Whether the sheet is there.
    pub file: bool,
    /// Whether each delivery of the held trace was taken.
    pub kept: &'a [bool],
    /// Whether the export still waits.
    pub waiting: bool,
}

/// What is wrong with the end of the wait, `None` when it ended as the answer says.
#[must_use]
pub fn wait_answer_problem(seen: &WaitAnswered<'_>) -> Option<String> {
    let problem = if seen.waiting {
        "the export still waits after its answer".to_owned()
    } else if seen.file && !seen.writes {
        "the answer cancels the export, but the sheet was written".to_owned()
    } else if !seen.file && seen.writes {
        "the answer lets the sheet be written, but there is none".to_owned()
    } else if seen.kept != [false] {
        format!("the late trace settled the export again: {:?}", seen.kept)
    } else {
        return None;
    };
    Some(problem)
}

/// The keyboard around the closing of a dialog.
///
/// A field of it had the keyboard, the window's own scope has it afterwards, and Undo and Redo
/// reached the design.
#[derive(Clone, Copy, Debug)]
pub struct KeyboardReturn {
    /// Whether a field of the dialog had the keyboard.
    pub field_held: bool,
    /// Whether a control of the window had it after the dialog closed.
    pub home_after: bool,
    /// Whether Ctrl+Z undid the design and Ctrl+Y redid it.
    pub undo_redo: (bool, bool),
}

/// What is wrong with the way of the keyboard, `None` when it came back.
#[must_use]
pub fn keyboard_problem(seen: KeyboardReturn) -> Option<String> {
    let (undone, redone) = seen.undo_redo;
    let problem = if !seen.field_held {
        "no field of the dialog had the keyboard, so its closing proves nothing"
    } else if !seen.home_after {
        "the keyboard did not come back to the window"
    } else if !undone {
        "Ctrl+Z did not undo the design"
    } else if !redone {
        "Ctrl+Y did not redo the design"
    } else {
        return None;
    };
    Some(problem.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_window_has_to_be_open_before_and_closed_after() {
        assert_eq!(not_open(&[("Help", true), ("Paths", true)]), None);
        assert_eq!(
            not_open(&[("Help", true), ("Locate Inclusion", false), ("Camera Rig", false)]),
            Some("not open: Locate Inclusion, Camera Rig".to_owned())
        );
        assert_eq!(not_open(&[]), Some("no window was opened".to_owned()));
        assert_eq!(left_open(&[("Help", false), ("Paths", false)]), None);
        assert_eq!(
            left_open(&[("Help", false), ("Camera Rig", true)]),
            Some("still open after the main window closed: Camera Rig".to_owned())
        );
    }

    #[test]
    fn convert_counts_only_when_the_zone_changed_both_ways() {
        let shown = |notice, tiles, can_undo| ZoneColorShown {
            notice,
            tiles,
            can_undo,
        };
        assert_eq!(convert_problem(false, shown(true, 1, false)), None);
        let before = "expected ZoneColorShown { notice: true, tiles: 1, can_undo: false }";
        assert!(
            convert_problem(false, shown(false, 2, false))
                .is_some_and(|text| text.starts_with(before))
        );
        assert!(convert_problem(false, shown(true, 1, true)).is_some());
        assert_eq!(convert_problem(true, shown(false, 2, true)), None);
        let after = "expected ZoneColorShown { notice: false, tiles: 2, can_undo: true }";
        assert!(
            convert_problem(true, shown(true, 1, false))
                .is_some_and(|text| text.starts_with(after))
        );
        assert!(convert_problem(true, shown(false, 1, true)).is_some());
    }

    #[test]
    fn only_the_right_answer_writes_the_sheet_and_only_once() {
        struct Case {
            writes: bool,
            file: bool,
            kept: &'static [bool],
            waiting: bool,
            said: Option<&'static str>,
        }
        let case = |writes, file, kept, waiting, said| Case {
            writes,
            file,
            kept,
            waiting,
            said,
        };
        let cases = [
            case(false, false, &[false], false, None),
            case(true, true, &[false], false, None),
            case(
                false,
                true,
                &[false],
                false,
                Some("the answer cancels the export, but the sheet was written"),
            ),
            case(
                true,
                false,
                &[false],
                false,
                Some("the answer lets the sheet be written, but there is none"),
            ),
            case(
                false,
                false,
                &[true],
                false,
                Some("the late trace settled the export again: [true]"),
            ),
            case(
                false,
                false,
                &[],
                false,
                Some("the late trace settled the export again: []"),
            ),
            case(
                false,
                false,
                &[false],
                true,
                Some("the export still waits after its answer"),
            ),
        ];
        for case in cases {
            let seen = WaitAnswered {
                writes: case.writes,
                file: case.file,
                kept: case.kept,
                waiting: case.waiting,
            };
            assert_eq!(wait_answer_problem(&seen).as_deref(), case.said, "{seen:?}");
        }
    }

    #[test]
    fn a_closed_dialog_counts_only_when_its_field_had_the_keyboard() {
        let seen = |field_held, home_after, undo_redo| KeyboardReturn {
            field_held,
            home_after,
            undo_redo,
        };
        let cases = [
            (seen(true, true, (true, true)), None),
            (
                seen(false, true, (true, true)),
                Some("no field of the dialog had the keyboard, so its closing proves nothing"),
            ),
            (
                seen(true, false, (false, false)),
                Some("the keyboard did not come back to the window"),
            ),
            (
                seen(true, true, (false, true)),
                Some("Ctrl+Z did not undo the design"),
            ),
            (
                seen(true, true, (true, false)),
                Some("Ctrl+Y did not redo the design"),
            ),
        ];
        for (seen, said) in cases {
            assert_eq!(keyboard_problem(seen).as_deref(), said, "{seen:?}");
        }
    }
}
