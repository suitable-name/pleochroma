//! Tests for the edits that keep a solve: finish-only edits, history jumps and geometry edits.

use super::*;

fn is_solved_now(state: &AppState) -> bool {
    state.solve.current_tiers(generation(state)).is_some()
}

#[test]
fn a_finish_edit_on_a_solved_design_keeps_it_solved() {
    let mut state = template_state();
    solve_now(&mut state);
    let tier_count = state.solve.last_tiers().expect("solved").len();
    let before = generation(&state);
    let revision = state.solve.revision();

    assert_eq!(
        crate::design_props::set_inclusion_haze(&mut state, 0.5),
        Ok(true)
    );
    assert_ne!(
        generation(&state),
        before,
        "the session still counts the edit"
    );
    assert!(is_solved_now(&state));
    assert_eq!(
        state
            .solve
            .current_tiers(generation(&state))
            .map(<[_]>::len),
        Some(tier_count)
    );
    assert_ne!(state.solve.revision(), revision, "the panel re-pushes");
    assert!(state.solve.current_planes(generation(&state)).is_some());
    assert!(tier_rows(&state).iter().all(|row| !row.is_stale));
    assert!(matches!(
        status_line(&state).kind,
        StatusKind::Solved | StatusKind::Problem
    ));
    assert_eq!(should_auto_solve(&state), None, "nothing to solve");
    assert!(begin_solve(&mut state).is_none());

    // A frosted girdle is a finish too, and a second edit rebases again.
    assert_eq!(
        crate::design_props::set_frosted_girdle(&mut state, true),
        Ok(true)
    );
    assert!(is_solved_now(&state));
}

#[test]
fn undo_and_redo_of_a_finish_edit_keep_the_solve() {
    let mut state = template_state();
    solve_now(&mut state);
    crate::design_props::set_inclusion_haze(&mut state, 0.5).expect("edit");
    assert!(is_solved_now(&state));

    undo(&mut state).expect("undo");
    assert!(is_solved_now(&state), "undoing a haze edit moves no mast");
    redo(&mut state).expect("redo");
    assert!(is_solved_now(&state), "redoing it neither");
    assert!(tier_rows(&state).iter().all(|row| !row.is_stale));
}

#[test]
fn a_history_jump_over_finish_steps_keeps_the_solve() {
    let mut state = template_state();
    let start = state.session.history_position();
    solve_now(&mut state);
    crate::design_props::set_inclusion_haze(&mut state, 0.5).expect("edit");
    crate::design_props::set_frosted_girdle(&mut state, true).expect("edit");
    let end = state.session.history_position();
    assert_eq!(end, start + 2);
    assert!(is_solved_now(&state));

    crate::history::jump_to(&mut state, start).expect("jump back");
    assert!(is_solved_now(&state), "two finish steps back");
    assert!(tier_rows(&state).iter().all(|row| !row.is_stale));
    crate::history::jump_to(&mut state, end).expect("jump forward");
    assert!(is_solved_now(&state), "two finish steps forward");
}

#[test]
fn a_history_jump_over_a_geometry_step_goes_stale() {
    let mut state = template_state();
    let start = state.session.history_position();
    solve_now(&mut state);
    set_angle_from_text(&mut state, CROWN, "35").expect("edit");
    crate::design_props::set_inclusion_haze(&mut state, 0.5).expect("edit");
    solve_now(&mut state);
    assert!(is_solved_now(&state));

    crate::history::jump_to(&mut state, start).expect("jump back");
    assert!(!is_solved_now(&state), "the angle step was crossed");
    solve_now(&mut state);
    crate::history::jump_to(&mut state, start + 2).expect("jump forward");
    assert!(!is_solved_now(&state));
}

#[test]
fn a_history_jump_on_a_stale_design_leaves_it_stale() {
    let mut state = template_state();
    let start = state.session.history_position();
    crate::design_props::set_inclusion_haze(&mut state, 0.5).expect("edit");
    crate::history::jump_to(&mut state, start).expect("jump");
    assert!(!is_solved_now(&state), "never solved, so nothing to keep");
}

#[test]
fn a_finish_edit_on_a_stale_design_leaves_it_stale() {
    let mut state = template_state();
    assert!(!is_solved_now(&state), "never solved");
    crate::design_props::set_inclusion_haze(&mut state, 0.5).expect("edit");
    assert!(!is_solved_now(&state));
    assert_eq!(status_line(&state).text, "Not solved since the last edit.");

    solve_now(&mut state);
    set_angle_from_text(&mut state, CROWN, "35").expect("edit");
    assert!(!is_solved_now(&state));
    crate::design_props::set_inclusion_haze(&mut state, 0.25).expect("edit");
    assert!(!is_solved_now(&state), "a stale solve is not revived");
    assert!(tier_rows(&state).iter().all(|row| row.is_stale));
}

#[test]
fn a_geometry_edit_still_goes_stale_and_so_does_its_undo() {
    let mut state = template_state();
    solve_now(&mut state);
    set_angle_from_text(&mut state, CROWN, "35").expect("edit");
    assert!(!is_solved_now(&state));
    solve_now(&mut state);
    undo(&mut state).expect("undo");
    assert!(!is_solved_now(&state), "undoing an angle moves a mast");
    solve_now(&mut state);
    redo(&mut state).expect("redo");
    assert!(!is_solved_now(&state));
}
