//! The sweep dialog's form: the default range, reading the three number fields, and the
//! time estimate and summary line shown before a run.

use super::{
    MAX_SWEEP_ANGLE_DEG, MIN_SWEEP_ANGLE_DEG, SweepError, SweepPlan, SweepRange,
    workers::{active_workers, tilt_threads_for},
};
use crate::{loading::eval_number, solve_policy::SolveCostEstimate};
use pleochroma_cut_core::{Design, design::snap_noise};

/// How far either side of the current angle the dialog's range starts out, degrees.
pub const DEFAULT_SWEEP_HALF_RANGE_DEG: f64 = crate::angle_range::DEFAULT_HALF_SPAN_DEG;

/// The step the dialog starts out with, degrees.
pub const DEFAULT_SWEEP_STEP_DEG: f64 = 0.5;

/// How far either side of the tier's angle the Two Tiers mode's grid starts out, degrees.
pub const HALF_RANGE_2D_DEG: f64 = 2.0;

/// The flattest end the Two Tiers mode's starting range reaches, degrees from flat.
pub const RANGE_FLOOR_2D_DEG: f64 = 0.5;

/// Seconds a row costs besides its solve: the fast score and the checks.
const ROW_BASE_SECONDS: f64 = 0.03;

/// Seconds a row's solve costs per facet plane of the design.
const SOLVE_SECONDS_PER_PLANE: f64 = 0.0004;

/// A design with tier targets solves several times over (a bootstrap and a bisection).
const TARGET_SOLVE_FACTOR: f64 = 4.0;

/// Reference seconds for one row's 721 tilt poses. The Linux optical-model-2 calibration
/// on 12-tier designs took a median 29.722664 s for rutile with the 16-thread tracer pool,
/// rounded to the nearest half second.
const TILT_ROW_SECONDS: f64 = 29.5;

/// Ratio to the reference when the tracer runs inline. The matching one-thread Linux run
/// took a median 252.032911 s. This also supplies a serial estimate on `wasm32`.
const SERIAL_TILT_FACTOR: f64 = 252.032_911 / TILT_ROW_SECONDS;

/// How much of the worker count turns into speed.
const PARALLEL_EFFICIENCY: f64 = 0.8;

/// The range the dialog starts with for a tier at `current_deg`, as `(from, to)`.
///
/// The shared default span ([`crate::angle_range::default_angle_span`]): five degrees
/// either side of the angle, kept between 0.5 and 89.5 degrees from flat, flattest first,
/// float noise snapped. Magnitudes are used, so a pavilion tier at `-41` gives `(36, 46)`:
/// the side of the girdle comes from the tier, not from the sign.
#[must_use]
pub fn default_range(current_deg: f64) -> (f64, f64) {
    crate::angle_range::default_angle_span(current_deg)
}

/// The range a tier starts with in the Two Tiers mode: two degrees either side of the tier's
/// angle in half-degree steps, as magnitudes, flattest first.
///
/// The ends stay between 0.5 and 89.5 degrees from flat and float noise is snapped, so a
/// pavilion tier at `-41` gives `39` to `43`: the side of the girdle comes from the tier, not
/// from the sign.
#[must_use]
pub fn default_range_2d(angle_deg: f64) -> SweepRange {
    let magnitude = angle_deg.abs();
    SweepRange {
        from_deg: snap_noise((magnitude - HALF_RANGE_2D_DEG).max(RANGE_FLOOR_2D_DEG)),
        to_deg: snap_noise((magnitude + HALF_RANGE_2D_DEG).min(MAX_SWEEP_ANGLE_DEG - 0.4)),
        step_deg: DEFAULT_SWEEP_STEP_DEG,
    }
}

/// The entry of `tiers` the Two Tiers form starts with for the Down Tier.
///
/// The first tier on the other side of the girdle from the tier at `across_choice`, else the
/// first other tier, else the across tier itself. `0` when `across_choice` is not an entry of
/// `tiers`.
#[must_use]
pub fn default_down_tier(design: &Design, tiers: &[usize], across_choice: usize) -> usize {
    let Some(&across_tier) = tiers.get(across_choice) else {
        return 0;
    };
    let below_girdle = |tier: usize| {
        design
            .tiers
            .get(tier)
            .map(|found| found.angle_deg.is_sign_negative())
    };
    let across_side = below_girdle(across_tier);
    let others = || {
        tiers
            .iter()
            .enumerate()
            .filter(move |&(_, &tier)| tier != across_tier)
    };
    others()
        .find(|&(_, &tier)| below_girdle(tier) != across_side)
        .or_else(|| others().next())
        .map_or(across_choice, |(index, _)| index)
}

/// Which entry of `tiers` the sweep form's tier list starts on: the tier selected in the tier
/// table when it can be swept, else the first offered tier.
#[must_use]
pub fn default_sweep_tier(tiers: &[usize], selected: Option<usize>) -> usize {
    selected
        .and_then(|tier| tiers.iter().position(|&offered| offered == tier))
        .unwrap_or(0)
}

/// An angle as the text of a number field: its magnitude, no trailing zeros, no float
/// noise.
#[must_use]
pub fn format_angle_input(angle_deg: f64) -> String {
    snap_noise(angle_deg.abs()).to_string()
}

/// A tier's angle after a Tune nudge of `delta_deg`: the angle's magnitude plus `delta_deg`,
/// degrees. A pavilion tier's stored angle keeps its minus sign, so it is the magnitude the
/// nudge moves.
///
/// # Errors
///
/// A sentence for the toast (the caller puts the tier's name in front) when the result falls
/// outside the sweep's 0.1 to 89.9 degrees from flat: the tier then stays where it is.
pub fn nudged_angle(angle_deg: f64, delta_deg: f64) -> Result<f64, String> {
    // A button's step arrives as a single precision number (0.1 reads 0.100000001): taken to
    // four decimals, so that the tier gets the angle the button names.
    let delta_deg = (delta_deg * 1e4).round() / 1e4;
    let wanted = angle_deg.abs() + delta_deg;
    if (MIN_SWEEP_ANGLE_DEG..=MAX_SWEEP_ANGLE_DEG).contains(&wanted) {
        Ok(wanted)
    } else {
        Err(format!(
            "cannot go to {wanted:.2}\u{b0}: a tier stays between {MIN_SWEEP_ANGLE_DEG} and \
             {MAX_SWEEP_ANGLE_DEG} degrees."
        ))
    }
}

/// Reads the three number fields of the dialog (each may be arithmetic: `41.5 - 3`).
///
/// The angles are read as typed. [`super::plan_sweep`] takes their magnitudes, so `40` and
/// `-40` mean the same for a pavilion tier and for a crown tier: the side of the girdle
/// comes from the tier.
///
/// # Errors
///
/// [`SweepError::BadNumber`] with a message naming the field (`From 'x' is not a
/// number.`).
pub fn parse_sweep_range(from: &str, to: &str, step: &str) -> Result<SweepRange, SweepError> {
    let read = |label: &str, text: &str| {
        eval_number(text, None).map_err(|error| SweepError::BadNumber(error.message(label, text)))
    };
    Ok(SweepRange {
        from_deg: read("From", from)?,
        to_deg: read("To", to)?,
        step_deg: read("Step", step)?,
    })
}

/// A rough guess of how long a sweep of `rows` angles takes, in seconds.
///
/// The solve depends on plane count and tier targets. Tilt cost depends on whether each
/// row runs the tracer inline or uses its pool. Active workers are credited at 80 percent
/// efficiency, with a floor of one worker and enough time for each wave of rows.
#[must_use]
pub fn estimate_seconds(
    rows: usize,
    tilt_average: bool,
    workers: usize,
    cost: SolveCostEstimate,
) -> f64 {
    let mut solve = SOLVE_SECONDS_PER_PLANE * cost.planes as f64;
    if cost.has_tier_targets {
        solve *= TARGET_SOLVE_FACTOR;
    }
    let workers = active_workers(rows, workers);
    let tilt = if !tilt_average {
        0.0
    } else if tilt_threads_for(workers) == Some(1) {
        TILT_ROW_SECONDS * SERIAL_TILT_FACTOR
    } else {
        TILT_ROW_SECONDS
    };
    let per_row = ROW_BASE_SECONDS + solve + tilt;
    let speedup = (workers as f64 * PARALLEL_EFFICIENCY).max(1.0);
    let waves = rows.div_ceil(workers) as f64;
    (rows as f64 / speedup).max(waves) * per_row
}

/// A duration for a sentence: "under a second", "about 12 seconds", "about 3 minutes".
#[must_use]
pub fn format_duration_estimate(seconds: f64) -> String {
    if seconds < 1.0 {
        return "under a second".to_owned();
    }
    if seconds < 90.0 {
        let rounded = if seconds < 10.0 {
            seconds.round()
        } else {
            (seconds / 5.0).round() * 5.0
        };
        let count = pleochroma::cast::f64_to_u64(rounded);
        return format!("about {count} second{}", if count == 1 { "" } else { "s" });
    }
    let minutes = pleochroma::cast::f64_to_u64((seconds / 60.0).round().max(2.0));
    format!("about {minutes} minutes")
}

/// The line under the form before a run: how many angles, over what range (magnitudes,
/// flattest first), and how long it takes (`duration` from [`format_duration_estimate`]).
#[must_use]
pub fn plan_summary(plan: &SweepPlan, duration: &str) -> String {
    let (Some(first), Some(last)) = (plan.angles.first(), plan.angles.last()) else {
        return String::new();
    };
    format!(
        "{} angles from {:.2} to {:.2} degrees. This takes {duration}.",
        plan.angles.len(),
        first.abs(),
        last.abs()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comma_in_the_sweep_range_says_what_to_type() {
        let error = parse_sweep_range("41,5 + 0.5", "45", "0.5").unwrap_err();
        assert!(matches!(
            error,
            SweepError::BadNumber(message)
                if message == "From '41,5 + 0.5' uses a comma as the decimal mark: type 41.5 + 0.5."
        ));
        let range = parse_sweep_range("41,5", "45", "0.5").unwrap();
        assert_eq!(range.from_deg, 41.5);
    }
}
