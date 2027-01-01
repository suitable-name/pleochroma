//! Orchestration tests for [`LiveLane`] + [`LiveEpoch`], with no window and no worker:
//! the "worker" is simulated by applying synthetic `FRAME` deltas to each chunk's own
//! accumulator exactly as the connection thread would.

use super::*;
use crate::bridge::{
    render_thread::RenderContext,
    sample_cursor::tests::{apply_frame, assert_partition},
};
use glam::Vec3;
use pleochroma_net::{
    client::ApplyOutcome,
    messages::{FrameHeader, StreamEvent},
    radiance,
};
use std::time::Duration;

fn t(ms: u64) -> Instant {
    // One fixed origin per test process is enough: only differences matter.
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *ORIGIN.get_or_init(Instant::now) + Duration::from_millis(ms)
}

/// Traces every sample of a chunk (as a well-behaved worker would) and reports `Done`.
fn complete_chunk(lane: &mut LiveLane, chunk: &ChunkRequest, done_at: Instant) -> ChunkEnd {
    chunk.start();
    apply_frame(
        &chunk.accumulator,
        chunk.request_id,
        chunk.first_sample,
        chunk.samples,
        1.0,
    );
    let Some(DoneOutcome::Merged(end)) = lane.chunk_done(chunk.request_id, done_at) else {
        panic!("the chunk is in flight and has samples");
    };
    end
}

/// The size the lane would claim next when it was measured at `rate` (`None`: not measured
/// yet) with chunks of `secs` seconds, by [`ChunkPolicy::LIVE`].
fn next_chunk_size(rate: Option<f64>, secs: f64) -> u32 {
    let mut lane = LiveLane::new(Arc::new(LiveEpoch::new(1, 1, 1)), true);
    lane.rate = rate;
    lane.target_secs = secs;
    lane.chunk_want()
}

/// The chunk of a connection that ended is claimed again and draws on the failure budget; one
/// whose end was already merged is left for its update.
#[test]
fn a_lost_chunk_is_claimed_again_and_a_merged_one_is_not() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 100));
    let mut lane = LiveLane::new(Arc::clone(&epoch), false);
    assert_eq!(lane.lose_chunk(), None, "nothing in flight");

    let chunk = lane.next_chunk(1, t(0)).expect("a chunk");
    chunk.start();
    apply_frame(&chunk.accumulator, 1, chunk.first_sample, 2, 1.0);
    assert_eq!(lane.lose_chunk(), Some(ChunkVerdict::Continue));
    assert_eq!(epoch.remote_done(), 0);

    let again = lane.next_chunk(2, t(10)).expect("claimed again");
    assert_eq!((again.first_sample, again.samples), (0, 8));
    assert_eq!(lane.lose_chunk(), Some(ChunkVerdict::GaveUp));

    let epoch = Arc::new(LiveEpoch::new(1, 1, 100));
    let mut lane = LiveLane::new(Arc::clone(&epoch), false);
    let chunk = lane.next_chunk(1, t(0)).expect("a chunk");
    chunk.start();
    apply_frame(&chunk.accumulator, 1, chunk.first_sample, 8, 1.0);
    epoch.merge_chunk(&chunk.accumulator);
    assert_eq!(lane.lose_chunk(), None, "the end is on its way");
    let Some(DoneOutcome::Merged(end)) = lane.chunk_done(1, t(20)) else {
        panic!("the merged chunk is noted");
    };
    assert_eq!(end.done, 8);
}

/// A refused chunk goes back to the local tracer and ends the lane without a failure.
#[test]
fn a_refused_chunk_goes_back_and_ends_the_lane_without_a_failure() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 100));
    let mut lane = LiveLane::new(Arc::clone(&epoch), false);
    let chunk = lane.next_chunk(1, t(0)).expect("a chunk");
    assert_eq!((chunk.first_sample, chunk.samples), (0, 8));
    assert!(!lane.refuse(2), "another request");
    assert!(!lane.is_finished(), "the lane is still busy");
    assert!(lane.refuse(1));
    assert!(lane.is_finished());
    assert_eq!(
        epoch
            .claim_local(100)
            .map(|range| (range.first_sample(), range.samples())),
        Some((0, 8))
    );
    assert!(!lane.refuse(1), "nothing in flight");
}

#[test]
fn chunk_sizing_starts_small_and_then_follows_the_measured_rate() {
    let secs = LIVE_CHUNK_TARGET_SECS;
    assert_eq!(next_chunk_size(None, secs), 8, "the calibration chunk");
    assert_eq!(
        next_chunk_size(Some(100.0), secs),
        150,
        "1.5 s at 100 spp/s"
    );
    assert_eq!(next_chunk_size(Some(100.0), 6.0), 600, "6 s at 100 spp/s");
    assert_eq!(next_chunk_size(Some(0.1), secs), 2, "the floor");
    assert_eq!(next_chunk_size(Some(f64::NAN), secs), 2);
    assert_eq!(
        next_chunk_size(Some(1e12), secs),
        pleochroma_dispatch::DEFAULT_MAX_CHUNK_SAMPLES,
        "the per-request ceiling"
    );
}

/// The desktop's chunk duration is the preset's, not a copy of it, and a target that is not
/// a usable duration falls back to the preset's own instead of panicking.
#[test]
fn the_live_chunk_duration_is_the_live_presets() {
    assert_eq!(
        Duration::from_secs_f64(LIVE_CHUNK_TARGET_SECS),
        ChunkPolicy::LIVE.target
    );
    assert_eq!(
        next_chunk_size(Some(100.0), f64::INFINITY),
        next_chunk_size(Some(100.0), LIVE_CHUNK_TARGET_SECS)
    );
}

/// A growing lane doubles its chunk duration after every completed rate-sized chunk, up to
/// its cap; the calibration chunk does not grow it, and a lane without growth keeps 1.5 s.
#[test]
fn settled_chunks_grow_to_the_cap_only_on_a_growing_lane() {
    let run = |mut lane: LiveLane| {
        // Calibration: 8 samples in 100 ms, 80 spp/s; each later chunk takes exactly its
        // duration at that rate, so the rate stays 80 spp/s.
        let probe = lane.next_chunk(1, t(0)).unwrap();
        assert_eq!(probe.samples, ChunkPolicy::LIVE.calibration_samples);
        complete_chunk(&mut lane, &probe, t(100));
        let mut clock = 100;
        let mut sizes = Vec::new();
        for id in 2..=6 {
            let chunk = lane.next_chunk(id, t(clock)).unwrap();
            sizes.push(chunk.samples);
            clock += u64::from(chunk.samples) * 1000 / 80;
            complete_chunk(&mut lane, &chunk, t(clock));
        }
        sizes
    };
    let growing =
        LiveLane::new(Arc::new(LiveEpoch::new(1, 1, 100_000)), false).with_chunk_growth(6.0);
    assert_eq!(run(growing), [120, 240, 480, 480, 480]);
    let plain = LiveLane::new(Arc::new(LiveEpoch::new(1, 1, 100_000)), false);
    assert_eq!(run(plain), [120, 120, 120, 120, 120]);
    assert_eq!(
        grown_chunk_secs(TransferMode::FinalOnly).to_bits(),
        LIVE_CHUNK_GROWN_SECS_WHEN_FINISHED.to_bits()
    );
    assert_eq!(
        grown_chunk_secs(TransferMode::LiveProgressive).to_bits(),
        LIVE_CHUNK_GROWN_SECS_STREAMED.to_bits()
    );
}

#[test]
fn a_finished_chunk_updates_the_rate_and_the_next_chunk_is_sized_from_it() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 10_000));
    let mut lane = LiveLane::new(Arc::clone(&epoch), true);
    let first = lane.next_chunk(1, t(0)).unwrap();
    assert_eq!(
        (first.first_sample, first.samples),
        (0, ChunkPolicy::LIVE.calibration_samples)
    );
    assert!(
        lane.next_chunk(2, t(0)).is_none(),
        "one chunk in flight at a time"
    );
    // 8 samples in 100 ms -> 80 spp/s -> the next chunk covers ~1.5 s = 120 samples.
    complete_chunk(&mut lane, &first, t(100));
    let rate = lane.rate().unwrap();
    assert!((rate - 80.0).abs() < 1e-6, "rate {rate}");
    let second = lane.next_chunk(2, t(100)).unwrap();
    assert_eq!((second.first_sample, second.samples), (8, 120));
}

#[test]
fn the_lane_never_claims_past_the_target_and_then_reports_finished() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 12));
    let mut lane = LiveLane::new(Arc::clone(&epoch), true);
    let a = lane.next_chunk(1, t(0)).unwrap();
    complete_chunk(&mut lane, &a, t(10));
    let b = lane.next_chunk(2, t(10)).unwrap();
    assert_eq!((b.first_sample, b.samples), (8, 4), "clamped to the target");
    complete_chunk(&mut lane, &b, t(20));
    assert!(lane.next_chunk(3, t(20)).is_none());
    assert!(lane.is_finished());
    assert_eq!(epoch.remote_done(), 12);
}

#[test]
fn increasing_a_finished_budget_continues_after_the_existing_samples() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 8));
    let mut lane = LiveLane::new(Arc::clone(&epoch), false);
    let first = lane.next_chunk(1, t(0)).unwrap();
    complete_chunk(&mut lane, &first, t(100));
    assert!(lane.next_chunk(2, t(101)).is_none());
    assert!(lane.is_finished());
    assert!(!lane.set_target_samples(12));
    let next = lane.next_chunk(3, t(102)).unwrap();
    assert_eq!((next.first_sample, next.samples), (8, 4));
    complete_chunk(&mut lane, &next, t(200));
    assert_eq!(epoch.remote_done(), 12);
}

#[test]
fn a_reduced_budget_preserves_unclaimed_retry_work_for_a_later_increase() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 8));
    let mut lane = LiveLane::new(Arc::clone(&epoch), false);
    let first = lane.next_chunk(1, t(0)).unwrap();
    assert_eq!(
        lane.chunk_failed(first.request_id),
        Some(ChunkVerdict::Continue)
    );
    assert!(!lane.set_target_samples(3));
    let prefix = lane.next_chunk(2, t(1)).unwrap();
    assert_eq!((prefix.first_sample, prefix.samples), (0, 3));
    complete_chunk(&mut lane, &prefix, t(100));
    assert!(lane.next_chunk(3, t(101)).is_none());
    assert!(!lane.set_target_samples(8));
    let tail = lane.next_chunk(4, t(102)).unwrap();
    assert_eq!((tail.first_sample, tail.samples), (3, 5));
    complete_chunk(&mut lane, &tail, t(200));
    assert_eq!(epoch.remote_done(), 8);
}

#[test]
fn changing_a_display_only_budget_requests_a_new_whole_image() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 8));
    let mut lane = LiveLane::display_only(Arc::clone(&epoch));
    lane.next_chunk(1, t(0)).unwrap();
    for (target, refused) in [(16, true), (16, true), (16, true), (8, false)] {
        assert_eq!(lane.set_target_samples(target), refused, "target {target}");
        assert_eq!(
            epoch.target_samples(),
            8,
            "the old request keeps its own budget"
        );
    }
}

/// Before the claim there is no request a changed target could contradict: the lane takes
/// it, and the claim then covers it.
#[test]
fn a_display_only_lane_without_a_request_takes_the_new_target() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 8));
    let mut lane = LiveLane::display_only(Arc::clone(&epoch));
    assert!(!lane.set_target_samples(16));
    assert!(!lane.set_target_samples(32));
    let chunk = lane.next_chunk(1, t(0)).unwrap();
    assert_eq!(chunk.samples, 32);
    assert!(!lane.set_target_samples(32));
    assert!(lane.set_target_samples(8));
    assert_eq!(epoch.target_samples(), 32);
}

/// An ended chunk (finished or abandoned) hands its payload decoder to the epoch, and
/// the next chunk's accumulator takes it, so scratch and decompression context are not
/// rebuilt per chunk.
#[test]
fn the_decoder_of_an_ended_chunk_is_lent_to_the_next_chunk() {
    let epoch = Arc::new(LiveEpoch::new(2, 2, 64));
    let mut lane = LiveLane::new(Arc::clone(&epoch), true);
    assert!(epoch.take_lent().is_none(), "nothing ended yet");

    let chunk = lane.next_chunk(1, t(0)).unwrap();
    complete_chunk(&mut lane, &chunk, t(5));
    // The next chunk takes the lent decoder at once.
    let _next = lane.next_chunk(2, t(10)).unwrap();
    assert!(epoch.take_lent().is_none(), "the next chunk took it");

    assert_eq!(lane.abandon(), Some(2));
    assert!(epoch.take_lent().is_some(), "an abandoned chunk lends too");
    assert!(epoch.take_lent().is_none());
}

/// The first claim allocates no frame and starts no request: the connection does both.
#[test]
fn claiming_a_chunk_touches_no_frame() {
    let epoch = Arc::new(LiveEpoch::new(2, 2, 64));
    let mut lane = LiveLane::new(Arc::clone(&epoch), true);
    let chunk = lane.next_chunk(1, t(0)).unwrap();
    let state = || {
        let acc = chunk.accumulator.lock().unwrap();
        (
            acc.buffer().to_vec(),
            acc.current_request_id(),
            acc.expected_range(),
        )
    };
    assert_eq!(state(), (Vec::new(), None, None));
    assert_eq!(epoch.remote_snapshot(), (vec![Vec3::ZERO; 4], 0));
    chunk.start();
    assert_eq!(state(), (vec![Vec3::ZERO; 4], Some(1), Some((0, 8))));
}

/// From the third chunk on no frame is allocated, and no sample is lost or counted twice.
#[test]
fn the_buffer_of_an_ended_chunk_is_lent_to_the_next_one() {
    let epoch = Arc::new(LiveEpoch::new(2, 2, 10_000));
    let mut lane = LiveLane::new(Arc::clone(&epoch), true);
    let mut pointers = Vec::new();
    let mut clock = 0;
    let mut total = 0;
    for (id, value) in [(1_u32, 1.0_f32), (2, 2.0), (3, 4.0), (4, 8.0)] {
        let chunk = lane.next_chunk(id, t(clock)).unwrap();
        chunk.start();
        let (held, pointer) = {
            let acc = chunk.accumulator.lock().unwrap();
            (acc.buffer().to_vec(), acc.buffer().as_ptr())
        };
        assert_eq!(held, vec![Vec3::ZERO; 4], "chunk {id}");
        pointers.push(pointer);
        apply_frame(
            &chunk.accumulator,
            id,
            chunk.first_sample,
            chunk.samples,
            value,
        );
        total += chunk.samples;
        clock += 1500;
        assert!(matches!(
            lane.chunk_done(id, t(clock)),
            Some(DoneOutcome::Merged(_))
        ));
    }
    assert_ne!(pointers[1], pointers[0], "the first buffer is the sum");
    assert_eq!(pointers[2], pointers[1]);
    assert_eq!(pointers[3], pointers[1]);
    assert_eq!(epoch.remote_snapshot(), (vec![Vec3::splat(15.0); 4], total));
}

/// A drag mid-chunk: the lane hands back the in-flight id to cancel, nothing of the
/// abandoned chunk is merged, and nothing of it -- not even a late `FRAME` still on the
/// wire -- leaks into the next epoch.
#[test]
fn a_drag_mid_chunk_cancels_and_nothing_leaks_into_the_next_epoch() {
    let ctx = Mutex::new(RenderContext::default());
    let epoch1 = Arc::new(LiveEpoch::new(2, 2, 64));
    {
        let mut c = ctx.lock().unwrap();
        c.remote.active = true;
        c.live_epoch = Some(Arc::clone(&epoch1));
    }
    let mut lane1 = LiveLane::new(Arc::clone(&epoch1), true);
    let chunk1 = lane1.next_chunk(1, t(0)).unwrap();
    chunk1.start();
    apply_frame(&chunk1.accumulator, 1, chunk1.first_sample, 3, 5.0);
    assert_eq!(epoch1.remote_done(), 3);

    // The drag: cancel on the wire, abandon the lane, release the context.
    assert_eq!(
        lane1.abandon(),
        Some(1),
        "the in-flight request must be cancelled"
    );
    ctx.lock().unwrap().release_remote();
    assert_eq!(
        epoch1.remote_done(),
        0,
        "an abandoned chunk is never merged"
    );
    {
        let c = ctx.lock().unwrap();
        let (remote_active, has_epoch, dirty) = (c.remote.active, c.live_epoch.is_some(), c.dirty);
        drop(c);
        assert!(!remote_active);
        assert!(!has_epoch);
        assert!(dirty, "local restarts from a clean buffer");
    }
    // A late reply for the abandoned chunk can no longer move the lane.
    assert!(lane1.chunk_done(1, t(5)).is_none());
    assert!(lane1.chunk_failed(1).is_none());

    // The next settle: a brand-new epoch and lane.
    let epoch2 = Arc::new(LiveEpoch::new(2, 2, 64));
    let mut lane2 = LiveLane::new(Arc::clone(&epoch2), true);
    let chunk2 = lane2.next_chunk(2, t(10)).unwrap();
    chunk2.start();
    // A late FRAME for request 1 reaching the new chunk's accumulator is stale.
    let buf = vec![Vec3::splat(99.0); 4];
    let bytes = radiance::encode(&buf);
    let stale = StreamEvent::Frame(FrameHeader::for_payload_sized(1, 0, 3, (2, 2), &bytes));
    let outcome = chunk2
        .accumulator
        .lock()
        .unwrap()
        .apply(&stale, Some(&bytes))
        .unwrap();
    assert_eq!(outcome, ApplyOutcome::StaleDropped);
    // ... and one reaching the OLD accumulator touches only that orphaned buffer.
    apply_frame(&chunk1.accumulator, 1, chunk1.first_sample + 3, 2, 7.0);
    assert_eq!(epoch2.remote_done(), 0);
    assert_eq!(epoch2.remote_snapshot(), (vec![Vec3::ZERO; 4], 0));
}

/// Plays one epoch to completion: the remote lane dispatches chunks (the `fail_*`
/// closure decides after how many samples a chunk dies, `None` = completes) while a
/// local tracer claims 2 samples per "frame". Returns every range each side traced
/// and the final (local, remote) counts.
fn play_epoch(
    target: u32,
    local_lane: bool,
    mut fail_after: impl FnMut(u32) -> Option<u32>,
) -> (Vec<(u32, u32)>, u32, u32, Vec<ChunkVerdict>) {
    let epoch = Arc::new(LiveEpoch::new(1, 1, target));
    let mut lane = LiveLane::new(Arc::clone(&epoch), local_lane);
    let mut traced = Vec::new();
    let mut local_count = 0;
    let mut verdicts = Vec::new();
    let mut request_id = 0;
    let mut clock = 0;
    loop {
        request_id += 1;
        clock += 50;
        if let Some(chunk) = lane.next_chunk(request_id, t(clock)) {
            if let Some(done) = fail_after(request_id) {
                chunk.start();
                let done = done.min(chunk.samples);
                if done > 0 {
                    apply_frame(
                        &chunk.accumulator,
                        request_id,
                        chunk.first_sample,
                        done,
                        1.0,
                    );
                    traced.push((chunk.first_sample, done));
                }
                verdicts.push(lane.chunk_failed(request_id).unwrap());
            } else {
                complete_chunk(&mut lane, &chunk, t(clock + 40));
                traced.push((chunk.first_sample, chunk.samples));
            }
        }
        if local_lane && let Some(range) = epoch.claim_local(2) {
            traced.push((range.first_sample(), range.samples()));
            local_count += range.samples();
        }
        if lane.is_finished() && local_count + epoch.remote_done() >= target {
            break;
        }
        assert!(request_id < 10_000, "the epoch never finished");
    }
    assert!(
        epoch.claim_local(2).is_none(),
        "nothing may be left to trace once the count reached the target"
    );
    traced.sort_unstable();
    (traced, local_count, epoch.remote_done(), verdicts)
}

/// A chunk failing midway keeps its prefix, returns the remainder to the local tracer,
/// and the epoch still ends with EXACTLY `target` samples, each index traced once.
#[test]
fn a_failure_mid_chunk_returns_the_remainder_and_the_final_count_is_exact() {
    let target = 64;
    let (traced, local, remote, verdicts) = play_epoch(target, true, |id| (id == 1).then_some(3));
    assert_eq!(verdicts, vec![ChunkVerdict::Continue]);
    assert_eq!(local + remote, target);
    assert_partition(&traced, 0, target);
}

/// Two failures in a row: the lane gives up for this epoch (exactly one `GaveUp`),
/// and local finishes everything that was not traced, count still exact.
#[test]
fn two_consecutive_failures_give_up_and_local_finishes_exactly() {
    let target = 40;
    let (traced, local, remote, verdicts) = play_epoch(target, true, |id| (id <= 2).then_some(1));
    assert_eq!(verdicts, vec![ChunkVerdict::Continue, ChunkVerdict::GaveUp]);
    assert_eq!(remote, 2, "each failed chunk kept its one-sample prefix");
    assert_eq!(local + remote, target);
    assert_partition(&traced, 0, target);
}

/// `RemoteOnly` has no local tracer: a failed chunk's remainder is retried by the lane
/// itself, and the epoch still ends exact.
#[test]
fn remote_only_retries_its_own_remainder() {
    let target = 20;
    let (traced, local, remote, verdicts) = play_epoch(target, false, |id| (id == 1).then_some(5));
    assert_eq!(verdicts, vec![ChunkVerdict::Continue]);
    assert_eq!(local, 0);
    assert_eq!(remote, target);
    assert_partition(&traced, 0, target);
}

/// A `RemoteOnly` lane takes a returned tail from the cursor's retry pile in the bounded
/// size of its chunk policy: a long tail is split, its head claimed now and the rest kept
/// for the next claim.
#[test]
fn a_remote_only_lane_takes_a_returned_tail_from_the_cursor_pile_in_bounded_chunks() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 1000));
    let tail = epoch.claim_remote(100).unwrap();
    epoch.return_to_local(tail);
    let mut lane = LiveLane::new(Arc::clone(&epoch), false);
    lane.rate = Some(2.0); // 1.5 s at 2 spp/s: chunks of 3 samples.

    let head = lane.next_chunk(1, t(0)).unwrap();
    assert_eq!(
        (head.first_sample, head.samples),
        (0, 3),
        "the head of the tail, not the whole of it"
    );
    // 3 samples in 100 ms: the rate becomes (2 + 30) / 2 = 16 spp/s, chunks of 24 samples.
    complete_chunk(&mut lane, &head, t(100));
    let next = lane.next_chunk(2, t(100)).unwrap();
    assert_eq!(
        (next.first_sample, next.samples),
        (3, 24),
        "the rest of the tail continues where the head stopped"
    );
}

/// A lane that shares the epoch with the local tracer never takes the retry pile: that tail
/// belongs to the tracer, and the lane claims fresh samples past it.
#[test]
fn a_lane_beside_a_local_tracer_leaves_the_retry_pile_alone() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 1000));
    let tail = epoch.claim_remote(100).unwrap();
    epoch.return_to_local(tail);
    let mut lane = LiveLane::new(Arc::clone(&epoch), true);
    let fresh = lane.next_chunk(1, t(0)).unwrap();
    assert_eq!(fresh.first_sample, 100, "fresh samples, not the tail");
    assert_eq!(
        epoch
            .claim_local(1000)
            .map(pleochroma_dispatch::SampleRange::samples),
        Some(100),
        "the tail is still there for the local tracer"
    );
}

/// An 8192 x 8192 epoch (768 MiB of radiance, more than one wire message
/// holds) ends the live lane without a panic, and the samples it claimed stay available to
/// the local tracer.
#[test]
fn an_oversized_frame_ends_the_live_lane_without_a_panic() {
    let epoch = Arc::new(LiveEpoch::new(8192, 8192, 100));
    let mut lane = LiveLane::new(Arc::clone(&epoch), true);
    assert_eq!(
        lane.end_reason(),
        None,
        "a lane that has not ended has no reason"
    );
    assert!(lane.next_chunk(1, t(0)).is_none(), "no chunk can be built");
    assert!(lane.is_finished(), "the lane ended for this epoch");
    // The lane says why it ended, with the frame size.
    assert_eq!(
        lane.end_reason(),
        Some(
            "A picture of 8192x8192 pixels is too large to render on the coordinator. It \
             renders on this computer."
        )
    );
    assert!(lane.next_chunk(2, t(1)).is_none());
    assert_eq!(
        epoch
            .claim_local(100)
            .map(|range| (range.first_sample(), range.samples())),
        Some((0, 8)),
        "the claimed calibration chunk went back to the local tracer"
    );
}

/// `measured_rate` keeps its own whole-dispatch division below `MIN_RATE_SPAN` (a fast worker's
/// calibration chunk still gives a rate), where `marginal_rate` gives none; a chunk that
/// traced nothing or took no time gives none.
#[test]
fn a_short_calibration_chunk_still_gives_a_rate_and_an_empty_one_does_not() {
    let flight = |at: Instant| InFlight {
        request_id: 1,
        dispatched_at: at,
        first_progress: None,
    };
    let start = t(0);
    let short = Duration::from_millis(10);
    assert!(short < pleochroma_dispatch::MIN_RATE_SPAN, "test premise");
    assert_eq!(marginal_rate(8, short), None, "the shared formula refuses");
    let rate = measured_rate(&flight(start), 8, start + short).expect("a rate");
    assert!((rate - 800.0).abs() < 1e-6, "rate {rate}");
    assert_eq!(measured_rate(&flight(start), 0, start + short), None);
    assert_eq!(measured_rate(&flight(start), 8, start), None);
}

// ---- A final-picture (display-only) lane ------------------------------------------

/// A display-only lane asks for the whole budget in ONE request (display frames of
/// separate requests would each show only their own samples), finishes without
/// merging any radiance, and never claims again.
#[test]
fn a_display_only_lane_claims_the_whole_budget_once_and_merges_nothing() {
    let epoch = Arc::new(LiveEpoch::new(2, 2, 256));
    let mut lane = LiveLane::display_only(Arc::clone(&epoch));
    assert!(lane.is_display_only());
    let chunk = lane.next_chunk(7, t(0)).expect("one chunk");
    assert_eq!((chunk.first_sample, chunk.samples), (0, 256));
    // The remote sends display frames only, so the chunk's accumulator stays empty.
    let Some(DoneOutcome::Merged(end)) = lane.chunk_done(7, t(500)) else {
        panic!("a display-only DONE is merged");
    };
    assert_eq!(
        (end.range.first_sample(), end.range.samples(), end.done),
        (0, 256, 256)
    );
    assert!(lane.is_finished());
    assert_eq!(lane.next_chunk(8, t(600)).map(|c| c.samples), None);
    assert_eq!(epoch.remote_done(), 0, "no radiance was ever merged");
}

/// A failed display-only request is retried whole (there is no local lane to hand
/// its range to), and gives up after the usual number of failures in a row.
#[test]
fn a_failed_display_only_request_is_retried_whole() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 64));
    let mut lane = LiveLane::display_only(Arc::clone(&epoch));
    let first = lane.next_chunk(1, t(0)).unwrap();
    assert_eq!(
        lane.chunk_failed(first.request_id),
        Some(ChunkVerdict::Continue)
    );
    let retry = lane.next_chunk(2, t(10)).expect("retried");
    assert_eq!((retry.first_sample, retry.samples), (0, 64));
    assert_eq!(
        lane.chunk_failed(retry.request_id),
        Some(ChunkVerdict::GaveUp)
    );
}

/// A `DONE` that merged no sample is not a completion. Its range goes
/// back, it draws on the failure budget, and repeated empty DONEs give the lane up instead of
/// retrying forever (a `RemoteOnly` lane claims its own retry pile again).
#[test]
fn repeated_empty_dones_exhaust_the_failure_budget_and_give_up() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 64));
    let mut lane = LiveLane::new(Arc::clone(&epoch), false);
    let mut verdicts = Vec::new();
    for id in 1..=MAX_CONSECUTIVE_CHUNK_FAILURES {
        let chunk = lane
            .next_chunk(id, t(u64::from(id)))
            .expect("the range is claimable again");
        // No frame arrived: the accumulator is empty when the DONE comes.
        let Some(DoneOutcome::Empty(verdict)) = lane.chunk_done(chunk.request_id, t(10)) else {
            panic!("an empty DONE");
        };
        verdicts.push(verdict);
    }
    assert_eq!(verdicts, vec![ChunkVerdict::Continue, ChunkVerdict::GaveUp]);
    assert!(lane.is_finished(), "the lane gave up");
    assert_eq!(epoch.remote_done(), 0, "nothing was ever merged");
}

/// A `DONE` with samples is merged, whether the range is complete or short; a display-only
/// one is complete without any radiance, and a foreign one means nothing.
#[test]
fn a_done_with_samples_is_merged() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 64));
    let mut lane = LiveLane::new(Arc::clone(&epoch), false);
    let full = lane.next_chunk(1, t(0)).unwrap();
    assert_eq!(full.samples, 8);
    let end = complete_chunk(&mut lane, &full, t(10));
    assert!(end.is_complete());

    let short = lane.next_chunk(2, t(10)).unwrap();
    short.start();
    apply_frame(&short.accumulator, 2, short.first_sample, 1, 1.0);
    let Some(DoneOutcome::Merged(end)) = lane.chunk_done(2, t(20)) else {
        panic!("a short DONE is merged");
    };
    assert_eq!(end.done, 1);
    assert!(!end.is_complete());

    assert_eq!(lane.chunk_done(99, t(30)), None);

    let mut shown = LiveLane::display_only(Arc::new(LiveEpoch::new(1, 1, 64)));
    shown.next_chunk(7, t(0)).unwrap();
    let Some(DoneOutcome::Merged(end)) = shown.chunk_done(7, t(40)) else {
        panic!("a display-only DONE is merged");
    };
    assert!(end.is_complete());
}
