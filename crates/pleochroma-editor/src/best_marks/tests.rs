//! Best marks compare figures as the table shows them.

use super::best_in_column;

#[test]
fn one_rule_marks_the_best_at_the_shown_decimals() {
    let column = [Some(22.0), Some(24.96), Some(25.04)];
    assert_eq!(
        best_in_column(&column, true, 1),
        vec![false, true, true],
        "24.96 and 25.04 both read 25.0 at one decimal"
    );
    assert_eq!(
        best_in_column(&column, true, 2),
        vec![false, false, true],
        "at two decimals only 25.04 reads the best"
    );
    let same = [Some(24.96), Some(25.04), Some(25.01)];
    assert_eq!(
        best_in_column(&same, true, 1),
        vec![false, false, false],
        "shown values all equal mark none"
    );
    assert_eq!(
        best_in_column(&[Some(3.0), Some(5.0), Some(4.0)], false, 1),
        vec![true, false, false],
        "lower is better"
    );
    assert_eq!(
        best_in_column(&[Some(20.0), None, Some(25.04)], true, 1),
        vec![false, false, true],
        "an entry without the figure never wins"
    );
    assert_eq!(
        best_in_column(&[None, None], false, 1),
        vec![false, false],
        "an empty column marks none"
    );
}
