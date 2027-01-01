use std::{
    borrow::Cow,
    time::{Duration, Instant},
};

use super::{
    super::{
        FrameExecution, FramePath, GpuFrameRenderer, GpuFrameScene, GpuPipelineKind, SortedSwitch,
        classify_material, material_class, tray_shadow_source::megakernel_source_for,
    },
    assert_close, material, oriented, scalar_source,
};
use crate::{
    geometry::StandardGemCuts,
    optics::{
        GemMaterial,
        raytracer::{Camera, Estimator, LightingPreset},
    },
    renderer::gpu::{
        GpuContext, compute,
        event_wavefront::{
            EventWavefrontRenderer, needed_kernels, pipelines::with_scalar_absorption,
        },
        test_support::context_or_skip,
    },
};
use glam::Vec3;

const SAMPLES: u32 = 8;
const SEED: u32 = 37;
const PAIRS: usize = 7;

#[derive(Clone, Copy, Debug)]
enum Schedule {
    Mega,
    Event,
}

enum RunRenderer {
    Mega(Box<GpuFrameRenderer>),
    Event(Box<EventWavefrontRenderer>),
}

fn new_renderer(ctx: &GpuContext, schedule: Schedule) -> RunRenderer {
    match schedule {
        Schedule::Mega => {
            let mut r = GpuFrameRenderer::with_context(ctx.clone()).expect("megakernel device");
            r.set_pipeline_kind(GpuPipelineKind::Megakernel);
            r.set_sorted(SortedSwitch::Off);
            r.set_stage_ends(Some(Vec::new()));
            r.set_estimator(Some(Estimator::Branching));
            RunRenderer::Mega(Box::new(r))
        }
        Schedule::Event => {
            let mut r = EventWavefrontRenderer::new(ctx.clone());
            r.set_estimator(Some(Estimator::Branching));
            RunRenderer::Event(Box::new(r))
        }
    }
}

fn prepare(renderer: &mut RunRenderer, ctx: &GpuContext, scene: &GpuFrameScene<'_>, scalar: bool) {
    let class = classify_material(scene.material);
    match renderer {
        RunRenderer::Mega(r) => {
            let key = material_class::pipeline_key(class);
            let source = megakernel_source_for(key).expect("megakernel source");
            let source = if scalar {
                Cow::Owned(scalar_source(&source))
            } else {
                source
            };
            let options = if material_class::gated_loop_enabled() {
                material_class::pipeline_constants_gated(key).to_vec()
            } else {
                material_class::pipeline_constants(key).to_vec()
            };
            let pipeline = compute::create_compute_pipeline_with_constants(
                &ctx.device,
                "hoisted absorption transport",
                &source,
                "transport_main",
                &options,
            );
            assert!(r.pipelines_specialised.insert(key, pipeline).is_none());
        }
        RunRenderer::Event(r) => {
            let kernels = needed_kernels(class, scene);
            let mut compile = || {
                for kernel in &kernels {
                    r.ensure_pipeline(*kernel, class)
                        .expect("event kernel preparation");
                }
            };
            if scalar {
                let ((), compiled) = with_scalar_absorption(compile);
                assert_eq!(compiled, kernels.len(), "scalar source substitutions");
            } else {
                compile();
            }
        }
    }
}

fn render(renderer: &mut RunRenderer, scene: &GpuFrameScene<'_>, scalar: bool) -> Vec<Vec3> {
    let pixels = (scene.width * scene.height) as usize;
    let mut xyz = vec![Vec3::ZERO; pixels];
    match renderer {
        RunRenderer::Mega(r) => {
            let mut observed = FrameExecution::default();
            r.accumulate_observed(scene, &[], SEED, SAMPLES, &mut xyz, &mut observed)
                .expect("completed megakernel");
            assert!(observed.chunks().iter().all(|c| {
                c.path == FramePath::Megakernel
                    && c.estimator == Estimator::Branching
                    && c.pipeline_class == classify_material(scene.material)
            }));
            assert_eq!(
                observed.chunks().iter().map(|c| c.tuples).sum::<usize>(),
                pixels * SAMPLES as usize
            );
        }
        RunRenderer::Event(r) => {
            let mut run =
                || pollster::block_on(r.accumulate_observed(scene, &[], SEED, SAMPLES, &mut xyz));
            let observed = if scalar {
                let (result, extra) = with_scalar_absorption(run);
                assert_eq!(extra, 0, "renderer used the prepared scalar pipelines");
                result
            } else {
                run()
            };
            let observed = observed.expect("completed event wavefront");
            assert_eq!(observed.estimator, Some(Estimator::Branching));
            assert_eq!(observed.tuples, pixels as u64 * u64::from(SAMPLES));
            assert_eq!(observed.pipeline_class, classify_material(scene.material));
            for kernel in needed_kernels(observed.pipeline_class, scene) {
                assert!(
                    r.compiled_pipelines()
                        .any(|entry| entry == (kernel, observed.pipeline_class))
                );
            }
        }
    }
    xyz
}

fn verify_xyz(shared: &[Vec3], scalar: &[Vec3]) {
    assert_eq!(shared.len(), scalar.len());
    assert!(scalar.iter().filter(|v| v.y > 0.0).count() > scalar.len() / 4);
    for (a, b) in shared.iter().zip(scalar) {
        for (x, y) in a.to_array().into_iter().zip(b.to_array()) {
            assert_close(x, y, 2e-6, 2e-6);
        }
    }
}

fn clear_absorption(host: &GemMaterial) -> GemMaterial {
    use crate::optics::absorption::AbsorptionTensor;

    let mut clear = host.clone();
    clear.absorption = AbsorptionTensor::isotropic(Vec::new());
    if let Some(zoning) = &mut clear.zoning {
        zoning.base.tensor = clear.absorption.clone();
        for zone in &mut zoning.zones {
            zone.absorption.tensor = clear.absorption.clone();
        }
    }
    clear
}

fn scene<'a>(
    camera: &'a Camera,
    planes: &'a [crate::geometry::GpuFacetPlane],
    material: &'a GemMaterial,
) -> GpuFrameScene<'a> {
    GpuFrameScene {
        camera,
        planes,
        material,
        facet_finishes: &[],
        width: 48,
        height: 48,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.65, 0.4),
    }
}

/// A full render with the grouped absorption equals the scalar render
/// on the megakernel and the event wavefront. Skips (fails under `PLEOCHROMA_REQUIRE_GPU=1`) without
/// an adapter.
#[test]
fn full_render_matches_scalar_on_megakernel_and_event_wavefront() {
    let Some(ctx) =
        context_or_skip("full_render_matches_scalar_on_megakernel_and_event_wavefront")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 4.0, 24.0).expect("camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let cases = [
        ("homogeneous absorption", material(0, false)),
        ("zoned absorption shared", material(4, false)),
        ("zoned absorption dispersive", material(4, true)),
        (
            "homogeneous haze",
            material(0, true).with_scattering(1.2, 0.3),
        ),
        ("zoned oriented scatter", oriented(material(4, true))),
    ];
    for schedule in [Schedule::Mega, Schedule::Event] {
        for (label, host) in &cases {
            let frame = scene(&camera, &planes, host);
            let (mut shared, mut scalar) =
                (new_renderer(&ctx, schedule), new_renderer(&ctx, schedule));
            prepare(&mut shared, &ctx, &frame, false);
            prepare(&mut scalar, &ctx, &frame, true);
            let xyz = render(&mut shared, &frame, false);
            verify_xyz(&xyz, &render(&mut scalar, &frame, true));

            let clear = clear_absorption(host);
            let clear = render(&mut shared, &scene(&camera, &planes, &clear), false);
            assert!(clear.iter().all(|pixel| pixel.is_finite()));
            let signal = xyz
                .iter()
                .zip(clear)
                .map(|(color, clear)| (color.y - clear.y).abs())
                .fold(0.0, f32::max);
            assert!(
                signal > 1e-4,
                "{schedule:?} {label}: absorption positive control {signal}"
            );
            println!(
                "{schedule:?} {label}: {} completed XYZ tuples, peak Y signal={signal}",
                frame.width * frame.height * SAMPLES
            );
        }
    }
}

type PairTimes = Vec<(Duration, Duration)>;

fn measure_cold(
    ctx: &GpuContext,
    schedule: Schedule,
    scene: &GpuFrameScene<'_>,
) -> (PairTimes, PairTimes) {
    let mut pipeline_times = Vec::new();
    let mut render_times = Vec::new();
    for pair in 0..PAIRS {
        let mut pipelines = [Duration::ZERO; 2];
        let mut first = [Duration::ZERO; 2];
        let mut frames = [Vec::new(), Vec::new()];
        for i in [pair % 2, 1 - pair % 2] {
            let scalar = i == 1;
            let cold = Instant::now();
            let mut renderer = new_renderer(ctx, schedule);
            let compile = Instant::now();
            prepare(&mut renderer, ctx, scene, scalar);
            pipelines[i] = compile.elapsed();
            frames[i] = render(&mut renderer, scene, scalar);
            first[i] = cold.elapsed();
        }
        verify_xyz(&frames[0], &frames[1]);
        pipeline_times.push(pipelines.into());
        render_times.push(first.into());
    }
    (pipeline_times, render_times)
}

fn measure_warm(ctx: &GpuContext, schedule: Schedule, scene: &GpuFrameScene<'_>) -> PairTimes {
    let mut renderers = std::array::from_fn::<_, 2, _>(|i| {
        let scalar = i == 1;
        let mut r = new_renderer(ctx, schedule);
        prepare(&mut r, ctx, scene, scalar);
        drop(render(&mut r, scene, scalar));
        r
    });
    (0..PAIRS)
        .map(|pair| {
            let mut durations = [Duration::ZERO; 2];
            let mut frames = [Vec::new(), Vec::new()];
            for i in [pair % 2, 1 - pair % 2] {
                let start = Instant::now();
                frames[i] = render(&mut renderers[i], scene, i == 1);
                durations[i] = start.elapsed();
            }
            verify_xyz(&frames[0], &frames[1]);
            <(Duration, Duration)>::from(durations)
        })
        .collect()
}

fn summary(values: impl IntoIterator<Item = f64>) -> (f64, f64, f64, f64) {
    let mut values: Vec<_> = values.into_iter().collect();
    values.sort_by(f64::total_cmp);
    let median = values[values.len() / 2];
    let mut deviations: Vec<_> = values.iter().map(|v| (v - median).abs()).collect();
    deviations.sort_by(f64::total_cmp);
    (
        median,
        values[0],
        values[values.len() - 1],
        deviations[deviations.len() / 2],
    )
}

fn report(label: &str, pairs: &[(Duration, Duration)]) {
    let ms = |d: Duration| d.as_secs_f64() * 1_000.0;
    let shared = summary(pairs.iter().map(|(a, _)| ms(*a)));
    let scalar = summary(pairs.iter().map(|(_, b)| ms(*b)));
    let difference = summary(pairs.iter().map(|(a, b)| ms(*a) - ms(*b)));
    println!(
        "{label} (median, min, max, MAD ms): shared={shared:?} scalar={scalar:?} paired={difference:?}"
    );
}

fn process_rss() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let size = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    size.split_whitespace()
        .nth(1)?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}

fn sampled_memory(ctx: &GpuContext, run: impl FnOnce()) -> (Option<u64>, Option<u64>, Option<u64>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let sampler = scope.spawn(|| {
            let mut live = None;
            let mut capacity = None;
            let mut rss = None;
            loop {
                rss = rss.max(process_rss());
                if let Some(report) = ctx.device.generate_allocator_report() {
                    live = live.max(Some(report.total_allocated_bytes));
                    capacity = capacity.max(Some(report.total_reserved_bytes));
                }
                if done.load(Ordering::Acquire) {
                    break (live, capacity, rss);
                }
                std::thread::park_timeout(Duration::from_millis(2));
            }
        });
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
        done.store(true, Ordering::Release);
        sampler.thread().unpark();
        let peaks = sampler.join().expect("memory sampling");
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
        peaks
    })
}

#[test]
#[ignore = "hardware performance measurement; disable persisted and driver pipeline caches"]
fn complete_frame_cold_and_warm_paired_cost() {
    let ctx =
        context_or_skip("complete_frame_cold_and_warm_paired_cost").expect("hardware");
    assert!(
        !crate::renderer::gpu::pipeline_cache::configured(),
        "disable the persisted wgpu pipeline cache"
    );
    let info = ctx.adapter.get_info();
    if info.driver.eq_ignore_ascii_case("radv") {
        assert!(std::env::var("MESA_SHADER_CACHE_DISABLE").is_ok_and(|v| v == "true" || v == "1"));
    }
    println!(
        "{info:?}, {PAIRS} alternating paired repetitions, {SAMPLES} spp, seed offset {SEED}"
    );
    let camera = Camera::new(0.35, 0.28, 4.0, 24.0).expect("camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    println!(
        "pipeline creation measured on host; register and occupancy data require driver diagnostics"
    );
    let cases = [
        ("four zones, shared frame", material(4, false), true),
        ("four zones, dispersive frames", material(4, true), true),
        ("homogeneous absorption", material(0, false), false),
        (
            "homogeneous haze",
            material(0, true).with_scattering(1.2, 0.3),
            false,
        ),
        ("zoned oriented scatter", oriented(material(4, true)), false),
    ];
    for schedule in [Schedule::Mega, Schedule::Event] {
        for (label, host, cold) in &cases {
            let scene = scene(&camera, &planes, host);
            if *cold {
                let (pipeline, render) = measure_cold(&ctx, schedule, &scene);
                report(
                    &format!("{schedule:?} {label} pipeline preparation"),
                    &pipeline,
                );
                report(
                    &format!("{schedule:?} {label} cold complete frame"),
                    &render,
                );
            }
            report(
                &format!("{schedule:?} {label} warm complete frame"),
                &measure_warm(&ctx, schedule, &scene),
            );
            for scalar in [false, true] {
                let peaks = sampled_memory(&ctx, || {
                    let mut renderer = new_renderer(&ctx, schedule);
                    prepare(&mut renderer, &ctx, &scene, scalar);
                    drop(render(&mut renderer, &scene, scalar));
                });
                println!(
                    "{schedule:?} {label} scalar={scalar} sampled peak bytes (device allocated, device reserved, host process RSS)={peaks:?}"
                );
            }
        }
    }
}
