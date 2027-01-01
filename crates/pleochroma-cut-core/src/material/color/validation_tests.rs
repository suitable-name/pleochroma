//! The validation of a [`ColorMode`]: non-finite numbers are a typed error on the way out
//! ([`ColorMode::try_to_json`]) and on the way in (the `try_` constructors).

use super::{ColorMode, ColorModeError};
use crate::material::test_fixtures::ruby;

/// A non-finite strength (or fantasy color) serializes as `null`, which
/// `from_json` refuses, so `try_to_json` is a typed error naming the field instead of a text
/// that cannot be read back; a finite payload still round trips.
#[test]
fn a_non_finite_payload_is_a_typed_error_naming_the_field() {
    let finite = ColorMode::physics(ruby(), [0.2, 0.3, 0.4]);
    let json = finite.try_to_json().expect("a finite payload serialises");
    assert_eq!(ColorMode::from_json(&json), Some(finite));

    for strength in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut recipe = ruby();
        recipe.strength = strength;
        let mode = ColorMode::physics(recipe, [0.2, 0.3, 0.4]);
        let raw = serde_json::to_string(&mode).expect("serde writes it");
        assert!(ColorMode::from_json(&raw).is_none(), "{strength}: {raw}");
        let error = ColorModeError::NonFinite {
            field: "last_recipe.strength",
        };
        assert_eq!(mode.try_to_json(), Err(error.clone()), "{strength}");
        assert!(error.to_string().contains("last_recipe.strength"));
    }
    let mode = ColorMode::fantasy([f32::NAN, 0.0, 0.0]);
    assert_eq!(
        mode.try_to_json(),
        Err(ColorModeError::NonFinite {
            field: "fantasy_rgb"
        })
    );
    let mut recipe = ruby();
    recipe.reference_path_mm = f32::INFINITY;
    assert_eq!(
        ColorMode::physics(recipe, [0.0; 3]).validate(),
        Err(ColorModeError::NonFinite {
            field: "last_recipe.reference_path_mm"
        })
    );
}

/// A payload read back from stored text builds the native DTO (the library row
/// still returns the typed error should it not, see `library_row::tests`), and the DTO of a non-finite payload is the typed error.
#[test]
fn a_stored_payload_builds_its_dto_and_a_non_finite_one_is_an_error() {
    use crate::native::try_color_recipe_dto;
    let stored = ColorMode::physics(ruby(), [0.2, 0.3, 0.4]);
    let text = stored.try_to_json().expect("serialises");
    let read = ColorMode::from_json(&text).expect("reads");
    assert!(try_color_recipe_dto(&read).is_ok());
    let mut recipe = ruby();
    recipe.strength = f64::NAN;
    assert_eq!(
        try_color_recipe_dto(&ColorMode::physics(recipe, [0.0; 3])).err(),
        Some(ColorModeError::NonFinite {
            field: "last_recipe.strength"
        })
    );
}

/// The validating constructors refuse NaN and infinity on the way in, and
/// `try_install_recipe` leaves the mode as it was.
#[test]
fn the_validating_constructors_refuse_non_finite_values() {
    assert!(ColorMode::try_fantasy([0.1, 0.2, 0.3]).is_ok());
    assert!(ColorMode::try_physics(ruby(), [0.1, 0.2, 0.3]).is_ok());
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(ColorMode::try_fantasy([0.0, bad, 0.0]).is_err());
        assert!(ColorMode::try_physics(ruby(), [bad, 0.0, 0.0]).is_err());
    }
    let mut recipe = ruby();
    recipe.strength = f64::NAN;
    assert_eq!(
        ColorMode::try_physics(recipe.clone(), [0.0; 3]),
        Err(ColorModeError::NonFinite {
            field: "last_recipe.strength"
        })
    );
    let mut mode = ColorMode::fantasy([0.4, 0.5, 0.6]);
    let before = mode.clone();
    assert!(mode.try_install_recipe(recipe).is_err());
    assert_eq!(mode, before, "a refused recipe changes nothing");
    assert!(mode.try_install_recipe(ruby()).is_ok());
    assert!(mode.is_physics());
}
