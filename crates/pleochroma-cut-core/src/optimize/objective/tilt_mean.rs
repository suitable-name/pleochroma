//! The tilt term of the objective: the weighted means over a finished tilt sweep.

use super::ObjectiveComponents;
use pleochroma::color::metrics::{AxisProfile, TILT_ANGLES_DEG};

/// The weight of the tilt `tilt_deg` degrees from table-up in the tilt term: `cos^2(t)`.
///
/// A view near edge-on is one nobody takes of a stone, so it counts for less than the face-up
/// view: 1 face-up, 0.75 at 30 degrees, 0.25 at 60, 0 edge-on. It is the weight GIA 1998 gives the
/// light returned at that angle.
pub(in crate::optimize) fn tilt_weight(tilt_deg: f32) -> f64 {
    let cosine = f64::from(tilt_deg).to_radians().cos();
    cosine * cosine
}

/// The three objective figures of a finished `Full` sweep: the mean over every tilt of every
/// axis, each tilt weighted by [`tilt_weight`].
///
/// The serial f64 sums add in `PROFILE_AZIMUTHS_DEG` order, whichever sweep produced the
/// profiles. A profile that was not measured (a stone with no geometry, C6) adds neither a value
/// nor a weight; with none measured the figures are zero.
pub(in crate::optimize) fn components_from_profiles(
    profiles: &[AxisProfile],
) -> ObjectiveComponents {
    let mut brilliance_sum = 0.0f64;
    let mut extinction_sum = 0.0f64;
    let mut windowing_sum = 0.0f64;
    let mut weights = 0.0f64;
    for profile in profiles.iter().filter(|profile| profile.measured) {
        for (i, &tilt) in TILT_ANGLES_DEG.iter().enumerate() {
            let weight = tilt_weight(tilt);
            brilliance_sum = weight.mul_add(f64::from(profile.brilliance[i]), brilliance_sum);
            extinction_sum = weight.mul_add(f64::from(profile.extinction[i]), extinction_sum);
            windowing_sum = weight.mul_add(f64::from(profile.windowing[i]), windowing_sum);
            weights += weight;
        }
    }
    // With no profile measured every sum is zero, whatever it is divided by.
    let weights = if weights > 0.0 { weights } else { 1.0 };
    ObjectiveComponents {
        windowing_pct: mean_pct(windowing_sum, weights),
        extinction_pct: mean_pct(extinction_sum, weights),
        tilt_brilliance_pct: mean_pct(brilliance_sum, weights),
    }
}

/// `sum / weights` narrowed to the `f32` the objective components hold.
fn mean_pct(sum: f64, weights: f64) -> f32 {
    pleochroma::cast::f64_to_f32(sum / weights)
}
