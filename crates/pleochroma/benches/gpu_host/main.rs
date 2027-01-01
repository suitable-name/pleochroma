//! GPU host and kernel workloads: one case per performance question of the GPU side.
//!
//! Each case builds its scene, renderer and buffers outside the timed closure, renders one frame
//! to compile the pipelines, and then times repeated frames (or calls) at sample indices that
//! advance per iteration. A case needs a GPU adapter: without one it prints one line naming
//! itself and returns without timing.
//!
//! # Cases
//!
//! The two engines' accumulate calls (`renderer::gpu::hybrid`, 64x48 pixels):
//!
//! - `gpu_accumulate_alone_8`: 8 GPU samples through `accumulate`.
//! - `cpu_accumulate_alone_8`: 8 CPU samples through `cpu_accumulate` (no GPU).
//!
//! The megakernel family at a frame that needs several chunks (640x480, 4 samples per pixel, 32
//! bounces, Diamond under the ring rig), in `chunking.rs`:
//!
//! - `megakernel_frame`, `staged_frame`, `sorted_frame`: one engine each,
//!   chunk timing warm after the first frame.
//! - `megakernel_frame_cold_ramp`, `staged_frame_cold_ramp`,
//!   `sorted_frame_cold_ramp`: the chunk timing is forgotten before every frame, so each
//!   frame climbs the chunk-size ramp from 32,768 tuples.
//! - `staged_frame_small_chunks`, `sorted_frame_small_chunks`: a 2 MiB output
//!   budget forces about eight chunks per frame.
//! - `live_pass_frame`: an adaptive (live-tile) pass over every tile, which reads each
//!   chunk back through one reused staging buffer and waits for a chunk before starting the next.
//!
//! The event wavefront (`EventWavefrontRenderer`), in `wavefront_cases.rs`:
//!
//! - `wavefront_small_stone_bounces_4`, `wavefront_small_stone_bounces_64`: the stone
//!   covers a few percent of a 256x192 frame, so nearly every ray ends in the first round.
//! - `wavefront_full_stone_bounces_64`: the same frame with the stone filling it.
//! - `wavefront_16_calls_spp1`, `wavefront_1_call_spp16`: 16 samples as 16 calls of
//!   one sample and as one call; each with `_with_tools` for a carved stone.
//!
//! The sorted wavefront and the legacy wavefront (160x120 pixels, 4 samples, 12 bounces), also in
//! `wavefront_cases.rs`:
//!
//! - `sorted_biaxial`, `sorted_isotropic`, `legacy_wavefront_biaxial`,
//!   `legacy_wavefront_isotropic`.
//!
//! Band evaluation, one pair per engine (in `bands.rs`): a sapphire with no absorption bands
//! against the same sapphire with eight bands per axis of strength zero (the same image, the bands
//! only cost time). The megakernel pair evaluates the bands once per ray, the wavefront pairs in
//! several kernels of every bounce. The zone pairs do the same for the bands of every zone of a
//! zoned sapphire. The frame cases are 160x120 pixels, 4 samples, 12 bounces; the event cases
//! 256x192 pixels, 2 samples, 12 bounces:
//!
//! - `bands_megakernel_none`, `bands_megakernel_idle8`, `bands_sorted_none`,
//!   `bands_sorted_idle8`, `bands_legacy_none`, `bands_legacy_idle8`.
//! - `bands_event_none`, `bands_event_idle8`.
//! - `zones_megakernel_none`, `zones_megakernel_idle8`, `zones_event_none`,
//!   `zones_event_idle8`.
//!
//! The megakernel and the staged megakernel on the three repeats of the transport units (192x144
//! pixels, 8 samples, 32 bounces), in `variants.rs`:
//!
//! - `index_setup_biaxial_megakernel`, `index_setup_isotropic_megakernel`,
//!   `index_setup_parked_biaxial_staged`, `index_setup_parked_isotropic_staged`.
//! - `carve_tools_megakernel`, `carve_no_tools_megakernel`.
//! - `studio_ring_collect_megakernel`, `studio_ring_branching_megakernel`,
//!   `studio_light_tent_megakernel`, `studio_iso_hemisphere_megakernel`.
//!
//! Variants the plain frame cases leave out (192x144 pixels, 8 samples, 32 bounces), also in
//! `variants.rs`:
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
//! `cargo bench -p pleochroma --features gpu-bench-telemetry --bench gpu_host` runs every case, and
//! `cargo bench -p pleochroma --features gpu-bench-telemetry --bench gpu_host -- <case name>` runs one. The bench
//! target uses opt-in host timing around real pipeline creation and queue submission.
//!
//! # Profile
//!
//! On the Linux server: `cargo bench -p pleochroma --features gpu-bench-telemetry --bench gpu_host --no-run`
//! prints the path of the bench binary (`target/release/deps/gpu_host-<hash>`), and then
//! `perf record -g -- <path of the bench binary> --bench <case name>` profiles one case.
//!
//! # Environment on the AMD 780M server (RADV)
//!
//! The bench binary never calls `gpu_driver::apply`, so the RADV scheduler workaround has to be
//! in the environment of the shell that runs it (and of `perf`): source the test scripts' helper
//! first, from the repository root,
//!
//! ```text.
//! scripts/radv_workaround.sh
//! radv_test_workaround on "$PWD"
//! ```
//!
//! which exports `ACO_DEBUG=nosched` and a Mesa shader cache folder of its own. Without it the
//! large kernels are mis-scheduled and the timings are not those of the applications. Unset
//! `PLEOCHROMA_STAGED` and `PLEOCHROMA_SORTED`: the frame cases pin their engine and ignore both,
//! but the GPU accumulate case and the live pass follow them. The estimator is the one the applications
//! run (`Estimator::APP_DEFAULT`), except on the legacy wavefront, which only runs `Branching`.
//! An unexpected engine, incomplete work or bad output during warm-up invalidates the case.
//! The same problem during measurement aborts the case before it can report timings.

use divan::{Bencher, black_box};
use glam::Vec3;
use pleochroma::{
    geometry::{StandardGemCuts, tool::ToolPrimitive},
    optics::{
        GemMaterial,
        raytracer::{
            BACKDROP_GREY, Camera, DEFAULT_MAX_BOUNCES, Estimator, LightingPreset,
            environment::TrayMirror, set_default_estimator,
        },
    },
    renderer::gpu::{
        GpuContext, GpuFrameRenderer, GpuFrameScene, GpuPipelineKind,
        event_wavefront::EventWavefrontRenderer,
        frame::{
            FrameExecution, FramePath, SortedSettings, SortedSwitch, classify_material,
            material_class,
        },
        hybrid::cpu_accumulate,
    },
};

/// The chunk-sizing cases.
mod chunking;

/// The event, sorted and legacy wavefront cases.
mod wavefront_cases;

/// The absorption-band pairs.
mod bands;

/// The transport-unit repeats and the variant cases.
mod variants;

mod measurement;
use measurement::{Completion, FrameExpectation, Workload, bench_gpu, measure_setup};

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
    const fn label(self) -> &'static str {
        match self {
            Self::Megakernel => "megakernel",
            Self::Staged => "staged megakernel",
            Self::Sorted => "sorted wavefront",
            Self::LegacyWavefront => "legacy wavefront",
        }
    }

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

    /// The frame size, samples and bounce cap of the wavefront cases.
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
    match measure_setup(case, "device and renderer setup", GpuFrameRenderer::new) {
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
    let camera =
        Camera::new(0.60, 0.45, spec.distance, 42.0).expect("a fixed pose is a valid camera");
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
    let workload = Workload {
        engine: spec.engine.label(),
        width: spec.width,
        height: spec.height,
        spp: spec.spp,
        calls: 1,
    };
    let expected = frame_expectation(spec);
    let mut execution = FrameExecution::default();
    bench_gpu(bencher, case, workload, false, |offset, frame| {
        if spec.cold_ramp && offset != 0 {
            spec.engine.restart_timing(&mut renderer);
        }
        renderer
            .accumulate_observed(
                black_box(&scene),
                black_box(&spec.tools),
                black_box(offset),
                spec.spp,
                &mut frame.sums,
                &mut execution,
            )
            .map_err(|error| error.to_string())?;
        expected.check(execution.chunks(), spec.engine.label())
    });
}

fn frame_expectation(spec: &FrameCase) -> FrameExpectation {
    let path = match spec.engine {
        Engine::Megakernel => FramePath::Megakernel,
        Engine::Staged => FramePath::Staged(
            STAGE_ENDS
                .iter()
                .copied()
                .filter(|end| *end < spec.max_bounces)
                .chain([spec.max_bounces])
                .collect(),
        ),
        Engine::Sorted => FramePath::Sorted,
        Engine::LegacyWavefront => FramePath::LegacyWavefront,
    };
    let estimator = if spec.tray || !spec.tools.is_empty() {
        Estimator::Branching
    } else {
        spec.estimator
    };
    let pipeline_class = classify_material(&spec.material)
        | if spec.tray {
            material_class::TRAY_MIRROR
        } else {
            0
        };
    FrameExpectation {
        path,
        estimator,
        pipeline_class,
    }
}

/// Times a synchronized megakernel accumulation of Diamond under the ring rig.
fn run_gpu_accumulate(bencher: Bencher, case: &str, (width, height): (u32, u32), spp: u32) {
    let Some(mut renderer) = acquire(case) else {
        return;
    };
    let engine = Engine::Megakernel;
    assert!(engine.select(&mut renderer));
    renderer.set_estimator(Some(Estimator::APP_DEFAULT));
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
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
    let workload = Workload {
        engine: engine.label(),
        width,
        height,
        spp,
        calls: 1,
    };
    let expected = FrameExpectation {
        path: FramePath::Megakernel,
        estimator: Estimator::APP_DEFAULT,
        pipeline_class: classify_material(&material),
    };
    let mut execution = FrameExecution::default();
    bench_gpu(bencher, case, workload, false, |_offset, frame| {
        renderer
            .accumulate_observed(
                black_box(&scene),
                &[],
                0,
                spp,
                &mut frame.sums,
                &mut execution,
            )
            .map_err(|error| error.to_string())?;
        expected.check(execution.chunks(), engine.label())
    });
}

/// `GpuFrameRenderer::accumulate` alone with 8 samples per pixel: the GPU engine's call.
///
/// The control of `cpu_accumulate_alone_8`: one engine, no merge.
#[divan::bench(sample_size = 1, sample_count = 20)]
fn gpu_accumulate_alone_8(bencher: Bencher) {
    run_gpu_accumulate(bencher, "gpu_accumulate_alone_8", (64, 48), 8);
}

/// `cpu_accumulate` alone with 8 samples per pixel: the CPU engine's threads, partials and merge.
///
/// It needs no GPU. It pays the per-call thread spawns and the partial buffers.
/// The sample range is fixed, so every call traces the same indices.
#[divan::bench(sample_size = 1, sample_count = 20)]
fn cpu_accumulate_alone_8(bencher: Bencher) {
    let (width, height) = (64u32, 48u32);
    set_default_estimator(Estimator::APP_DEFAULT);
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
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
    assert_frame_valid("cpu_accumulate_alone_8", &accum);
    bencher.bench_local(|| {
        cpu_accumulate(black_box(&scene), 0, 8, &mut accum);
        black_box(accum.first().copied())
    });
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
    let ctx = match measure_setup(case, "device setup", GpuContext::acquire) {
        Ok(ctx) => ctx,
        Err(error) => {
            println!("{case}: skipped, no usable GPU adapter ({error})");
            return;
        }
    };
    let adapter = ctx.adapter.get_info();
    let mut renderer = EventWavefrontRenderer::new(ctx);
    println!("{case}: {} ({:?})", adapter.name, adapter.backend);
    renderer.set_estimator(Some(Estimator::Branching));
    let camera =
        Camera::new(0.60, 0.45, spec.distance, 42.0).expect("a fixed pose is a valid camera");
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
    let workload = Workload {
        engine: "event wavefront",
        width: spec.width,
        height: spec.height,
        spp: spec.spp,
        calls: spec.calls,
    };
    let class = classify_material(&spec.material);
    bench_gpu(bencher, case, workload, false, |base, frame| {
        let mut tuples = 0;
        for call in 0..spec.calls {
            let offset = base.wrapping_add(call.wrapping_mul(spec.spp));
            let executed = pollster::block_on(renderer.accumulate_observed(
                black_box(&scene),
                black_box(&spec.tools),
                offset,
                spec.spp,
                &mut frame.sums,
            ))
            .map_err(|error| error.to_string())?;
            if executed.estimator != Some(Estimator::Branching) || executed.pipeline_class != class
            {
                return Err(format!(
                    "expected branching event wavefront class {class}, ran {executed:?}"
                ));
            }
            tuples += executed.tuples;
        }
        Ok(Completion {
            engine: "event wavefront",
            tuples,
        })
    });
}
