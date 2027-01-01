//! The one-axis and window families of the tilt sweep.

use super::{
    super::{
        finished::FinishedStone,
        pose_batch::{
            AxisReadings, UNSAMPLED, WorkerSpawnError, resolve_threads, run_poses, sweep_axes,
            sweep_axes_gated,
        },
        prepared::PreparedEval,
        profile::{EVALUATIONS_PER_AXIS, PROFILE_AZIMUTHS_DEG},
    },
    FULL_TILT_DEG, FULL_TILT_DEG_INDEX, ObservedTiltWindow, observed_axes_stepped,
    total_evaluations, window_poses,
};
use crate::{
    observation::{ObservationCoverage, ObservationReason, ObservationStatus},
    optics::materials::GemMaterial,
};

/// Window poses asked ahead of one cancel check, per worker thread.
const WINDOW_CHUNK_PER_THREAD: usize = 4;

/// The readings of the one axis at `azimuth_deg`.
pub(in crate::color::metrics) fn axis_readings(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    azimuth_deg: f32,
    max_threads: Option<usize>,
) -> AxisReadings {
    // One curve set per azimuth; the all-placeholder set keeps this total without a panic path.
    sweep_axes(stone, material, &[azimuth_deg], max_threads)
        .axes
        .into_iter()
        .next()
        .unwrap_or([UNSAMPLED; EVALUATIONS_PER_AXIS])
}

/// [`axis_readings`] with `step` before every evaluation; `None` when it refused.
pub(in crate::color::metrics) fn axis_readings_stepped(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    azimuth_deg: f32,
    max_threads: Option<usize>,
    step: &mut dyn FnMut() -> bool,
) -> Result<Option<AxisReadings>, WorkerSpawnError> {
    let swept = sweep_axes_gated(stone, material, &[azimuth_deg], max_threads, &mut |_axis| {
        step()
    })?;
    Ok(swept.and_then(|sweep| sweep.axes.into_iter().next()))
}

/// The coverage of a window that was cancelled before it was published.
const fn cancelled_coverage(expected: usize) -> ObservationCoverage {
    ObservationCoverage::new(
        ObservationStatus::Cancelled(ObservationReason::CallerStopped),
        0,
        expected,
    )
}

/// The window of `max_tilt_deg` degrees; a set `cancel` publishes no poses.
pub(super) fn tilt_window(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
    max_tilt_deg: u16,
    cancelled: &dyn Fn() -> bool,
) -> Result<ObservedTiltWindow, ObservationCoverage> {
    if max_tilt_deg >= FULL_TILT_DEG {
        let sweep = observed_axes_stepped(stone, material, max_threads, &mut |_| {
            !cancelled()
        })
        .map_err(|_| {
            ObservationCoverage::new(
                ObservationStatus::Failed(ObservationReason::SolverFailed),
                0,
                total_evaluations(),
            )
        })?
        .ok_or_else(|| cancelled_coverage(total_evaluations()))?;
        if cancelled() {
            return Err(cancelled_coverage(total_evaluations()));
        }
        return Ok(ObservedTiltWindow {
            max_tilt_deg: FULL_TILT_DEG,
            axes: sweep.axes,
        });
    }
    let prepared = PreparedEval::new_finished(stone, material);
    let threads = resolve_threads(max_threads);
    let (poses, slots) = window_poses(max_tilt_deg);
    let chunk = (threads * WINDOW_CHUNK_PER_THREAD).max(1);
    let mut readings = Vec::with_capacity(poses.len());
    for batch in poses.chunks(chunk) {
        if cancelled() {
            return Err(cancelled_coverage(poses.len()));
        }
        readings.extend(run_poses(prepared.as_ref(), batch, threads));
    }
    if cancelled() {
        return Err(cancelled_coverage(poses.len()));
    }
    let mut axes = vec![[UNSAMPLED; EVALUATIONS_PER_AXIS]; PROFILE_AZIMUTHS_DEG.len()];
    let (pole, others) = readings
        .split_first()
        .ok_or_else(|| cancelled_coverage(poses.len()))?;
    for axis in &mut axes {
        axis[FULL_TILT_DEG_INDEX] = *pole;
    }
    for (&(axis, slot), &reading) in slots.iter().zip(others) {
        axes[axis][slot] = reading;
    }
    Ok(ObservedTiltWindow { max_tilt_deg, axes })
}
