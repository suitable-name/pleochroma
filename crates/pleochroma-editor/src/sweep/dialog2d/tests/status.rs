//! What the Two Tiers mode keeps as its status line, and why a selected pair cannot be used.

use super::*;

#[test]
fn each_mode_keeps_its_status_line_when_its_results_are_cleared() {
    let mut state = TwoTierDialog::new();
    assert_eq!(state.status, "");
    state.status = "Done: 3 angles, 2 valid.".to_owned();
    state.clear_results();
    assert_eq!(state.status, "Done: 3 angles, 2 valid.");
    state.reset();
    assert_eq!(state.status, "");
}

#[test]
fn a_pair_that_cannot_be_used_says_why() {
    const CURRENT: &str = "The design already has this pair. Select another one.";
    const NO_STONE: &str = "This pair gives no stone. Select another one.";
    let check = |state: &TwoTierDialog, expected: &str| {
        assert_eq!(use_refusal(state), expected);
        assert_eq!(
            use_refusal(state).is_empty(),
            state.pick().is_some(),
            "{expected}"
        );
    };
    check(&TwoTierDialog::new(), "Run a sweep first.");
    let mut state = two_tier();
    check(&state, "Select an angle pair first, on the map.");
    for col in 0..3 {
        for row in 0..2 {
            assert!(state.select(col, row));
            assert_eq!(
                use_refusal(&state).is_empty(),
                state.pick().is_some(),
                "{col} {row}"
            );
        }
    }
    assert!(state.select(1, 1));
    check(&state, CURRENT);
    assert!(state.select(0, 0));
    check(&state, NO_STONE);
    assert!(state.select(2, 0));
    check(&state, "");
    if let Some(outcome) = &mut state.outcome {
        for cell in &mut outcome.cells {
            if (cell.col, cell.row) == (2, 0) {
                cell.angle_a = 90.0;
            }
        }
    }
    check(&state, NO_STONE);

    let mut state = two_tier();
    assert!(state.select(2, 0));
    state.mark_applied(2, 0, ResultBasis::of(&session()));
    check(&state, CURRENT);
}
