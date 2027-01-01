//! The twin, determinism and decline tests of `cached_tests`: the phase B kernel and the GPU
//! completion against the CPU shader sample for sample, and the passes whose bits must not depend
//! on timing, slab layout or tier. They share the fixture and the helpers of the parent module.

use std::time::Duration;

use super::{super::tests::bits, *};
use crate::{
    optics::raytracer::transport::PreparedMaterial,
    renderer::{
        frame_scene::StoneExtras,
        gpu::frame::classify_material,
        gpu_backend::backend::{DECLINE_CACHE_CONCAVE, DECLINE_CACHE_FRAME, DECLINE_FRAME_SIZE},
        path_cache::{DISPERSION_GATE_BG, build::dispersion_b_minus_g},
        tilt_fixture::hardware::{PRESETS, View, stone, view_camera, view_environment},
    },
};

/// The phase B kernel against `Shader::shade_sample`: with one sample per pass the value a cached
/// pixel gets IS the sample (plus its residual completion), so every cached pixel of every sample
/// index can be compared with the CPU twin.
#[test]
fn the_phase_b_kernel_matches_the_cpu_shader_sample_for_sample() {
    let Some(backend) =
        acquire_or_skip("the_phase_b_kernel_matches_the_cpu_shader_sample_for_sample")
    else {
        return;
    };
    assert_phase_b_twin(&backend, &Fixture::new());
}

/// The phase B kernel's absorption (`pcb_principal_alphas`, `pcb_optical_depth`) against the CPU
/// shader on the colored benchmark sapphire.
#[test]
fn the_phase_b_kernel_matches_the_cpu_shader_on_a_colored_sapphire() {
    let Some(backend) =
        acquire_or_skip("the_phase_b_kernel_matches_the_cpu_shader_on_a_colored_sapphire")
    else {
        return;
    };
    assert_phase_b_twin(&backend, &Fixture::colored());
}

/// The shared body of the phase B twins: eight single-sample passes of `fixture`'s stone against
/// the CPU shader.
fn assert_phase_b_twin(backend: &GpuBackend, fixture: &Fixture) {
    let scene = fixture.scene();
    let frame = cache_frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let shader = frame
        .current_shader(
            &scene,
            &fixture.soa,
            StoneExtras::plain(),
            &PreparedMaterial::new(&fixture.material),
        )
        .expect("the cache serves its own scene");

    let (mut compared, mut outliers) = (0_usize, 0_usize);
    let mut worst = 0.0_f32;
    for sample in 0..8_u32 {
        let (outcome, accum, _) =
            cached_pass(backend, fixture, &cache, &live, (sample, 1), Vec3::ZERO);
        assert_eq!(outcome, GpuAccumulate::Done);
        for y in 0..FRAME.1 {
            for x in 0..FRAME.0 {
                let rot = pixel_rotations(y * FRAME.0 + x);
                // Pixels the cache has no positions for are the path tracer's: not a twin.
                let Some(parts) = frame.shade_sample(&shader, (x, y), sample, &rot) else {
                    continue;
                };
                let cpu = parts.total();
                let gpu = accum[(y * FRAME.0 + x) as usize];
                compared += 1;
                let error = (gpu - cpu).abs();
                let allowed =
                    cpu.abs().max(gpu.abs()) * SAMPLE_REL_TOL + Vec3::splat(SAMPLE_ABS_TOL);
                worst = worst.max((error / allowed).max_element());
                if error.cmpgt(allowed).any() {
                    outliers += 1;
                }
            }
        }
    }
    println!(
        "phase B twin: {compared} samples compared, {outliers} outliers, worst error/tolerance {worst:.2}"
    );
    assert!(compared > 0, "the stone must cover some pixels");
    assert!(
        (outliers as f64) <= SAMPLE_OUTLIER_SHARE * compared as f64,
        "{outliers} of {compared} samples are outside the twin tolerance"
    );
}

/// Every cached pixel of eight single-sample passes of `view` under `preset`, as
/// `(GPU, CPU)`. The turned and the unturned view share their camera and stone, so their
/// entries pair up.
fn tilt_samples(backend: &GpuBackend, preset: LightingPreset, view: View) -> Vec<(Vec3, Vec3)> {
    let (planes, material) = stone();
    let soa = build_plane_soa(&planes);
    let fixture = Fixture {
        camera: view_camera(view),
        planes,
        material,
        soa,
        environment: view_environment(preset, view),
    };
    let scene = fixture.scene();
    let frame = cache_frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let shader = frame
        .current_shader(
            &scene,
            &fixture.soa,
            StoneExtras::plain(),
            &PreparedMaterial::new(&fixture.material),
        )
        .expect("the cache serves its own scene");
    let mut samples = Vec::new();
    for sample in 0..8_u32 {
        let (outcome, accum, _) =
            cached_pass(backend, &fixture, &cache, &live, (sample, 1), Vec3::ZERO);
        assert_eq!(outcome, GpuAccumulate::Done);
        for y in 0..FRAME.1 {
            for x in 0..FRAME.0 {
                let rot = pixel_rotations(y * FRAME.0 + x);
                // Pixels the cache has no positions for are the path tracer's: not a twin.
                if let Some(parts) = frame.shade_sample(&shader, (x, y), sample, &rot) {
                    samples.push((accum[(y * FRAME.0 + x) as usize], parts.total()));
                }
            }
        }
    }
    backend.release_path_cache(&cache);
    samples
}

/// Whether a GPU sample is within the twin tolerance of a CPU sample.
fn within_twin_tolerance(gpu: Vec3, cpu: Vec3) -> bool {
    let allowed = cpu.abs().max(gpu.abs()) * SAMPLE_REL_TOL + Vec3::splat(SAMPLE_ABS_TOL);
    !(gpu - cpu).abs().cmpgt(allowed).any()
}

/// Fails when more than the twin share of `pairs` lies outside the twin tolerance.
fn assert_twins(what: &str, pairs: impl Iterator<Item = (Vec3, Vec3)>) {
    let (mut compared, mut outliers) = (0_usize, 0_usize);
    for (gpu, cpu) in pairs {
        compared += 1;
        outliers += usize::from(!within_twin_tolerance(gpu, cpu));
    }
    println!("sky axis twin -- {what}: {outliers} outliers of {compared} samples");
    assert!(compared > 0, "{what}: no sample");
    assert!(
        (outliers as f64) <= SAMPLE_OUTLIER_SHARE * compared as f64,
        "{what}: {outliers} of {compared} samples are outside the twin tolerance"
    );
}

/// A view tilted by 40 degrees under the Grading tray and in the contrast view,
/// the lighting turned for the camera, shades in the phase B kernel as the CPU shader does, with
/// the table-up control and the unturned view; where the CPU's turned and unturned samples
/// differ by more than a tenth, each GPU picture follows its own. Fails if the kernel measures
/// either lighting from `+y` or the pass's uniform misses the axis.
#[test]
fn a_tilted_frame_matches_the_cpu() {
    let Some(backend) = acquire_or_skip("a_tilted_frame_matches_the_cpu") else {
        return;
    };
    println!(
        "a_tilted_frame_matches_the_cpu: adapter {:?}, GPU path cache",
        backend.adapter_label()
    );
    for preset in PRESETS {
        let turned = tilt_samples(&backend, preset, View::Turned);
        let table_up = tilt_samples(&backend, preset, View::TableUp);
        let unturned = tilt_samples(&backend, preset, View::Unturned);
        assert_twins(&format!("{preset:?} turned"), turned.iter().copied());
        assert_twins(&format!("{preset:?} table up"), table_up.iter().copied());
        assert_twins(&format!("{preset:?} unturned"), unturned.iter().copied());

        assert_eq!(turned.len(), unturned.len());
        let region: Vec<usize> = (0..turned.len())
            .filter(|&at| {
                let (a, b) = (turned[at].1, unturned[at].1);
                (a - b).abs().max_element() > 0.1 * a.abs().max(b.abs()).max_element()
            })
            .collect();
        assert!(
            region.len() >= 100,
            "{preset:?}: only {} samples show the axis",
            region.len()
        );
        assert_twins(
            &format!("{preset:?} turned, sensitive samples"),
            region.iter().map(|&at| turned[at]),
        );
        assert_twins(
            &format!("{preset:?} unturned, sensitive samples"),
            region.iter().map(|&at| unturned[at]),
        );
        let crossed = region
            .iter()
            .filter(|&&at| within_twin_tolerance(turned[at].0, unturned[at].1))
            .count();
        assert!(
            (crossed as f64) <= SAMPLE_OUTLIER_SHARE * region.len() as f64,
            "{preset:?}: {crossed} turned samples match the unturned lighting"
        );
    }
}

/// Nothing in a pass may depend on when an upload happens, on the slab size or on the tier: one
/// run with a slab per tile and an artificial delay in every upload equals a run with one big
/// resident slab, bit for bit.
#[test]
fn the_output_does_not_depend_on_upload_timing_slab_size_or_tier() {
    let Some(backend) =
        acquire_or_skip("the_output_does_not_depend_on_upload_timing_slab_size_or_tier")
    else {
        return;
    };
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let frame = cache_frame(&scene, &fixture.soa);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let pass = (5, 24);

    let streaming = GpuPathCache::new(&frame, CacheTier::SystemRam)
        .with_slab_budget_bytes(1)
        .with_stage_delay(Duration::from_millis(3));
    let (outcome, slow, slow_half) =
        cached_pass(&backend, &fixture, &streaming, &live, pass, Vec3::ZERO);
    assert_eq!(outcome, GpuAccumulate::Done);
    assert!(streaming.planned_slabs() > 1, "one slab per tile streams");
    assert_eq!(
        slabs_on_gpu(&backend),
        0,
        "the system-RAM tier drops slabs after use"
    );

    let resident = GpuPathCache::new(&frame, CacheTier::Vram);
    let (outcome, fast, fast_half) =
        cached_pass(&backend, &fixture, &resident, &live, pass, Vec3::ZERO);
    assert_eq!(outcome, GpuAccumulate::Done);
    assert_eq!(resident.planned_slabs(), 1);
    assert!(
        slabs_on_gpu(&backend) > 0,
        "the video-memory tier keeps its slab"
    );
    assert_eq!(bits(&slow), bits(&fast));
    assert_eq!(bits(&slow_half), bits(&fast_half));

    // A second pass over the resident slab uploads nothing and gives the same bits again.
    let (_, again, again_half) =
        cached_pass(&backend, &fixture, &resident, &live, pass, Vec3::ZERO);
    assert_eq!(bits(&fast), bits(&again));
    assert_eq!(bits(&fast_half), bits(&again_half));

    backend.release_path_cache(&resident);
    assert_eq!(slabs_on_gpu(&backend), 0);
}

/// Slabs of any cache currently on the GPU.
fn slabs_on_gpu(backend: &GpuBackend) -> usize {
    let mutex = backend.renderer.as_ref().expect("a GPU backend");
    let renderer = mutex.lock().expect("the renderer lock");
    renderer.cached_slab_count()
}

/// Whether the GPU completion of material class `class` is available on this device, as the
/// renderer reports it (`None` when it has no answer for the class).
fn completes_on_gpu(backend: &GpuBackend, class: u32) -> Option<bool> {
    let mutex = backend.renderer.as_ref().expect("a GPU backend");
    let renderer = mutex.lock().expect("the renderer lock");
    renderer.completes_on_gpu(class)
}

/// Pixels outside the live tiles are untouched, and the half buffer follows the sample parity.
#[test]
fn only_live_tiles_change_and_half_b_follows_the_sample_parity() {
    let Some(backend) =
        acquire_or_skip("only_live_tiles_change_and_half_b_follows_the_sample_parity")
    else {
        return;
    };
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let frame = cache_frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);
    let live = LiveTiles::from_indices(FRAME.0, FRAME.1, TILE, vec![1, 5, 6]);

    let (outcome, accum, half_b) = cached_pass(&backend, &fixture, &cache, &live, (3, 1), SENTINEL);
    assert_eq!(outcome, GpuAccumulate::Done);
    let in_live = |index: usize| {
        let index = u32::try_from(index).expect("a frame index fits a u32");
        let (x, y) = (index % FRAME.0, index / FRAME.0);
        live.indices().contains(&frame.tile_of((x, y)))
    };
    for index in 0..frame_len() {
        if in_live(index) {
            // One odd sample: the sum IS the odd half, bitwise.
            assert_eq!(
                accum[index].to_array().map(f32::to_bits),
                half_b[index].to_array().map(f32::to_bits)
            );
        } else {
            assert_eq!(
                accum[index], SENTINEL,
                "pixel {index} is outside the live tiles"
            );
            assert_eq!(half_b[index], SENTINEL);
        }
    }

    // One even sample: half-buffer B receives nothing.
    let (outcome, _, half_b) = cached_pass(&backend, &fixture, &cache, &live, (4, 1), Vec3::ZERO);
    assert_eq!(outcome, GpuAccumulate::Done);
    assert!(half_b.iter().all(|p| *p == Vec3::ZERO));
    backend.release_path_cache(&cache);
}

/// The declines: another frame size, and a cancelled pass.
#[test]
fn a_mismatched_or_cancelled_pass_leaves_the_buffers_untouched() {
    let Some(backend) =
        acquire_or_skip("a_mismatched_or_cancelled_pass_leaves_the_buffers_untouched")
    else {
        return;
    };
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let frame = cache_frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);

    let wrong_size = LiveTiles::all(FRAME.0 + TILE, FRAME.1, TILE);
    let (outcome, accum, half_b) =
        cached_pass(&backend, &fixture, &cache, &wrong_size, (0, 2), SENTINEL);
    assert_eq!(outcome, GpuAccumulate::Declined(DECLINE_FRAME_SIZE));
    assert!(accum.iter().chain(&half_b).all(|p| *p == SENTINEL));

    let wrong_tile = LiveTiles::all(FRAME.0, FRAME.1, TILE * 2);
    let (outcome, accum, _) =
        cached_pass(&backend, &fixture, &cache, &wrong_tile, (0, 2), SENTINEL);
    assert_eq!(outcome, GpuAccumulate::Declined(DECLINE_CACHE_FRAME));
    assert!(accum.iter().all(|p| *p == SENTINEL));

    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let mut accum = vec![SENTINEL; frame_len()];
    let mut half_b = vec![SENTINEL; frame_len()];
    let cancelled = AtomicBool::new(true);
    let outcome = backend.try_accumulate_cached_live_cancellable(
        GpuPass {
            scene: &fixture.gpu_scene(),
            tools: &[],
            surface: &SurfaceScene::IDEAL,
            sample_offset: 0,
            spp: 4,
        },
        &live,
        &cache,
        &mut accum,
        &mut half_b,
        &cancelled,
    );
    assert_eq!(outcome, GpuAccumulate::Cancelled);
    assert!(accum.iter().chain(&half_b).all(|p| *p == SENTINEL));
    backend.release_path_cache(&cache);
}

/// A stone with concave tools is declined with the concave reason before any GPU work,
/// so a backend without an adapter returns it too (not the no-adapter reason), and the buffers
/// stay untouched.
#[test]
fn a_concave_stone_declines_the_cached_pass_with_the_concave_reason() {
    let backend = GpuBackend::disabled();
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let frame = cache_frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let tools = [crate::geometry::tool::ToolPrimitive::ball(
        Vec3::new(0.2, 0.32, 0.1),
        0.25,
    )];
    let mut accum = vec![SENTINEL; frame_len()];
    let mut half_b = vec![SENTINEL; frame_len()];
    let outcome = backend.try_accumulate_cached_live_cancellable(
        GpuPass {
            scene: &fixture.gpu_scene(),
            tools: &tools,
            surface: &SurfaceScene::IDEAL,
            sample_offset: 0,
            spp: 1,
        },
        &live,
        &cache,
        &mut accum,
        &mut half_b,
        &AtomicBool::new(false),
    );
    assert_eq!(outcome, GpuAccumulate::Declined(DECLINE_CACHE_CONCAVE));
    assert!(accum.iter().chain(&half_b).all(|p| *p == SENTINEL));
}

/// What a sample-for-sample comparison of a cached pass with its CPU twin found.
#[derive(Default)]
struct TwinCounts {
    compared: usize,
    fired: usize,
    fired_outliers: usize,
    kept_outliers: usize,
    worst: f32,
}

/// Runs `samples` single-sample cached passes over every tile and compares each cached pixel with
/// `PathCacheFrame::shade_sample(...).total()` (the CPU kept part plus the CPU completion), under
/// the file's per-sample tolerance. Also asserts the half buffer bit for bit against the sample
/// parity.
fn compare_with_cpu_twin(
    backend: &GpuBackend,
    fixture: &Fixture,
    frame: &PathCacheFrame<'_, '_>,
    cache: &GpuPathCache<'_, '_, '_>,
    samples: u32,
) -> TwinCounts {
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let scene = fixture.scene();
    let shader = frame
        .current_shader(
            &scene,
            &fixture.soa,
            StoneExtras::plain(),
            &PreparedMaterial::new(&fixture.material),
        )
        .expect("the cache serves its own scene");
    let mut counts = TwinCounts::default();
    for sample in 0..samples {
        let (outcome, accum, half_b) =
            cached_pass(backend, fixture, cache, &live, (sample, 1), Vec3::ZERO);
        assert_eq!(outcome, GpuAccumulate::Done);
        if sample.is_multiple_of(2) {
            assert!(
                half_b.iter().all(|p| *p == Vec3::ZERO),
                "half B must stay empty on the even sample {sample}"
            );
        } else {
            assert_eq!(
                bits(&half_b),
                bits(&accum),
                "half B is the sum on the odd sample {sample}"
            );
        }
        for y in 0..FRAME.1 {
            for x in 0..FRAME.0 {
                let rot = pixel_rotations(y * FRAME.0 + x);
                let Some(parts) = frame.shade_sample(&shader, (x, y), sample, &rot) else {
                    continue;
                };
                let cpu = parts.total();
                let gpu = accum[(y * FRAME.0 + x) as usize];
                let error = (gpu - cpu).abs();
                let allowed =
                    cpu.abs().max(gpu.abs()) * SAMPLE_REL_TOL + Vec3::splat(SAMPLE_ABS_TOL);
                counts.worst = counts.worst.max((error / allowed).max_element());
                counts.compared += 1;
                counts.fired += usize::from(parts.traced);
                if error.cmpgt(allowed).any() {
                    if parts.traced {
                        counts.fired_outliers += 1;
                    } else {
                        counts.kept_outliers += 1;
                    }
                }
            }
        }
    }
    counts
}

/// Prints the counts of a twin run.
fn print_twin_counts(name: &str, counts: &TwinCounts) {
    let share = |part: usize, whole: usize| part as f64 / whole.max(1) as f64;
    let unfired = counts.compared - counts.fired;
    println!(
        "{name}: {} samples compared, {} fired ({:.1} %), {} fired outliers ({:.2} % of fired), {} unfired outliers ({:.2} % of unfired), worst error/tolerance {:.2}",
        counts.compared,
        counts.fired,
        100.0 * share(counts.fired, counts.compared),
        counts.fired_outliers,
        100.0 * share(counts.fired_outliers, counts.fired),
        counts.kept_outliers,
        100.0 * share(counts.kept_outliers, unfired),
        counts.worst
    );
}

/// The shared body of the completion twins: 16 single-sample passes at the coarse cutoff, GPU
/// completion (or, with `host_completion`, the host fallback) against the CPU shader.
fn run_twin(name: &str, fixture: &Fixture, host_completion: bool) {
    let Some(backend) = acquire_or_skip(name) else {
        return;
    };
    let scene = fixture.scene();
    let frame = cache_frame_with(&scene, &fixture.soa, options_with_cutoff(COARSE_CUTOFF));
    let mut cache = GpuPathCache::new(&frame, CacheTier::Vram);
    if host_completion {
        cache = cache.with_cpu_completion();
    }
    let counts = compare_with_cpu_twin(&backend, fixture, &frame, &cache, 16);
    print_twin_counts(name, &counts);
    if !host_completion {
        assert_eq!(
            completes_on_gpu(&backend, classify_material(&fixture.material)),
            Some(true),
            "the completion must be available wherever the live megakernel runs; check the device storage-buffer limit"
        );
    }
    assert!(
        counts.fired as f64 >= MIN_FIRED_SHARE * counts.compared as f64,
        "only {} of {} samples fired; raise the cutoff of the fixture",
        counts.fired,
        counts.compared
    );
    // With the host fallback the completion is the same CPU code on both sides.
    let outlier_share = if host_completion {
        SAMPLE_OUTLIER_SHARE
    } else {
        COMPLETION_OUTLIER_SHARE
    };
    assert!(
        counts.fired_outliers as f64 <= outlier_share * counts.fired as f64,
        "{} of {} fired samples are outside the twin tolerance",
        counts.fired_outliers,
        counts.fired
    );
    let unfired = counts.compared - counts.fired;
    assert!(
        counts.kept_outliers as f64 <= SAMPLE_OUTLIER_SHARE * unfired.max(1) as f64,
        "{} of {unfired} unfired samples are outside the twin tolerance",
        counts.kept_outliers
    );
    backend.release_path_cache(&cache);
}

/// The GPU completion is the CPU completion: every cached pixel of 16 samples at a coarse cutoff
/// (most samples fire) matches `PathCacheFrame::shade_sample` on a sapphire-like stone.
#[test]
fn the_gpu_completion_matches_the_cpu_completion_sample_for_sample() {
    run_twin(
        "the_gpu_completion_matches_the_cpu_completion_sample_for_sample",
        &Fixture::new(),
        false,
    );
}

/// The same twin on a moissanite-like stone, where every branch is a per-bin record.
#[test]
fn the_gpu_completion_matches_the_cpu_completion_on_a_dispersive_birefringent_stone() {
    let material = GemMaterial::new_custom(
        "cached gpu test moissanite-like",
        2.65,
        0.07,
        0.043,
        [0.0; 3],
    );
    assert!(
        dispersion_b_minus_g(&material) > DISPERSION_GATE_BG,
        "every branch must be a per-bin record"
    );
    run_twin(
        "the_gpu_completion_matches_the_cpu_completion_on_a_dispersive_birefringent_stone",
        &Fixture::with_material(material),
        false,
    );
}

/// The host completion fallback still equals the CPU shader (the same code on both sides).
#[test]
fn the_host_completion_fallback_still_matches_the_cpu_twin() {
    run_twin(
        "the_host_completion_fallback_still_matches_the_cpu_twin",
        &Fixture::new(),
        true,
    );
}

/// A GPU-completed pass depends neither on the order fired samples are appended in nor on the
/// slab layout: a streaming cache, a resident one and a second resident run give equal bits in the
/// sum and half B at a coarse cutoff.
#[test]
fn a_gpu_completed_pass_does_not_depend_on_the_fired_order_or_the_slab_layout() {
    let Some(backend) = acquire_or_skip(
        "a_gpu_completed_pass_does_not_depend_on_the_fired_order_or_the_slab_layout",
    ) else {
        return;
    };
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let frame = cache_frame_with(&scene, &fixture.soa, options_with_cutoff(COARSE_CUTOFF));
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let pass = (5, 24);

    let streaming = GpuPathCache::new(&frame, CacheTier::SystemRam)
        .with_slab_budget_bytes(1)
        .with_stage_delay(Duration::from_millis(3));
    let (outcome, slow, slow_half) =
        cached_pass(&backend, &fixture, &streaming, &live, pass, Vec3::ZERO);
    assert_eq!(outcome, GpuAccumulate::Done);
    assert!(streaming.planned_slabs() > 1, "one slab per tile streams");

    let resident = GpuPathCache::new(&frame, CacheTier::Vram);
    let (outcome, fast, fast_half) =
        cached_pass(&backend, &fixture, &resident, &live, pass, Vec3::ZERO);
    assert_eq!(outcome, GpuAccumulate::Done);
    assert_eq!(bits(&slow), bits(&fast));
    assert_eq!(bits(&slow_half), bits(&fast_half));

    let (_, again, again_half) =
        cached_pass(&backend, &fixture, &resident, &live, pass, Vec3::ZERO);
    assert_eq!(bits(&fast), bits(&again));
    assert_eq!(bits(&fast_half), bits(&again_half));

    backend.release_path_cache(&streaming);
    backend.release_path_cache(&resident);
    assert_eq!(slabs_on_gpu(&backend), 0);
}
