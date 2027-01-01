//! The carat texts of the planner: the typed carat, the Fit to Weight factor, the model's
//! carat text and the failure line.

#[cfg(test)]
mod tests;

use super::{
    inputs::{FIT_FAILED_PREFIX, parse_weighed},
    problem::FieldProblem,
};
use pleochroma_cut_core::yield_metrics::carat_weight;

/// Shown when Fit to Weight is pressed without a typed weight.
pub const NO_WEIGHING_MESSAGE: &str =
    "Type the weighed carat first, so there is a weight to scale the model to.";

/// Whether `text` is a typed weight rather than the carat the window wrote (`shown`).
#[must_use]
pub fn is_typed_text(shown: Option<&str>, text: &str) -> bool {
    !text.trim().is_empty() && shown != Some(text)
}

/// `text` when it is a typed weight, else empty.
#[must_use]
pub fn typed_of<'a>(shown: Option<&str>, text: &'a str) -> &'a str {
    if is_typed_text(shown, text) { text } else { "" }
}

/// The weighed carat typed into the carat field: `None` while the field holds the
/// model's own carat (or nothing). `shown` is the carat text the window wrote itself,
/// which is a display and not a weighing.
///
/// # Errors
///
/// Returns the problem of the `carat` field for a typed text that is not a positive number.
pub fn typed_carat(shown: Option<&str>, text: &str) -> Result<Option<f64>, FieldProblem> {
    parse_weighed(typed_of(shown, text))
}

/// The uniform scale that takes a model of `current` carat to `target` carat: the cube
/// root of their ratio. `None` when either figure is not positive, or when the scale is
/// within 0.01 % of 1 (nothing to fit).
#[must_use]
pub fn fit_factor(current: f64, target: f64) -> Option<f64> {
    if !(current > 0.0 && target > 0.0) {
        return None;
    }
    let factor = (target / current).cbrt();
    (factor.is_finite() && (factor - 1.0).abs() >= 1e-4).then_some(factor)
}

/// The carat text the window writes for a model of `volume_mm3` and `specific_gravity`.
#[must_use]
pub fn model_carat_text(volume_mm3: f64, specific_gravity: f64) -> String {
    format!("{:.2}", carat_weight(volume_mm3, specific_gravity))
}

/// The error-line text for a Fit to weight that could not scale the model, naming the
/// reason (a scaled rough over the size limit, a failed rebuild of a mesh).
#[must_use]
pub fn failure_text(reason: &str) -> String {
    format!("{FIT_FAILED_PREFIX} {reason}")
}
