//! Tests of the hybrid sub-batch split: the verdict rule, cancel and decline paths with a CPU
//! twin standing in for the GPU, and the once-per-request scene inputs.

use super::*;
use crate::{
    assets::TrayRef,
    render_core::{
        hold_cpu_threads,
        hybrid::twin::{CpuTwin, Twin},
    },
    test_support::{WAIT, scene},
};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{FieldSolveFailures, InjectedFieldSolveFailure},
    },
};
use std::sync::{Mutex, atomic::Ordering, mpsc};

/// A sub-batch whose CPU share never ran is never accepted, whatever the GPU
/// did, and a declined GPU share is not retraced into a buffer that lacks the CPU share.
#[test]
fn a_sub_batch_whose_cpu_share_never_ran_is_discarded_whatever_the_gpu_did() {
    for gpu in [
        GpuAccumulate::Done,
        GpuAccumulate::Declined("test: the GPU declines"),
        GpuAccumulate::Cancelled,
    ] {
        assert_eq!(
            batch_verdict(false, gpu),
            BatchVerdict::Discard,
            "CPU share missing, GPU {gpu:?}"
        );
    }
}

#[test]
fn a_sub_batch_with_a_complete_cpu_share_follows_the_gpu_outcome() {
    assert_eq!(
        batch_verdict(true, GpuAccumulate::Done),
        BatchVerdict::Accept
    );
    assert_eq!(
        batch_verdict(true, GpuAccumulate::Declined("test: the GPU declines")),
        BatchVerdict::RetraceGpuShare
    );
    assert_eq!(
        batch_verdict(true, GpuAccumulate::Cancelled),
        BatchVerdict::Discard
    );
}

/// End to end: the CPU share queues for permits that another request holds,
/// `cancel` is set, and the sub-batch reports `false` without touching the split.
#[test]
fn a_cancelled_cpu_share_discards_the_sub_batch_and_keeps_the_split() {
    let scene = scene(8, 8);
    let gpu = GpuBackend::disabled();
    let cancel = AtomicBool::new(true);
    let camera = scene_camera(&scene).expect("the test scene's camera is valid");
    let prep = PreparedTrace::new(&scene);
    let zones = build_zones(&prep).expect("the test scene's material prepares");
    let kit = CpuKit::unpooled(&prep, &zones);
    let hdr_map = crate::assets::resolved_hdr_map(&scene);
    let environment =
        crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
    let batch = SplitBatch {
        gpu: &gpu,
        prep: &kit,
        camera: &camera,
        environment,
        first_sample: 0,
        threads: 1,
        gpu_share: 2,
        cpu_share: 2,
        frac: 0.5,
        cancel: &cancel,
        hooks: SplitHooks::default(),
    };
    let never = AtomicBool::new(false);
    let _held = hold_cpu_threads(usize::MAX, &never).expect("the pool is not cancelled");
    let mut buffer = vec![Vec3::ZERO; 64];
    let mut gpu_buf = Vec::new();
    let mut gpu_frac = Some(0.5);
    assert!(!batch.run(&mut buffer, &mut gpu_buf, &mut gpu_frac));
    assert_eq!(gpu_frac, Some(0.5), "a discarded sub-batch blends nothing");
}

/// A CPU share cancelled between rows (the permits were free, `cancel` is up when the
/// threads claim their first row) leaves a missing or partial share in the buffer. A
/// declined GPU share is then not retraced onto it, the sub-batch is discarded and the
/// split is kept.
#[test]
fn a_cpu_share_cancelled_mid_pass_discards_the_sub_batch_and_keeps_the_split() {
    let scene = scene(8, 8);
    let gpu = GpuBackend::disabled();
    let cancel = AtomicBool::new(true);
    let camera = scene_camera(&scene).expect("the test scene's camera is valid");
    let prep = PreparedTrace::new(&scene);
    let zones = build_zones(&prep).expect("the test scene's material prepares");
    let kit = CpuKit::unpooled(&prep, &zones);
    let hdr_map = crate::assets::resolved_hdr_map(&scene);
    let environment =
        crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
    let batch = SplitBatch {
        gpu: &gpu,
        prep: &kit,
        camera: &camera,
        environment,
        first_sample: 0,
        threads: 1,
        gpu_share: 2,
        cpu_share: 2,
        frac: 0.5,
        cancel: &cancel,
        hooks: SplitHooks::default(),
    };
    let mut buffer = vec![Vec3::ZERO; 64];
    let mut gpu_buf = Vec::new();
    let mut gpu_frac = Some(0.5);
    assert!(!batch.run(&mut buffer, &mut gpu_buf, &mut gpu_frac));
    assert_eq!(gpu_frac, Some(0.5), "a discarded sub-batch blends nothing");
}

/// Runs one 2 + 2 sample sub-batch of an 8 x 8 scene with a twin in `mode`; the result of
/// `run`, the summed buffer and the split afterwards.
fn run_twin(mode: Twin) -> (bool, Vec<Vec3>, Option<f64>) {
    run_twin_cancelled(mode, false)
}

/// [`run_twin`] with `cancel` already up when `cancelled`: the twin ignores the flag, the CPU
/// share sees it.
fn run_twin_cancelled(mode: Twin, cancelled: bool) -> (bool, Vec<Vec3>, Option<f64>) {
    let scene = scene(8, 8);
    let twin = CpuTwin {
        scene: &scene,
        mode,
    };
    let cancel = AtomicBool::new(cancelled);
    let camera = scene_camera(&scene).expect("the test scene's camera is valid");
    let prep = PreparedTrace::new(&scene);
    let zones = build_zones(&prep).expect("the test scene's material prepares");
    let kit = CpuKit::unpooled(&prep, &zones);
    let hdr_map = crate::assets::resolved_hdr_map(&scene);
    let environment =
        crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
    let batch = SplitBatch {
        gpu: &twin,
        prep: &kit,
        camera: &camera,
        environment,
        first_sample: 0,
        threads: 1,
        gpu_share: 2,
        cpu_share: 2,
        frac: 0.5,
        cancel: &cancel,
        hooks: SplitHooks::default(),
    };
    let mut buffer = vec![Vec3::ZERO; 64];
    let mut gpu_buf = Vec::new();
    let mut gpu_frac = Some(0.5);
    let ran = batch.run(&mut buffer, &mut gpu_buf, &mut gpu_frac);
    (ran, buffer, gpu_frac)
}

/// The four samples traced on the CPU alone, as the split must add up to.
fn cpu_only_sum() -> Vec<Vec3> {
    crate::render_core::trace_samples(&scene(8, 8), 0, 4, 1)
}

fn assert_adds_up(actual: &[Vec3], expected: &[Vec3]) {
    assert_eq!(
        (actual.len(), expected.len()),
        (64, 64),
        "both images are 8 x 8"
    );
    for (index, (a, e)) in actual.iter().zip(expected).enumerate() {
        assert!(
            a.is_finite() && e.is_finite(),
            "pixel {index}: {a:?} vs {e:?}"
        );
        let scale = a.abs().max(e.abs()).max(Vec3::splat(1e-6));
        let rel = (*a - *e).abs() / scale;
        assert!(rel.max_element() < 1e-3, "pixel {index}: {a:?} vs {e:?}");
    }
}

/// An accepted 2 + 2 batch blends the split with the two engines' own times. Equal
/// times keep 0.5; a GPU three times as fast gives 0.7 x 0.5 + 0.3 x 0.75, the reverse
/// 0.7 x 0.5 + 0.3 x 0.25. Fails if the times are swapped, the blend is skipped or constant,
/// the estimate is dropped or a share is lost or counted twice.
#[test]
fn an_accepted_batch_blends_the_split_from_the_measured_times() {
    let expected_sum = cpu_only_sum();
    for (gpu_ms, cpu_ms, expected) in [(1, 1, 0.5), (1, 3, 0.575), (3, 1, 0.425)] {
        let calls = RefCell::new(Vec::new());
        let on_cpu_start =
            |first: u32, samples: u32| calls.borrow_mut().push(("cpu", first, samples));
        let gpu_calls = Mutex::new(Vec::new());
        let (ran, sum, frac) = run_watched(
            Twin::Traces,
            |share| gpu_calls.lock().unwrap().push(share),
            SplitHooks {
                times: Some((Duration::from_millis(gpu_ms), Duration::from_millis(cpu_ms))),
                on_cpu_start: Some(&on_cpu_start),
                ran: None,
            },
        );
        assert!(ran);
        assert_eq!(*gpu_calls.lock().unwrap(), [(0, 2)]);
        assert_eq!(*calls.borrow(), [("cpu", 2, 2)]);
        let frac = frac.expect("an accepted batch keeps an estimate");
        assert!(
            (frac - expected).abs() < 1e-12,
            "GPU {gpu_ms} ms, CPU {cpu_ms} ms: {frac} instead of {expected}"
        );
        assert_adds_up(&sum, &expected_sum);
    }
}

/// The two shares really run at once: each side signals its start and waits for the other's
/// before it asks for CPU permits, so a dispatch that runs one after the other never meets.
/// No time is compared; the blended split stays within what two positive times can give.
#[test]
fn the_two_shares_of_a_split_run_at_once() {
    let (gpu_started, gpu_start) = mpsc::channel();
    let (cpu_started, start_of_cpu) = mpsc::channel();
    let start_of_cpu = Mutex::new(start_of_cpu);
    let gpu_met = AtomicBool::new(false);
    let cpu_met = RefCell::new(false);
    let on_cpu_start = |_: u32, _: u32| {
        cpu_started.send(()).expect("the GPU side listens");
        *cpu_met.borrow_mut() = gpu_start.recv_timeout(WAIT).is_ok();
    };
    let (ran, sum, frac) = run_watched(
        Twin::Traces,
        |_| {
            gpu_started.send(()).expect("the CPU side listens");
            let met = start_of_cpu.lock().unwrap().recv_timeout(WAIT).is_ok();
            gpu_met.store(met, Ordering::Relaxed);
        },
        SplitHooks {
            on_cpu_start: Some(&on_cpu_start),
            ..SplitHooks::default()
        },
    );
    assert!(gpu_met.load(Ordering::Relaxed) && *cpu_met.borrow());
    assert!(ran);
    assert_adds_up(&sum, &cpu_only_sum());
    let frac = frac.expect("an accepted batch keeps an estimate");
    assert!((0.35..=0.65).contains(&frac), "{frac}");
}

/// A refused helper thread costs time and nothing else: the calling thread traces both shares,
/// the sum, the split and the noted ranges are those of a run with a helper.
#[test]
fn a_split_without_a_helper_thread_adds_up_and_keeps_the_split() {
    let refused = pleochroma::share_out::refuse_helpers(0);
    let watched = |mode| {
        let gpu_calls = Mutex::new(Vec::new());
        let noted = RefCell::new(Vec::new());
        let on_cpu_start = |_: u32, _: u32| {};
        let outcome = run_watched(
            mode,
            |share| gpu_calls.lock().unwrap().push(share),
            SplitHooks {
                times: Some((Duration::from_millis(1), Duration::from_millis(3))),
                on_cpu_start: Some(&on_cpu_start),
                ran: Some(&noted),
            },
        );
        (
            outcome,
            noted.into_inner(),
            gpu_calls.into_inner().unwrap(),
        )
    };

    let ((ran, sum, frac), noted, calls) = watched(Twin::Traces);
    assert!(ran);
    assert_adds_up(&sum, &cpu_only_sum());
    let frac = frac.expect("an accepted batch keeps an estimate");
    assert!((frac - 0.575).abs() < 1e-12, "{frac}");
    assert_eq!(
        noted,
        [
            EngineRange::new(Engine::Gpu, 0, 2),
            EngineRange::new(Engine::Cpu, 2, 2)
        ]
    );
    assert_eq!(calls, [(0, 2)]);

    let ((ran, sum, frac), _, _) = watched(Twin::Declines);
    assert!(ran);
    assert_adds_up(&sum, &cpu_only_sum());
    assert_eq!(frac, None);

    let ((ran, _, frac), _, _) = watched(Twin::Cancels);
    assert!(!ran);
    assert_eq!(frac, Some(0.5));

    assert_eq!(refused.refused(), 3, "one helper for each run");
}

/// The image check refuses a buffer that lacks its last pixel, so a shortened result
/// cannot pass the comparison.
#[test]
#[should_panic(expected = "both images are 8 x 8")]
fn a_shortened_image_fails_the_comparison() {
    let full = cpu_only_sum();
    assert_adds_up(&full[..63], &full);
}

/// A twin that runs `on_share` with its range before it traces.
struct WatchedTwin<'a, F> {
    twin: CpuTwin<'a>,
    on_share: F,
}

impl<F: Fn((u32, u32)) + Sync> GpuShare for WatchedTwin<'_, F> {
    fn accumulate(
        &self,
        share: GpuShareRange<'_, '_, '_>,
        out: &mut [Vec3],
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        (self.on_share)((share.first_sample, share.samples));
        self.twin.accumulate(share, out, cancel, lost)
    }
}

/// The ranges noted for a sub-batch name the engine that really traced them: both for an
/// accepted one, the CPU for both after a declined GPU share, nothing for a discarded one.
/// Fails if a discarded share is noted or a retraced share is credited to the GPU.
#[test]
fn the_noted_ranges_name_the_engine_that_traced_them() {
    let noted = |mode| {
        let ran = RefCell::new(Vec::new());
        run_watched(
            mode,
            |_| {},
            SplitHooks {
                ran: Some(&ran),
                ..SplitHooks::default()
            },
        );
        ran.into_inner()
    };
    let cpu = |first| EngineRange::new(Engine::Cpu, first, 2);
    assert_eq!(
        noted(Twin::Traces),
        [EngineRange::new(Engine::Gpu, 0, 2), cpu(2)]
    );
    assert_eq!(noted(Twin::Declines), [cpu(0), cpu(2)]);
    assert_eq!(noted(Twin::Cancels), []);
}

/// Runs one 2 + 2 sample sub-batch of an 8 x 8 scene from a 0.5 split over a watched twin in
/// `mode`.
fn run_watched(
    mode: Twin,
    on_share: impl Fn((u32, u32)) + Sync,
    hooks: SplitHooks<'_>,
) -> (bool, Vec<Vec3>, Option<f64>) {
    let scene = scene(8, 8);
    let twin = WatchedTwin {
        twin: CpuTwin {
            scene: &scene,
            mode,
        },
        on_share,
    };
    let cancel = AtomicBool::new(false);
    let camera = scene_camera(&scene).expect("the test scene's camera is valid");
    let prep = PreparedTrace::new(&scene);
    let zones = build_zones(&prep).expect("the test scene's material prepares");
    let kit = CpuKit::unpooled(&prep, &zones);
    let hdr_map = crate::assets::resolved_hdr_map(&scene);
    let environment =
        crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
    let batch = SplitBatch {
        gpu: &twin,
        prep: &kit,
        camera: &camera,
        environment,
        first_sample: 0,
        threads: 1,
        gpu_share: 2,
        cpu_share: 2,
        frac: 0.5,
        cancel: &cancel,
        hooks,
    };
    let mut buffer = vec![Vec3::ZERO; 64];
    let mut gpu_buf = Vec::new();
    let mut gpu_frac = Some(0.5);
    let ran = batch.run(&mut buffer, &mut gpu_buf, &mut gpu_frac);
    (ran, buffer, gpu_frac)
}

/// A GPU share that declines mid-batch is retraced on the CPU: the sum still
/// equals the CPU-only trace, and the GPU is no longer offered work. Fails if the retrace
/// is skipped (samples missing) or run twice (samples doubled).
#[test]
fn a_declined_gpu_share_is_retraced_to_the_cpu_only_sum_and_the_split_is_cleared() {
    let (ran, sum, frac) = run_twin(Twin::Declines);
    assert!(ran);
    assert_adds_up(&sum, &cpu_only_sum());
    assert_eq!(frac, None);
}

/// A GPU share that finishes while the CPU share is cancelled (the twin ignores `cancel`)
/// is still discarded: the CPU rows are missing. Fails if `dispatch_concurrently` reports
/// the CPU share as traced whatever `trace_prepared_timed` said.
#[test]
fn a_finished_gpu_share_does_not_save_a_cancelled_cpu_share() {
    let (ran, _, frac) = run_twin_cancelled(Twin::Traces, true);
    assert!(!ran);
    assert_eq!(frac, Some(0.5), "a discarded sub-batch blends nothing");
}

/// A declined GPU share beside a cancelled CPU share is not retraced onto the missing rows:
/// the sub-batch is discarded and the split stays.
#[test]
fn a_declined_gpu_share_beside_a_cancelled_cpu_share_discards_the_sub_batch() {
    let (ran, _, frac) = run_twin_cancelled(Twin::Declines, true);
    assert!(!ran);
    assert_eq!(frac, Some(0.5));
}

/// A GPU share cancelled during the batch discards it, and the split is kept.
#[test]
fn a_cancelled_gpu_share_discards_the_sub_batch_and_keeps_the_split() {
    let (ran, _, frac) = run_twin(Twin::Cancels);
    assert!(!ran);
    assert_eq!(frac, Some(0.5));
}

/// A hybrid sub-batch builds the per-scene inputs (surfaces, finishes, material,
/// plane table) once for both engines, not once per engine; and a caller that loops over the
/// sub-batches of a request builds them once for all of them.
#[test]
fn the_scene_inputs_are_built_once_per_request_and_not_once_per_sub_batch() {
    use crate::render_core::prepared::built_on_this_thread;
    let scene = scene(8, 8);
    let gpu = GpuBackend::disabled();
    let never = AtomicBool::new(false);
    let input = |prepared| HybridInput {
        scene: &scene,
        range: SampleSpan::new(0, 4),
        threads: 1,
        cancel: &never,
        tray: TrayRef::default(),
        prepared,
        rows: None,
    };
    // A split sub-batch with no caller-held value: one build, shared by both halves.
    let before = built_on_this_thread();
    let mut bufs = HybridBuffers::default();
    let mut gpu_frac = Some(0.5);
    assert!(
        hybrid_trace_into(&gpu, input(None), &mut gpu_frac, &mut bufs)
            .expect("the test scene's camera is valid")
    );
    assert_eq!(built_on_this_thread() - before, 1);
    // Three sub-batches of one request over one value: no further build.
    let prep = PreparedTrace::new(&scene);
    let zones = build_zones(&prep).expect("the test scene's material prepares");
    let kit = CpuKit::unpooled(&prep, &zones);
    let before = built_on_this_thread();
    for _ in 0..3 {
        let mut gpu_frac = Some(0.5);
        assert!(
            hybrid_trace_into(&gpu, input(Some(&kit)), &mut gpu_frac, &mut bufs)
                .expect("the test scene's camera is valid")
        );
    }
    assert_eq!(built_on_this_thread(), before);
    // The shared value traces the same sums as a built-per-call one.
    let mut fresh = HybridBuffers::default();
    assert!(
        hybrid_trace_into(&gpu, input(None), &mut Some(0.5), &mut fresh)
            .expect("the test scene's camera is valid")
    );
    assert_eq!(bufs.sum, fresh.sum);
}

/// The input bundle reaches the CPU-only path of `hybrid_trace_into` unchanged.
#[test]
fn a_sub_batch_without_a_gpu_share_traces_the_whole_range_on_the_cpu() {
    let scene = scene(8, 8);
    let gpu = GpuBackend::disabled();
    let never = AtomicBool::new(false);
    let mut gpu_frac = None;
    let mut bufs = HybridBuffers::default();
    let input = HybridInput {
        scene: &scene,
        range: SampleSpan::new(3, 2),
        threads: 1,
        cancel: &never,
        tray: TrayRef::default(),
        prepared: None,
        rows: None,
    };
    assert!(
        hybrid_trace_into(&gpu, input, &mut gpu_frac, &mut bufs)
            .expect("the test scene's camera is valid")
    );
    assert_eq!(bufs.sum, crate::render_core::trace_samples(&scene, 3, 2, 1));
}

/// A sub-batch counts its CPU rows on the counter its input carries (the kit it builds
/// itself) or its caller's kit carries, and on no thread-local: a input with neither counts
/// nothing.
#[test]
fn a_sub_batch_counts_its_cpu_rows_on_the_counter_it_carries() {
    use crate::render_core::row_progress::{OnRow, RowSink};

    let scene = scene(8, 8);
    let gpu = GpuBackend::disabled();
    let never = AtomicBool::new(false);
    let input = |prepared, rows| HybridInput {
        scene: &scene,
        range: SampleSpan::new(3, 2),
        threads: 1,
        cancel: &never,
        tray: TrayRef::default(),
        prepared,
        rows,
    };
    // Counts rows only: a wait for processors behind other tests adds nothing.
    let (own, held, none) = (OnRow::new(|| {}), OnRow::new(|| {}), OnRow::new(|| {}));
    let mut bufs = HybridBuffers::default();
    assert!(
        hybrid_trace_into(&gpu, input(None, Some(&own)), &mut None, &mut bufs)
            .expect("the test scene's camera is valid")
    );
    let prep = PreparedTrace::new(&scene);
    let zones = build_zones(&prep).expect("the test scene's material prepares");
    let kit = CpuKit::unpooled(&prep, &zones).counting(Some(&held));
    assert!(
        hybrid_trace_into(&gpu, input(Some(&kit), None), &mut None, &mut bufs)
            .expect("the test scene's camera is valid")
    );
    assert!(
        hybrid_trace_into(&gpu, input(None, None), &mut None, &mut bufs)
            .expect("the test scene's camera is valid")
    );
    assert_eq!((own.rows(), held.rows(), none.rows()), (8, 8, 0));
}

/// A GPU stand-in that answers `outcome` and, like the backend, hands out what its share lost
/// only when that is `Done`.
struct LossyShare {
    outcome: GpuAccumulate,
    lost: FrameSolveReport,
}

impl GpuShare for LossyShare {
    fn accumulate(
        &self,
        _share: GpuShareRange<'_, '_, '_>,
        _out: &mut [Vec3],
        _cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        if self.outcome == GpuAccumulate::Done {
            lost.merge(self.lost.clone());
        }
        self.outcome
    }
}

/// The request's collector gets the losses of both halves of an accepted sub-batch, each
/// once; a declined GPU share leaves the processor's own losses of both ranges; a discarded
/// sub-batch leaves nothing. Fails when the split drops the graphics card's report, adds it
/// twice, or keeps it for a sub-batch it throws away.
#[test]
fn a_split_sub_batch_hands_each_halfs_losses_to_the_collector_once() {
    let mut stone = scene(8, 8);
    stone.material = GemMaterial::by_name("Zircon").expect("built-in material");
    stone.planes = StandardGemCuts::standard_round_brilliant();
    (stone.yaw, stone.pitch, stone.distance) = (0.35, 0.28, 5.0);
    let camera = scene_camera(&stone).expect("the test scene's camera is valid");
    let prep = PreparedTrace::new(&stone);
    let zones = build_zones(&prep).expect("the test scene's material prepares");
    let hdr_map = crate::assets::resolved_hdr_map(&stone);
    let environment =
        crate::assets::environment_for(&stone, hdr_map.as_deref(), TrayRef::default(), &camera);
    let _injected = InjectedFieldSolveFailure::channel(3);

    // What the processor loses over the samples `first .. first + count`.
    let cpu = |first: u32, count: u32| {
        let collected = Mutex::new(FrameSolveReport::default());
        let kit = CpuKit::unpooled(&prep, &zones).reporting(&collected);
        let mut buffer = vec![Vec3::ZERO; 64];
        let span = SampleSpan::new(first, count);
        let never = AtomicBool::new(false);
        let traced = trace_prepared_timed(&kit, span, 1, &camera, environment, &mut buffer, &never);
        assert!(traced.done);
        crate::blocks::lock::into_inner(collected)
    };
    let mut channel_five = FieldSolveFailures::NONE;
    channel_five.record(5);
    let mut card = FrameSolveReport::default();
    card.record(63, channel_five);

    let run = |outcome: GpuAccumulate, cancelled: bool| {
        let gpu = LossyShare {
            outcome,
            lost: card.clone(),
        };
        let collected = Mutex::new(FrameSolveReport::default());
        let kit = CpuKit::unpooled(&prep, &zones).reporting(&collected);
        let cancel = AtomicBool::new(cancelled);
        let batch = SplitBatch {
            gpu: &gpu,
            prep: &kit,
            camera: &camera,
            environment,
            first_sample: 0,
            threads: 1,
            gpu_share: 2,
            cpu_share: 2,
            frac: 0.5,
            cancel: &cancel,
            hooks: SplitHooks::default(),
        };
        let mut buffer = vec![Vec3::ZERO; 64];
        let ran = batch.run(&mut buffer, &mut Vec::new(), &mut Some(0.5));
        (ran, crate::blocks::lock::into_inner(collected))
    };

    let mut both = cpu(2, 2);
    assert!(!both.is_clean(), "the processor share loses light");
    both.merge(card.clone());
    assert_eq!(run(GpuAccumulate::Done, false), (true, both));

    let mut retraced = cpu(2, 2);
    retraced.merge(cpu(0, 2));
    assert_eq!(
        run(GpuAccumulate::Declined("test: the GPU declines"), false),
        (true, retraced)
    );
    assert_eq!(
        run(GpuAccumulate::Done, true),
        (false, FrameSolveReport::default())
    );
}
