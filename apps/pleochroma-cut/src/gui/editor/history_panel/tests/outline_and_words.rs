//! When the tab's keyboard outline is told to go back to the current step, and the manual's
//! words for a row without a picture.

use super::*;
use pleochroma_cut_test_support::markdown::Page;

#[test]
fn every_change_of_the_current_design_counts_as_a_move() {
    let mut state = state_with_steps(History::MAX_UNDO_STEPS);
    let (mut panel, _model) = new_panel();
    assert!(panel.sync(&state, 72));
    assert_eq!(panel.moves, 1, "the first look counts one");
    let start = panel.moves;
    assert_eq!(panel.current_position, History::MAX_UNDO_STEPS);

    change(&mut state, 77.0);
    assert!(panel.sync(&state, 72));
    assert_eq!(panel.moves, start + 1);
    assert_eq!(panel.current_position, History::MAX_UNDO_STEPS);

    assert!(panel.sync(&state, 144));
    assert_eq!(panel.moves, start + 1, "only the picture size changed");

    state.undo().expect("undo must work");
    assert!(panel.sync(&state, 144));
    assert_eq!(panel.moves, start + 2);

    state.jump_to(10).expect("jump must work");
    assert!(panel.sync(&state, 144));
    assert_eq!(panel.moves, start + 3);

    state.undo().expect("undo must work");
    change(&mut state, 78.0);
    assert!(panel.sync(&state, 144));
    assert_eq!(panel.moves, start + 4);

    panel.moves = i32::MAX;
    change(&mut state, 79.0);
    assert!(panel.sync(&state, 144));
    assert_eq!(panel.moves, i32::MIN);
}

#[test]
fn chapter_18_names_every_word_a_row_can_show() {
    let page = Page::topic("18-history-and-variants#the-pictures");
    for text in [
        NoPicture::DoesNotSolve.text(),
        NoPicture::NotClosed.text(),
        NoPicture::Fault.text(),
        NoPicture::NotStarted.text(),
        DRAWING_TEXT,
    ] {
        assert!(page.contains(&format!("\"{text}\"")), "{text}: {page}");
    }
}
