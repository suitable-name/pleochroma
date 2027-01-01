//! The tilt sweep: the full-axis profile of every [`PROFILE_AZIMUTHS_DEG`] axis, from
//! [`super::profile::evaluate_full_axis_profile_at_azimuth`].
//!
//! [`evaluate_all_axes_profiles_stepped`] is the same sweep with a progress and cancel hook
//! between the evaluations, for callers that report progress or cancel.
//!
//! Both sweeps of all axes also fill the extras of every axis ([`AxisExtras`]); a tilt window
//! and a sweep of one axis do not. [`tilt_to_window`] reads one number from a whole sweep.
//!
//! A sweep is rated under the standard, so it takes no lighting.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    finished::FinishedStone,
    pose_batch::{
        AxesSweep, AxisReadings, RATING_POSE, RatedPose, WorkerSpawnError, display_curves,
        sweep_axes_gated, sweep_axes_gated_with_extras, sweep_axes_with_extras, sweep_jobs,
    },
    profile::{PROFILE_AZIMUTHS_DEG, TILT_ANGLES_DEG},
    small_tilt::{
        SMALL_TILT_POSE_COUNT, observe_small_tilt_mean, small_tilt_camera, small_tilt_poses,
    },
};
#[cfg(test)]
use super::{pose_batch::UNSAMPLED, prepared::PreparedEval, profile::EVALUATIONS_PER_AXIS};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    observation::{
        Observation, ObservationCoverage, ObservationReason, ObservationStatus, ObservationValue,
    },
    optics::materials::GemMaterial,
};

/// One axis's three curves, each `TILT_ANGLES_DEG`-indexed (181 points, -90 to +90 degrees).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AxisProfile {
    /// Brilliance %.
    #[serde(with = "curve_181")]
    pub brilliance: [f32; 181],
    /// Extinction %.
    #[serde(with = "curve_181")]
    pub extinction: [f32; 181],
    /// Windowing %.
    #[serde(with = "curve_181")]
    pub windowing: [f32; 181],
    /// Whether every requested pose has complete measured coverage. When false, display values
    /// may include neutral placeholders. Filters must require complete measurement.
    pub measured: bool,
    /// The further curves of a sweep of all axes; `None` for a tilt window, a converted
    /// triple and a profile written without them.
    #[serde(default)]
    pub extras: Option<Box<AxisExtras>>,
}

impl From<([f32; 181], [f32; 181], [f32; 181])> for AxisProfile {
    /// A legacy profile built from three finite curves counts as measured.
    fn from((brilliance, extinction, windowing): ([f32; 181], [f32; 181], [f32; 181])) -> Self {
        Self {
            brilliance,
            extinction,
            windowing,
            measured: brilliance
                .iter()
                .chain(&extinction)
                .chain(&windowing)
                .copied()
                .all(f32::is_finite),
            extras: None,
        }
    }
}

/// Serde for the 181-point curves of [`AxisProfile`]: serde derives arrays only up to 32
/// elements, so a curve crosses as a sequence of its values.
mod curve_181 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

    pub fn serialize<S: Serializer>(curve: &[f32; 181], serializer: S) -> Result<S::Ok, S::Error> {
        curve.as_slice().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f32; 181], D::Error> {
        let values = Vec::<f32>::deserialize(deserializer)?;
        values
            .try_into()
            .map_err(|_| D::Error::custom("a tilt curve must hold 181 values"))
    }
}

/// Where a running sweep is, reported before each raytrace evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepProgress {
    /// The axis being swept, an index into [`PROFILE_AZIMUTHS_DEG`].
    pub axis: usize,
    /// Evaluations admitted so far. Parallel workers may still be tracing some of them.
    pub done: usize,
    /// Evaluations planned for this sweep, including the shared pole once.
    pub total: usize,
}

impl AxisProfile {
    fn from_readings(readings: &AxisReadings, max_tilt_deg: u16) -> Self {
        let [mut brilliance, mut extinction, mut windowing] = display_curves(readings);
        let mut measured = true;
        for (slot, &tilt) in TILT_ANGLES_DEG.iter().enumerate() {
            if tilt.abs() <= f32::from(max_tilt_deg) {
                measured &= readings[slot].coverage.is_measured();
            } else {
                brilliance[slot] = 0.0;
                extinction[slot] = 0.0;
                windowing[slot] = 0.0;
            }
        }
        Self {
            brilliance,
            extinction,
            windowing,
            measured,
            extras: None,
        }
    }

    /// The profiles of a sweep of all axes, with their extras.
    fn from_rated(axes: &[[RatedPose; 181]]) -> Vec<Self> {
        axes.iter()
            .map(|axis| {
                let readings: AxisReadings = axis.map(|pose| pose.reading);
                let mut profile = Self::from_readings(&readings, FULL_TILT_DEG);
                profile.extras = Some(Box::new(AxisExtras::from_poses(axis)));
                profile
            })
            .collect()
    }
}

/// Raytrace evaluations the whole sweep takes: the pole once, then the 180 other poses of each
/// of the four axes (721).
#[must_use]
pub const fn total_evaluations() -> usize {
    sweep_jobs(PROFILE_AZIMUTHS_DEG.len())
}

/// Sweeps every [`PROFILE_AZIMUTHS_DEG`] axis, each a full 181-point +-90 degree profile,
/// in axis order.
///
/// Axis 0 is swept too, rather than reusing the live render's own value: that one covers
/// only the positive half and cannot supply the negative half a full-axis sweep needs.
/// This takes 721 raytrace evaluations. Native builds use up to 16 threads, and `wasm32`
/// runs on the calling thread.
#[must_use]
pub fn evaluate_all_axes_profiles(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
) -> Vec<AxisProfile> {
    evaluate_all_axes_profiles_geom(StoneGeometry::planes_only(planes), material)
}

/// [`evaluate_all_axes_profiles`] for a stone with tools; bit-identical to it when
/// `geom.tools` is empty.
#[must_use]
pub fn evaluate_all_axes_profiles_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
) -> Vec<AxisProfile> {
    evaluate_all_axes_profiles_geom_threaded(geom, material, None)
}

/// [`evaluate_all_axes_profiles_geom`] with an explicit worker cap.
///
/// All 721 poses share one prepared stone. On native builds, `None` uses the machine's
/// parallelism (at most 16 threads). A caller that already parallelises across designs can
/// pass its share, with `Some(1)` running on the calling thread. On `wasm32` the sweep runs
/// inline. Each pose writes the curve slot it owns, so the curves are
/// bit-identical for any thread count, and the callers' serial f64 means over them are
/// untouched.
#[must_use]
pub fn evaluate_all_axes_profiles_geom_threaded(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
) -> Vec<AxisProfile> {
    evaluate_all_axes_profiles_finished_threaded(
        FinishedStone::polished(geom),
        material,
        max_threads,
    )
}

/// [`evaluate_all_axes_profiles_geom_threaded`] for a stone with facet finishes.
///
/// A frosted facet scatters light diffusely, so a frosted design's tilt curves differ from its
/// polished ones (see [`evaluate_full_axis_profile_at_azimuth_finished_threaded`]). Without a
/// frosted facet in `stone.finishes` this is the polished sweep, bit for bit.
///
/// [`evaluate_full_axis_profile_at_azimuth_finished_threaded`]: super::profile::evaluate_full_axis_profile_at_azimuth_finished_threaded
#[must_use]
pub fn evaluate_all_axes_profiles_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
) -> Vec<AxisProfile> {
    AxisProfile::from_rated(&sweep_axes_with_extras(
        stone,
        material,
        &PROFILE_AZIMUTHS_DEG,
        max_threads,
    ))
}

/// [`evaluate_all_axes_profiles`] with a hook before every evaluation.
///
/// `step` is called with the sweep's [`SweepProgress`] and can stop the sweep by
/// answering `false`, which returns `None`. When it never does, the curves are
/// bit-identical to [`evaluate_all_axes_profiles`]'s.
///
/// # Errors
///
/// Returns [`WorkerSpawnError`] when a worker thread cannot be spawned.
pub fn evaluate_all_axes_profiles_stepped(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<Vec<AxisProfile>>, WorkerSpawnError> {
    evaluate_all_axes_profiles_stepped_geom(StoneGeometry::planes_only(planes), material, step)
}

/// [`evaluate_all_axes_profiles_stepped`] for a stone with tools; bit-identical to it
/// when `geom.tools` is empty.
///
/// # Errors
///
/// Returns [`WorkerSpawnError`] when a worker thread cannot be spawned.
pub fn evaluate_all_axes_profiles_stepped_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<Vec<AxisProfile>>, WorkerSpawnError> {
    evaluate_all_axes_profiles_stepped_geom_threaded(geom, material, None, step)
}

/// [`evaluate_all_axes_profiles_stepped_geom`] with an explicit worker cap (see
/// [`evaluate_all_axes_profiles_geom_threaded`]).
///
/// `step` runs on the calling thread only, never concurrently, in evaluation order. On a
/// parallel run it is asked a few evaluations per worker ahead of the work, so a reported
/// `done` includes poses whose evaluation is still pending. The first `false` stops the
/// sweep before the next batch starts. Serial runs (`Some(1)`, `wasm32`) interleave ask and
/// evaluate exactly as the pre-parallel sweep did.
///
/// # Errors
///
/// Returns [`WorkerSpawnError`] when a worker thread cannot be spawned.
pub fn evaluate_all_axes_profiles_stepped_geom_threaded(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<Vec<AxisProfile>>, WorkerSpawnError> {
    evaluate_all_axes_profiles_stepped_finished_threaded(
        FinishedStone::polished(geom),
        material,
        max_threads,
        step,
    )
}

/// [`evaluate_all_axes_profiles_stepped_geom_threaded`] for a stone with facet finishes.
///
/// See [`evaluate_all_axes_profiles_finished_threaded`]. Without a frosted facet in
/// `stone.finishes` this is the polished stepped sweep, bit for bit.
///
/// # Errors
///
/// Returns [`WorkerSpawnError`] when a worker thread cannot be spawned.
pub fn evaluate_all_axes_profiles_stepped_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<Vec<AxisProfile>>, WorkerSpawnError> {
    evaluate_azimuths_profiles_stepped(stone, material, &PROFILE_AZIMUTHS_DEG, max_threads, step)
}

fn evaluate_azimuths_profiles_stepped(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    azimuths: &[f32],
    max_threads: Option<usize>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<Vec<AxisProfile>>, WorkerSpawnError> {
    let swept = sweep_axes_gated_with_extras(
        stone,
        material,
        azimuths,
        max_threads,
        &mut progress_gate(sweep_jobs(azimuths.len()), step),
    )?;
    Ok(swept.map(|axes| AxisProfile::from_rated(&axes)))
}

/// Calls `step` with the progress before each evaluation.
fn progress_gate(
    total: usize,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> impl FnMut(usize) -> bool {
    let mut done = 0;
    move |axis| {
        let go = step(SweepProgress { axis, done, total });
        done += 1;
        go
    }
}

fn observed_axes_stepped(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<AxesSweep>, WorkerSpawnError> {
    sweep_axes_gated(
        stone,
        material,
        &PROFILE_AZIMUTHS_DEG,
        max_threads,
        &mut progress_gate(total_evaluations(), step),
    )
}

/// The rating range of a Design Paths run, in degrees from table-up, when the run sets none.
///
/// This is a start value until the owner's calibration sessions.
pub const PATHS_TILT_RATING_DEFAULT_DEG: u16 = 30;

/// The index of table-up (tilt 0) in the 181-point curves.
const FULL_TILT_DEG_INDEX: usize = 90;

/// The largest tilt of the profile, in degrees: the range at which a window is the whole profile.
const FULL_TILT_DEG: u16 = 90;

/// The tilts, in degrees, at which [`small_tilt_windowing`] reads the windowing.
const SMALL_TILT_READ_DEG: [f32; 4] = [5.0, 10.0, 15.0, 20.0];

/// The tilt profile cut to the tilts within a range, on the four profile axes.
///
/// `axes` holds one [`AxisProfile`] per entry of [`PROFILE_AZIMUTHS_DEG`], each with its
/// 181-point curves indexed like [`TILT_ANGLES_DEG`]. Only the entries with
/// `|tilt| <= max_tilt_deg` are measured; the others are `0.0` and are never read by the
/// functions of this module. The table-up entry (index 90) is traced once and is the same value
/// on all four axes.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TiltWindow {
    /// The range in degrees from table-up, at most 90.
    pub max_tilt_deg: u16,
    /// The four axes, in the order of [`PROFILE_AZIMUTHS_DEG`].
    pub axes: Vec<AxisProfile>,
}

/// The mean brilliance, windowing and extinction over a tilt range, in percent.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TiltMeans {
    /// Mean brilliance %.
    pub brilliance: f32,
    /// Mean windowing %.
    pub windowing: f32,
    /// Mean extinction %.
    pub extinction: f32,
}

impl ObservationValue for TiltMeans {
    fn is_finite(&self) -> bool {
        [self.brilliance, self.windowing, self.extinction].is_finite()
    }
}

/// The poses of a window and the `(axis, entry)` slot of each pose but the first.
type WindowPoses = (Vec<(f32, f32)>, Vec<(usize, usize)>);

/// The distinct poses of a window of `max_tilt_deg` (below 90) and where each lands.
///
/// The first pose is the shared table-up pole, the rating's own pose. Then, per axis in order,
/// the tilts `-1` to `-max` and `1` to `max` (a pair per degree). Every other camera comes
/// from [`small_tilt_camera`], the tilt-to-pose formula of the whole profile. The slots are
/// `(axis, entry)` for every pose but the first.
fn window_poses(max_tilt_deg: u16) -> WindowPoses {
    let reach = usize::from(max_tilt_deg);
    let mut poses = Vec::with_capacity(1 + 2 * reach * PROFILE_AZIMUTHS_DEG.len());
    let mut slots = Vec::with_capacity(2 * reach * PROFILE_AZIMUTHS_DEG.len());
    poses.push(RATING_POSE);
    for (axis, &azimuth) in PROFILE_AZIMUTHS_DEG.iter().enumerate() {
        for degrees in 1..=reach {
            let tilt = degrees as f32;
            poses.push(small_tilt_camera(azimuth, -tilt));
            slots.push((axis, FULL_TILT_DEG_INDEX - degrees));
            poses.push(small_tilt_camera(azimuth, tilt));
            slots.push((axis, FULL_TILT_DEG_INDEX + degrees));
        }
    }
    (poses, slots)
}

/// Traces the tilt profile up to `max_tilt_deg` degrees from table-up, both ways, on all axes.
///
/// Every entry is the very pose of entry `90 +- tilt` of
/// [`evaluate_all_axes_profiles_finished_threaded`], so a value is the same number whichever
/// function traced it, entry 90 (table-up) of every axis included: both trace the rating's own
/// pose once and write it to all four axes. At 30 degrees that is 244 entries from 241 poses.
/// From 90 degrees up it is the whole profile. `max_threads` is as in the whole-profile
/// function. `cancel` is read between small batches of poses (and before each batch of the
/// whole profile); `None` is returned only when it was set.
#[must_use]
pub fn evaluate_tilt_window_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
    max_tilt_deg: u16,
    cancel: &AtomicBool,
) -> Option<TiltWindow> {
    evaluate_tilt_window_observed(stone, material, max_threads, max_tilt_deg, cancel)
        .ok()
        .map(ObservedTiltWindow::into_display)
}

/// A tilt window with one observation and ray denominator per pose.
pub struct ObservedTiltWindow {
    max_tilt_deg: u16,
    axes: Vec<AxisReadings>,
}

impl ObservedTiltWindow {
    /// Returns one pose's brilliance, extinction and windowing in that order.
    /// Slots outside the requested window are marked unavailable.
    #[must_use]
    pub fn pose(&self, axis: usize, slot: usize) -> Option<Observation<[f32; 3]>> {
        self.axes.get(axis)?.get(slot).copied()
    }

    /// Reduces the measured entries inside the requested tilt range.
    /// Returns an estimate for partial coverage and an unavailable empty aggregate.
    #[must_use]
    pub fn means_within(&self, max_tilt_deg: u16) -> Observation<TiltMeans> {
        if max_tilt_deg > self.max_tilt_deg {
            return Observation::unavailable(ObservationReason::NotRequested, 0);
        }
        reduce_tilt(self.axes.len(), f32::from(max_tilt_deg), |axis, slot| {
            self.axes[axis][slot]
        })
    }

    /// Windowing observations at 5, 10, 15 and 20 degrees, with eight poses per angle.
    #[must_use]
    pub fn small_tilt_windowing(&self) -> [Observation<f32>; 4] {
        SMALL_TILT_READ_DEG.map(|tilt| {
            if tilt > f32::from(self.max_tilt_deg) {
                return Observation::unavailable(
                    ObservationReason::NotRequested,
                    SMALL_TILT_POSE_COUNT,
                );
            }
            observe_small_tilt_mean(&small_tilt_readings(tilt, |axis, slot| {
                self.pose(axis, slot).map_or_else(
                    || Observation::unavailable(ObservationReason::NoSamples, 1),
                    |reading| {
                        Observation::new(reading.value.map(|values| values[2]), reading.coverage)
                    },
                )
            }))
        })
    }

    /// Converts the observed window into legacy display curves. Each axis is marked measured
    /// only when every requested pose on it has complete coverage.
    #[must_use]
    pub fn into_display(self) -> TiltWindow {
        let axes = self
            .axes
            .iter()
            .map(|axis| AxisProfile::from_readings(axis, self.max_tilt_deg))
            .collect();
        TiltWindow {
            max_tilt_deg: self.max_tilt_deg,
            axes,
        }
    }
}

/// Traces the requested tilt window with the status of each pose preserved.
///
/// # Errors
///
/// Returns cancelled coverage if the caller set `cancel`. Cancelled windows publish no poses.
pub fn evaluate_tilt_window_observed(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
    max_tilt_deg: u16,
    cancel: &AtomicBool,
) -> Result<ObservedTiltWindow, ObservationCoverage> {
    evaluate_tilt_window_observed_while(stone, material, max_threads, max_tilt_deg, &|| {
        cancel.load(Ordering::Relaxed)
    })
}

/// Traces the same tilt window while checking the caller's cancellation predicate.
///
/// # Errors
///
/// Returns cancelled coverage with no poses when stopped, or failed coverage when
/// the sweep could not start.
pub fn evaluate_tilt_window_observed_while(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
    max_tilt_deg: u16,
    cancelled: &dyn Fn() -> bool,
) -> Result<ObservedTiltWindow, ObservationCoverage> {
    families::tilt_window(stone, material, max_threads, max_tilt_deg, cancelled)
}

fn reduce_tilt(
    axes: usize,
    max_tilt_deg: f32,
    reading: impl Fn(usize, usize) -> Observation<[f32; 3]>,
) -> Observation<TiltMeans> {
    let mut sums = [0.0_f64; 3];
    let mut valid = 0_u32;
    let mut expected = 0_u32;
    let mut reason = ObservationReason::NoSamples;
    for axis in 0..axes {
        for (slot, tilt) in TILT_ANGLES_DEG.iter().enumerate() {
            if tilt.abs() > max_tilt_deg {
                continue;
            }
            expected += 1;
            let reading = reading(axis, slot);
            if let ObservationStatus::Failed(failure) = reading.coverage.status {
                reason = failure;
            }
            if let Some(values) = reading.measured_value() {
                if !values.into_iter().all(f32::is_finite) {
                    reason = ObservationReason::NonFinite;
                    continue;
                }
                valid += 1;
                for (sum, value) in sums.iter_mut().zip(values) {
                    *sum += f64::from(value);
                }
            }
        }
    }
    if valid == 0 {
        return Observation::unavailable(reason, expected as usize);
    }
    let [brilliance, extinction, windowing] =
        sums.map(|sum| crate::cast::f64_to_f32(sum / f64::from(valid)));
    let status = if valid == expected {
        ObservationStatus::Measured
    } else {
        ObservationStatus::Estimated(ObservationReason::PartialCoverage)
    };
    Observation::new(
        Some(TiltMeans {
            brilliance,
            windowing,
            extinction,
        }),
        ObservationCoverage::new(status, valid as usize, expected as usize),
    )
}

/// Reduces legacy axes that are marked measured, with exact finite-sample and expected counts.
#[must_use]
pub fn observe_tilt_window_means(window: &TiltWindow, max_tilt_deg: u16) -> Observation<TiltMeans> {
    let axes = &window.axes;
    let axis_count = PROFILE_AZIMUTHS_DEG.len();
    let expected = axis_count * (2 * usize::from(max_tilt_deg.min(FULL_TILT_DEG)) + 1);
    if window.max_tilt_deg > FULL_TILT_DEG || axes.len() > axis_count {
        return Observation::new(
            None,
            ObservationCoverage::new(
                ObservationStatus::Failed(ObservationReason::InvalidInput),
                0,
                expected,
            ),
        );
    }
    if max_tilt_deg > window.max_tilt_deg {
        return Observation::unavailable(ObservationReason::NotRequested, expected);
    }
    reduce_tilt(axis_count, f32::from(max_tilt_deg), |axis_index, slot| {
        let Some(measured) = axes.get(axis_index).filter(|axis| axis.measured) else {
            return Observation::unavailable(ObservationReason::NoSamples, 1);
        };
        Observation::new(
            Some([
                measured.brilliance[slot],
                measured.extinction[slot],
                measured.windowing[slot],
            ]),
            ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
        )
    })
}

/// The mean brilliance, windowing and extinction over the whole window.
///
/// The numeric compatibility API uses NaN for incomplete coverage. Use
/// [`observe_tilt_window_means`] to read the status and the sample counts.
#[must_use]
pub fn tilt_window_means(window: &TiltWindow) -> TiltMeans {
    tilt_window_means_within(window, window.max_tilt_deg).unwrap_or(TiltMeans {
        brilliance: f32::NAN,
        windowing: f32::NAN,
        extinction: f32::NAN,
    })
}

/// The mean over the requested range when the full set of observations is available.
#[must_use]
pub fn tilt_window_means_within(window: &TiltWindow, max_tilt_deg: u16) -> Option<TiltMeans> {
    let observed = observe_tilt_window_means(window, max_tilt_deg);
    observed.measured_value()
}

/// The windowing at 5, 10, 15 and 20 degrees of tilt, read from the window.
///
/// Each value is [`small_tilt_mean`] of the eight [`small_tilt_poses`] of that tilt, taken from
/// the entries that hold those poses. `None` when the window does not provide complete
/// measured coverage for all four tilts.
#[must_use]
pub fn small_tilt_windowing(window: &TiltWindow) -> Option<[f32; 4]> {
    if !(20..=FULL_TILT_DEG).contains(&window.max_tilt_deg)
        || window.axes.len() != PROFILE_AZIMUTHS_DEG.len()
    {
        return None;
    }
    let mut means = [0.0; 4];
    for (mean, &tilt) in means.iter_mut().zip(&SMALL_TILT_READ_DEG) {
        let readings = small_tilt_readings(tilt, |axis, slot| {
            let axis = &window.axes[axis];
            if !axis.measured {
                return Observation::unavailable(ObservationReason::NoSamples, 1);
            }
            Observation::new(
                Some(axis.windowing[slot]),
                ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
            )
        });
        *mean = observe_small_tilt_mean(&readings).measured_value()?;
    }
    Some(means)
}

fn small_tilt_readings(
    tilt: f32,
    reading: impl Fn(usize, usize) -> Observation<f32>,
) -> [Observation<f32>; SMALL_TILT_POSE_COUNT] {
    let poses = small_tilt_poses(tilt);
    std::array::from_fn(|pose| {
        TILT_ANGLES_DEG
            .iter()
            .position(|&slot| slot == poses[pose].1)
            .map_or_else(
                || Observation::unavailable(ObservationReason::NotRequested, 1),
                |slot| reading(pose / 2, slot),
            )
    })
}

mod extras;
mod families;
mod subset;
mod window_onset;

pub use extras::{AxisExtras, NO_EXTRA_READING};
pub(in crate::color::metrics) use families::{axis_readings, axis_readings_stepped};
pub use subset::{TiltAxisSelectionError, evaluate_selected_axes_profiles_stepped_finished_threaded};
pub use window_onset::{TiltToWindow, WINDOW_ONSET_PCT, tilt_to_window};

#[cfg(test)]
mod status_tests;

#[cfg(test)]
mod tests;
