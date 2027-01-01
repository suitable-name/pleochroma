use super::super::{CtxBase, cancel_tests::capture, with_export_ctx};
use super::*;
use crate::bridge::export_thread::batch::BatchEnd;
use pleochroma::renderer::gpu_backend::GpuBackend;

/// With no offset the absolute index is the count. An offset shifts every index that reaches
/// the accumulators (the cursor, the calibration probes) alike, and a sum past the largest
/// index saturates instead of wrapping.
#[test]
fn the_absolute_sample_index_is_the_count_without_an_offset() {
    for done in [0, 1, 3, 4096, u32::MAX] {
        assert_eq!(absolute_sample(0, done), done);
    }
    assert_eq!(absolute_sample(16_384, 0), 16_384);
    assert_eq!(absolute_sample(16_384, 5), 16_389);
    assert_eq!(absolute_sample(u32::MAX, 5), u32::MAX);
}

/// A calibration probe that advances the absolute index by `n` advances the sample count
/// by `n`, whatever the offset.
#[test]
fn a_probe_advances_the_count_by_the_samples_it_traced() {
    for offset in [0, 7, 16_384] {
        let before = 2;
        let mut absolute = absolute_sample(offset, before);
        absolute += 3;
        assert_eq!(absolute.saturating_sub(offset), before + 3);
    }
}

#[test]
fn a_snapshot_render_still_ends_its_claims_on_the_snapshot_points() {
    for ((chunk, base, traced), (samples, limit)) in [
        ((10, None, 5), (10, 64)),
        ((1, Some(0), 15), (1, 1)),
        ((10, Some(0), 0), (10, 16)),
        ((10, Some(2), 10), (4, 4)),
        ((64, Some(0), 4096), (64, 64)),
    ] {
        assert_eq!(
            claim_size_of(chunk, base, traced),
            ClaimSize { samples, limit },
            "({chunk}, {base:?}, {traced})"
        );
    }
}

#[test]
fn a_missing_card_buffer_adds_nothing() {
    let mut accum = vec![Vec3::ONE; 2];
    merge_lane_buffers(&mut accum, None, None);
    assert_eq!(accum, [Vec3::ONE; 2]);
    let ones = [Vec3::ONE; 2];
    merge_lane_buffers(&mut accum, None, Some(&ones));
    assert_eq!(accum, [Vec3::splat(2.0); 2]);
}

#[test]
fn a_carried_split_without_a_buffer_is_dropped() {
    let scene = capture();
    let (gpu, cancel) = (GpuBackend::disabled(), AtomicBool::new(false));
    let job = RenderJob {
        scene: &scene,
        cam_yaw: scene.yaw,
        cam_pitch: scene.pitch,
        width: 8,
        height: 8,
        samples_per_pixel: 32,
        sample_offset: 0,
        compute_target: ComputeTarget::LocalOnly,
        worker: None,
        cancel: &cancel,
    };
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (8, 8),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context is built");
            let (mut accum, mut card) = (vec![Vec3::ZERO; 64], vec![Vec3::ZERO; 64]);
            let split = |buffers: (&mut [Vec3], Option<&mut [Vec3]>)| {
                let mut done = 0;
                starting_split(
                    ctx,
                    &job,
                    LocalComputeTarget::CpuGpu,
                    Some(0.5),
                    false,
                    &mut done,
                    buffers,
                )
            };
            assert_eq!(split((&mut accum, None)), None);
            assert_eq!(split((&mut accum, Some(&mut card))), Some(0.5));
        },
    );
}

#[test]
fn the_outcome_of_a_refused_lane_depends_on_who_else_renders() {
    let error = std::io::Error::other("no");
    let sentence = "The remote lane could not start: the worker thread could not be created (no).";
    let (local, note) = both::refused_lane(true, &error);
    assert_eq!(local.fatal, None);
    assert_eq!(local.final_rate, None);
    assert_eq!(note, Some(format!("{sentence} Rendering locally only.")));

    let (remote, note) = both::refused_lane(false, &error);
    assert_eq!(remote.fatal.as_deref(), Some(sentence));
    assert_eq!(remote.final_rate, None);
    assert_eq!(note, None);
}

#[test]
fn a_refused_remote_lane_leaves_the_picture_to_the_local_lane() {
    use super::super::cancel_tests::{Card, with_scripted_ctx};
    use crate::harness_support::refuse_next_thread;

    let cancel = AtomicBool::new(false);
    let card = Card::default();
    with_scripted_ctx(&card, &cancel, |ctx| {
        let local_rate = LocalRate::starting_at(None);
        let make_setup = |run_local| LaneSetup {
            ctx,
            cursor: SampleCursor::new(0, 8),
            local_claim_size: 8,
            snapshot_base: None,
            width: 8,
            height: 8,
            cancel: &cancel,
            fallback_to_local: run_local,
            run_local,
            local_rate: &local_rate,
        };
        let capability = RemoteCapability {
            worker: WorkerSettings { address: "127.0.0.1:0".to_owned(), ..WorkerSettings::default() },
            max_pixels: 64,
            hdr: false,
            coordinator: false,
            zoning: false,
        };
        let scene = ctx.scene;
        let scene_state = remote::scene_state_from_snapshot(scene, 8, 8, scene.yaw, scene.pitch);
        let progress = RemoteProgress::new(64);
        let lane = RemoteLane {
            rate: 1.0,
            capability: &capability,
            scene_state: &scene_state,
            progress: &progress,
        };
        let mut expected = [Vec3::ZERO; 64];
        let normal = run_lanes(&make_setup(true), None, &mut None, &mut expected, None, |_, _, _| {});
        assert_eq!(normal.fatal, None);

        let mut locally = [Vec3::ZERO; 64];
        let setup = make_setup(true);
        let fault = refuse_next_thread("export-remote-lane");
        let mut completed = 0;
        let local = run_lanes(
            &setup, Some(lane), &mut None, &mut locally, None, |done, _, _| completed = done,
        );
        assert!(fault.reached());
        assert_eq!(local.fatal, None);
        assert_eq!(local.final_rate, None);
        assert_eq!(completed, 8);
        assert!(setup.cursor.claim(1).is_none());
        let bits = |pixel: Vec3| pixel.to_array().map(f32::to_bits);
        assert_eq!(locally.map(bits), expected.map(bits));
        let sentence = "The remote lane could not start: the worker thread could not be created (refused by the UI harness).";
        assert_eq!(
            ctx.take_cache_note().map(ProgressNote::into_text),
            Some(format!("{sentence} Rendering locally only.")),
        );

        let mut remote_pixels = [Vec3::ZERO; 64];
        let fault = refuse_next_thread("export-remote-lane");
        let mut callbacks = 0;
        let remote = run_lanes(
            &make_setup(false), Some(lane), &mut None, &mut remote_pixels, None,
            |_, _, _| callbacks += 1,
        );
        assert!(fault.reached());
        assert_eq!(remote.fatal.as_deref(), Some(sentence));
        assert_eq!(remote.final_rate, None);
        assert_eq!(callbacks, 0);
        assert_eq!(remote_pixels, [Vec3::ZERO; 64]);
        assert!(ctx.take_cache_note().is_none());
    });
}

#[test]
fn only_a_failure_of_the_local_lane_stops_the_remote_one() {
    for (end, answer, raised) in [
        (BatchEnd::Done, None, false),
        (BatchEnd::Cancelled, None, false),
        (BatchEnd::Abandoned, None, false),
        (BatchEnd::Failed("no".into()), Some("no".to_owned()), true),
    ] {
        let (cancel, abandoned) = (AtomicBool::new(false), AtomicBool::new(false));
        let stop = LaneStop {
            cancel: &cancel,
            abandoned: &abandoned,
        };
        assert_eq!(both::local_end(stop, end), answer);
        assert_eq!(abandoned.load(Ordering::Relaxed), raised);
        assert!(!cancel.load(Ordering::Relaxed));
    }
}

/// A panic of the local loop stops the remote lane, so the scope does not wait for the whole
/// budget. The bound of the wait only turns a missing guard into a failure instead of a test
/// that never ends.
#[test]
fn a_panic_of_the_local_lane_ends_the_remote_one() {
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || sent.send(run_with_a_panicking_local_lane()));
    let (payload, abandoned, cancelled, done, exhausted) = received
        .recv_timeout(std::time::Duration::from_secs(120))
        .expect("the remote lane was stopped");
    assert_eq!(payload, Some("local"));
    assert!(abandoned && done);
    assert!(!cancelled);
    assert!(!exhausted, "samples are left");
}

/// The settings of a worker that is not there: every request to it fails at once.
fn unreachable_worker() -> WorkerSettings {
    WorkerSettings {
        address: "127.0.0.1:1".to_owned(),
        ..WorkerSettings::default()
    }
}

/// Runs both lanes against a worker that is not there, with a local lane that panics at its
/// first report: the panic's payload, the flags `abandoned`, `cancel` and `remote_lane_done`,
/// and whether the shared pool ran dry.
fn run_with_a_panicking_local_lane() -> (Option<&'static str>, bool, bool, bool, bool) {
    use super::super::{CtxBase, cancel_tests::capture, with_export_ctx};
    use pleochroma::renderer::gpu_backend::GpuBackend;
    use std::panic::{self, AssertUnwindSafe};

    let scene = capture();
    let gpu = GpuBackend::disabled();
    let cancel = AtomicBool::new(false);
    let abandoned = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (4, 4),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context is built");
            let local_rate = LocalRate::starting_at(None);
            let setup = LaneSetup {
                ctx,
                cursor: SampleCursor::new(0, 1_000_000),
                local_claim_size: local_chunk_size(1_000_000),
                snapshot_base: None,
                width: 4,
                height: 4,
                cancel: &cancel,
                fallback_to_local: true,
                run_local: true,
                local_rate: &local_rate,
            };
            let capability = RemoteCapability {
                worker: unreachable_worker(),
                max_pixels: 1 << 20,
                hdr: false,
                coordinator: false,
                zoning: false,
            };
            let state = remote::scene_state_from_snapshot(&scene, 4, 4, scene.yaw, scene.pitch);
            let progress = RemoteProgress::new(16);
            let shared = SharedLanes {
                cursor: &setup.cursor,
                stop: LaneStop {
                    cancel: &cancel,
                    abandoned: &abandoned,
                },
                remote_lane_done: &done,
                local_rate: &local_rate,
            };
            let job = RemoteLaneJob {
                capability: &capability,
                scene_state: &state,
                progress: &progress,
                width: 4,
                height: 4,
                initial_rate: 1.0,
                fallback_to_local: true,
            };
            let mut accum = vec![Vec3::ZERO; 16];
            let mut gpu_frac = None;
            let unwound = panic::catch_unwind(AssertUnwindSafe(|| {
                both::run_both(
                    &setup,
                    shared,
                    &job,
                    &mut gpu_frac,
                    (&mut accum, None),
                    |_, _, _| panic::resume_unwind(Box::new("local")),
                )
            }));
            let payload = unwound
                .err()
                .and_then(|payload| payload.downcast_ref::<&str>().copied());
            (
                payload,
                abandoned.load(Ordering::Relaxed),
                cancel.load(Ordering::Relaxed),
                done.load(Ordering::Acquire),
                setup.cursor.shared_pool_exhausted(),
            )
        },
    )
}

/// A speed measured before the coordinator changed says nothing about the next frame.
#[test]
fn a_speed_of_the_old_backend_is_not_carried_to_the_next_frame() {
    let changed = || {
        Some(RemoteCapability {
            worker: WorkerSettings::default(),
            max_pixels: 1 << 20,
            hdr: false,
            coordinator: true,
            zoning: false,
        })
    };
    for (final_rate, capability, planned, carried, next) in [
        (Some(3.0), None, Some(2.0), Some(1.0), Some(3.0)),
        (None, None, Some(2.0), Some(1.0), Some(2.0)),
        (None, None, None, Some(1.0), Some(1.0)),
        (None, None, Some(0.0), None, None),
        (None, changed(), Some(2.0), Some(1.0), None),
        (Some(3.0), changed(), Some(2.0), None, Some(3.0)),
    ] {
        let outcome = remote::RemoteLaneOutcome {
            fatal: None,
            final_rate,
            capability,
        };
        assert_eq!(next_remote_rate(&outcome, planned, carried), next);
    }
}
