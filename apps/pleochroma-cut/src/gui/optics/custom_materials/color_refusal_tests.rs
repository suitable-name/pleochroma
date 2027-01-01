//! A color mode that cannot be stored (a number that is not finite) is refused on save, from the
//! dialog's state and not from text, with a message that names the field.

use super::save_color;
use crate::gui::optics::physics_state::{PhysicsState, refresh};
use pleochroma::optics::chromophore::{ChromophoreCatalogue, ColorRecipe};
use pleochroma_cut_core::material::{ColorMode, ColorModeError};
use std::sync::{Arc, Mutex};

fn ruby_json() -> String {
    let cat = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", cat.data_version);
    recipe.set_amount("Cr", 0.3);
    refresh(&mut recipe, cat).expect("the ruby resolves");
    ColorMode::physics(recipe, [0.1, 0.2, 0.3])
        .try_to_json()
        .expect("a finite ruby serializes")
}

/// The dialog state over a stored ruby, with its strength changed to `strength`.
fn state_with_strength(strength: f64) -> PhysicsState {
    let mut state = PhysicsState::open(
        &ruby_json(),
        [0.1, 0.2, 0.3],
        "Ruby",
        0.0,
        ChromophoreCatalogue::global(),
        0,
    );
    state
        .mode
        .last_recipe
        .as_mut()
        .expect("the stored recipe is open")
        .strength = strength;
    state
}

/// The state refuses the mode with the typed error; the view carries the sentence in its own
/// field and the text it falls back to is not an error text.
#[test]
fn a_non_finite_mode_is_refused_by_the_dialog_state_naming_the_field() {
    let state = state_with_strength(f64::NAN);
    assert_eq!(
        state.try_mode_json(),
        Err(ColorModeError::NonFinite {
            field: "last_recipe.strength"
        })
    );
    let view = state.view(ChromophoreCatalogue::global());
    let sentence = view.mode_error.expect("the view says why");
    assert!(sentence.contains("last_recipe.strength"), "{sentence}");
    assert!(sentence.contains("cannot be saved"), "{sentence}");
    assert_eq!(
        state.mode_json(),
        ruby_json(),
        "the opened text is untouched"
    );
}

/// The view's own field follows the state through its cache: a strength that turns finite again
/// clears the sentence, and one that turns non-finite sets it, on the same state and the same
/// catalogue.
#[test]
fn the_views_mode_error_follows_the_mode_through_the_cache() {
    let catalogue = ChromophoreCatalogue::global();
    let mut state = state_with_strength(f64::NAN);
    assert!(state.view(catalogue).mode_error.is_some());
    state.mode.last_recipe.as_mut().expect("a recipe").strength = 2.0;
    assert_eq!(state.view(catalogue).mode_error, None);
    state.mode.last_recipe.as_mut().expect("a recipe").strength = f64::INFINITY;
    let sentence = state.view(catalogue).mode_error.expect("refused again");
    assert!(sentence.contains("last_recipe.strength"), "{sentence}");
}

/// A finite mode has no error and a changed strength is saved as the mode's own JSON.
#[test]
fn a_finite_mode_has_no_error() {
    let state = state_with_strength(2.0);
    assert_eq!(state.view(ChromophoreCatalogue::global()).mode_error, None);
    assert_eq!(Ok(state.mode_json()), state.mode.try_to_json());
}

/// The save handler's check asks the state: the refusal names the field; a finite state passes.
#[test]
fn the_save_check_refuses_from_the_state_and_names_the_field() {
    let bad = Arc::new(Mutex::new(state_with_strength(f64::INFINITY)));
    let message = save_color(&bad).expect_err("the save is refused");
    assert!(message.contains("last_recipe.strength"), "{message}");
    assert!(message.contains("cannot be saved"), "{message}");

    let good = Arc::new(Mutex::new(state_with_strength(2.0)));
    let expected = good.lock().unwrap().try_mode_json().expect("a finite mode");
    assert_eq!(save_color(&good), Ok(expected));
}

#[test]
fn save_refuses_the_pending_recipe_without_consuming_the_previous_color() {
    let mut state = state_with_strength(2.0);
    let before = state.mode_json();
    let catalogue = ChromophoreCatalogue::global();
    let job = state.pick([150, 40, 90], catalogue);
    let state = Arc::new(Mutex::new(state));
    let error = save_color(&state).unwrap_err();
    assert!(error.contains("Wait for the color calculation"), "{error}");
    assert_eq!(state.lock().unwrap().mode_json(), before);
    assert!(state.lock().unwrap().finish_solve(
        job.generation,
        Err(pleochroma::optics::chromophore::PhysicsSolveError::Cancelled.into()),
        catalogue,
    ));
    assert_eq!(save_color(&state).unwrap(), before);
}
