//! A calibration probe cancelled during its CPU sample: its two GPU samples are folded into the
//! request exactly once and no decision is cached. The GPU is a double that adds known frames, so
//! the test runs without an adapter.

use crate::{
    assets::TrayRef,
    cli::ComputeMode,
    render_core::{
        SampleSpan, hold_cpu_threads,
        hybrid::{
            CachedCalibration, HybridInput, JobKey, calibrate_fixed_cached, finalize_split_cache,
            is_cached_for_test, job_key,
            observe::{Engine, EngineRange, RequestProbe},
            twin::FixedGpu,
        },
        prepared::with_unpooled_kit,
        row_progress::{OnRow, RowCount, RowSink},
        trace_samples, wait_for_permit_waiter,
    },
    stream_emit::{
        emitter::PendingDelta,
        tracer::{Reporter, SharedState, fold_calibration},
    },
    test_support::{WAIT, scene},
};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::{FieldSolveFailures, FrameSolveReport},
    renderer::gpu_backend::GpuBackend,
};
use pleochroma_net::SceneState;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// The request's first sample: not zero, so a lost offset shows.
const OFFSET: u32 = 5;

/// The frame the GPU double adds for the probe's sample `sample` (0 or 1): whole numbers that
/// differ per pixel, channel and sample.
fn gpu_frame(sample: u16) -> Vec<Vec3> {
    (0..64_u16)
        .map(|i| {
            Vec3::new(
                1000.0_f32.mul_add(f32::from(sample), f32::from(i)),
                f32::from(2 * i + 1),
                f32::from(3 * i + sample),
            )
        })
        .collect()
}

fn gpu(times: Option<(Duration, Duration)>) -> FixedGpu {
    FixedGpu {
        first_sample: OFFSET,
        frames: [gpu_frame(0), gpu_frame(1)],
        times,
        lost: [FrameSolveReport::default(), FrameSolveReport::default()],
    }
}

/// A report of one sample that lost channel `channel` at `pixel`.
fn lost_at(pixel: u32, channel: usize) -> FrameSolveReport {
    let mut failures = FieldSolveFailures::NONE;
    failures.record(channel);
    let mut report = FrameSolveReport::default();
    report.record(pixel, failures);
    report
}

/// Probes `scene` with `double` as `calibrate_hybrid_split` does (the probe's kit reports into
/// the reporter) and folds the result. Returns the calibration, what went out with the pending
/// samples, and whether anything is left for the next pass.
fn probe_and_fold(
    (key, scene): (JobKey, &SceneState),
    double: &FixedGpu,
    (cancel, rows): (&AtomicBool, RowCount<'_>),
) -> (CachedCalibration, FrameSolveReport, bool) {
    let state = Arc::new(Mutex::new(SharedState::new(64)));
    let (progress_tx, _progress_rx) = mpsc::channel();
    let reporter = Reporter::new(&state, &progress_tx);
    let mut out = vec![Vec3::ZERO; 64];
    let calibration = with_unpooled_kit(scene, rows, |kit| {
        let kit = kit.reporting(&reporter.pass_lost);
        let input = HybridInput {
            prepared: Some(&kit),
            ..input(scene, cancel, None)
        };
        calibrate_fixed_cached(key, double, input, &mut out)
    })
    .expect("the test scene's material prepares");
    let mut produced = 0;
    fold_calibration(calibration, OFFSET, &reporter, &mut out, &mut produced);
    let sent = state.lock().unwrap().pending_delta.take_lost();
    let left_over = !reporter.pass_lost.lock().unwrap().is_clean();
    finalize_split_cache(key, None);
    (calibration, sent, left_over)
}

/// Calibration probe: the losses of probe samples that stay in the picture go out with
/// them once; those of a probe whose samples are discarded do not go out, and none waits for
/// the next pass. Fails when the probe's share hands its report to nobody, when the fold keeps
/// a discarded probe's, or when a sample's report is booked twice.
#[test]
fn a_probe_reports_the_losses_of_the_samples_it_keeps_and_no_others() {
    let scene = scene(8, 8);
    let lossy = |times| FixedGpu {
        lost: [lost_at(3, 1), lost_at(5, 2)],
        ..gpu(Some(times))
    };
    let mut both = lost_at(3, 1);
    both.merge(lost_at(5, 2));
    let even = (Duration::from_millis(4), Duration::from_millis(4));
    let card_far_ahead = (Duration::from_micros(1), Duration::from_secs(10));
    let go = AtomicBool::new(false);

    let (calibration, sent, left_over) =
        probe_and_fold((own_key(&scene, 53), &scene), &lossy(even), (&go, None));
    assert_eq!(
        calibration,
        CachedCalibration::Split {
            gpu_frac: 0.5,
            consumed: 3
        }
    );
    assert_eq!((sent, left_over), (both.clone(), false), "kept");

    let (calibration, sent, left_over) = probe_and_fold(
        (own_key(&scene, 59), &scene),
        &lossy(card_far_ahead),
        (&go, None),
    );
    assert_eq!(calibration, CachedCalibration::GpuOnly { consumed: 0 });
    assert_eq!(
        (sent, left_over),
        (FrameSolveReport::default(), false),
        "discarded"
    );

    // Cancelled during the processor's sample: the two card samples stay, with their losses.
    let cancel = AtomicBool::new(false);
    let rows = OnRow::new(|| cancel.store(true, Ordering::Release));
    let (calibration, sent, left_over) = probe_and_fold(
        (own_key(&scene, 61), &scene),
        &lossy(even),
        (&cancel, Some(&rows)),
    );
    assert_eq!(calibration, CachedCalibration::Cancelled { consumed: 2 });
    assert_eq!((sent, left_over), (both, false), "cut short");
}

/// The two GPU frames added up.
fn gpu_sum() -> Vec<Vec3> {
    gpu_frame(0)
        .iter()
        .zip(gpu_frame(1))
        .map(|(a, b)| *a + b)
        .collect()
}

fn bits(frame: &[Vec3]) -> Vec<[u32; 3]> {
    frame
        .iter()
        .map(|pixel| pixel.to_array().map(f32::to_bits))
        .collect()
}

/// A key of its own for one test (the cache is process-wide), with no decision in it.
fn own_key(scene: &SceneState, threads: usize) -> JobKey {
    let key = job_key(&GpuBackend::disabled(), scene, threads, ComputeMode::Hybrid);
    finalize_split_cache(key, None);
    key
}

fn input<'a>(scene: &'a SceneState, cancel: &'a AtomicBool, rows: RowCount<'a>) -> HybridInput<'a> {
    HybridInput {
        scene,
        range: SampleSpan::new(OFFSET, 8),
        threads: 1,
        cancel,
        tray: TrayRef::default(),
        prepared: None,
        rows,
    }
}

/// What the tracer's fold branch made of one calibration.
struct Folded {
    split: Option<f64>,
    produced: u32,
    samples_done: u32,
    pending: Vec<Vec3>,
    range: Option<(u32, u32)>,
    folds: usize,
    shares: Vec<EngineRange>,
}

/// Runs the fold branch of `calibrate_hybrid_split` over `calibration` and the probe's buffer.
fn fold(calibration: CachedCalibration, buffer: &mut Vec<Vec3>) -> Folded {
    let probe = Arc::new(RequestProbe::default());
    let mut shared = SharedState::new(64);
    shared.probe = Some(Arc::clone(&probe));
    let state = Arc::new(Mutex::new(shared));
    let (progress_tx, progress_rx) = mpsc::channel();
    let reporter = Reporter::new(&state, &progress_tx);
    let mut produced = 0;
    let split = fold_calibration(calibration, OFFSET, &reporter, buffer, &mut produced);
    let mut guard = state.lock().unwrap();
    let (pending, range) =
        std::mem::replace(&mut guard.pending_delta, PendingDelta::new(0)).into_parts();
    let samples_done = guard.samples_done;
    drop(guard);
    Folded {
        split,
        produced,
        samples_done,
        pending,
        range,
        folds: progress_rx.try_iter().count(),
        shares: probe.folded(),
    }
}

/// The contract of an interrupted third sample: exactly the two GPU samples, folded once.
fn assert_keeps_the_gpu_prefix(calibration: CachedCalibration, mut out: Vec<Vec3>, key: JobKey) {
    assert_eq!(calibration, CachedCalibration::Cancelled { consumed: 2 });
    assert_eq!(bits(&out), bits(&gpu_sum()));
    assert!(
        !is_cached_for_test(&key),
        "a cancelled probe is no decision"
    );
    let folded = fold(calibration, &mut out);
    assert_eq!(folded.split, None);
    assert_eq!((folded.produced, folded.samples_done), (2, 2));
    assert_eq!(folded.range, Some((OFFSET, 2)));
    assert_eq!(bits(&folded.pending), bits(&gpu_sum()));
    assert_eq!(folded.folds, 1);
    assert_eq!(folded.shares, [EngineRange::new(Engine::Gpu, OFFSET, 2)]);
}

/// A probe cancelled while its CPU sample waits for permits keeps the two GPU samples.
/// Fails if the prefix is cleared, counted as 0 or 3, or the outcome is cached.
#[test]
fn a_probe_cancelled_in_the_permit_wait_folds_the_two_gpu_samples_once() {
    let scene = scene(8, 8);
    let key = own_key(&scene, 41);
    let double = gpu(None);
    let cancel = AtomicBool::new(false);
    let held = hold_cpu_threads(usize::MAX, &AtomicBool::new(false)).expect("the pool is granted");
    let mut out = vec![Vec3::ZERO; 64];
    let (calibration, waited) = std::thread::scope(|scope| {
        let probe = scope
            .spawn(|| calibrate_fixed_cached(key, &double, input(&scene, &cancel, None), &mut out));
        let waited = wait_for_permit_waiter(&cancel, WAIT);
        // Raised whatever was seen, so the probe ends; the permits stay held until it has.
        cancel.store(true, Ordering::Relaxed);
        (probe.join().expect("the probe does not panic"), waited)
    });
    drop(held);
    assert!(waited, "the CPU sample queued for permits");
    assert_keeps_the_gpu_prefix(calibration, out, key);
}

/// A probe cancelled after the first committed row of its CPU sample keeps the two GPU
/// samples without that row. Fails if the partial sample reaches the sum.
#[test]
fn a_probe_cancelled_after_one_cpu_row_folds_the_two_gpu_samples_once() {
    let scene = scene(8, 8);
    let key = own_key(&scene, 43);
    let double = gpu(None);
    let cancel = AtomicBool::new(false);
    let rows = OnRow::new(|| cancel.store(true, Ordering::Release));
    let mut out = vec![Vec3::ZERO; 64];
    let calibration =
        calibrate_fixed_cached(key, &double, input(&scene, &cancel, Some(&rows)), &mut out);
    assert_eq!(rows.rows(), 1, "the pass was cut after its first row");
    assert_keeps_the_gpu_prefix(calibration, out, key);
}

/// The passing control: a probe that runs to its end with equal times splits evenly,
/// counts three samples, caches the split, and a second job takes it without folding anything.
#[test]
fn a_completed_probe_counts_its_cpu_sample_and_caches_the_split() {
    let scene = scene(8, 8);
    let key = own_key(&scene, 47);
    let time = Duration::from_millis(4);
    let double = gpu(Some((time, time)));
    let cancel = AtomicBool::new(false);
    let mut out = vec![Vec3::ZERO; 64];
    let calibration = calibrate_fixed_cached(key, &double, input(&scene, &cancel, None), &mut out);
    let cpu = trace_samples(&scene, OFFSET + 2, 1, 1);
    let expected: Vec<Vec3> = gpu_sum().iter().zip(&cpu).map(|(a, b)| *a + *b).collect();
    assert_eq!(
        calibration,
        CachedCalibration::Split {
            gpu_frac: 0.5,
            consumed: 3
        }
    );
    assert_eq!(bits(&out), bits(&expected));
    assert!(is_cached_for_test(&key));
    let folded = fold(calibration, &mut out);
    assert_eq!(folded.split, Some(0.5));
    assert_eq!((folded.produced, folded.samples_done), (3, 3));
    assert_eq!(folded.range, Some((OFFSET, 3)));
    assert_eq!(bits(&folded.pending), bits(&expected));
    assert_eq!(folded.folds, 1);
    assert_eq!(
        folded.shares,
        [
            EngineRange::new(Engine::Gpu, OFFSET, 2),
            EngineRange::new(Engine::Cpu, OFFSET + 2, 1),
        ]
    );

    let mut untouched = vec![Vec3::ZERO; 64];
    let hit = calibrate_fixed_cached(key, &double, input(&scene, &cancel, None), &mut untouched);
    assert_eq!(
        hit,
        CachedCalibration::Split {
            gpu_frac: 0.5,
            consumed: 0
        }
    );
    assert_eq!(untouched, [Vec3::ZERO; 64]);
    let folded = fold(hit, &mut untouched);
    assert_eq!((folded.produced, folded.folds), (0, 0));
    assert_eq!(folded.shares, []);
    finalize_split_cache(key, None);
}
