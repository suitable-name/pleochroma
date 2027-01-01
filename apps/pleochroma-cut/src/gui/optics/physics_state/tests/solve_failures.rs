use super::super::failure::{Failure, RefusedAction};
use super::*;
use crate::gui::optics::physics_solver::SolveFailure;
use pleochroma::optics::chromophore::solver::UnresolvedReason;

const REFUSED: &str = "The change was not applied: the recipe does not fit the color data.";
const NOT_CALCULATED: &str =
    "No recipe was found: the color of the candidates could not be calculated.";
const SHORT_PATH: &str = "No recipe was found: the equivalent path must be longer than 0 mm.";

/// A change that gives two end members more than a whole crystal, which does not resolve.
fn over_full_garnet(s: &mut PhysicsState, step: UndoStep) -> bool {
    s.change_recipe(step, RefusedAction::Edit, cat(), |recipe| {
        recipe.set_amount("almandine", 0.9);
        recipe.set_amount("spessartine", 0.9);
    })
}

#[test]
fn a_change_that_does_not_resolve_changes_nothing_and_leaves_a_note() {
    let mut s = state_for("garnet_pyralspite");
    assert!(s.add_item("almandine", cat()));
    let _ = s.take_prefill();
    let mode = s.mode.clone();
    let (undo, redo) = (s.history.can_undo(), s.history.can_redo());

    assert!(!over_full_garnet(&mut s, UndoStep::Whole));
    assert!(!over_full_garnet(&mut s, UndoStep::Drag));
    assert_eq!(s.mode, mode);
    assert_eq!((s.history.can_undo(), s.history.can_redo()), (undo, redo));
    assert!(s.drag_origin.is_none());
    assert_eq!(s.take_prefill(), None);
    assert_eq!(s.view(cat()).note_text, REFUSED);
}

#[test]
fn a_first_edit_without_a_recipe_starts_from_the_blank_one() {
    let mut s = state_without_recipe();
    assert!(s.view(cat()).note_text.contains("host"));
    let mut empty = cat().clone();
    empty.hosts.retain(|h| h.id != "corundum");
    s.set_strength(2.0, &empty);
    assert!(s.recipe().is_none());
    assert_eq!(s.view(cat()).note_text, REFUSED);

    assert!(s.add_item("Cr", cat()));
    let recipe = s.recipe().expect("the blank recipe with chromium");
    assert!(recipe.amount("Cr") > 0.0 && recipe.fermi.is_some());
    assert!(s.take_prefill().is_some());
    assert!(!s.history.can_undo(), "there was no recipe to go back to");
    assert_eq!(s.view(cat()).note_text, "");
}

#[test]
fn a_refused_edit_during_a_search_leaves_the_search_and_its_answer_alone() {
    let mut s = state_for("garnet_pyralspite");
    assert!(s.add_item("almandine", cat()));
    let job = s.pick([150, 40, 60], cat());
    assert!(!over_full_garnet(&mut s, UndoStep::Whole));
    assert!(s.solving);
    assert!(!job.cancel.load(Ordering::SeqCst));
    let solution = solve_now(&job.host, job.target_lab, job.reference_path_mm);
    assert!(s.finish_solve(job.generation, Ok(solution), cat()));
    let view = s.view(cat());
    assert_eq!(view.note_text, "");
    assert_ne!(view.match_text, "");

    assert!(!over_full_garnet(&mut s, UndoStep::Whole));
    assert_ne!(s.view(cat()).note_text, "");
    let mut other = ColorRecipe::new("garnet_pyralspite", cat().data_version);
    other.set_amount("Cr", 1.0);
    s.found = vec![other];
    assert!(s.choose_found(0, cat()));
    assert_eq!(s.view(cat()).note_text, "");
}

#[test]
fn a_lost_calculation_says_what_happened() {
    for (lost, sentence) in [
        (
            Lost::NotStarted("no threads left".into()),
            "The color could not be calculated: the worker thread could not be created (no threads left).",
        ),
        (
            Lost::Panicked,
            "The color could not be calculated: the work stopped because of an internal error.",
        ),
    ] {
        let mut s = ruby_state();
        assert!(s.add_item("Cr", cat()));
        let mode = s.mode.clone();
        let undo = s.history.can_undo();
        let job = s.pick([200, 30, 60], cat());
        assert!(s.finish_solve(job.generation, Err(SolveFailure::Lost(lost)), cat()));
        assert_eq!(s.view(cat()).note_text, sentence);
        assert!(!s.solving);
        assert_eq!(s.mode, mode);
        assert_eq!(s.history.can_undo(), undo);
    }
}

#[test]
fn current_failure_clears_the_solve_view_and_preserves_recipe_and_undo() {
    let mut state = ruby_state();
    let first = state.pick([200, 30, 60], cat());
    let solution = solve_now(&first.host, first.target_lab, first.reference_path_mm);
    assert!(state.finish_solve(first.generation, Ok(solution), cat()));
    assert_ne!(state.view(cat()).match_text, "");

    let mode_before = state.mode.clone();
    let undo_before = state.history.can_undo();
    let redo_before = state.history.can_redo();
    let next = state.pick([20, 20, 200], cat());
    assert!(state.stop_solve());
    assert!(state.finish_solve(
        next.generation,
        Err(PhysicsSolveError::InvalidReferencePath.into()),
        cat(),
    ));

    let view = state.view(cat());
    assert!(!view.solving);
    assert!(!view.can_stop);
    assert_eq!(view.progress_text, "");
    assert_eq!(view.found.len(), 0);
    assert_eq!(view.match_text, "");
    assert_eq!(view.target, Some([20, 20, 200]));
    assert_eq!(state.summary, None);
    assert_eq!(view.note_text, SHORT_PATH);
    assert_eq!(state.mode, mode_before);
    assert_eq!(state.history.can_undo(), undo_before);
    assert_eq!(state.history.can_redo(), redo_before);
    assert!(state.cancel.is_none());
    assert!(state.progress.is_none());
    assert!(!state.asks.stop_asked);

    state.set_path(5.0, cat());
    let edited = state.view(cat());
    assert!(!edited.note_text.contains("No recipe was found"));
    assert_eq!(edited.match_text, "");
}

#[test]
fn unresolved_alternative_prevents_the_solve_from_being_installed() {
    let mut state = ruby_state();
    let before = state.mode.clone();
    let job = state.pick([200, 30, 60], cat());
    let mut result = solve_now(&job.host, job.target_lab, job.reference_path_mm);
    result
        .alternatives
        .push(pleochroma::optics::chromophore::Alternative {
            recipe: ColorRecipe::new("missing-test-host", cat().data_version),
            achieved: result.achieved,
            delta_e: result.delta_e,
            delta_e_a: result.delta_e_a,
            reachable: result.reachable,
        });
    assert!(state.finish_solve(job.generation, Ok(result), cat()));
    assert_eq!(
        state.failure,
        Some(Failure::Search(SolveFailure::Solver(
            PhysicsSolveError::RecipeDidNotResolve
        )))
    );
    assert_eq!(state.mode, before);
    assert_eq!(state.found.len(), 0);
    assert_eq!(state.summary, None);
    assert!(!state.history.can_undo());
}

#[test]
fn an_unavailable_catalogue_host_leaves_the_old_recipe_bands_and_version_intact() {
    let mut state = ruby_state();
    assert!(state.add_item("Cr", cat()));
    let accepted = state.mode.clone();
    let accepted_json = state.mode_json();
    let undo = state.history.can_undo();
    let mut unavailable = cat().clone();
    unavailable.data_version = unavailable.data_version.wrapping_add(1);
    unavailable.hosts.retain(|host| host.id != state.host_id);
    state.update_data(&unavailable);
    assert_eq!(state.mode, accepted);
    assert_eq!(state.mode_json(), accepted_json);
    assert_eq!(state.failure, Some(Failure::Refused(RefusedAction::Update)));
    assert_eq!(state.history.can_undo(), undo);
    assert!(!state.solving);
}

/// The note names what the cutter did when a changed recipe does not resolve.
#[test]
fn a_refused_change_names_the_action() {
    let mut state = ruby_state();
    assert_eq!(
        state.view(cat()).note_text,
        "Pure host: add elements or pick a color."
    );
    assert!(state.add_item("Cr", cat()));
    let accepted = state.mode.clone();
    let mut unavailable = cat().clone();
    unavailable.hosts.retain(|host| host.id != state.host_id);

    state.update_data(&unavailable);
    assert_eq!(
        state.view(cat()).note_text,
        "The recipe was not updated: it does not fit the current color data."
    );
    assert!(!state.change_recipe(UndoStep::Whole, RefusedAction::Edit, &unavailable, |r| {
        r.set_strength(2.0);
    }));
    assert_eq!(state.view(cat()).note_text, REFUSED);
    let mut other = ColorRecipe::new("corundum", cat().data_version);
    other.set_amount("V", 300.0);
    state.found = vec![other];
    assert!(!state.choose_found(0, &unavailable));
    assert_eq!(
        state.view(cat()).note_text,
        "This recipe cannot be used: it does not fit the current color data."
    );
    assert_eq!(state.mode, accepted);

    let mut state = ruby_state();
    assert!(state.add_item("Cr", cat()));
    state.mode.last_recipe.as_mut().expect("a recipe").host = "no-such-host".to_owned();
    let kept = state.mode.clone();
    state.set_total_pos(0.5, cat());
    assert_eq!(
        state.view(cat()).note_text,
        "The total was not changed: the recipe does not fit the color data."
    );
    assert_eq!(state.mode, kept);
}

/// A stopped search and a failed one are told apart.
#[test]
fn the_end_of_a_search_is_told_as_what_it_was() {
    let out_of_budget = PhysicsSolveError::NoVerifiedRecipe {
        capped: true,
        reason: UnresolvedReason::BudgetExhausted,
    };
    for (stop, error, note) in [
        (
            true,
            out_of_budget,
            "The search was stopped before it found a recipe.",
        ),
        (true, PhysicsSolveError::InvalidReferencePath, SHORT_PATH),
        (
            false,
            out_of_budget,
            "No recipe was found within the Search Budget. Raise it and solve again.",
        ),
    ] {
        let mut state = ruby_state();
        let job = state.pick([200, 30, 60], cat());
        if stop {
            assert!(state.stop_solve());
        }
        assert!(state.finish_solve(job.generation, Err(error.into()), cat()));
        assert_eq!(state.view(cat()).note_text, note, "{stop} {error:?}");
    }
}

#[test]
fn failed_initial_fit_preserves_fantasy_color_and_can_be_retried() {
    let fantasy = [0.2, 1.0, 2.0];
    let mut state = PhysicsState::open("", fantasy, "Ruby", 0.0, cat(), 0);
    let initial = state.set_mode(true, None, cat()).expect("initial fit");
    assert!(state.recipe().is_none());
    let pending = ColorMode::from_json(&state.mode_json()).expect("fantasy fallback");
    assert_eq!(pending, ColorMode::fantasy(fantasy));
    assert!(state.take_prefill().is_none());

    assert!(state.finish_solve(
        initial.generation,
        Err(PhysicsSolveError::RecipeDidNotResolve.into()),
        cat(),
    ));
    let view = state.view(cat());
    assert!(view.active, "the Physics editor stays open for a retry");
    assert_eq!(view.note_text, NOT_CALCULATED);
    assert_eq!(view.match_text, "");
    assert!(!view.solving);
    assert!(!view.can_stop);
    assert!(!view.host.optics_locked);
    assert!(state.recipe().is_none());
    assert!(!state.history.can_undo());
    assert!(state.take_prefill().is_none());
    assert_eq!(ColorMode::from_json(&state.mode_json()), Some(pending));

    let next = state.pick([200, 30, 60], cat());
    assert_eq!(state.view(cat()).note_text, "");
    assert!(state.can_stop());
    assert!(!state.finish_solve(
        initial.generation,
        Err(PhysicsSolveError::UnknownHost.into()),
        cat()
    ));
    let solution = solve_now(&next.host, next.target_lab, next.reference_path_mm);
    assert!(state.finish_solve(next.generation, Ok(solution), cat()));
    assert!(state.recipe().is_some());
    assert!(!state.history.can_undo());
    assert_ne!(state.view(cat()).match_text, "");
}
