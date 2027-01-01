//! The seams of the Rough Color wizard for the tutorial video harness and the UI harness.
//!
//! They put the open wizard into a state its own buttons cannot reach, and hold synthetic photos of a known absorption, what the wizard's fit and its saved plan hold
//! afterwards (see `gui::rough_colour::wizard::harness_synth`), and the verdicts on both, so the
//! lesson and the two-zone scenario judge alike.

use super::verdicts::{acceptance_stored, fit_matches_input, fit_residual_bounded};
use std::path::PathBuf;

pub use crate::gui::rough_colour::wizard::fit_bound::{
    BLUE_ABSORBER, COLOR_TOLERANCE, GREEN_ABSORBER,
};
pub use crate::gui::rough_colour::wizard::harness_synth::{
    FitReading, REFERENCE_PATH_MM, Reading, Tint, compare_center, drag_selected_zone,
    end_zone_drag, fit_reading, paint_window, point_on_photo, read, show_isolated_step,
    stored_zone_rgb, synthesize_photos, zone_count,
};

/// The most whitened residual a fit of the synthetic photos may leave (a perfect fit has about 1).
pub const RESIDUAL_BOUND: f64 = 3.0;

/// How closely the stored zone colors must equal the accepted fit's: the stored text round-trips.
pub const STORED_TOLERANCE: f32 = 0.002;

/// How many times the planner asked for result rows; `None` before the planner window was
/// created.
#[must_use]
pub fn results_requests() -> Option<u64> {
    crate::gui::harness_results_requests()
}

/// Stores the seeded rough color on the saved plan `plan_id` and tells the planner, as the
/// wizard's Accept does.
///
/// # Errors
///
/// The database cannot be opened or a write fails.
pub fn accept_for(plan_id: i64) -> Result<(), String> {
    let path = super::database_path();
    crate::gui::harness_store_color_of(&path.to_string_lossy(), plan_id)?;
    crate::gui::harness_colour_stored();
    Ok(())
}

/// Puts the open rough color wizard in the state of a finished capture session.
///
/// That state is a stored rig, the mesh aligned to it, a stone photo and a white frame for the
/// first views, and an applied calibration, so every step of its strip can be opened while the
/// restored fit stays. `photos` is one `(stone photo, white frame)` pair per view, starting with
/// the first; at least two.
///
/// The Rough Color tutorial videos and UI harness use this staged capture to exercise the
/// wizard's own controls without a physical camera rig (see `gui::rough_colour::wizard::harness_prime`).
///
/// # Errors
///
/// The wizard is not open, the planner has no mesh rough, fewer than two pairs, or the calibration
/// cannot be built.
pub fn prime_rough_color_wizard(photos: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    crate::gui::rough_colour::wizard::harness_prime::prime(photos)
}

/// Adds a second rig, a copy of the picked one under `name`, to the open rough color wizard.
///
/// # Errors
///
/// The wizard is not open or has no rig picked.
pub fn add_rough_color_rig(name: &str) -> Result<(), String> {
    crate::gui::rough_colour::wizard::harness_prime::add_rig(name)
}

/// The absorption of each of `zones` zones (base first): all green, or, with `two_zone`, every
/// second zone blue.
#[must_use]
pub fn zone_tints(zones: usize, two_zone: bool) -> Vec<Tint> {
    (0..zones)
        .map(|zone| {
            if two_zone && zone % 2 == 1 {
                BLUE_ABSORBER
            } else {
                GREEN_ABSORBER
            }
        })
        .collect()
}

/// The verdict on a fit just made by Start Fit: a bounded residual, the colors of the photos, and
/// not yet accepted.
///
/// # Errors
///
/// What differs, as a sentence.
pub fn judge_fit(fit: &FitReading) -> Result<(), String> {
    fit_residual_bounded(fit.residual_rms, RESIDUAL_BOUND)?;
    fit_matches_input(&fit.known, &fit.fitted, COLOR_TOLERANCE)
        .map_err(|why| format!("Start Fit found other colors than the photos hold: {why}"))?;
    if fit.accepted {
        return Err("a new fit is shown as accepted before Accept was pressed".to_owned());
    }
    Ok(())
}

/// The verdict on Accept: the wizard reports the result accepted and the saved plan holds the
/// colors of the accepted fit.
///
/// # Errors
///
/// What differs, as a sentence.
pub fn judge_accept(
    wizard_accepted: bool,
    fit: &FitReading,
    stored: Option<Vec<[f32; 3]>>,
) -> Result<(), String> {
    acceptance_stored(
        wizard_accepted,
        stored.as_ref().map(Vec::len),
        fit.fitted.len(),
    )?;
    fit_matches_input(&fit.fitted, &stored.unwrap_or_default(), STORED_TOLERANCE)
        .map_err(|why| format!("the saved plan holds other colors than the accepted fit: {why}"))
}
