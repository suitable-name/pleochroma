//! Remote chunk sizing and throughput measurement.
//!
//! [`remote_claim_samples`] sizes a chunk from the rules of `pleochroma_dispatch`
//! ([`ChunkPolicy`]), [`remote_request_rate`] measures throughput with
//! [`marginal_rate`], and
//! [`calibrate_remote_rate`] seeds the first chunk's rate. See the `mod.rs` doc.

use super::{
    capability::RemoteCapability,
    dispatch::{BatchEnd, RemoteBatchOutcome, run_remote_batch},
};
use crate::bridge::{export_thread::batch::LaneStop, remote::frame_accumulator::remote_accumulator};
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_dispatch::{ChunkPolicy, marginal_rate};
use pleochroma_net::{SceneState, client::Accumulator};
use std::{
    sync::{Mutex, PoisonError, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// No speed is known. A claim then has the floor of the policy, `REMOTE_MIN_SPP` samples
/// (`ChunkPolicy::samples_for_rate`).
pub(in crate::bridge::export_thread) const UNMEASURED_RATE: f64 = 0.0;

/// Sample count for the remote calibration probe, see [`calibrate_remote_rate`]: the
/// calibration size of [`ChunkPolicy::EXPORT`]. Large enough that one network round trip is
/// small against the tracing time, small enough to cost little.
pub(in crate::bridge::export_thread) const REMOTE_CALIBRATION_SAMPLES: u32 =
    ChunkPolicy::EXPORT.calibration_samples;

/// The chunk sizing rules for a peer: [`ChunkPolicy::COORDINATOR_EXPORT`] (about 90 s per
/// request) when `coordinator`, else [`ChunkPolicy::EXPORT`] (about 22 s).
///
/// A coordinator cuts each request into its own chunks, so a long request costs this side
/// no responsiveness, and the fixed cost of a request (connection, scene upload, job set-up,
/// final transfer) is paid once per 90 seconds of work instead of once per 22.
const fn remote_chunk_policy(coordinator: bool) -> ChunkPolicy {
    if coordinator {
        ChunkPolicy::COORDINATOR_EXPORT
    } else {
        ChunkPolicy::EXPORT
    }
}

/// How many samples the next remote request covers: about the target time of its peer, and never
/// more than the remote lane's share of what is left.
///
/// It is [`ChunkPolicy::tail_aware_samples`] of [`remote_chunk_policy`], so never below the
/// policy floor (a non-finite, zero or tiny rate must not shrink the chunk until per-request
/// overhead dominates) and never above what one request may carry. `local_rate` is `None`
/// without a local lane.
#[must_use]
pub(in crate::bridge::export_thread) fn remote_claim_samples(
    rate: f64,
    coordinator: bool,
    unclaimed: u32,
    local_rate: Option<f64>,
) -> u32 {
    remote_chunk_policy(coordinator).tail_aware_samples(
        rate,
        unclaimed,
        rate + local_rate.unwrap_or(0.0),
    )
}

/// The throughput one finished request measured, in samples/sec, by
/// [`marginal_rate`] (so `None` for no samples or a span under its minimum).
///
/// `samples_done` over `request_elapsed` (the whole request, send to `DONE`) is the rate of
/// a coordinator peer and the fallback for a plain worker. It includes every fixed cost of
/// a request, which is what a chunk sized to a target duration must be measured against.
/// A window from the first progress report to `DONE` would not: a coordinator reports
/// progress only when a lane's chunk merges, so that window misses the first chunk's work
/// and the last chunk's transfer.
///
/// A plain worker with at least two progress reports is measured over the span between its
/// first and last report: rendering plus the ongoing per-`FRAME` transfer, without the
/// one-time setup and tail. With one report (`advance` is `None`) it gets the whole request.
#[must_use]
pub(in crate::bridge::export_thread) fn remote_request_rate(
    coordinator: bool,
    samples_done: u32,
    request_elapsed: Duration,
    advance: Option<(u32, Duration)>,
) -> Option<f64> {
    let whole_request = || marginal_rate(samples_done, request_elapsed);
    if coordinator {
        return whole_request();
    }
    advance
        .and_then(|(samples, span)| marginal_rate(samples, span))
        .or_else(whole_request)
}

/// Whether the calibration returned a whole acknowledged probe, was cancelled by
/// the caller, failed, was refused for good, or met a coordinator of another kind.
/// The caller decides whether local tracing is allowed.
#[derive(Debug)]
pub(in crate::bridge::export_thread) enum RemoteCalibration {
    Ready(f64),
    Cancelled,
    Failed(String),
    Refused(String),
    BackendChanged(Box<RemoteCapability>),
}

/// Measures a fresh remote lane. A verified plain-worker prefix can be kept after a
/// failed probe, but ambiguous coordinator data and unacknowledged full probes are
/// discarded. An accepted prefix advances together with its matching radiance.
pub(in crate::bridge::export_thread) fn calibrate_remote_rate(
    capability: &RemoteCapability,
    scene_state: &SceneState,
    width: u32,
    height: u32,
    samples_done: &mut u32,
    (accum, lost): (&mut [Vec3], &mut FrameSolveReport),
    cancel: &AtomicBool,
) -> RemoteCalibration {
    let probe = REMOTE_CALIBRATION_SAMPLES;
    let remote_accumulator = match remote_accumulator(width, height) {
        Ok(accumulator) => accumulator,
        Err(message) => return RemoteCalibration::Failed(message),
    };
    let timer = Instant::now();
    // No other lane runs yet, so nothing but the user's Cancel can stop the probe.
    let abandoned = AtomicBool::new(false);
    let outcome = run_remote_batch(
        capability,
        scene_state.clone(),
        (*samples_done, probe),
        (width, height),
        &remote_accumulator,
        LaneStop {
            cancel,
            abandoned: &abandoned,
        },
        &|_| {},
    );
    finish_calibration(
        probe,
        outcome,
        &remote_accumulator,
        samples_done,
        (accum, lost),
        timer.elapsed(),
    )
}

fn finish_calibration(
    probe: u32,
    outcome: RemoteBatchOutcome,
    accumulator: &Mutex<Accumulator>,
    samples_done: &mut u32,
    (accum, lost): (&mut [Vec3], &mut FrameSolveReport),
    elapsed: Duration,
) -> RemoteCalibration {
    if outcome.accepted > 0 {
        let acc = accumulator.lock().unwrap_or_else(PoisonError::into_inner);
        if acc.samples_done() != outcome.accepted || accum.len() != acc.buffer().len() {
            return RemoteCalibration::Failed(
                "the pixels of the speed test did not match the number of samples".to_owned(),
            );
        }
        for (dst, src) in accum.iter_mut().zip(acc.buffer()) {
            *dst += *src;
        }
        acc.lost_light().add_to(lost);
        drop(acc);
        *samples_done += outcome.accepted;
    }

    match outcome.end {
        BatchEnd::Complete => {
            let elapsed = elapsed.as_secs_f64().max(1e-9);
            RemoteCalibration::Ready(outcome.rate.unwrap_or_else(|| f64::from(probe) / elapsed))
        }
        BatchEnd::UserCancelled => RemoteCalibration::Cancelled,
        BatchEnd::RemoteAborted => RemoteCalibration::Failed(
            "it stopped the speed test without being asked".to_owned(),
        ),
        BatchEnd::Failed(message) => RemoteCalibration::Failed(message),
        BatchEnd::Refused(message) => RemoteCalibration::Refused(message),
        BatchEnd::BackendChanged(capability) => RemoteCalibration::BackendChanged(capability),
    }
}

#[cfg(test)]
mod tests {
    use super::{super::REMOTE_MIN_SPP, *};
    use crate::bridge::export_thread::sample_cursor::SampleCursor;
    use pleochroma_dispatch::{DEFAULT_MAX_CHUNK_SAMPLES, MIN_RATE_SPAN};

    #[test]
    fn calibration_commits_only_the_sealed_prefix_and_matches_one_pass_after_retry() {
        use pleochroma_net::{
            messages::{FrameHeader, LostLight, StreamEvent},
            radiance,
        };
        let remote_accumulator = Mutex::new(Accumulator::new(1, 1));
        let mut acc = remote_accumulator.lock().unwrap();
        acc.begin_request_contiguous(7, 33, 8);
        let wire = radiance::as_bytes(&[Vec3::splat(4.0)]).to_vec();
        let header = FrameHeader::for_payload_sized(7, 33, 4, (1, 1), &wire);
        let event = StreamEvent::Frame(header.with_lost(LostLight {
            solves: 3,
            pixels: 1,
        }));
        acc.apply_owned(&event, Some(wire)).unwrap();
        drop(acc);

        let mut absolute = 33;
        let mut sums = [Vec3::ZERO];
        let mut lost = FrameSolveReport::default();
        let result = finish_calibration(
            8,
            RemoteBatchOutcome {
                accepted: 4,
                end: BatchEnd::Failed("timeout".to_owned()),
                rate: None,
            },
            &remote_accumulator,
            &mut absolute,
            (&mut sums, &mut lost),
            Duration::from_secs(31),
        );
        // Fails when the kept probe samples lose what they lost on the way.
        assert_eq!((lost.pixel_count(), lost.solve_count()), (1, 3));
        assert!(matches!(result, RemoteCalibration::Failed(_)));
        assert_eq!(absolute, 37);
        assert_eq!(sums[0], Vec3::splat(4.0));
        sums[0] += Vec3::splat((41 - absolute) as f32);
        assert_eq!(sums[0], Vec3::splat(8.0));

        // Nothing accepted: nothing is added and the index stays.
        let mut absolute = 33;
        let mut sums = [Vec3::ZERO];
        let mut lost = FrameSolveReport::default();
        let result = finish_calibration(
            8,
            RemoteBatchOutcome {
                accepted: 0,
                end: BatchEnd::Failed("timeout".to_owned()),
                rate: None,
            },
            &remote_accumulator,
            &mut absolute,
            (&mut sums, &mut lost),
            Duration::from_secs(31),
        );
        assert!(matches!(result, RemoteCalibration::Failed(_)));
        assert_eq!(absolute, 33);
        assert_eq!(sums[0], Vec3::ZERO);
        assert_eq!((lost.pixel_count(), lost.solve_count()), (0, 0));

        // A refusal of the request is told apart from a failure.
        let refused = finish_calibration(
            8,
            RemoteBatchOutcome {
                accepted: 0,
                end: BatchEnd::Refused("x".to_owned()),
                rate: None,
            },
            &remote_accumulator,
            &mut absolute,
            (&mut sums, &mut lost),
            Duration::from_secs(1),
        );
        assert!(matches!(refused, RemoteCalibration::Refused(message) if message == "x"));

        // The whole probe accepted: all of it is added.
        let whole = Mutex::new(Accumulator::new(1, 1));
        let mut acc = whole.lock().unwrap();
        acc.begin_request_contiguous(8, 33, 8);
        let wire = radiance::as_bytes(&[Vec3::splat(8.0)]).to_vec();
        let header = FrameHeader::for_payload_sized(8, 33, 8, (1, 1), &wire);
        acc.apply_owned(&StreamEvent::Frame(header), Some(wire))
            .unwrap();
        drop(acc);
        let result = finish_calibration(
            8,
            RemoteBatchOutcome {
                accepted: 8,
                end: BatchEnd::Complete,
                rate: Some(2.0),
            },
            &whole,
            &mut absolute,
            (&mut sums, &mut lost),
            Duration::from_secs(4),
        );
        assert!(matches!(result, RemoteCalibration::Ready(_)));
        assert_eq!(absolute, 41);
        assert_eq!(sums[0], Vec3::splat(8.0));
    }

    // ---- Chunk sizing -------------------------------------------------------------

    /// The chunk sizes of a remote lane that works alone: the crate's policy, asked through
    /// `remote_claim_samples` with plenty left and no local lane.
    fn alone(rate: f64, coordinator: bool) -> u32 {
        remote_claim_samples(rate, coordinator, u32::MAX, None)
    }

    #[test]
    fn remote_claim_samples_targets_rate_times_the_target_duration() {
        assert_eq!(alone(1000.0, false), 22_000);
    }

    #[test]
    fn remote_claim_samples_targets_ninety_seconds_for_a_coordinator() {
        assert_eq!(alone(100.0, true), 9_000);
        assert_eq!(alone(500.0, true), 45_000);
    }

    #[test]
    fn remote_claim_samples_never_drops_below_the_floor_for_a_tiny_rate() {
        for coordinator in [false, true] {
            assert_eq!(alone(0.01, coordinator), REMOTE_MIN_SPP);
            assert_eq!(alone(0.0, coordinator), REMOTE_MIN_SPP);
        }
    }

    #[test]
    fn remote_claim_samples_falls_back_to_the_floor_for_non_finite_rates() {
        for coordinator in [false, true] {
            assert_eq!(alone(f64::NAN, coordinator), REMOTE_MIN_SPP);
            assert_eq!(alone(-100.0, coordinator), REMOTE_MIN_SPP);
        }
    }

    #[test]
    fn the_remote_lane_takes_its_share_of_what_is_left() {
        for (unclaimed, local_rate, expected) in [
            (4096, Some(50.0), 2048),
            (4096, Some(150.0), 1024),
            (100_000, Some(50.0), 4500),
            (4096, None, 4096),
            (40, Some(50.0), 32),
            (0, None, 4500),
        ] {
            assert_eq!(
                remote_claim_samples(50.0, true, unclaimed, local_rate),
                expected,
                "{unclaimed} {local_rate:?}"
            );
        }
        assert_eq!(remote_claim_samples(0.0, true, 4096, Some(50.0)), 32);
    }

    #[test]
    fn remote_claim_samples_scales_up_for_a_faster_measured_rate() {
        let slow = alone(500.0, false);
        let fast = alone(1000.0, false);
        assert!(fast > slow);
        assert!((2.0f64.mul_add(-f64::from(slow), f64::from(fast))).abs() < 2.0);
    }

    /// The desktop's thresholds are the crate preset's numbers, not copies of them.
    #[test]
    fn the_desktop_export_numbers_are_the_export_preset() {
        assert_eq!(REMOTE_MIN_SPP, ChunkPolicy::EXPORT.min_samples);
        assert_eq!(
            REMOTE_CALIBRATION_SAMPLES,
            ChunkPolicy::EXPORT.calibration_samples
        );
        assert_eq!(remote_chunk_policy(false), ChunkPolicy::EXPORT);
        assert_eq!(remote_chunk_policy(true), ChunkPolicy::COORDINATOR_EXPORT);
    }

    // `SampleCursor` guarantees disjointness (see its own test coverage); this proves
    // `remote_claim_samples`' output is a sane, positive claim size to drive it with.
    #[test]
    fn remote_claim_samples_output_is_always_a_usable_positive_claim_size() {
        for total in [32u32, 100, 1000, 32768] {
            for rate in [0.0, 0.01, 50.0, 1000.0, 1_000_000.0] {
                for coordinator in [false, true] {
                    let cursor = SampleCursor::new(0, total);
                    let want = remote_claim_samples(rate, coordinator, total, None);
                    assert!(want > 0, "a chunk size of 0 would never advance the cursor");
                    // `SampleCursor::claim` clamps whatever is asked for to the actual budget.
                    if let Some(claimed) = cursor.claim(want) {
                        assert_eq!(claimed.first_sample(), 0);
                        assert!(claimed.samples() <= total);
                    }
                }
            }
        }
    }

    // The peer answers a request above its per-request limit with a validation error,
    // which the lane would count as a failed chunk: 90 s of a fast coordinator is more
    // than one request may carry.
    #[test]
    fn remote_claim_samples_never_exceeds_what_one_request_may_carry() {
        assert_eq!(alone(1000.0, true), DEFAULT_MAX_CHUNK_SAMPLES);
        assert_eq!(alone(1_000_000.0, false), DEFAULT_MAX_CHUNK_SAMPLES);
        assert_eq!(alone(1000.0, false), 22_000);
        assert_eq!(alone(100.0, true), 9_000);
    }

    #[test]
    fn a_stopped_speed_test_is_a_clause() {
        let accumulator = Mutex::new(Accumulator::new(1, 1));
        let result = finish_calibration(
            8,
            RemoteBatchOutcome {
                accepted: 0,
                end: BatchEnd::RemoteAborted,
                rate: None,
            },
            &accumulator,
            &mut 0,
            (&mut [Vec3::ZERO], &mut FrameSolveReport::default()),
            Duration::from_secs(1),
        );
        assert!(matches!(
            result,
            RemoteCalibration::Failed(message)
                if message == "it stopped the speed test without being asked"
        ));
    }

    // ---- Request rate --------------------------------------------------------------

    #[test]
    fn remote_request_rate_with_one_coarse_progress_jump_is_the_whole_request_value() {
        // 1000 samples in a 25 s request whose only progress report landed at 20 s: no
        // span to measure, so a worker gets the whole request, and so does a coordinator.
        let whole = Some(1000.0 / 25.0);
        assert_eq!(
            remote_request_rate(false, 1000, Duration::from_secs(25), None),
            whole
        );
        assert_eq!(
            remote_request_rate(true, 1000, Duration::from_secs(25), None),
            whole
        );
    }

    #[test]
    fn remote_request_rate_of_a_worker_with_two_progress_reports_is_their_span() {
        // 200 samples advanced over 2 s of a 25 s request: the worker renders at
        // 100/s however long its setup and tail took.
        assert_eq!(
            remote_request_rate(
                false,
                1000,
                Duration::from_secs(25),
                Some((200, Duration::from_secs(2)))
            ),
            Some(100.0)
        );
    }

    #[test]
    fn remote_request_rate_of_a_coordinator_ignores_its_progress_span() {
        assert_eq!(
            remote_request_rate(
                true,
                1000,
                Duration::from_secs(25),
                Some((200, Duration::from_secs(2)))
            ),
            Some(40.0)
        );
    }

    #[test]
    fn remote_request_rate_falls_back_to_the_whole_request_for_an_instantaneous_span() {
        assert_eq!(
            remote_request_rate(
                false,
                1000,
                Duration::from_secs(25),
                Some((200, Duration::ZERO))
            ),
            Some(40.0)
        );
    }

    #[test]
    fn remote_request_rate_is_none_when_no_sample_was_traced() {
        assert_eq!(
            remote_request_rate(false, 0, Duration::from_secs(25), None),
            None
        );
        assert_eq!(
            remote_request_rate(true, 0, Duration::from_secs(25), None),
            None
        );
    }

    /// A request shorter than the crate's minimum span says nothing about throughput, so it
    /// gives no rate.
    #[test]
    fn a_request_shorter_than_the_minimum_span_has_no_rate() {
        assert_eq!(
            remote_request_rate(true, 1000, MIN_RATE_SPAN / 2, None),
            None
        );
        assert_eq!(
            remote_request_rate(false, 1000, MIN_RATE_SPAN, Some((10, MIN_RATE_SPAN / 2))),
            marginal_rate(1000, MIN_RATE_SPAN)
        );
    }
}
