//! What an accepted pattern color leaves of the state.

use super::*;

/// A state opened over a stored ruby on a 6 mm stone.
fn opened_on_a_stored_ruby() -> PhysicsState {
    let json = stored_physics_mode([0.1, 0.2, 0.3])
        .try_to_json()
        .unwrap();
    PhysicsState::open(&json, [0.0; 3], "Ruby", 6.0, cat(), 0)
}

#[test]
fn a_taken_pattern_color_starts_a_new_history() {
    let mut s = opened_on_a_stored_ruby();
    s.view_fractions = false;
    s.search_evals = 5;
    s.search_max_items = 2;
    s.toggle_lock("Cr");
    s.set_strength(2.0, cat());
    s.release();
    assert!(s.undo(cat()));
    let generation = s.generation;

    s.take_pattern_color();

    assert!(!s.is_dirty());
    assert!(s.recipe().is_none());
    let edit = s.view(cat()).edit;
    assert!(!edit.can_undo && !edit.can_redo);
    assert!(s.locked.is_empty());
    assert!(s.target.is_none());
    assert_eq!(s.found, [] as [pleochroma::optics::chromophore::ColorRecipe; 0]);
    assert!(!s.solving);
    assert_eq!(s.mode, ColorMode::fantasy([0.0; 3]));
    assert_eq!(s.host_id, "corundum");
    assert_eq!(s.stone_width_mm, 6.0);
    assert!(!s.view_fractions);
    assert_eq!(s.search_evals, 5);
    assert_eq!(s.search_max_items, 2);
    assert!(s.generation > generation);

    // The first solve after it installs a recipe with nothing behind it.
    let job = s.set_mode(true, None, cat()).expect("an initial fit");
    let lab = ColorMode::fantasy([0.2, 2.8, 2.4]).fantasy_target_lab();
    let solution = solve_now(&job.host, lab, job.reference_path_mm);
    assert!(s.finish_solve(job.generation, Ok(solution), cat()));
    assert!(s.recipe().is_some());
    assert!(!s.redo(cat()));
}

#[test]
fn a_search_that_runs_when_a_pattern_is_accepted_ends() {
    let mut s = opened_on_a_stored_ruby();
    let job = s.pick([200, 30, 60], cat());

    s.take_pattern_color();

    assert!(job.cancel.load(Ordering::SeqCst));
    let solution = solve_now(&job.host, job.target_lab, job.reference_path_mm);
    assert!(!s.finish_solve(job.generation, Ok(solution), cat()));
    assert!(s.recipe().is_none());
}
