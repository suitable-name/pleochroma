use super::*;
use crate::test_support::scene as sized_scene;

mod decisions;
mod measure;

/// A cancel flag that is never set, for callers with no cancellation to exercise.
fn never_cancel() -> AtomicBool {
    AtomicBool::new(false)
}

/// The bundle one probe or sub-batch of `samples` from `first_sample` is called with.
fn input<'a>(
    scene: &'a SceneState,
    (first_sample, samples): (u32, u32),
    threads: usize,
    cancel: &'a AtomicBool,
) -> HybridInput<'a> {
    HybridInput {
        scene,
        range: SampleSpan::new(first_sample, samples),
        threads,
        cancel,
        tray: TrayRef::default(),
        prepared: None,
        rows: None,
    }
}

/// [`hybrid_trace_into`] with freshly allocated buffers: the summed radiance, or `None` for a
/// discarded (cancelled) sub-batch, without the Stone Shadow or the Tray Reflection.
fn hybrid_trace(
    gpu: &GpuBackend,
    scene: &SceneState,
    (first_sample, samples): (u32, u32),
    threads: usize,
    gpu_frac: &mut Option<f64>,
    cancel: &AtomicBool,
) -> Option<Vec<Vec3>> {
    let mut bufs = HybridBuffers::default();
    hybrid_trace_into(
        gpu,
        input(scene, (first_sample, samples), threads, cancel),
        gpu_frac,
        &mut bufs,
    )
    .expect("the test scene's camera is valid")
    .then_some(bufs.sum)
}

#[test]
fn calibrate_declines_when_the_gpu_declines() {
    let scene = sized_scene(8, 8);
    let gpu = GpuBackend::disabled();
    let mut out = vec![Vec3::ZERO; 64];
    assert_eq!(
        calibrate(&gpu, input(&scene, (0, 8), 1, &never_cancel()), &mut out),
        CalibrationOutcome::GpuDeclined
    );
    // Nothing written -- decline never touches `out`, so a caller bailing out on
    // GpuDeclined never has to clean up a partial calibration buffer.
    assert!(out.iter().all(|v| *v == Vec3::ZERO));
}

/// Too few samples to even spend the 3-sample probe -- must resolve to the same
/// fallback-to-single-engine outcome a genuine GPU decline does, not panic.
#[test]
fn calibrate_declines_when_there_are_too_few_samples_to_probe_with() {
    let scene = sized_scene(8, 8);
    let gpu = GpuBackend::disabled();
    let mut out = vec![Vec3::ZERO; 64];
    assert_eq!(
        calibrate(&gpu, input(&scene, (0, 2), 1, &never_cancel()), &mut out),
        CalibrationOutcome::GpuDeclined
    );
}

/// A `cancel` already set before the first probe sample is honoured at once: `consumed` is
/// 0 and `out` is untouched. The checks between probes need a real adapter, since a
/// disabled backend declines regardless of `cancel`. The `#[ignore]`d
/// `measure_hybrid_speedup_against_gpu_only` exercises them on a machine with one.
#[test]
fn calibrate_honors_a_cancel_already_set_before_the_first_probe_sample() {
    let scene = sized_scene(8, 8);
    let gpu = GpuBackend::disabled();
    let mut out = vec![Vec3::ZERO; 64];
    let cancel = AtomicBool::new(true);
    assert_eq!(
        calibrate(&gpu, input(&scene, (0, 8), 1, &cancel), &mut out),
        CalibrationOutcome::Cancelled { consumed: 0 }
    );
    assert!(out.iter().all(|v| *v == Vec3::ZERO));
}

/// The CPU probe sample was cancelled, either in the permit wait or mid-pass. Neither
/// is CPU time, so no split comes out of it, and only the two GPU samples are counted.
#[test]
fn a_probe_whose_cpu_sample_was_cancelled_keeps_the_gpu_samples_and_derives_no_split() {
    // A wait or cut-short pass that would read as "the CPU is very slow" and so as a
    // GPU-heavy split.
    assert_eq!(
        finish_probe(false, 0.001, 5.0),
        CalibrationOutcome::Cancelled { consumed: 2 }
    );
    // The same timings of a probe that ran are a decision (a dominant GPU).
    assert!(matches!(
        finish_probe(true, 0.001, 5.0),
        CalibrationOutcome::GpuDominates { .. }
    ));
}

/// What the CPU sample of a probe reads, for the probe tests: run `f` with the kit, camera and
/// environment of the 8 x 8 test scene.
fn with_probe_inputs<R>(f: impl FnOnce(&CpuKit<'_>, &Camera, EnvironmentSource<'_>) -> R) -> R {
    let scene = sized_scene(8, 8);
    let camera = scene_camera(&scene).expect("the test scene's camera is valid");
    let prep = PreparedTrace::new(&scene);
    let zones = build_zones(&prep).expect("the test scene's material prepares");
    let kit = CpuKit::unpooled(&prep, &zones);
    let hdr_map = crate::assets::resolved_hdr_map(&scene);
    let environment =
        crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
    f(&kit, &camera, environment)
}

/// Through the probe's real CPU half: a CPU sample cancelled in the permit wait makes the
/// whole probe `Cancelled { consumed: 2 }` and leaves the GPU samples in `out`, while the
/// same timings of a sample that ran make a decision. Fails if the probe reports a cancelled
/// sample as traced or touches `out`.
#[test]
fn a_cpu_probe_sample_cancelled_in_the_permit_wait_cancels_the_probe() {
    with_probe_inputs(|kit, camera, environment| {
        let never = never_cancel();
        let held = crate::render_core::hold_cpu_threads(usize::MAX, &never)
            .expect("the pool is not cancelled");
        let cancel = AtomicBool::new(true);
        // The two GPU samples of the probe, standing in `out`.
        let mut out = vec![Vec3::ONE; 64];
        let outcome = cpu_probe(
            kit,
            (SampleSpan::new(2, 1), 1),
            (camera, environment),
            (&mut out, &cancel),
            (0.001, None),
        );
        assert_eq!(outcome, CalibrationOutcome::Cancelled { consumed: 2 });
        assert_eq!(
            out,
            [Vec3::ONE; 64],
            "a cancelled probe leaves `out` as it was"
        );
        drop(held);
        let ran = cpu_probe(
            kit,
            (SampleSpan::new(2, 1), 1),
            (camera, environment),
            (&mut out, &never),
            (0.001, None),
        );
        assert!(
            matches!(
                ran,
                CalibrationOutcome::Split(_, 3) | CalibrationOutcome::GpuDominates { .. }
            ),
            "{ran:?}"
        );
    });
}

/// The processor sample of the calibration probe is traced about the camera. The
/// stand-in for the graphics card adds nothing, so what the probe leaves in `out` is that sample.
/// Fails if the probe lights it as fixed to the stone.
#[test]
fn a_calibration_probe_traces_its_processor_sample_about_the_camera() {
    use crate::test_support::{tilted_scene, trace::assert_lit_about_the_viewer};
    for preset in [
        pleochroma::optics::raytracer::LightingPreset::IsoHemisphere,
        pleochroma::optics::raytracer::LightingPreset::Aset,
    ] {
        let scene = tilted_scene(preset);
        let zeros = vec![Vec3::ZERO; 256];
        let twin = twin::FixedGpu {
            first_sample: 0,
            frames: [zeros.clone(), zeros],
            times: Some((
                std::time::Duration::from_millis(1),
                std::time::Duration::from_millis(1),
            )),
            lost: [FrameSolveReport::default(), FrameSolveReport::default()],
        };
        let mut out = vec![Vec3::ZERO; 256];
        let never = never_cancel();
        let outcome = calibrate_with(&twin, input(&scene, (0, 8), 2, &never), &mut out);
        assert!(
            matches!(
                outcome,
                CalibrationOutcome::Split(_, 3) | CalibrationOutcome::GpuDominates { .. }
            ),
            "{outcome:?}"
        );
        assert_lit_about_the_viewer(&out, &scene, (2, 1), &format!("{preset:?}"));
    }
}

/// A scene whose traced material the preparation refuses (NaN scattering asymmetry).
fn scene_with_a_degenerate_material() -> SceneState {
    let mut broken = sized_scene(8, 8);
    broken.material = broken.material.clone().with_scattering(0.5, f32::NAN);
    broken
}

/// `calibrate_with`: a probe over a scene whose material cannot be prepared
/// is `GpuDeclined` and spends no sample, even over a twin that would trace; the CPU path that
/// follows refuses the request.
#[test]
fn a_probe_of_a_scene_with_a_degenerate_material_is_declined_untouched() {
    use super::twin::{CpuTwin, Twin};
    let scene = scene_with_a_degenerate_material();
    let never = never_cancel();
    let twin = CpuTwin {
        scene: &scene,
        mode: Twin::Traces,
    };
    let mut out = vec![Vec3::ZERO; 64];
    let outcome = calibrate_with(&twin, input(&scene, (0, 8), 1, &never), &mut out);
    assert_eq!(outcome, CalibrationOutcome::GpuDeclined);
    assert!(
        out.iter().all(|v| *v == Vec3::ZERO),
        "the probe wrote nothing"
    );
}

/// `hybrid_trace_into`: a sub-batch over a scene whose material cannot be
/// prepared is refused with `KitError::Material`, tracing nothing.
#[test]
fn a_sub_batch_of_a_scene_with_a_degenerate_material_is_refused() {
    let scene = scene_with_a_degenerate_material();
    let never = never_cancel();
    let mut bufs = HybridBuffers::default();
    let refused = hybrid_trace_into(
        &GpuBackend::disabled(),
        input(&scene, (0, 4), 1, &never),
        &mut None,
        &mut bufs,
    );
    assert!(
        matches!(
            refused,
            Err(crate::render_core::prepared::KitError::Material(_))
        ),
        "{refused:?}"
    );
    assert!(
        bufs.sum.iter().all(|v| *v == Vec3::ZERO),
        "nothing was traced"
    );
}

/// The probe over the CPU twin of the GPU: a decline of its samples is `GpuDeclined`, a
/// cancellation is `Cancelled` with nothing consumed, and a probe that ran spends exactly three
/// samples (the twin's two and the CPU's one) into `out`.
#[test]
fn the_probe_follows_what_the_gpu_share_answers() {
    use super::twin::{CpuTwin, Twin};
    let scene = sized_scene(8, 8);
    let never = never_cancel();
    let probe = |mode| {
        let twin = CpuTwin {
            scene: &scene,
            mode,
        };
        let mut out = vec![Vec3::ZERO; 64];
        let outcome = calibrate_with(&twin, input(&scene, (0, 8), 1, &never), &mut out);
        (outcome, out)
    };
    assert_eq!(probe(Twin::Declines).0, CalibrationOutcome::GpuDeclined);
    assert_eq!(
        probe(Twin::Cancels).0,
        CalibrationOutcome::Cancelled { consumed: 0 }
    );
    let (ran, out) = probe(Twin::Traces);
    assert!(
        matches!(
            ran,
            CalibrationOutcome::Split(_, 3) | CalibrationOutcome::GpuDominates { .. }
        ),
        "{ran:?}"
    );
    let three = render_core_trace_samples(&scene, 0, 3, 1);
    for (got, want) in out.iter().zip(&three) {
        let scale = got.abs().max(want.abs()).max(Vec3::splat(1e-6));
        assert!(((*got - *want).abs() / scale).max_element() < 1e-3);
    }
}

/// A probe that ran both engines splits by the measured throughputs, three samples
/// spent.
#[test]
fn a_probe_that_ran_all_three_samples_splits_by_the_measured_throughput() {
    match finish_probe(true, 1.0, 1.0) {
        CalibrationOutcome::Split(frac, consumed) => {
            assert!((frac - 0.5).abs() < 1e-12, "equal times split evenly");
            assert_eq!(consumed, 3);
        }
        other => panic!("expected a split, got {other:?}"),
    }
}

/// A cancelled probe is no decision, so nothing is cached for the profile, and the
/// folded sample count is passed on.
#[test]
fn a_cancelled_probe_is_never_cached() {
    let key = JobKey {
        compute_mode: compute_mode_tag(ComputeMode::Hybrid),
        gpu_id: 0xDEAD_0005,
        threads: 1,
        resolution_bucket: 6,
        tool_bucket: 0,
        estimator: 0,
    };
    assert_eq!(
        settle_calibration(key, CalibrationOutcome::Cancelled { consumed: 1 }),
        CachedCalibration::Cancelled { consumed: 1 }
    );
    assert!(
        !CALIBRATION_CACHE.lock().unwrap().contains_key(&key),
        "a cancelled probe must never be cached"
    );
}

/// The share arithmetic rounds to the nearest whole sample, never exceeds the range and maps
/// out-of-range fractions to the ends.
#[test]
fn the_gpu_share_rounds_to_the_nearest_sample_within_the_range() {
    assert_eq!(round_to_u32(0.0, 7), 0);
    assert_eq!(round_to_u32(7.0, 7), 7);
    assert_eq!(round_to_u32(3.4, 7), 3);
    assert_eq!(round_to_u32(3.5, 7), 4, "halves round away from zero");
    assert_eq!(round_to_u32(3.6, 7), 4);
    assert_eq!(round_to_u32(9.0, 7), 7, "never above the range");
    assert_eq!(round_to_u32(f64::INFINITY, 7), 7);
    assert_eq!(round_to_u32(-2.0, 7), 0);
    assert_eq!(round_to_u32(f64::NAN, 7), 0);
    assert_eq!(round_to_u32(5.0, 0), 0);
    assert_eq!(round_to_u32(4_000_000_000.0, u32::MAX), 4_000_000_000);
    assert_eq!(
        round_to_u32(f64::from(u32::MAX), u32::MAX),
        u32::MAX,
        "the whole u32 range"
    );
}

#[test]
fn hybrid_trace_falls_back_to_cpu_only_when_gpu_frac_is_none() {
    let scene = sized_scene(8, 8);
    let gpu = GpuBackend::disabled();
    let mut gpu_frac = None;
    let hybrid = hybrid_trace(&gpu, &scene, (0, 4), 1, &mut gpu_frac, &never_cancel())
        .expect("gpu_share == 0 here, so this can never observe a cancellation");
    let cpu_only = render_core_trace_samples(&scene, 0, 4, 1);
    assert_eq!(hybrid, cpu_only);
    // A disabled backend never reports throughput to blend.
    assert_eq!(gpu_frac, None);
}

/// Compares CPU with CPU. With the GPU disabled the GPU share is always 0, so this only
/// pins the degenerate path and that a stale `gpu_frac` is ignored. A real CPU/GPU split is
/// covered only by the `#[ignore]`d `measure_hybrid_speedup_against_gpu_only`, which reports
/// throughput and compares no sums.
#[test]
fn hybrid_trace_equals_the_whole_range_on_cpu_with_the_gpu_share_disabled() {
    let scene = sized_scene(8, 8);
    let gpu = GpuBackend::disabled();
    let mut gpu_frac = Some(0.8);
    let hybrid = hybrid_trace(&gpu, &scene, (10, 6), 2, &mut gpu_frac, &never_cancel())
        .expect("gpu_share == 0 here, so this can never observe a cancellation");
    let direct = render_core_trace_samples(&scene, 10, 6, 2);
    assert_eq!(hybrid, direct);
}

/// A cached split reaches a scene the live renderer cannot trace (a Stone Shadow it
/// cannot sample: `supports_tray_shadow` follows the renderer, so it also turns false after a
/// device loss). The split is dropped and the call goes CPU-only, so the branch is reachable and
/// stays. A backend without an adapter is the same state a lost device leaves.
#[test]
fn a_cached_split_is_cleared_for_a_scene_the_gpu_cannot_shadow() {
    // A studio light with a backdrop: the shadow is cast on the backdrop, so a scene without one
    // has no shadow map to build.
    let scene = SceneState {
        stone_shadow: true,
        backdrop: 1.0,
        ..sized_scene(8, 8)
    };
    let gpu = GpuBackend::disabled();
    assert!(
        !scene_uses_gpu(&scene, &gpu),
        "the shadow needs a renderer that can sample it"
    );
    // A shadowed scene is traced with the map its request resolved, as every caller does.
    let cancel = never_cancel();
    let tray = crate::assets::resolve_tray(&scene, None, &cancel).expect("the shadow builds");
    let mut gpu_frac = Some(0.6);
    let mut bufs = HybridBuffers::default();
    let done = hybrid_trace_into(
        &gpu,
        HybridInput {
            tray: tray.view(),
            ..input(&scene, (0, 4), 1, &cancel)
        },
        &mut gpu_frac,
        &mut bufs,
    )
    .expect("the test scene's camera is valid");
    assert!(done, "a CPU-only sub-batch with no cancel always finishes");
    assert_eq!(gpu_frac, None, "the stale split is dropped, not blended");
    assert!(
        !include_str!("../mod.rs").contains("never_cancel"),
        "no never-set flag is left"
    );
    assert_eq!(bufs.sum.len(), 64);
}

fn render_core_trace_samples(
    scene: &SceneState,
    first: u32,
    samples: u32,
    threads: usize,
) -> Vec<Vec3> {
    super::super::trace_samples(scene, first, samples, threads)
}

/// The reservation must never starve the CPU side entirely -- `--threads 1`, or a
/// single-core machine, still has to trace its share with one thread rather than
/// zero.
#[test]
fn cpu_threads_beside_gpu_never_returns_zero() {
    assert_eq!(cpu_threads_beside_gpu(1), 1, "one core still traces");
    assert_eq!(cpu_threads_beside_gpu(2), 1, "two cores: one reserved");
    assert!(
        cpu_threads_beside_gpu(0) >= 1,
        "0 means `all available`, which must still resolve to at least one thread"
    );
}

/// On anything with cores to spare, exactly one is held back -- not a fraction, not
/// half: only the single submit-and-poll thread needs protecting.
#[test]
fn cpu_threads_beside_gpu_reserves_exactly_one_core() {
    for n in 3..=16usize {
        assert_eq!(
            cpu_threads_beside_gpu(n),
            n - 1,
            "with {n} cores the tracer should get {} of them",
            n - 1
        );
    }
}

// -- calibrate_cached / JobKey / finalize_split_cache -----------------------------
//
// A disabled `GpuBackend` always declines, so these tests cannot reach a real `Split` or
// `GpuDominates`. Only the `#[ignore]`d `measure_hybrid_speedup_against_gpu_only` does. The
// others confirm that a decline is never cached, or drive the cache directly with a
// synthetic `JobKey` whose sentinel `gpu_id` no adapter identity takes.

/// A decline must never be cached, since it can depend on the request's material and not
/// only on the [`JobKey`]. It is called twice, so a phantom hit would show up.
#[test]
fn calibrate_cached_never_caches_a_gpu_decline() {
    let gpu = GpuBackend::disabled();
    let scene = sized_scene(8, 8);
    let key = JobKey {
        compute_mode: compute_mode_tag(ComputeMode::Hybrid),
        gpu_id: 0xDEAD_0001,
        threads: 1,
        resolution_bucket: 6,
        tool_bucket: 0,
        estimator: 0,
    };
    let mut out = vec![Vec3::ZERO; 64];
    for _ in 0..2 {
        let outcome = calibrate_cached(
            key,
            &gpu,
            input(&scene, (0, 8), 1, &never_cancel()),
            &mut out,
        );
        assert_eq!(outcome, CachedCalibration::GpuDeclined);
    }
    assert!(
        !CALIBRATION_CACHE.lock().unwrap().contains_key(&key),
        "a decline must never be cached"
    );
}

/// A pre-seeded `Split` entry must answer a matching key WITHOUT reaching
/// `calibrate` at all: `gpu` is disabled here, so if this call fell through to a real
/// probe it would decline, never `Split`. Getting `Split` back, with `out` untouched,
/// proves the cache hit short-circuited the probe entirely.
#[test]
fn calibrate_cached_hits_without_reprobing() {
    let gpu = GpuBackend::disabled();
    let scene = sized_scene(8, 8);
    let key = JobKey {
        compute_mode: compute_mode_tag(ComputeMode::Hybrid),
        gpu_id: 0xDEAD_0002,
        threads: 2,
        resolution_bucket: 8,
        tool_bucket: 0,
        estimator: 0,
    };
    CALIBRATION_CACHE
        .lock()
        .unwrap()
        .insert(key, CachedDecision::Split { gpu_frac: 0.42 });

    let mut out = vec![Vec3::ZERO; 64];
    let outcome = calibrate_cached(
        key,
        &gpu,
        input(&scene, (0, 8), 2, &never_cancel()),
        &mut out,
    );
    assert_eq!(
        outcome,
        CachedCalibration::Split {
            gpu_frac: 0.42,
            consumed: 0
        }
    );
    assert!(
        out.iter().all(|v| *v == Vec3::ZERO),
        "a cache hit dispatches nothing, so `out` must stay untouched"
    );

    CALIBRATION_CACHE.lock().unwrap().remove(&key);
}

/// Same short-circuit, for a pre-seeded `GpuOnly` entry.
#[test]
fn calibrate_cached_hits_gpu_only_the_same_way() {
    let gpu = GpuBackend::disabled();
    let scene = sized_scene(8, 8);
    let key = JobKey {
        compute_mode: compute_mode_tag(ComputeMode::Hybrid),
        gpu_id: 0xDEAD_0003,
        threads: 4,
        resolution_bucket: 10,
        tool_bucket: 0,
        estimator: 0,
    };
    CALIBRATION_CACHE.lock().unwrap().insert(
        key,
        CachedDecision::GpuOnly {
            since: Instant::now(),
        },
    );

    let mut out = vec![Vec3::ZERO; 64];
    let outcome = calibrate_cached(
        key,
        &gpu,
        input(&scene, (0, 8), 4, &never_cancel()),
        &mut out,
    );
    assert_eq!(outcome, CachedCalibration::GpuOnly { consumed: 0 });

    CALIBRATION_CACHE.lock().unwrap().remove(&key);
}

/// [`finalize_split_cache`]'s two write-back paths: `Some` overwrites with the job's
/// own final blend, `None` evicts rather than leaving a now-stale split behind.
#[test]
fn finalize_split_cache_overwrites_on_some_and_evicts_on_none() {
    let key = JobKey {
        compute_mode: compute_mode_tag(ComputeMode::Hybrid),
        gpu_id: 0xDEAD_0004,
        threads: 1,
        resolution_bucket: 12,
        tool_bucket: 0,
        estimator: 0,
    };
    CALIBRATION_CACHE
        .lock()
        .unwrap()
        .insert(key, CachedDecision::Split { gpu_frac: 0.1 });

    // Below the cutoff: a split stays a split. (A blend above it is `1.0`, a GPU-only
    // decision -- see `a_split_that_blended_past_the_cutoff_is_stored_as_a_gpu_only_decision`.)
    finalize_split_cache(key, Some(0.55));
    assert_eq!(
        CALIBRATION_CACHE.lock().unwrap().get(&key).copied(),
        Some(CachedDecision::Split { gpu_frac: 0.55 }),
        "a live split at job end must overwrite the cache with the job's final blend"
    );

    finalize_split_cache(key, None);
    assert_eq!(
        CALIBRATION_CACHE.lock().unwrap().get(&key).copied(),
        None,
        "a mid-job GPU decline must evict the cached split, not leave a stale one"
    );
}

/// `--threads 0` ("let the OS decide") and a request that spells out this machine's
/// own realized count must land in the same cache entry.
#[test]
fn job_key_collapses_a_zero_threads_request_onto_its_realized_count() {
    let gpu = GpuBackend::disabled();
    let scene = sized_scene(8, 8);
    let realized = super::super::effective_thread_count(0);
    assert_eq!(
        job_key(&gpu, &scene, 0, ComputeMode::Hybrid),
        job_key(&gpu, &scene, realized, ComputeMode::Hybrid),
        "`--threads 0` and its own realized count must share one cache entry"
    );
}

/// Different compute modes, and a far larger resolution, must never collapse onto
/// the same [`JobKey`] -- each has its own achievable throughput.
#[test]
fn job_key_distinguishes_compute_modes_and_resolutions() {
    let gpu = GpuBackend::disabled();
    let scene = sized_scene(8, 8);
    let hybrid_key = job_key(&gpu, &scene, 4, ComputeMode::Hybrid);
    let only_gpu_key = job_key(&gpu, &scene, 4, ComputeMode::OnlyGpu);
    assert_ne!(hybrid_key, only_gpu_key);

    let bigger_scene = sized_scene(4000, 3000);
    let bigger_key = job_key(&gpu, &bigger_scene, 4, ComputeMode::Hybrid);
    assert_ne!(
        hybrid_key, bigger_key,
        "a far larger resolution must land in a different bucket"
    );
}

/// The tool-count tag: `0` for no tools, then one step per power of two up to the maximum
/// tool count.
#[test]
fn tool_bucket_is_zero_for_no_tools_and_steps_by_powers_of_two() {
    assert_eq!(tool_bucket(0), 0);
    let expected = [
        (1, 1),
        (2, 2),
        (3, 2),
        (4, 3),
        (7, 3),
        (8, 4),
        (64, 7),
        (128, 8),
    ];
    for (count, bucket) in expected {
        assert_eq!(tool_bucket(count), bucket, "{count} tools");
    }
    let mut last = 0;
    for count in 0..=pleochroma::geometry::tool::MAX_TOOL_PRIMITIVES {
        let bucket = tool_bucket(count);
        assert!(bucket >= last, "the bucket never decreases ({count} tools)");
        last = bucket;
    }
}

/// A tool-heavy stone must not reuse a GPU/CPU split measured on a plain one, while two
/// stones with a tool count of the same order, and a plain stone twice, share an entry.
#[test]
fn job_key_separates_a_tool_heavy_stone_from_a_plain_one() {
    let gpu = GpuBackend::disabled();
    let plain = sized_scene(8, 8);
    let with_tools = |count: usize| SceneState {
        tools: vec![pleochroma::geometry::tool::ToolPrimitive::ball(Vec3::ZERO, 0.1); count],
        ..sized_scene(8, 8)
    };
    let key = |scene: &SceneState| job_key(&gpu, scene, 4, ComputeMode::Hybrid);

    assert_eq!(
        key(&plain),
        key(&sized_scene(8, 8)),
        "a plain stone keeps one entry"
    );
    assert_ne!(
        key(&plain),
        key(&with_tools(1)),
        "one tool is not a plain stone"
    );
    assert_ne!(
        key(&with_tools(1)),
        key(&with_tools(8)),
        "8 tools cost more than 1"
    );
    assert_eq!(
        key(&with_tools(4)),
        key(&with_tools(7)),
        "tool counts of the same order share a calibration"
    );
}

/// A tool-free scene has tool bucket `0`, and its other key fields are as [`JobKey`]
/// describes.
#[test]
fn job_key_of_a_tool_free_scene_has_tool_bucket_zero() {
    let gpu = GpuBackend::disabled();
    let scene = sized_scene(8, 8);
    let key = job_key(&gpu, &scene, 3, ComputeMode::Hybrid);
    assert_eq!(
        key,
        JobKey {
            compute_mode: compute_mode_tag(ComputeMode::Hybrid),
            gpu_id: 0,
            threads: super::super::effective_thread_count(3),
            resolution_bucket: 6,
            tool_bucket: 0,
            estimator: 0,
        }
    );
}

/// [`calibrate_now`] runs at start-up in `serve` and `join`, but only with a live adapter.
/// This checks that it runs without panicking on a disabled backend, and that it leaves no
/// cache entry, since a decline is never cached.
#[test]
fn calibrate_now_is_callable_and_never_caches_a_decline() {
    let gpu = GpuBackend::disabled();
    let scene = sized_scene(8, 8);
    calibrate_now(&gpu, &scene, 1, ComputeMode::Hybrid);
    let key = job_key(&gpu, &scene, 1, ComputeMode::Hybrid);
    assert!(!CALIBRATION_CACHE.lock().unwrap().contains_key(&key));
}

/// The key follows the adapter, not the address of the backend object: two backends
/// of the same adapter share decisions, another adapter or none never inherits them.
#[test]
fn the_job_key_follows_the_adapter_and_not_the_backend_address() {
    assert_eq!(
        adapter_identity(Some("NVIDIA RTX 4070")),
        adapter_identity(Some("NVIDIA RTX 4070"))
    );
    assert_ne!(
        adapter_identity(Some("NVIDIA RTX 4070")),
        adapter_identity(Some("AMD Radeon 680M"))
    );
    assert_eq!(adapter_identity(None), 0);
    assert_ne!(
        adapter_identity(Some("")),
        0,
        "a real adapter is never 'none'"
    );
    let scene = sized_scene(8, 8);
    let (first, second) = (GpuBackend::disabled(), GpuBackend::disabled());
    assert_eq!(
        job_key(&first, &scene, 2, ComputeMode::Hybrid),
        job_key(&second, &scene, 2, ComputeMode::Hybrid),
        "two backends without an adapter are one profile, whatever their addresses"
    );
}

/// The start-up probe of `serve` and of `join` is this one scene, and it selects the
/// calibration key the apps' scenes hit (512 x 512, the app default estimator).
#[test]
fn the_shared_probe_scene_selects_the_key_of_the_apps_default_scenes() {
    let scene = probe_scene();
    assert_eq!((scene.width, scene.height), (512, 512));
    assert_eq!(scene.estimator, Estimator::APP_DEFAULT);
    let gpu = GpuBackend::disabled();
    assert_eq!(
        job_key(&gpu, &scene, 1, ComputeMode::Hybrid).resolution_bucket,
        18
    );
}

/// `resolution_bucket` is the floor of the base-2 logarithm, as its doc says.
#[test]
fn the_resolution_bucket_is_the_floor_of_the_pixel_count_logarithm() {
    let gpu = GpuBackend::disabled();
    // 100 x 100 = 10_000 pixels: between 2^13 and 2^14.
    let key = job_key(&gpu, &sized_scene(100, 100), 1, ComputeMode::Hybrid);
    assert_eq!(key.resolution_bucket, 13);
}
