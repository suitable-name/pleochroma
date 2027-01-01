//! The starting speed of the remote lane: carried over from the last frame, or measured by a
//! probe before the first chunk, and what each end of that probe means.

use super::{super::super::types::AccumulationCarry, RenderJob, absolute_sample};
use crate::bridge::export_thread::{
    params::ComputeTarget,
    remote::{
        REMOTE_CALIBRATION_SAMPLES, REMOTE_MIN_SPP, RemoteCalibration, RemoteCapability,
        UNMEASURED_RATE, calibrate_remote_rate, exceeds_pixel_cap,
    },
};
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::SceneState;

/// Starting rate (samples/sec) for a remote lane with no calibration probe: the `RemoteOnly`
/// case where the whole budget is smaller than one probe. The value barely matters, since
/// `SampleCursor::claim` clamps the only chunk to the remainder. Not `0.0` or negative, which
/// `ChunkPolicy::samples_for_rate` reads as "use the floor".
const DEFAULT_REMOTE_RATE_GUESS: f64 = 1000.0;

/// Resolves the remote lane's starting throughput estimate for this call: reuses
/// `carry.remote_rate` once a prior call on the same carry has measured one
/// (skipping the calibration probe entirely), or times a fresh
/// [`REMOTE_CALIBRATION_SAMPLES`]-sample probe. A probe that meets a coordinator of another
/// kind updates `capability`, and `carry` with it. `Ok(None)` means "no remote lane this call"
/// (not worth it for the SPP remaining, cancelled, or the probe failed with a local lane
/// there); `Err` is fatal only for `ComputeTarget::RemoteOnly`.
pub(super) fn resolve_remote_rate(
    job: &RenderJob<'_>,
    carry: &mut AccumulationCarry,
    (capability, scene_state): (&mut RemoteCapability, &SceneState),
    samples_done: &mut u32,
    (accum, lost): (&mut [Vec3], &mut FrameSolveReport),
    pending_note: &mut Option<String>,
) -> Result<Option<f64>, String> {
    let RenderJob {
        compute_target,
        width,
        height,
        samples_per_pixel,
        sample_offset,
        cancel,
        ..
    } = *job;
    let remaining = samples_per_pixel - *samples_done;
    // `RemoteOnly` bypasses `REMOTE_MIN_SPP`: that threshold only avoids the overhead
    // of remote when local could handle a tiny remainder alone, which is irrelevant
    // once the user explicitly chose `RemoteOnly`.
    let worth_attempting = scene_state.engine.is_ray()
        || remaining >= REMOTE_MIN_SPP
        || matches!(compute_target, ComputeTarget::RemoteOnly);
    if !worth_attempting || remaining == 0 {
        return Ok(None);
    }
    if scene_state.engine.is_ray() {
        return Ok(Some(DEFAULT_REMOTE_RATE_GUESS));
    }
    if let Some(seeded) = carry.remote_rate {
        return Ok(Some(seeded));
    }

    // A failed or short probe's reason reaches the user through `RemoteCalibration`.
    // `Cancelled` gets no note: the caller's `cancel` check ends the render right after.
    let calibration = if remaining >= REMOTE_CALIBRATION_SAMPLES {
        // `samples_done` counts samples; the probe wants the absolute index it starts at.
        let mut absolute = absolute_sample(sample_offset, *samples_done);
        let (calibration, changed) = calibrated(capability, (width, height), |capability| {
            calibrate_remote_rate(
                capability,
                scene_state,
                width,
                height,
                &mut absolute,
                (&mut *accum, &mut *lost),
                cancel,
            )
        });
        if changed {
            carry.remote_capability = Some(capability.clone());
        }
        *samples_done = absolute.saturating_sub(sample_offset);
        calibration
    } else {
        // Only reachable via the `RemoteOnly` bypass above, when the ENTIRE sample
        // budget is smaller than one calibration probe. Spending any of that tiny
        // budget on a throwaway timing probe would waste a disproportionate share of
        // it, and the guessed rate barely matters -- `SampleCursor::claim`'s clamp
        // sizes the first (only) chunk to the whole remainder regardless.
        RemoteCalibration::Ready(DEFAULT_REMOTE_RATE_GUESS)
    };
    let rate = measured_rate(calibration, compute_target, pending_note)?;
    if rate.is_some_and(|rate| rate > 0.0) {
        carry.remote_rate = rate;
    }
    Ok(rate)
}

/// Runs `probe`; when the coordinator turns out to be of another kind, takes that over and runs
/// it once more. The flag says that `capability` changed.
fn calibrated(
    capability: &mut RemoteCapability,
    (width, height): (u32, u32),
    mut probe: impl FnMut(&RemoteCapability) -> RemoteCalibration,
) -> (RemoteCalibration, bool) {
    let found = match probe(capability) {
        RemoteCalibration::BackendChanged(found) => found,
        other => return (other, false),
    };
    if exceeds_pixel_cap(width, height, &found) {
        let reason = format!("it now renders at most {} pixels", found.max_pixels);
        return (RemoteCalibration::Refused(reason), false);
    }
    *capability = *found;
    let again = match probe(capability) {
        RemoteCalibration::BackendChanged(_) => {
            RemoteCalibration::Failed("its workers keep changing".to_owned())
        }
        other => other,
    };
    (again, true)
}

/// The lane's starting rate after its measurement.
///
/// A coordinator that refused ends a Remote Only render; with a local lane it is a note. A probe
/// that only failed starts a Remote Only lane without a speed ([`UNMEASURED_RATE`]), because
/// the lane sends the samples again.
fn measured_rate(
    calibration: RemoteCalibration,
    compute_target: ComputeTarget,
    pending_note: &mut Option<String>,
) -> Result<Option<f64>, String> {
    let message = match calibration {
        RemoteCalibration::Ready(rate) => return Ok(Some(rate)),
        RemoteCalibration::Cancelled => return Ok(None),
        RemoteCalibration::Refused(message) => {
            return rejected(&message, compute_target, pending_note);
        }
        RemoteCalibration::Failed(message) => message,
        // `calibrated` never hands this on.
        RemoteCalibration::BackendChanged(_) => "its workers keep changing".to_owned(),
    };
    if matches!(compute_target, ComputeTarget::RemoteOnly) {
        *pending_note = Some(format!(
            "The coordinator failed ({message}). The samples are sent again."
        ));
        return Ok(Some(UNMEASURED_RATE));
    }
    rejected(&message, compute_target, pending_note)
}

/// No remote lane: the end of a Remote Only render, else a note.
fn rejected(
    message: &str,
    compute_target: ComputeTarget,
    pending_note: &mut Option<String>,
) -> Result<Option<f64>, String> {
    let note = format!("The coordinator rejected this export ({message}).");
    if matches!(compute_target, ComputeTarget::RemoteOnly) {
        return Err(note);
    }
    *pending_note = Some(format!("{note} Rendering locally only."));
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::WorkerSettings;

    fn capability(coordinator: bool, max_pixels: u32) -> RemoteCapability {
        RemoteCapability {
            worker: WorkerSettings::default(),
            max_pixels,
            hdr: false,
            coordinator,
            zoning: false,
        }
    }

    fn changed(coordinator: bool, max_pixels: u32) -> RemoteCalibration {
        RemoteCalibration::BackendChanged(Box::new(capability(coordinator, max_pixels)))
    }

    /// Every outcome of a measurement: a rate, a note or the end.
    #[test]
    fn a_measurement_gives_a_rate_a_note_or_the_end() {
        let measure = |calibration, target| {
            let mut note = None;
            let rate = measured_rate(calibration, target, &mut note);
            (rate, note)
        };

        assert_eq!(
            measure(RemoteCalibration::Ready(120.0), ComputeTarget::Both),
            (Ok(Some(120.0)), None)
        );
        assert_eq!(
            measure(RemoteCalibration::Cancelled, ComputeTarget::RemoteOnly),
            (Ok(None), None)
        );
        assert_eq!(
            measure(
                RemoteCalibration::Failed("busy".to_owned()),
                ComputeTarget::Both
            ),
            (
                Ok(None),
                Some(
                    "The coordinator rejected this export (busy). Rendering locally only."
                        .to_owned()
                )
            )
        );
        assert_eq!(
            measure(
                RemoteCalibration::Refused("busy".to_owned()),
                ComputeTarget::RemoteOnly
            ),
            (
                Err("The coordinator rejected this export (busy).".to_owned()),
                None
            )
        );
    }

    #[test]
    fn a_lost_speed_test_starts_a_remote_only_lane_without_a_speed() {
        let measure = |calibration, target| {
            let mut note = None;
            let rate = measured_rate(calibration, target, &mut note);
            (rate, note)
        };
        for target in [ComputeTarget::RemoteOnly, ComputeTarget::Both] {
            assert_eq!(
                measure(RemoteCalibration::Ready(5.0), target),
                (Ok(Some(5.0)), None)
            );
            assert_eq!(
                measure(RemoteCalibration::Cancelled, target),
                (Ok(None), None)
            );
        }
        let failed = || RemoteCalibration::Failed("cut off".to_owned());
        assert_eq!(
            measure(failed(), ComputeTarget::RemoteOnly),
            (
                Ok(Some(0.0)),
                Some("The coordinator failed (cut off). The samples are sent again.".to_owned())
            )
        );
        assert_eq!(
            measure(failed(), ComputeTarget::Both),
            (
                Ok(None),
                Some(
                    "The coordinator rejected this export (cut off). Rendering locally only."
                        .to_owned()
                )
            )
        );
        let refused = || RemoteCalibration::Refused("too old".to_owned());
        assert_eq!(
            measure(refused(), ComputeTarget::RemoteOnly),
            (
                Err("The coordinator rejected this export (too old).".to_owned()),
                None
            )
        );
        assert_eq!(
            measure(refused(), ComputeTarget::Both),
            (
                Ok(None),
                Some(
                    "The coordinator rejected this export (too old). Rendering locally only."
                        .to_owned()
                )
            )
        );
    }

    /// Runs [`calibrated`] on a plain 1 x 1 coordinator with `answers` in turn: the result,
    /// the kind each probe was shaped for and the capability afterwards.
    fn probed(
        answers: Vec<RemoteCalibration>,
    ) -> ((RemoteCalibration, bool), Vec<bool>, RemoteCapability) {
        let mut current = capability(false, 1 << 20);
        let mut answers = answers.into_iter();
        let mut kinds = Vec::new();
        let result = calibrated(&mut current, (1, 1), |capability| {
            kinds.push(capability.coordinator);
            answers.next().expect("no further probe")
        });
        (result, kinds, current)
    }

    #[test]
    fn the_speed_test_is_repeated_once_for_a_changed_backend() {
        let (result, kinds, _) = probed(vec![RemoteCalibration::Ready(5.0)]);
        assert!(matches!(
            result,
            (RemoteCalibration::Ready(rate), false) if rate.to_bits() == 5.0_f64.to_bits()
        ));
        assert_eq!(kinds, [false]);

        let answers = vec![changed(true, 1 << 20), RemoteCalibration::Ready(7.0)];
        let (result, kinds, _) = probed(answers);
        assert!(matches!(
            result,
            (RemoteCalibration::Ready(rate), true) if rate.to_bits() == 7.0_f64.to_bits()
        ));
        assert_eq!(kinds, [false, true]);

        let (result, kinds, _) = probed(vec![changed(true, 1 << 20), changed(false, 1 << 20)]);
        assert!(matches!(
            result,
            (RemoteCalibration::Failed(reason), true) if reason == "its workers keep changing"
        ));
        assert_eq!(kinds.len(), 2);

        let (result, kinds, after) = probed(vec![changed(true, 0)]);
        assert!(matches!(
            result,
            (RemoteCalibration::Refused(reason), false)
                if reason == "it now renders at most 0 pixels"
        ));
        assert_eq!(kinds.len(), 1);
        assert_eq!(after, capability(false, 1 << 20));
    }
}
