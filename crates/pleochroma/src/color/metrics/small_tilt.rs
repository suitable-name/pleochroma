//! The eight small-tilt poses (the four profile axes, tilted both ways) and their mean.
//!
//! The same poses are entries `90 - tilt` and `90 + tilt` of the full-axis tilt profile
//! ([`super::TILT_ANGLES_DEG`]) on each axis of [`super::PROFILE_AZIMUTHS_DEG`], so a reader
//! that has the whole profile can take the eight values from it and a reader that has only
//! the stone can evaluate exactly these poses. The RI range and the windowing Check use this
//! module and nothing else for a small tilt.

use super::PROFILE_AZIMUTHS_DEG;
use crate::observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus};

/// How many poses [`small_tilt_poses`] returns: two directions on each profile axis.
pub const SMALL_TILT_POSE_COUNT: usize = 8;

/// The eight small-tilt poses for a tilt of `tilt_deg` degrees, as `(positive azimuth, signed
/// tilt)` in the convention of [`super::TILT_ANGLES_DEG`].
///
/// For each azimuth of [`PROFILE_AZIMUTHS_DEG`] in order the pose at `-tilt_deg` comes first,
/// then the one at `+tilt_deg`. A pose is the same as the entry `90 + tilt` of the full-axis
/// profile on that axis, where `tilt` is the signed value. Use [`small_tilt_camera`] for the
/// camera that evaluates a pose.
#[must_use]
pub fn small_tilt_poses(tilt_deg: f32) -> [(f32, f32); SMALL_TILT_POSE_COUNT] {
    let mut poses = [(0.0f32, 0.0f32); SMALL_TILT_POSE_COUNT];
    for (axis, &azimuth) in PROFILE_AZIMUTHS_DEG.iter().enumerate() {
        poses[2 * axis] = (azimuth, -tilt_deg);
        poses[2 * axis + 1] = (azimuth, tilt_deg);
    }
    poses
}

/// The mean of the eight values of a small-tilt measurement, in the order of
/// [`small_tilt_poses`].
#[must_use]
pub fn small_tilt_mean(values: &[f32; SMALL_TILT_POSE_COUNT]) -> f32 {
    values.iter().sum::<f32>() / 8.0
}

/// Reduces the eight pose observations, preserving the intended denominator and the
/// valid count. Only complete coverage may be used for a windowing check.
#[must_use]
pub fn observe_small_tilt_mean(
    poses: &[Observation<f32>; SMALL_TILT_POSE_COUNT],
) -> Observation<f32> {
    let mut valid = 0_u8;
    let mut sum = 0.0;
    let mut reason = ObservationReason::NoSamples;
    for pose in poses {
        if let ObservationStatus::Failed(failure) = pose.coverage.status {
            reason = failure;
        }
        if let Some(value) = pose.measured_value() {
            if !value.is_finite() {
                reason = ObservationReason::NonFinite;
                continue;
            }
            valid += 1;
            sum += value;
        }
    }
    if valid == 0 {
        return Observation::unavailable(reason, SMALL_TILT_POSE_COUNT);
    }
    if !sum.is_finite() {
        return Observation::new(
            None,
            ObservationCoverage::new(
                ObservationStatus::Failed(ObservationReason::NonFinite),
                0,
                SMALL_TILT_POSE_COUNT,
            ),
        );
    }
    let valid_samples = usize::from(valid);
    let status = if valid_samples == SMALL_TILT_POSE_COUNT {
        ObservationStatus::Measured
    } else {
        ObservationStatus::Estimated(ObservationReason::PartialCoverage)
    };
    Observation::new(
        Some(sum / f32::from(valid)),
        ObservationCoverage::new(status, valid_samples, SMALL_TILT_POSE_COUNT),
    )
}

/// The camera `(yaw, pitch)` in radians for one pose of [`small_tilt_poses`].
///
/// It is the tilt-to-pose formula of the full-axis profile: the pitch is `90 - |tilt|` degrees,
/// and the yaw is the positive azimuth for a tilt of zero or more and the azimuth plus 180
/// degrees for a negative one. The result is bit-identical to the pose the profile sweep
/// evaluates for the same tilt.
///
/// The tilt is in `[-90, 90]` degrees (a larger magnitude is clamped, so the pitch never goes
/// below the horizon); a NaN tilt stays a NaN pitch.
#[must_use]
pub fn small_tilt_camera(positive_azimuth_deg: f32, tilt_deg: f32) -> (f32, f32) {
    let tilt_deg = tilt_deg.clamp(-90.0, 90.0);
    let yaw_deg = if tilt_deg < 0.0 {
        positive_azimuth_deg + 180.0
    } else {
        positive_azimuth_deg
    };
    (yaw_deg.to_radians(), (90.0 - tilt_deg.abs()).to_radians())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        color::metrics::{
            FinishedStone, StoneOutline, TILT_ANGLES_DEG, canonical_environment,
            evaluate_full_axis_profile_at_azimuth_finished_threaded,
            evaluate_gem_optical_metrics_finished,
        },
        geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
        optics::materials::GemMaterial,
    };

    /// Ten degrees is entry 80 (negative) and 100 (positive) of the 1 degree profile, per axis,
    /// in the order the axes are listed.
    #[test]
    fn ten_degrees_are_entries_80_and_100_of_the_profile() {
        let poses = small_tilt_poses(10.0);
        for (axis, &azimuth) in PROFILE_AZIMUTHS_DEG.iter().enumerate() {
            assert_eq!(poses[2 * axis], (azimuth, TILT_ANGLES_DEG[80]));
            assert_eq!(poses[2 * axis + 1], (azimuth, TILT_ANGLES_DEG[100]));
        }
    }

    /// The camera of each pose evaluates to the very figures the full-axis sweep stores at
    /// entries 80 and 100 of that axis.
    #[test]
    fn the_poses_measure_what_the_full_profile_holds() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let environment = canonical_environment();
        let poses = small_tilt_poses(10.0);
        // One stone, two axes and four poses: its outline is measured once.
        let outline = StoneOutline::measure(&planes);
        let stone =
            FinishedStone::polished(StoneGeometry::planes_only(&planes)).with_outline(&outline);
        for axis in [0usize, 3] {
            let azimuth = PROFILE_AZIMUTHS_DEG[axis];
            let (brilliance, extinction, windowing) =
                evaluate_full_axis_profile_at_azimuth_finished_threaded(
                    stone, &material, azimuth, None,
                );
            for (slot, entry) in [(0usize, 80usize), (1, 100)] {
                let (pose_azimuth, tilt) = poses[2 * axis + slot];
                let (yaw, pitch) = small_tilt_camera(pose_azimuth, tilt);
                let metrics = evaluate_gem_optical_metrics_finished(
                    stone,
                    &material,
                    yaw,
                    pitch,
                    environment,
                );
                assert_eq!(
                    metrics.brilliance_pct.to_bits(),
                    brilliance[entry].to_bits()
                );
                assert_eq!(
                    metrics.extinction_pct.to_bits(),
                    extinction[entry].to_bits()
                );
                assert_eq!(metrics.windowing_pct.to_bits(), windowing[entry].to_bits());
            }
        }
    }

    /// A tilt beyond 90 degrees is clamped to it (the pitch stops at the horizon), the yaw
    /// still follows the sign, and a NaN tilt stays a NaN pitch.
    #[test]
    fn a_tilt_beyond_ninety_degrees_stops_at_the_horizon() {
        assert_eq!(
            small_tilt_camera(45.0, 120.0),
            small_tilt_camera(45.0, 90.0)
        );
        assert_eq!(
            small_tilt_camera(45.0, -120.0),
            small_tilt_camera(45.0, -90.0)
        );
        assert_eq!(small_tilt_camera(45.0, 120.0).1.to_bits(), 0.0f32.to_bits());
        assert!(small_tilt_camera(45.0, f32::NAN).1.is_nan());
    }

    /// The mean is the plain mean of the eight values.
    #[test]
    fn the_mean_is_the_plain_mean() {
        let values = [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        assert!((small_tilt_mean(&values) - 4.5).abs() < 1e-6);
        assert_eq!(small_tilt_mean(&[7.0; 8]).to_bits(), 7.0f32.to_bits());
    }

    #[test]
    fn small_tilt_partial_zero_has_coverage_but_cannot_pass() {
        let missing = Observation::unavailable(ObservationReason::NoHits, 1);
        let zero = Observation::new(
            Some(0.0),
            ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
        );
        let mut poses = [zero; SMALL_TILT_POSE_COUNT];
        poses[2] = missing;
        let partial = observe_small_tilt_mean(&poses);
        assert_eq!(partial.value.map(f32::to_bits), Some(0.0_f32.to_bits()));
        assert_eq!(
            partial.coverage,
            ObservationCoverage::new(
                ObservationStatus::Estimated(ObservationReason::PartialCoverage),
                7,
                8,
            )
        );
        assert!(partial.measured_value().is_none());
        let complete = observe_small_tilt_mean(&[zero; SMALL_TILT_POSE_COUNT]);
        assert_eq!(
            complete.coverage,
            ObservationCoverage::new(ObservationStatus::Measured, 8, 8)
        );
        assert_eq!(
            complete.measured_value().map(f32::to_bits),
            Some(0.0_f32.to_bits())
        );
    }
}
