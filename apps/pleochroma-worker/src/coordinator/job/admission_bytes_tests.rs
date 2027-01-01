//! What the admission of a job charges against the memory budget, byte for byte, at 1 x 1
//! (`--max-job-memory-mib`, as the help states it): 48 bytes per job, 48 per lane, 12 per
//! parked frame (one more than the lanes), and the viewer contribution and HDR map on top.
//! Every figure here is a literal, not the result of the functions under test.

use super::{
    Coordinator, JobConfig, LaneKey, OwnLaneSetup,
    acquire::{LaneSet, TakenLane, own_lane_of},
    plan::{JobPlan, WorkerPick},
    producer::{Job, reserve_lane_frames, run},
    served::LanesRun,
    stream_tests::Wire,
};
use crate::{
    assets::HeldAsset,
    stream_emit::{ContributionSlot, Output, StreamOutcome, StreamSpec, run_stream_with},
};
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_dispatch::{SampleRange, WorkerLane};
use pleochroma_net::{
    messages::{
        PayloadEncoding, RenderRequest, RequestIntent, StreamConfig, TransferMode, content_hash,
    },
    scene::HdrEnvironment,
};
use std::sync::Arc;

/// A `1 x 1` job on a coordinator with the own lane and a budget of `cap` bytes.
fn one_pixel_job(cap: u64) -> Job {
    let coordinator = Coordinator::new(None, Some(OwnLaneSetup::idle()), 0, cap);
    Job {
        coordinator: Arc::new(coordinator),
        viewer: Arc::from("laptop"),
        rates: Arc::default(),
        scene: crate::test_support::scene(1, 1),
        range: SampleRange::new(0, 4).expect("a valid range"),
        intent: RequestIntent::Batch,
        plan: JobPlan {
            own: true,
            workers: WorkerPick::None,
            fifo: false,
            whole_image: false,
            pool: JobConfig::default().batch,
        },
        asset: None,
        contribution: None,
        lanes_run: Arc::new(LanesRun::default()),
    }
}

/// Two lanes that could run the job.
fn two_lanes() -> LaneSet {
    (0..2)
        .map(|_| TakenLane {
            key: LaneKey::Own,
            lane: Arc::new(own_lane_of(&OwnLaneSetup::idle(), RequestIntent::Batch))
                as Arc<dyn WorkerLane>,
            joined: None,
        })
        .collect()
}

/// Runs `job` to its end as the connection does, and returns how the stream ended.
fn outcome_of(job: Job) -> StreamOutcome {
    let request = RenderRequest {
        intent: job.intent,
        request_id: 1,
        scene: job.scene.clone(),
        first_sample: 0,
        samples: 4,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 100,
            preview: None,
        },
    };
    let spec = StreamSpec {
        request: &request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: true,
        final_encoder: None,
    };
    let (mut wire, _hang_up) = Wire::new(None);
    let (outcome, _next) = run_stream_with(&mut wire, &spec, move |sink| run(&job, sink))
        .expect("the stream ends cleanly");
    outcome
}

/// The text of the refusal `job` ends with.
fn refusal_of(job: Job) -> String {
    match outcome_of(job) {
        StreamOutcome::Failed(error) => error.message,
        StreamOutcome::Completed => panic!("the job fitted its budget"),
        StreamOutcome::TracePanicked => panic!("the trace panicked"),
    }
}

/// One lane of a `1 x 1` job costs 120 bytes and two cost 180, and a lane that does
/// not fit is left out. A 36-byte lane or a missing parked frame moves a threshold.
#[test]
fn a_one_pixel_job_needs_120_bytes_for_one_lane_and_180_for_two() {
    // What the job holds before its lanes are charged.
    const BASE: u64 = 48;
    for (cap, lanes, held) in [(119, 0, 48), (120, 1, 120), (179, 1, 120), (180, 2, 180)] {
        let job = one_pixel_job(cap);
        let budget = job.coordinator.budget();
        let base = budget.try_reserve(BASE).expect("the job's own frames fit");
        let reserved = reserve_lane_frames(&job, two_lanes());
        let admitted = reserved.as_ref().map_or(0, |(set, _)| set.len());
        assert_eq!(admitted, lanes, "lanes admitted under {cap} bytes");
        assert_eq!(budget.in_use(), held, "bytes held under {cap} bytes");
        drop(reserved);
        assert_eq!(budget.in_use(), BASE, "the lanes are given back ({cap})");
        drop(base);
        assert_eq!(budget.in_use(), 0);
    }
}

/// The run itself refuses 119 bytes at the lane and renders with 120.
#[test]
fn the_run_of_a_one_pixel_job_fits_in_120_bytes_and_not_in_119() {
    let tight = one_pixel_job(119);
    let coordinator = Arc::clone(&tight.coordinator);
    let refused = refusal_of(tight);
    assert!(
        refused.contains("MiB more of in-flight buffers"),
        "{refused}"
    );
    assert_eq!(coordinator.budget().in_use(), 0);
    let exact = one_pixel_job(120);
    let coordinator = Arc::clone(&exact.coordinator);
    assert!(matches!(outcome_of(exact), StreamOutcome::Completed));
    assert_eq!(coordinator.budget().in_use(), 0);
}

/// An HDR map of 7 encoded bytes, decoded to 2 texels when `decoded`.
fn seven_byte_map(decoded: bool) -> Arc<HeldAsset> {
    let bytes = vec![0_u8; 7];
    let named = HdrEnvironment {
        content_hash: content_hash(&bytes),
        width: 2,
        height: 1,
    };
    let map = decoded
        .then(|| Arc::new(EnvironmentMap::from_rgb(2, 1, vec![[1.0; 3]; 2]).expect("a 2 x 1 map")));
    Arc::new(HeldAsset::new(named, Arc::new(bytes), map))
}

/// The viewer contribution (12 bytes per pixel), the encoded map (its 7 bytes) and
/// the decoded texels (12 bytes each) add to the job's 48 bytes, one on top of the other.
///
/// One byte under `48 + extra` the job itself is refused; at `48 + extra` it is admitted and
/// only its lane finds no room. Leaving an extra out, or taking the larger of two instead of
/// their sum, moves the first refusal.
#[test]
fn the_contribution_and_the_hdr_map_add_to_the_jobs_own_bytes() {
    for (contribution, map, extra) in [
        (false, None, 0),
        (true, None, 12),
        (false, Some(false), 7),
        (false, Some(true), 7 + 24),
        (true, Some(true), 12 + 7 + 24),
    ] {
        let job = |cap: u64| {
            let mut job = one_pixel_job(cap);
            let tail = SampleRange::new(4, 1).expect("the sample after the share");
            job.contribution = contribution.then(|| Arc::new(ContributionSlot::new(tail, 1, 1)));
            job.asset = map.map(seven_byte_map);
            job
        };
        let under = refusal_of(job(47 + extra));
        assert!(
            under.contains("MiB of in-flight buffers"),
            "{extra}: {under}"
        );
        let exact = job(48 + extra);
        let coordinator = Arc::clone(&exact.coordinator);
        let at = refusal_of(exact);
        assert!(
            at.contains("MiB more of in-flight buffers"),
            "{extra}: {at}"
        );
        assert_eq!(coordinator.budget().in_use(), 0, "{extra}");
    }
}
