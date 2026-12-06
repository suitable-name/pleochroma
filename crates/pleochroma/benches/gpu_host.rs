//! GPU host and kernel workloads: one case per parked performance item of the GPU side.
//!
//! Each case builds its scene, renderer and buffers outside the timed closure, renders one frame
//! to compile the pipelines, and then times repeated frames (or calls) at sample indices that
//! advance per iteration. A case needs a GPU adapter: without one it prints one line naming
//! itself and returns without timing.
//!
//! # Cases
//!
//! Hybrid CPU+GPU frames (`renderer::gpu::hybrid`, 64x48 pixels unless named otherwise):
//!
//! - `lg18_hybrid_split_4_4`: `render_hybrid` with 4 GPU and 4 CPU samples per pixel.
//! - `lg18_hybrid_gpu_only_8_0`: the GPU half and the buffers around it, no CPU samples.
//! - `lg18_hybrid_cpu_only_0_8`: the CPU half, its threads and the merge, no GPU samples.
//! - `lg18_gpu_accumulate_alone_8`: the same 8 GPU samples through `accumulate` directly.
//! - `lg18_cpu_accumulate_alone_8`: the same 8 CPU samples through `cpu_accumulate` (no GPU).
//! - `lg18_hybrid_large_frame_1_1`: 640x480 pixels, 1 + 1 samples, where the buffers weigh most.
//! - `lg18_hybrid_gpu_fails_early`: the GPU half is refused at once, the CPU half still runs.
//!
//! The megakernel family at a frame that needs several chunks (640x480, 4 samples per pixel, 32
//! bounces, Diamond under the ring rig):
//!
//! - `lh1_11_megakernel_frame`, `lh1_11_staged_frame`, `lh1_11_sorted_frame`: one engine each,
//!   chunk timing warm after the first frame.
//! - `lh1_11_megakernel_frame_cold_ramp`, `lh1_11_staged_frame_cold_ramp`,
//!   `lh1_11_sorted_frame_cold_ramp`: the chunk timing is forgotten before every frame, so each
//!   frame climbs the chunk-size ramp from 32,768 tuples.
//! - `lh1_11_staged_frame_small_chunks`, `lh1_11_sorted_frame_small_chunks`: a 2 MiB output
//!   budget forces about eight chunks per frame.
//! - `lh1_11_live_pass_frame`: an adaptive (live-tile) pass over every tile, which allocates a
//!   staging buffer per chunk.
//!
//! The event wavefront (`EventWavefrontRenderer`):
//!
//! - `lh2_5_wavefront_small_stone_bounces_4`, `lh2_5_wavefront_small_stone_bounces_64`: the stone
//!   covers a few percent of a 256x192 frame, so nearly every ray ends in the first round.
//! - `lh2_5_wavefront_full_stone_bounces_64`: the same frame with the stone filling it.
//! - `lh2_6_wavefront_16_calls_spp1`, `lh2_6_wavefront_1_call_spp16`: 16 samples as 16 calls of
//!   one sample and as one call; each with `_with_tools` for a carved stone.
//!
//! The sorted wavefront and the legacy wavefront (160x120 pixels, 4 samples, 12 bounces):
//!
//! - `li11_sorted_biaxial`, `li11_sorted_isotropic`, `li11_legacy_wavefront_biaxial`,
//!   `li11_legacy_wavefront_isotropic`.
//!
//! Band evaluation, one pair per engine: a sapphire with no absorption bands against the same
//! sapphire with eight bands per axis of strength zero (the same image, the bands only cost time).
//! The megakernel pair evaluates the bands once per ray, the wavefront pairs in several kernels
//! of every bounce. The zone pairs do the same for the bands of every zone of a zoned sapphire.
//! The frame cases are 160x120 pixels, 4 samples, 12 bounces; the event cases 256x192 pixels,
//! 2 samples, 12 bounces:
//!
//! - `li11_bands_megakernel_none`, `li11_bands_megakernel_idle8`, `li11_bands_sorted_none`,
//!   `li11_bands_sorted_idle8`, `li11_bands_legacy_none`, `li11_bands_legacy_idle8`.
//! - `li11_bands_event_none`, `li11_bands_event_idle8`.
//! - `li3_zones_megakernel_none`, `li3_zones_megakernel_idle8`, `li3_zones_event_none`,
//!   `li3_zones_event_idle8`.
//!
//! The megakernel and the staged megakernel on the three repeats of the transport units (192x144
//! pixels, 8 samples, 32 bounces):
//!
//! - `lj7_index_setup_biaxial_megakernel`, `lj7_index_setup_isotropic_megakernel`,
//!   `lj7_index_setup_parked_biaxial_staged`, `lj7_index_setup_parked_isotropic_staged`.
//! - `lj7_carve_tools_megakernel`, `lj7_carve_no_tools_megakernel`.
//! - `lj7_studio_ring_collect_megakernel`, `lj7_studio_ring_branching_megakernel`,
//!   `lj7_studio_light_tent_megakernel`, `lj7_studio_iso_hemisphere_megakernel`.
//!
//! Variants the plain frame cases leave out (192x144 pixels, 8 samples, 32 bounces):
//!
//! - `lk_tray_mirror_megakernel`: the glossy tray under a lit backdrop, which compiles the tray
//!   variant of the megakernel (the mirror, the backdrop and the floor bounce).
//! - `lk_bragg_opal_megakernel`: an opal with its default play-of-color structure (Bragg domains,
//!   delta tracking inside the stone).
//! - `lk_whitted_gpu_frame`: the Ray-Traced (Whitted) GPU renderer on a 320x240 frame with four
//!   taps; the scene is uploaded once outside the timed closure.
//!
//! The estimator check's pipeline compile (a check item) has no case: its dispatch exists only
//! with the cargo feature `gpu-self-test`.
//!
//! # Run
//!
//! `cargo bench -p pleochroma --features gpu --bench gpu_host` runs every case, and
//! `cargo bench -p pleochroma --features gpu --bench gpu_host -- <case name>` runs one. The bench
//! target needs `required-features = ["gpu"]` in `Cargo.toml`.
//!
//! # Profile
//!
//! On the Linux server: `cargo bench -p pleochroma --features gpu --bench gpu_host --no-run`
//! prints the path of the bench binary (`target/release/deps/gpu_host-<hash>`), and then
//! `perf record -g -- <path of the bench binary> --bench <case name>` profiles one case.
//!
//! # Environment on the AMD 780M server (RADV)
//!
//! The bench binary never calls `gpu_driver::apply`, so the RADV scheduler workaround has to be
//! in the environment of the shell that runs it (and of `perf`): source the test scripts' helper
//! first, from the repository root,
//!
//! ```text
//! . scripts/radv_workaround.sh
//! radv_test_workaround on "$PWD"
//! ```
//!
//! which exports `ACO_DEBUG=nosched` and a Mesa shader cache folder of its own. Without it the
//! large kernels are mis-scheduled and the timings are not those of the applications. Unset
//! `PLEOCHROMA_STAGED` and `PLEOCHROMA_SORTED`: the frame cases pin their engine and ignore both,
//! but the hybrid cases and the live pass follow them. The estimator is the one the applications
//! run (`Estimator::APP_DEFAULT`), except on the legacy wavefront, which only runs `Branching`.
//! A sorted-wavefront case on a device that declines the sorted engine prints one skip line and
//! times nothing (`GpuFrameRenderer::has_declined_sorted`, read after the warm-up frame; the
//! renderer also logs the decline at warn level).

use std::sync::atomic::AtomicBool;

use divan::{Bencher, black_box};
use glam::{DVec3, Vec3};
use pleochroma::{
    geometry::{StandardGemCuts, tool::ToolPrimitive},
    optics::{
        GemMaterial,
        absorption::{AbsorptionBand, AbsorptionTensor},
        fluorescence::Fluorescence,
        inclusions::bragg::StructureSpec,
        raytracer::{
            BACKDROP_GREY, Camera, DEFAULT_MAX_BOUNCES, Estimator, LightingPreset,
            environment::TrayMirror, set_default_estimator, surface::SurfaceScene,
        },
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    },
    renderer::{
        adaptive::LiveTiles,
        engine::RayOptions,
        frame_scene::FrameScene,
        gpu::{
            GpuContext, GpuFrameRenderer, GpuFrameScene, GpuPipelineKind,
            event_wavefront::EventWavefrontRenderer,
            frame::{SortedSettings, SortedSwitch, classify_material, material_class},
            hybrid::{HybridScratch, HybridSplit, cpu_accumulate, render_hybrid_in},
        },
        gpu_backend::{GpuAccumulate, GpuBackend, GpuSceneRef, whitted::WhittedGpuBackend},
        whitted::WhittedPrep,
    },
};

fn main() {
    divan::main();
}

/// The bounce cap of the frame cases that compare engines: both default stage ends (5 and 12)
/// lie below it.
const HIGH_BOUNCES: u32 = 32;

/// The stage ends of the staged engine (the default of the applications).
const STAGE_ENDS: [u32; 2] = [5, 12];

/// The pool of the sorted wavefront, in bytes (the `PLEOCHROMA_SORTED=1` default).
const SORTED_POOL_BYTES: usize = 256 * 1024 * 1024;

/// An output budget small enough that a 640x480 frame at 4 samples needs about eight chunks.
const SMALL_CHUNK_BUDGET_BYTES: usize = 2 * 1024 * 1024;

/// A split whose GPU part exceeds what one dispatch holds (`65_535 * 64` samples per pixel), so
/// the GPU half is refused before any GPU work.
const REFUSED_GPU_SAMPLES: u32 = 4_194_241;

/// Pixels of a `width` x `height` frame.
const fn pixel_count(width: u32, height: u32) -> usize {
    width as usize * height as usize
}

/// The engine a frame case pins on the renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    /// The single `transport_main` megakernel.
    Megakernel,
    /// The megakernel in stages with compaction at [`STAGE_ENDS`].
    Staged,
    /// The sorted wavefront.
    Sorted,
    /// The legacy bounce wavefront (`GpuPipelineKind::Wavefront`).
    LegacyWavefront,
}

impl Engine {
    /// Pins this engine on `renderer`; `false` when the device cannot run it.
    fn select(self, renderer: &mut GpuFrameRenderer) -> bool {
        let kind = if self == Self::LegacyWavefront {
            GpuPipelineKind::Wavefront
        } else {
            GpuPipelineKind::Megakernel
        };
        renderer.set_pipeline_kind(kind);
        self.restart_timing(renderer);
        renderer.pipeline_kind() == kind
    }

    /// Sets this engine's switches again, which makes the renderer forget its chunk timing: the
    /// next frame starts at the first-dispatch size and climbs the ramp.
    fn restart_timing(self, renderer: &mut GpuFrameRenderer) {
        match self {
            Self::Staged => {
                renderer.set_sorted(SortedSwitch::Off);
                renderer.set_stage_ends(Some(STAGE_ENDS.to_vec()));
            }
            Self::Sorted => {
                renderer.set_stage_ends(Some(Vec::new()));
                renderer.set_sorted(SortedSwitch::On(SortedSettings::with_pool(
                    SORTED_POOL_BYTES,
                )));
            }
            Self::Megakernel | Self::LegacyWavefront => {
                renderer.set_sorted(SortedSwitch::Off);
                renderer.set_stage_ends(Some(Vec::new()));
            }
        }
    }
}

/// One frame workload of the megakernel family or the legacy wavefront.
struct FrameCase {
    /// The stone's material.
    material: GemMaterial,
    /// The carving tools; empty for a convex stone.
    tools: Vec<ToolPrimitive>,
    /// The camera distance; the stone fills the frame at 2.4.
    distance: f32,
    /// Frame width in pixels.
    width: u32,
    /// Frame height in pixels.
    height: u32,
    /// Samples per pixel of each frame.
    spp: u32,
    /// The bounce cap.
    max_bounces: u32,
    /// The lighting rig.
    preset: LightingPreset,
    /// The estimator the renderer is set to.
    estimator: Estimator,
    /// The engine pinned on the renderer.
    engine: Engine,
    /// An output budget in bytes; `None` keeps the default.
    chunk_budget: Option<usize>,
    /// Whether the chunk timing is forgotten before every frame.
    cold_ramp: bool,
    /// Whether a lit backdrop with the glossy tray mirror is attached to the rig.
    tray: bool,
}

impl FrameCase {
    /// The defaults: a convex stone filling a 192x144 frame, 8 samples, [`HIGH_BOUNCES`] bounces.
    ///
    /// The rig is the ring rig and the estimator the one the applications run (`Branching` on the
    /// legacy wavefront, which runs nothing else).
    fn new(material: GemMaterial, engine: Engine) -> Self {
        Self {
            material,
            tools: Vec::new(),
            distance: 2.4,
            width: 192,
            height: 144,
            spp: 8,
            max_bounces: HIGH_BOUNCES,
            preset: LightingPreset::RingLights,
            estimator: if engine == Engine::LegacyWavefront {
                Estimator::Branching
            } else {
                Estimator::APP_DEFAULT
            },
            engine,
            chunk_budget: None,
            cold_ramp: false,
            tray: false,
        }
    }

    /// The frame size and samples per pixel of the chunk-sizing cases.
    fn chunked(self) -> Self {
        Self {
            width: 640,
            height: 480,
            spp: 4,
            ..self
        }
    }

    /// The frame size, samples and bounce cap of the wavefront cases of LI-11.
    fn wavefront(self) -> Self {
        Self {
            width: 160,
            height: 120,
            spp: 4,
            max_bounces: DEFAULT_MAX_BOUNCES,
            ..self
        }
    }
}

/// The built-in material `name`, checked to run through the plain kernel class `kind`.
fn material(name: &str, kind: u32) -> GemMaterial {
    let material = GemMaterial::by_name(name).expect("the stone is a built-in material");
    let class = classify_material(&material);
    assert_eq!(
        class & material_class::KIND_MASK,
        kind,
        "{name} runs through the expected kernel class"
    );
    assert!(
        !material_class::uses_tray_variant(class) && !material_class::uses_optics_tables(class),
        "{name} runs the plain kernels"
    );
    material
}

/// Diamond: isotropic, colorless.
fn diamond() -> GemMaterial {
    material("Diamond", material_class::ISOTROPIC)
}

/// Topaz: biaxial.
fn topaz() -> GemMaterial {
    material("Topaz", material_class::BIAXIAL)
}

/// Eight tools (four balls, two cylinders, a frustum and a bicone) scattered over the stone, so
/// a ray that meets the stone meets several tool intervals.
fn carve_tools() -> Vec<ToolPrimitive> {
    let tools = vec![
        ToolPrimitive::ball(Vec3::new(0.25, 0.32, 0.1), 0.22),
        ToolPrimitive::ball(Vec3::new(-0.25, 0.3, 0.15), 0.16),
        ToolPrimitive::ball(Vec3::new(0.0, 0.34, -0.25), 0.14),
        ToolPrimitive::ball(Vec3::new(0.3, 0.1, -0.3), 0.12),
        ToolPrimitive::cylinder(
            Vec3::new(-0.3, 0.2, -0.2),
            Vec3::new(1.0, 0.0, 0.2).normalize(),
            0.08,
            0.5,
        ),
        ToolPrimitive::cylinder(Vec3::new(0.0, 0.25, 0.0), Vec3::Z, 0.05, 0.6),
        ToolPrimitive::frustum(Vec3::new(0.1, 0.0, 0.3), Vec3::X, 0.06, 0.12, 0.3),
        ToolPrimitive::bicone(Vec3::new(-0.2, -0.1, 0.25), Vec3::Y, 0.15, 0.1),
    ];
    for tool in &tools {
        tool.validate().expect("the carving tool is valid");
    }
    tools
}

/// Stops the bench when the untimed warm-up output of `case` is broken: a frame that traces
/// nothing would read as a fast one.
fn assert_frame_valid(case: &str, accum: &[Vec3]) {
    assert!(
        accum.iter().all(|sum| sum.is_finite()),
        "{case}: the warm-up frame has a non-finite pixel sum"
    );
    assert!(
        accum.iter().any(|sum| *sum != Vec3::ZERO),
        "{case}: the warm-up frame is black in every pixel"
    );
}

/// Acquires the renderer for `case`, or prints one line and returns `None`.
fn acquire(case: &str) -> Option<GpuFrameRenderer> {
    match GpuFrameRenderer::new() {
        Ok(renderer) => {
            println!("{case}: {}", renderer.adapter_label());
            Some(renderer)
        }
        Err(error) => {
            println!("{case}: skipped, no usable GPU adapter ({error})");
            None
        }
    }
}

/// Times repeated frames of `spec` on a renderer that pins `spec.engine`.
fn run_frames(bencher: Bencher, case: &str, spec: &FrameCase) {
    let Some(mut renderer) = acquire(case) else {
        return;
    };
    if !spec.engine.select(&mut renderer) {
        println!("{case}: skipped, the device cannot run the legacy wavefront");
        return;
    }
    renderer.set_estimator(Some(spec.estimator));
    if let Some(bytes) = spec.chunk_budget {
        renderer.set_chunk_budget_bytes(bytes);
    }
    let camera = Camera::new(0.60, 0.45, spec.distance, 42.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = GpuFrameScene {
        camera: &camera,
        width: spec.width,
        height: spec.height,
        planes: &planes,
        facet_finishes: &[],
        material: &spec.material,
        max_bounces: spec.max_bounces,
        environment: if spec.tray {
            spec.preset
                .studio(1.0, 0.85, 0.95)
                .with_backdrop(BACKDROP_GREY)
                .with_tray_mirror(TrayMirror::new(-1.0, 0.04))
        } else {
            spec.preset.studio(1.0, 0.85, 0.95)
        },
    };
    let mut accum = vec![Vec3::ZERO; pixel_count(spec.width, spec.height)];
    if let Err(error) = renderer.accumulate_with_tools(&scene, &spec.tools, 0, spec.spp, &mut accum)
    {
        println!("{case}: skipped, the warm-up frame failed ({error})");
        return;
    }
    assert_frame_valid(case, &accum);
    if spec.engine == Engine::Sorted && renderer.has_declined_sorted() {
        println!("{case}: skipped, the device declines the sorted engine");
        return;
    }
    let mut iteration = 0u32;
    bencher.bench_local(|| {
        iteration = iteration.wrapping_add(1);
        if spec.cold_ramp {
            spec.engine.restart_timing(&mut renderer);
        }
        let outcome = renderer.accumulate_with_tools(
            black_box(&scene),
            black_box(&spec.tools),
            black_box(iteration.wrapping_mul(spec.spp)),
            spec.spp,
            &mut accum,
        );
        black_box((outcome.is_ok(), accum.first().copied()))
    });
}

/// What a hybrid case times.
#[derive(Clone, Copy)]
enum Half {
    /// `render_hybrid` with a split both of whose halves run.
    Hybrid(HybridSplit),
    /// `render_hybrid` with a split whose GPU half is refused, so the call ends in an error.
    GpuFails(HybridSplit),
    /// `GpuFrameRenderer::accumulate` alone, with this many samples per pixel.
    GpuAlone(u32),
}

impl Half {
    /// Whether the timed call is expected to succeed.
    const fn expects_success(self) -> bool {
        !matches!(self, Self::GpuFails(_))
    }
}

/// Times one hybrid call of `half` on a `width` x `height` frame of Diamond under the ring rig,
/// on a renderer that follows the process engine switches.
fn run_hybrid(bencher: Bencher, case: &str, (width, height): (u32, u32), half: Half) {
    let Some(mut renderer) = acquire(case) else {
        return;
    };
    set_default_estimator(Estimator::APP_DEFAULT);
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: DEFAULT_MAX_BOUNCES,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let mut accum = vec![Vec3::ZERO; pixel_count(width, height)];
    let mut scratch = HybridScratch::default();
    let mut step = || -> bool {
        match half {
            Half::Hybrid(split) | Half::GpuFails(split) => render_hybrid_in(
                &mut renderer,
                black_box(&scene),
                split,
                &mut accum,
                &mut scratch,
            )
            .is_ok(),
            Half::GpuAlone(spp) => renderer
                .accumulate(black_box(&scene), 0, spp, &mut accum)
                .is_ok(),
        }
    };
    if step() != half.expects_success() {
        println!("{case}: skipped, the warm-up call did not end as the case expects");
        return;
    }
    bencher.bench_local(|| black_box(step()));
}

/// The hybrid accumulate with 4 GPU and 4 CPU samples per pixel on a small frame.
///
/// Finding LG-18. Every call allocates the GPU buffer, the CPU buffer, the per-thread partials
/// and the merged output, and spawns one OS thread per core plus one for the GPU dispatch. At
/// 64x48 pixels those costs dominate the traced samples. A fix that keeps the buffers and the
/// workers should lower this time, and the two `_only` cases below, by the allocation and spawn
/// share, and leave the GPU and CPU alone cases unchanged. The split is fixed, so every call
/// traces the same sample indices. Threads are part of the item, so this case is not
/// single-threaded.
#[divan::bench(sample_count = 20)]
fn lg18_hybrid_split_4_4(bencher: Bencher) {
    run_hybrid(
        bencher,
        "lg18_hybrid_split_4_4",
        (64, 48),
        Half::Hybrid(HybridSplit {
            gpu_samples: 4,
            cpu_samples: 4,
        }),
    );
}

/// The hybrid accumulate with every sample on the GPU: the GPU thread, its buffer and the merge.
///
/// Finding LG-18. Against `lg18_gpu_accumulate_alone_8` the difference is the per-call cost of
/// the hybrid wrapper (two frame-sized buffers, the thread, the merge) without any CPU tracing.
/// A fix should bring this time close to the alone case.
#[divan::bench(sample_count = 20)]
fn lg18_hybrid_gpu_only_8_0(bencher: Bencher) {
    run_hybrid(
        bencher,
        "lg18_hybrid_gpu_only_8_0",
        (64, 48),
        Half::Hybrid(HybridSplit {
            gpu_samples: 8,
            cpu_samples: 0,
        }),
    );
}

/// The hybrid accumulate with every sample on the CPU: the worker threads, partials and merge.
///
/// Finding LG-18. Against `lg18_cpu_accumulate_alone_8` the difference is the idle GPU thread,
/// its zeroed buffer and the merge. A fix that keeps the buffers should lower it.
#[divan::bench(sample_count = 20)]
fn lg18_hybrid_cpu_only_0_8(bencher: Bencher) {
    run_hybrid(
        bencher,
        "lg18_hybrid_cpu_only_0_8",
        (64, 48),
        Half::Hybrid(HybridSplit {
            gpu_samples: 0,
            cpu_samples: 8,
        }),
    );
}

/// `GpuFrameRenderer::accumulate` alone with 8 samples per pixel: the reference for the GPU half.
///
/// Finding LG-18. No hybrid wrapper is involved, so a fix of the hybrid state must leave this
/// time unchanged.
#[divan::bench(sample_count = 20)]
fn lg18_gpu_accumulate_alone_8(bencher: Bencher) {
    run_hybrid(
        bencher,
        "lg18_gpu_accumulate_alone_8",
        (64, 48),
        Half::GpuAlone(8),
    );
}

/// `cpu_accumulate` alone with 8 samples per pixel: the CPU half's threads, partials and merge.
///
/// Finding LG-18. It needs no GPU. It is the function `render_hybrid` runs for its CPU half, so
/// it carries the per-call thread spawns and the partial buffers; a fix that keeps them should
/// lower it. The sample range is fixed, so every call traces the same indices.
#[divan::bench(sample_count = 20)]
fn lg18_cpu_accumulate_alone_8(bencher: Bencher) {
    let (width, height) = (64u32, 48u32);
    set_default_estimator(Estimator::APP_DEFAULT);
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: DEFAULT_MAX_BOUNCES,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let mut accum = vec![Vec3::ZERO; pixel_count(width, height)];
    cpu_accumulate(&scene, 0, 8, &mut accum);
    assert_frame_valid("lg18_cpu_accumulate_alone_8", &accum);
    bencher.bench_local(|| {
        cpu_accumulate(black_box(&scene), 0, 8, &mut accum);
        black_box(accum.first().copied())
    });
}

/// The hybrid accumulate at 640x480 with one GPU and one CPU sample per pixel.
///
/// Finding LG-18. The four frame-sized buffers weigh 3.7 MB each here (about 400 MB at 8.3
/// megapixels), so the allocation share of the call grows against the small-frame case. A fix
/// that keeps the buffers should lower this time by more than it lowers the small-frame case.
#[divan::bench(sample_count = 10)]
fn lg18_hybrid_large_frame_1_1(bencher: Bencher) {
    run_hybrid(
        bencher,
        "lg18_hybrid_large_frame_1_1",
        (640, 480),
        Half::Hybrid(HybridSplit {
            gpu_samples: 1,
            cpu_samples: 1,
        }),
    );
}

/// The hybrid accumulate whose GPU half is refused at once while the CPU half has 32 samples.
///
/// Finding LG-18. The refusal comes before any GPU work (the request holds more samples per
/// pixel than one dispatch takes), yet the CPU half traces to the end before the error is
/// returned, so the time is the CPU half's. A cancel flag for the CPU workers should drop this
/// time to the cost of the refusal. The call ends in an error, which the case expects.
#[divan::bench(sample_count = 10)]
fn lg18_hybrid_gpu_fails_early(bencher: Bencher) {
    run_hybrid(
        bencher,
        "lg18_hybrid_gpu_fails_early",
        (64, 48),
        Half::GpuFails(HybridSplit {
            gpu_samples: REFUSED_GPU_SAMPLES,
            cpu_samples: 32,
        }),
    );
}

/// One frame per iteration on the plain megakernel, chunk timing warm.
///
/// Finding LH1-11 (chunk sizing). After the first frame the renderer sizes each chunk from the
/// measured time per tuple, which counts from submit to drain while the previous chunk still
/// runs. A fix that measures drain to drain should change the chunk sizes and with them this
/// frame time; the image does not change.
#[divan::bench(sample_count = 10)]
fn lh1_11_megakernel_frame(bencher: Bencher) {
    run_frames(
        bencher,
        "lh1_11_megakernel_frame",
        &FrameCase::new(diamond(), Engine::Megakernel).chunked(),
    );
}

/// One frame per iteration on the staged megakernel, chunk timing warm.
///
/// Finding LH1-11. As `lh1_11_megakernel_frame`, through the staged engine (stage ends 5 and 12).
#[divan::bench(sample_count = 10)]
fn lh1_11_staged_frame(bencher: Bencher) {
    run_frames(
        bencher,
        "lh1_11_staged_frame",
        &FrameCase::new(diamond(), Engine::Staged).chunked(),
    );
}

/// One frame per iteration on the sorted wavefront, chunk timing warm.
///
/// Finding LH1-11. As `lh1_11_megakernel_frame`, through the sorted engine with a 256 MiB pool.
#[divan::bench(sample_count = 10)]
fn lh1_11_sorted_frame(bencher: Bencher) {
    run_frames(
        bencher,
        "lh1_11_sorted_frame",
        &FrameCase::new(diamond(), Engine::Sorted).chunked(),
    );
}

/// The megakernel frame with the chunk timing forgotten before every frame.
///
/// Finding LH1-11 (the ramp). Every frame starts at 32,768 tuples and doubles about every two
/// chunks, as after each new picture of a batch or a viewport resize. A fix that keeps the
/// estimate per scene key should bring this time down to `lh1_11_megakernel_frame`.
#[divan::bench(sample_count = 10)]
fn lh1_11_megakernel_frame_cold_ramp(bencher: Bencher) {
    run_frames(
        bencher,
        "lh1_11_megakernel_frame_cold_ramp",
        &FrameCase {
            cold_ramp: true,
            ..FrameCase::new(diamond(), Engine::Megakernel).chunked()
        },
    );
}

/// The staged frame with the chunk timing forgotten before every frame.
///
/// Finding LH1-11 (the ramp). See `lh1_11_megakernel_frame_cold_ramp`.
#[divan::bench(sample_count = 10)]
fn lh1_11_staged_frame_cold_ramp(bencher: Bencher) {
    run_frames(
        bencher,
        "lh1_11_staged_frame_cold_ramp",
        &FrameCase {
            cold_ramp: true,
            ..FrameCase::new(diamond(), Engine::Staged).chunked()
        },
    );
}

/// The sorted frame with the chunk timing forgotten before every frame.
///
/// Finding LH1-11 (the ramp). See `lh1_11_megakernel_frame_cold_ramp`.
#[divan::bench(sample_count = 10)]
fn lh1_11_sorted_frame_cold_ramp(bencher: Bencher) {
    run_frames(
        bencher,
        "lh1_11_sorted_frame_cold_ramp",
        &FrameCase {
            cold_ramp: true,
            ..FrameCase::new(diamond(), Engine::Sorted).chunked()
        },
    );
}

/// The staged frame under a 2 MiB output budget: about eight chunks per frame, timing warm.
///
/// Finding LH1-11. Every chunk pays the per-chunk host work (parameter write, bind groups,
/// readback copy, map), so this case shows the per-chunk cost that a staging-buffer or
/// chunk-sizing fix changes.
#[divan::bench(sample_count = 10)]
fn lh1_11_staged_frame_small_chunks(bencher: Bencher) {
    run_frames(
        bencher,
        "lh1_11_staged_frame_small_chunks",
        &FrameCase {
            chunk_budget: Some(SMALL_CHUNK_BUDGET_BYTES),
            ..FrameCase::new(diamond(), Engine::Staged).chunked()
        },
    );
}

/// The sorted frame under a 2 MiB output budget: about eight chunks per frame, timing warm.
///
/// Finding LH1-11. See `lh1_11_staged_frame_small_chunks`.
#[divan::bench(sample_count = 10)]
fn lh1_11_sorted_frame_small_chunks(bencher: Bencher) {
    run_frames(
        bencher,
        "lh1_11_sorted_frame_small_chunks",
        &FrameCase {
            chunk_budget: Some(SMALL_CHUNK_BUDGET_BYTES),
            ..FrameCase::new(diamond(), Engine::Sorted).chunked()
        },
    );
}

/// An adaptive pass over every tile of a 640x480 frame at 4 samples, through `GpuBackend`.
///
/// Finding LH1-11 (the live pass). The live host pass allocates a new staging buffer for each
/// chunk and does not overlap one chunk with the next. A fix that reuses the staging buffer
/// should lower this time. The backend runs the live kernels, whatever engine the process
/// switches name.
#[divan::bench(sample_count = 10)]
fn lh1_11_live_pass_frame(bencher: Bencher) {
    let case = "lh1_11_live_pass_frame";
    let (backend, decline) = GpuBackend::acquire_with_diagnostics();
    if let Some(reason) = decline {
        println!("{case}: skipped, no usable GPU backend ({reason})");
        return;
    }
    let (width, height, spp) = (640u32, 480u32, 4u32);
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = diamond();
    let scene = GpuSceneRef {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: HIGH_BOUNCES,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        estimator: Some(Estimator::APP_DEFAULT),
    };
    let live = LiveTiles::all(width, height, 16);
    let cancel = AtomicBool::new(false);
    let mut accum = vec![Vec3::ZERO; pixel_count(width, height)];
    let mut half_b = vec![Vec3::ZERO; pixel_count(width, height)];
    let mut pass = |sample_offset: u32| {
        backend.try_accumulate_geom_surface_live_cancellable(
            black_box(&scene),
            &[],
            &SurfaceScene::IDEAL,
            sample_offset,
            spp,
            black_box(&live),
            &mut accum,
            &mut half_b,
            &cancel,
        )
    };
    if pass(0) != GpuAccumulate::Done {
        println!("{case}: skipped, the backend declined the adaptive pass");
        return;
    }
    let mut iteration = 0u32;
    bencher.bench_local(|| {
        iteration = iteration.wrapping_add(1);
        black_box(pass(iteration.wrapping_mul(spp)))
    });
}

/// The event wavefront on a frame where the stone is small and the bounce cap is 4.
///
/// Finding LH2-5. Most rays miss the stone and end in the first round, yet every kernel of
/// every round runs over every ray slot. With 4 bounces a chunk needs about 50 dispatches. Compare with `lh2_5_wavefront_small_stone_bounces_64`: the dead slots make the
/// time grow with the cap. A fix that counts live rays and skips empty dispatches should leave
/// this case nearly unchanged and cut the 64-bounce case far more.
#[divan::bench(sample_count = 10)]
fn lh2_5_wavefront_small_stone_bounces_4(bencher: Bencher) {
    run_wavefront(
        bencher,
        "lh2_5_wavefront_small_stone_bounces_4",
        &WavefrontCase {
            distance: 12.0,
            max_bounces: 4,
            ..WavefrontCase::new(diamond())
        },
    );
}

/// The event wavefront on the same small-stone frame with a bounce cap of 64.
///
/// Finding LH2-5. About 770 full-width dispatches and 66 submits per chunk, though only a few
/// percent of the rays are alive after the first rounds. A fix that stops when no ray is alive,
/// or skips kernels without work, should lower this time most.
#[divan::bench(sample_count = 10)]
fn lh2_5_wavefront_small_stone_bounces_64(bencher: Bencher) {
    run_wavefront(
        bencher,
        "lh2_5_wavefront_small_stone_bounces_64",
        &WavefrontCase {
            distance: 12.0,
            max_bounces: 64,
            ..WavefrontCase::new(diamond())
        },
    );
}

/// The event wavefront on a frame the stone fills, with a bounce cap of 64.
///
/// Finding LH2-5. The reference with most rays alive for many rounds: skipping dead slots
/// helps little here, so the time should change much less than the small-stone 64-bounce case.
#[divan::bench(sample_count = 10)]
fn lh2_5_wavefront_full_stone_bounces_64(bencher: Bencher) {
    run_wavefront(
        bencher,
        "lh2_5_wavefront_full_stone_bounces_64",
        &WavefrontCase {
            max_bounces: 64,
            ..WavefrontCase::new(diamond())
        },
    );
}

/// The event wavefront: 16 samples as 16 calls of one sample each on a 64x64 frame.
///
/// Finding LH2-6. Each call rebuilds the kernel list, up to 18 bind groups per chunk, the packed
/// planes and their hash. The mobile backend works this way. Against
/// `lh2_6_wavefront_1_call_spp16` the difference is the per-call cost times fifteen; a fix that
/// caches them should close most of that difference.
#[divan::bench(sample_count = 10)]
fn lh2_6_wavefront_16_calls_spp1(bencher: Bencher) {
    run_wavefront(
        bencher,
        "lh2_6_wavefront_16_calls_spp1",
        &WavefrontCase {
            spp: 1,
            calls: 16,
            ..WavefrontCase::per_call(diamond())
        },
    );
}

/// The event wavefront: the same 16 samples as one call on a 64x64 frame.
///
/// Finding LH2-6. The reference for `lh2_6_wavefront_16_calls_spp1`; a fix of the per-call work
/// should leave it nearly unchanged.
#[divan::bench(sample_count = 10)]
fn lh2_6_wavefront_1_call_spp16(bencher: Bencher) {
    run_wavefront(
        bencher,
        "lh2_6_wavefront_1_call_spp16",
        &WavefrontCase {
            spp: 16,
            calls: 1,
            ..WavefrontCase::per_call(diamond())
        },
    );
}

/// As `lh2_6_wavefront_16_calls_spp1`, for a stone carved with eight tools.
///
/// Finding LH2-6. The tools ride in the plane binding, so every call also packs and hashes the
/// planes with the tool records; a fix that caches the packed planes should lower this case more
/// than the convex one.
#[divan::bench(sample_count = 10)]
fn lh2_6_wavefront_16_calls_spp1_with_tools(bencher: Bencher) {
    run_wavefront(
        bencher,
        "lh2_6_wavefront_16_calls_spp1_with_tools",
        &WavefrontCase {
            spp: 1,
            calls: 16,
            tools: carve_tools(),
            ..WavefrontCase::per_call(diamond())
        },
    );
}

/// As `lh2_6_wavefront_1_call_spp16`, for a stone carved with eight tools.
///
/// Finding LH2-6. The reference for `lh2_6_wavefront_16_calls_spp1_with_tools`.
#[divan::bench(sample_count = 10)]
fn lh2_6_wavefront_1_call_spp16_with_tools(bencher: Bencher) {
    run_wavefront(
        bencher,
        "lh2_6_wavefront_1_call_spp16_with_tools",
        &WavefrontCase {
            spp: 16,
            calls: 1,
            tools: carve_tools(),
            ..WavefrontCase::per_call(diamond())
        },
    );
}

/// One event wavefront workload.
struct WavefrontCase {
    /// The stone's material.
    material: GemMaterial,
    /// The carving tools; empty for a convex stone.
    tools: Vec<ToolPrimitive>,
    /// The camera distance; the stone fills the frame at 2.4.
    distance: f32,
    /// Frame width in pixels.
    width: u32,
    /// Frame height in pixels.
    height: u32,
    /// Samples per pixel of each call.
    spp: u32,
    /// Calls per timed iteration.
    calls: u32,
    /// The bounce cap.
    max_bounces: u32,
}

impl WavefrontCase {
    /// A 256x192 frame, 2 samples in one call, 8 bounces, the stone filling the frame.
    const fn new(material: GemMaterial) -> Self {
        Self {
            material,
            tools: Vec::new(),
            distance: 2.4,
            width: 256,
            height: 192,
            spp: 2,
            calls: 1,
            max_bounces: 8,
        }
    }

    /// A 64x64 frame with 6 bounces, for the per-call cases.
    fn per_call(material: GemMaterial) -> Self {
        Self {
            width: 64,
            height: 64,
            max_bounces: 6,
            ..Self::new(material)
        }
    }
}

/// Times `spec.calls` calls of the event wavefront per iteration, each tracing `spec.spp` samples.
fn run_wavefront(bencher: Bencher, case: &str, spec: &WavefrontCase) {
    let ctx = match GpuContext::acquire() {
        Ok(ctx) => ctx,
        Err(error) => {
            println!("{case}: skipped, no usable GPU adapter ({error})");
            return;
        }
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    renderer.set_estimator(Some(Estimator::Branching));
    let camera = Camera::new(0.60, 0.45, spec.distance, 42.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = GpuFrameScene {
        camera: &camera,
        width: spec.width,
        height: spec.height,
        planes: &planes,
        facet_finishes: &[],
        material: &spec.material,
        max_bounces: spec.max_bounces,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let mut accum = vec![Vec3::ZERO; pixel_count(spec.width, spec.height)];
    let mut run_call = |sample_offset: u32, accum: &mut [Vec3]| -> bool {
        pollster::block_on(renderer.accumulate_with_tools(
            black_box(&scene),
            black_box(&spec.tools),
            sample_offset,
            spec.spp,
            accum,
        ))
        .is_ok()
    };
    if !run_call(0, &mut accum) {
        println!("{case}: skipped, the warm-up call failed");
        return;
    }
    assert_frame_valid(case, &accum);
    let mut iteration = 0u32;
    bencher.bench_local(|| {
        iteration = iteration.wrapping_add(1);
        let base = iteration.wrapping_mul(spec.calls).wrapping_mul(spec.spp);
        let mut all_ok = true;
        for call in 0..spec.calls {
            let offset = base.wrapping_add(call.wrapping_mul(spec.spp));
            all_ok &= run_call(offset, &mut accum);
        }
        black_box((all_ok, accum.first().copied()))
    });
}

/// The sorted wavefront on a biaxial stone (Topaz).
///
/// Finding LI-11. The front kernel and the arm kernel of every bounce each run the hoist of the
/// per-ray constants, two full dispersion and absorption evaluations for eight channels per
/// bounce, and a biaxial stone makes them dearest. A fix that keeps the hoisted values in the
/// ray record should lower this time. The sorted engine is pinned, but a device that declines it
/// runs the megakernel instead.
#[divan::bench(sample_count = 10)]
fn li11_sorted_biaxial(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_sorted_biaxial",
        &FrameCase::new(topaz(), Engine::Sorted).wavefront(),
    );
}

/// The sorted wavefront on an isotropic stone (Diamond).
///
/// Finding LI-11. The reference for `li11_sorted_biaxial`: the same hoist runs per bounce with
/// less to evaluate, so a fix should lower this time by less.
#[divan::bench(sample_count = 10)]
fn li11_sorted_isotropic(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_sorted_isotropic",
        &FrameCase::new(diamond(), Engine::Sorted).wavefront(),
    );
}

/// The legacy bounce wavefront on a biaxial stone (Topaz).
///
/// Finding LI-11. Every bounce regenerates the whole camera ray (random draws, jitter,
/// wavelengths) to get one vector, the observer direction. A fix that stores the observer in the
/// ray state should lower this time. The legacy wavefront runs `Branching` only.
#[divan::bench(sample_count = 10)]
fn li11_legacy_wavefront_biaxial(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_legacy_wavefront_biaxial",
        &FrameCase::new(topaz(), Engine::LegacyWavefront).wavefront(),
    );
}

/// The legacy bounce wavefront on an isotropic stone (Diamond).
///
/// Finding LI-11. The reference for `li11_legacy_wavefront_biaxial`; the camera-ray regeneration
/// is the same, so a fix should lower both by a similar absolute amount.
#[divan::bench(sample_count = 10)]
fn li11_legacy_wavefront_isotropic(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_legacy_wavefront_isotropic",
        &FrameCase::new(diamond(), Engine::LegacyWavefront).wavefront(),
    );
}

/// Millimetres per model unit of the zoned sapphire: a 7 mm stone of the cuts' 2 model units.
const ZONED_MM_PER_UNIT: f32 = 3.5;

/// The strength of an idle band: zero, which `encode_bands` uploads unchanged, so the kernel
/// evaluates the band (one `exp`) and adds nothing.
const IDLE_STRENGTH: f32 = 0.0;

/// The width of an idle band in cm^-1 (full width at half maximum), as the built-in sapphire's
/// first band.
const IDLE_FWHM_CM_INV: f32 = 4_878.0;

/// `count` energy-domain bands of strength zero with centres spread from 420 to 700 nm.
///
/// They are built with `AbsorptionBand::energy` like the built-in sapphire's bands. A band of
/// strength zero is uploaded as it is (`encode_bands` copies every band and the count), so the
/// kernel evaluates it and its coefficient is zero. `count` is at most 8, the GPU's capacity.
fn idle_bands(count: usize) -> Vec<AbsorptionBand> {
    let count = u8::try_from(count).expect("the band count fits a byte");
    let span = f32::from(count.saturating_sub(1).max(1));
    (0..count)
        .map(|index| {
            AbsorptionBand::energy(
                f32::from(index).mul_add(280.0 / span, 420.0),
                IDLE_FWHM_CM_INV,
                IDLE_STRENGTH,
            )
        })
        .collect()
}

/// The built-in sapphire with `count` idle bands on the ordinary and on the extraordinary ray.
///
/// `count == 0` leaves both lists empty. The result is the plain uniaxial stone whatever `count`.
fn sapphire_with_bands(count: usize) -> GemMaterial {
    let mut material = material("Sapphire", material_class::UNIAXIAL);
    material.absorption.o_ray = idle_bands(count);
    material.absorption.e_ray = idle_bands(count);
    material
}

/// A sapphire with three color zones, built as the CPU bench builds its zoned stone, with the
/// absorption lists of every zone replaced by `count` idle bands per axis.
///
/// The base zone keeps the built-in sapphire's own bands. Zone 1 is a slab across the X axis and
/// zone 2 the half space `y >= 1 mm`; the material is per millimetre with
/// `absorption_path_scale` set to [`ZONED_MM_PER_UNIT`].
fn zoned_sapphire_with_zone_bands(count: usize) -> GemMaterial {
    let sapphire = GemMaterial::by_name("Sapphire").expect("the stone is a built-in material");
    let per_mm =
        |tensor: AbsorptionTensor| ZoneAbsorption::per_mm(tensor.scaled(1.0 / ZONED_MM_PER_UNIT));
    let mut zoning = ZonedAbsorption::new(per_mm(sapphire.absorption.clone()));
    zoning.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: DVec3::X,
            offset_min: -1.0,
            offset_max: 1.0,
        },
        absorption: ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(Vec::new(), Vec::new())),
    });
    zoning.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Y,
            offset: 1.0,
        },
        absorption: per_mm(
            GemMaterial::by_name("Ruby")
                .expect("the stone is a built-in material")
                .absorption,
        ),
    });
    for zone in &mut zoning.zones {
        zone.absorption.tensor.o_ray = idle_bands(count);
        zone.absorption.tensor.e_ray = idle_bands(count);
    }
    let mut material = sapphire.with_zoning(zoning);
    material.absorption_path_scale = ZONED_MM_PER_UNIT;
    material
}

/// Asserts that the stones `none` and `idle` compile the same pipeline.
fn assert_same_class(what: &str, none: &GemMaterial, idle: &GemMaterial) {
    assert_eq!(
        classify_material(none),
        classify_material(idle),
        "{what}: the band-free and the idle-band stone must compile the same pipeline"
    );
}

/// The sapphire with `count` idle bands (0 or 8), after checking the pair has one class.
fn checked_band_stone(count: usize) -> GemMaterial {
    assert_same_class("bands", &sapphire_with_bands(0), &sapphire_with_bands(8));
    sapphire_with_bands(count)
}

/// The zoned sapphire with `count` idle bands (0 or 8) per zone, after checking the pair has one
/// class.
fn checked_zone_stone(count: usize) -> GemMaterial {
    assert_same_class(
        "zones",
        &zoned_sapphire_with_zone_bands(0),
        &zoned_sapphire_with_zone_bands(8),
    );
    zoned_sapphire_with_zone_bands(count)
}

/// The event wavefront case of the band pairs: 256x192 pixels, 2 samples, 12 bounces.
fn event_pair_case(material: GemMaterial) -> WavefrontCase {
    WavefrontCase {
        max_bounces: 12,
        ..WavefrontCase::new(material)
    }
}

/// The megakernel on a sapphire without absorption bands (160x120, 4 samples, 12 bounces).
///
/// Finding LI-11. The reference of `li11_bands_megakernel_idle8`: the same image, no bands to
/// evaluate. The megakernel hoists the per-ray constants once per ray.
#[divan::bench(sample_count = 10)]
fn li11_bands_megakernel_none(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_bands_megakernel_none",
        &FrameCase::new(checked_band_stone(0), Engine::Megakernel).wavefront(),
    );
}

/// The megakernel on a sapphire with eight idle bands per axis (160x120, 4 samples, 12 bounces).
///
/// Finding LI-11. Its pair is `li11_bands_megakernel_none`: the difference is the cost of the band
/// evaluation with the hoist once per ray, to compare with the wavefront pairs.
#[divan::bench(sample_count = 10)]
fn li11_bands_megakernel_idle8(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_bands_megakernel_idle8",
        &FrameCase::new(checked_band_stone(8), Engine::Megakernel).wavefront(),
    );
}

/// The sorted wavefront on a sapphire without absorption bands (160x120, 4 samples, 12 bounces).
///
/// Finding LI-11. The reference of `li11_bands_sorted_idle8`. A device that declines the sorted
/// engine times the megakernel instead.
#[divan::bench(sample_count = 10)]
fn li11_bands_sorted_none(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_bands_sorted_none",
        &FrameCase::new(checked_band_stone(0), Engine::Sorted).wavefront(),
    );
}

/// The sorted wavefront on a sapphire with eight idle bands per axis (160x120, 4 samples, 12
/// bounces).
///
/// Finding LI-11. Its pair is `li11_bands_sorted_none`: the difference is the cost of the band
/// evaluation with the hoist in several kernels of every bounce.
#[divan::bench(sample_count = 10)]
fn li11_bands_sorted_idle8(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_bands_sorted_idle8",
        &FrameCase::new(checked_band_stone(8), Engine::Sorted).wavefront(),
    );
}

/// The legacy wavefront on a sapphire without absorption bands (160x120, 4 samples, 12 bounces).
///
/// Finding LI-11. The reference of `li11_bands_legacy_idle8`.
#[divan::bench(sample_count = 10)]
fn li11_bands_legacy_none(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_bands_legacy_none",
        &FrameCase::new(checked_band_stone(0), Engine::LegacyWavefront).wavefront(),
    );
}

/// The legacy wavefront on a sapphire with eight idle bands per axis (160x120, 4 samples, 12
/// bounces).
///
/// Finding LI-11. Its pair is `li11_bands_legacy_none`: the difference is the cost of the band
/// evaluation in the legacy bounce kernels.
#[divan::bench(sample_count = 10)]
fn li11_bands_legacy_idle8(bencher: Bencher) {
    run_frames(
        bencher,
        "li11_bands_legacy_idle8",
        &FrameCase::new(checked_band_stone(8), Engine::LegacyWavefront).wavefront(),
    );
}

/// The event wavefront on a sapphire without absorption bands (256x192, 2 samples, 12 bounces).
///
/// Finding LI-11. The reference of `li11_bands_event_idle8`.
#[divan::bench(sample_count = 10)]
fn li11_bands_event_none(bencher: Bencher) {
    run_wavefront(
        bencher,
        "li11_bands_event_none",
        &event_pair_case(checked_band_stone(0)),
    );
}

/// The event wavefront on a sapphire with eight idle bands per axis (256x192, 2 samples, 12
/// bounces).
///
/// Finding LI-11. Its pair is `li11_bands_event_none`: the difference is the cost of the band
/// evaluation in the event wavefront's kernels.
#[divan::bench(sample_count = 10)]
fn li11_bands_event_idle8(bencher: Bencher) {
    run_wavefront(
        bencher,
        "li11_bands_event_idle8",
        &event_pair_case(checked_band_stone(8)),
    );
}

/// The megakernel on the zoned sapphire whose two shaped zones have no absorption bands (the base
/// zone keeps the sapphire bands; 160x120, 4 samples, 12 bounces).
///
/// Finding LI-3. The reference of `li3_zones_megakernel_idle8`: the same image, no bands of the
/// shaped zones to evaluate on the interior segments.
#[divan::bench(sample_count = 10)]
fn li3_zones_megakernel_none(bencher: Bencher) {
    run_frames(
        bencher,
        "li3_zones_megakernel_none",
        &FrameCase::new(checked_zone_stone(0), Engine::Megakernel).wavefront(),
    );
}

/// The megakernel on the zoned sapphire with eight idle bands per axis in every zone (160x120, 4
/// samples, 12 bounces).
///
/// Finding LI-3. Its pair is `li3_zones_megakernel_none`: the difference is the cost of the zone
/// band evaluation on every interior segment.
#[divan::bench(sample_count = 10)]
fn li3_zones_megakernel_idle8(bencher: Bencher) {
    run_frames(
        bencher,
        "li3_zones_megakernel_idle8",
        &FrameCase::new(checked_zone_stone(8), Engine::Megakernel).wavefront(),
    );
}

/// The event wavefront on the zoned sapphire whose two shaped zones have no absorption bands
/// (256x192, 2 samples, 12 bounces).
///
/// Finding LI-3. The reference of `li3_zones_event_idle8`.
#[divan::bench(sample_count = 10)]
fn li3_zones_event_none(bencher: Bencher) {
    run_wavefront(
        bencher,
        "li3_zones_event_none",
        &event_pair_case(checked_zone_stone(0)),
    );
}

/// The event wavefront on the zoned sapphire with eight idle bands per axis in every zone
/// (256x192, 2 samples, 12 bounces).
///
/// Finding LI-3. Its pair is `li3_zones_event_none`: the difference is the cost of the zone band
/// evaluation in the event wavefront's kernels.
#[divan::bench(sample_count = 10)]
fn li3_zones_event_idle8(bencher: Bencher) {
    run_wavefront(
        bencher,
        "li3_zones_event_idle8",
        &event_pair_case(checked_zone_stone(8)),
    );
}

/// The plain megakernel on a biaxial stone (Topaz).
///
/// Finding LJ-7 (index setup). Inside a biaxial stone both hero wave directions are equal, yet
/// the biaxial wave indices are solved twice per channel at every bounce. A fix that solves them
/// once should lower this time and leave `lj7_index_setup_isotropic_megakernel` unchanged.
#[divan::bench(sample_count = 10)]
fn lj7_index_setup_biaxial_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_index_setup_biaxial_megakernel",
        &FrameCase::new(topaz(), Engine::Megakernel),
    );
}

/// The plain megakernel on an isotropic stone (Diamond): the reference for the biaxial cases.
///
/// Finding LJ-7. It runs none of the biaxial index setup, so it must not change with a fix.
#[divan::bench(sample_count = 10)]
fn lj7_index_setup_isotropic_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_index_setup_isotropic_megakernel",
        &FrameCase::new(diamond(), Engine::Megakernel),
    );
}

/// The staged megakernel on a biaxial stone (Topaz): rays parked at bounces 5 and 12 resume.
///
/// Finding LJ-7 (index setup after a parked bounce). A resumed ray recomputes the index setup of
/// the bounce it parked at in the back half of the gated loop. A fix that parks that state
/// should lower this time against `lj7_index_setup_biaxial_megakernel`.
#[divan::bench(sample_count = 10)]
fn lj7_index_setup_parked_biaxial_staged(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_index_setup_parked_biaxial_staged",
        &FrameCase::new(topaz(), Engine::Staged),
    );
}

/// The staged megakernel on an isotropic stone (Diamond): the reference for the parked cases.
///
/// Finding LJ-7. The index setup is cheap for an isotropic stone, so a fix should lower this
/// time by less than the biaxial staged case.
#[divan::bench(sample_count = 10)]
fn lj7_index_setup_parked_isotropic_staged(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_index_setup_parked_isotropic_staged",
        &FrameCase::new(diamond(), Engine::Staged),
    );
}

/// The plain megakernel on a stone carved with eight tools.
///
/// Finding LJ-7 (carve intervals). The sort-free carve re-evaluates every tool interval for each
/// scan, (n + 1) x n intervals with up to six pieces each and five buffer reads per tool. A fix
/// that keeps the intervals should lower this time against `lj7_carve_no_tools_megakernel`.
#[divan::bench(sample_count = 10)]
fn lj7_carve_tools_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_carve_tools_megakernel",
        &FrameCase {
            tools: carve_tools(),
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The plain megakernel on the same stone without tools: the reference for the carve case.
///
/// Finding LJ-7. It never enters the carve, so it must not change with a fix.
#[divan::bench(sample_count = 10)]
fn lj7_carve_no_tools_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_carve_no_tools_megakernel",
        &FrameCase::new(diamond(), Engine::Megakernel),
    );
}

/// The megakernel under the ring rig with exit collection (what the applications run).
///
/// Finding LJ-7 (rig geometry). The studio rig sampler rebuilds the direction-only ring and
/// card geometry for every channel at every escape. A fix that builds it once per escape should
/// lower this time and the next one against the reference rig.
#[divan::bench(sample_count = 10)]
fn lj7_studio_ring_collect_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_studio_ring_collect_megakernel",
        &FrameCase::new(diamond(), Engine::Megakernel),
    );
}

/// The megakernel under the ring rig with the branching estimator.
///
/// Finding LJ-7 (rig geometry). As `lj7_studio_ring_collect_megakernel`, with the environment
/// sampled where a path escapes rather than at the exit leaves.
#[divan::bench(sample_count = 10)]
fn lj7_studio_ring_branching_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_studio_ring_branching_megakernel",
        &FrameCase {
            estimator: Estimator::Branching,
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The megakernel under the light tent rig.
///
/// Finding LJ-7 (rig geometry). The light tent sampler rebuilds its card geometry per channel
/// per escape like the ring rig; a fix should lower this time.
#[divan::bench(sample_count = 10)]
fn lj7_studio_light_tent_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_studio_light_tent_megakernel",
        &FrameCase {
            preset: LightingPreset::LightTent,
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The megakernel under the iso hemisphere rig: a reference rig of another lighting model.
///
/// Finding LJ-7. It does not run the ring or card sampler, so a rig-geometry fix should leave
/// this time unchanged.
#[divan::bench(sample_count = 10)]
fn lj7_studio_iso_hemisphere_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lj7_studio_iso_hemisphere_megakernel",
        &FrameCase {
            preset: LightingPreset::IsoHemisphere,
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// The megakernel under the ring rig with a lit backdrop and the glossy tray mirror.
///
/// The tray classes are left out of the other cases: this one compiles the tray variant of the
/// megakernel, whose floor bounce and backdrop terms the plain frames never run.
#[divan::bench(sample_count = 10)]
fn lk_tray_mirror_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lk_tray_mirror_megakernel",
        &FrameCase {
            tray: true,
            ..FrameCase::new(diamond(), Engine::Megakernel)
        },
    );
}

/// An opal with its default play-of-color structure: Bragg domains inside the stone.
fn bragg_opal() -> GemMaterial {
    let opal = GemMaterial::by_name("Opal").expect("Opal is a built-in material");
    let spec = StructureSpec::default_for("Opal").expect("Opal has a default structure");
    opal.with_structure_spec(&spec)
}

/// The plain megakernel on an opal with its default Bragg structure.
///
/// The structure adds the delta-tracking walk and the domain lookup to every interior segment, a
/// cost the Diamond and Sapphire cases never pay.
#[divan::bench(sample_count = 10)]
fn lk_bragg_opal_megakernel(bencher: Bencher) {
    run_frames(
        bencher,
        "lk_bragg_opal_megakernel",
        &FrameCase::new(bragg_opal(), Engine::Megakernel),
    );
}

/// The Ray-Traced (Whitted) GPU renderer on a 320x240 frame of Diamond with four taps.
///
/// The scene is prepared and uploaded once; the timed call dispatches the four taps over every
/// pixel and reads the sums back. Every iteration traces the same tap indices.
#[divan::bench(sample_count = 10)]
fn lk_whitted_gpu_frame(bencher: Bencher) {
    let case = "lk_whitted_gpu_frame";
    let (backend, decline) = WhittedGpuBackend::acquire_with_diagnostics();
    if let Some(reason) = decline {
        println!("{case}: skipped, no usable Ray-Traced GPU backend ({reason})");
        return;
    }
    let (width, height, taps) = (320u32, 240u32, 4u32);
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = diamond();
    let scene = FrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: HIGH_BOUNCES,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let options = RayOptions {
        aa_taps: 4,
        fire: true,
    };
    let Ok(prep) = WhittedPrep::new(&scene, Fluorescence::none(), options) else {
        println!("{case}: skipped, the Ray-Traced renderer declines the scene");
        return;
    };
    let Ok(prepared) = backend.prepare_cancellable(&scene, &[], &prep, &|| false) else {
        println!("{case}: skipped, the Ray-Traced upload was declined");
        return;
    };
    let mut accum = vec![Vec3::ZERO; pixel_count(width, height)];
    if backend.try_accumulate_prepared_cancellable(&prepared, 0, taps, &mut accum, &|| false)
        != GpuAccumulate::Done
    {
        println!("{case}: skipped, the warm-up frame was declined");
        return;
    }
    assert_frame_valid(case, &accum);
    bencher.bench_local(|| {
        let outcome = backend.try_accumulate_prepared_cancellable(
            black_box(&prepared),
            0,
            taps,
            &mut accum,
            &|| false,
        );
        black_box((outcome, accum.first().copied()))
    });
}
