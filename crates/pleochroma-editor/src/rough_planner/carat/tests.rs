use super::*;
use crate::rough_planner::{
    inputs::{MODEL_CHANGED_MESSAGE, is_input_message},
    texts::weight_check_lines,
};

#[test]
fn the_fit_factor_is_the_cube_root_of_the_carat_ratio() {
    let factor = fit_factor(3.40, 3.80).expect("a change");
    assert!((factor - (3.80f64 / 3.40).cbrt()).abs() < 1e-12, "{factor}");
    assert!(factor.powi(3).mul_add(3.40, -3.80).abs() < 1e-12);
    let shrink = fit_factor(10.0, 1.25).expect("a change");
    assert!((shrink - 0.5).abs() < 1e-12, "{shrink}");
}

#[test]
fn a_matching_or_impossible_weight_gives_no_factor() {
    assert_eq!(fit_factor(3.40, 3.40), None);
    assert_eq!(fit_factor(3.40, 3.40 * (1.0 + 2e-4)), None);
    assert_eq!(fit_factor(0.0, 3.40), None);
    assert_eq!(fit_factor(3.40, 0.0), None);
    assert_eq!(fit_factor(3.40, -1.0), None);
    assert_eq!(fit_factor(f64::NAN, 3.40), None);
}

/// The carat the window wrote itself is a display, not a weighing; "0.00" of a tiny rough
/// neither fails the weight check nor counts as typed.
#[test]
fn the_carat_the_window_wrote_is_not_a_typed_weight() {
    let tiny = model_carat_text(0.125, 2.65);
    assert_eq!(tiny, "0.00");
    assert!(!is_typed_text(Some(&tiny), &tiny));
    assert!(is_typed_text(Some(&tiny), "0.50"));
    let typed = typed_of(Some(&tiny), &tiny);
    assert_eq!(typed, "");
    assert_eq!(typed_carat(Some(&tiny), &tiny), Ok(None));
    assert_eq!(typed_carat(Some(&tiny), "0.50"), Ok(Some(0.5)));
    assert_eq!(parse_weighed(typed), Ok(None));
    assert_eq!(
        weight_check_lines(typed, "close".to_string(), 2),
        ("close".to_string(), 2)
    );
}

#[test]
fn a_refused_text_names_its_field() {
    let problem = typed_carat(None, "-1").unwrap_err();
    assert_eq!(problem.field, "carat");
    assert_eq!(
        String::from(problem.clone()),
        "Weighed carat must be greater than 0 ct."
    );
    assert_eq!(problem.message, "Weighed carat must be greater than 0 ct.");
}

#[test]
fn the_written_carat_has_two_decimals() {
    assert_eq!(model_carat_text(256.6, 2.65), "3.40");
    assert_eq!(model_carat_text(0.0, 2.65), "0.00");
}

#[test]
fn a_failed_fit_names_its_reason_on_the_error_line() {
    let text = failure_text("Dimensions must not exceed 2000 mm.");
    assert_eq!(
        text,
        "Fit to weight failed: Dimensions must not exceed 2000 mm."
    );
    assert!(is_input_message(&text));
    assert!(is_input_message(MODEL_CHANGED_MESSAGE));
    assert!(MODEL_CHANGED_MESSAGE.ends_with("Press Fit to weight again."));
}
