//! The keys of the chart and the table: where each step moves the selection.

use super::*;

#[test]
fn a_key_takes_the_readout_from_the_pointer() {
    let mut dialog = dialog_with(three_rows(), false);
    assert!(dialog.select(1));
    dialog.hover_at(Some(0.5));
    assert!(dialog.step_selection(RowStep::Next));
    assert_eq!(dialog.selected, Some(2));
    assert_eq!(dialog.hover, None);
    let text = readout(&dialog);
    assert!(text.starts_with("Selected: 42.00\u{b0}"), "{text}");

    // At the last row only the hover can still go.
    dialog.hover_at(Some(0.0));
    assert!(dialog.step_selection(RowStep::Next));
    assert_eq!(dialog.selected, Some(2));
    assert_eq!(dialog.hover, None);
    assert!(!dialog.step_selection(RowStep::Next));
}

/// The selected row before a key, and for each key whether it moved and the row after it.
type KeyRow = (Option<usize>, [(bool, usize); 4]);

#[test]
fn the_keys_stop_at_the_ends_and_start_at_the_first_row() {
    let steps = [
        RowStep::Previous,
        RowStep::Next,
        RowStep::First,
        RowStep::Last,
    ];
    let table: [KeyRow; 4] = [
        (None, [(true, 0), (true, 0), (true, 0), (true, 2)]),
        (Some(0), [(false, 0), (true, 1), (false, 0), (true, 2)]),
        (Some(1), [(true, 0), (true, 2), (true, 0), (true, 2)]),
        (Some(2), [(true, 1), (false, 2), (true, 0), (false, 2)]),
    ];
    for (start, expected) in table {
        for (step, (changed, row)) in steps.into_iter().zip(expected) {
            let mut dialog = dialog_with(three_rows(), false);
            dialog.selected = start;
            assert_eq!(dialog.step_selection(step), changed, "{start:?} {step:?}");
            assert_eq!(dialog.selected, Some(row), "{start:?} {step:?}");
        }
    }

    let mut empty = SweepDialog::new();
    for step in steps {
        assert!(!empty.step_selection(step), "{step:?}");
        assert_eq!(empty.selected, None);
    }

    let mut single = dialog_with(three_rows().into_iter().take(1).collect(), false);
    assert!(single.select(0));
    assert!(!single.step_selection(RowStep::Previous));
    assert!(!single.step_selection(RowStep::Next));
}

#[test]
fn a_step_has_a_number_for_each_front_end() {
    let codes: Vec<Option<RowStep>> = (-1..=4).map(RowStep::from_code).collect();
    assert_eq!(
        codes,
        [
            None,
            Some(RowStep::Previous),
            Some(RowStep::Next),
            Some(RowStep::First),
            Some(RowStep::Last),
            None,
        ]
    );
}
