//! Stone Shadow map: the build of a round brilliant, and the landings of rays on its paper.
//!
//! Needs the `stone-shadow` feature (the precompute is behind it). The studio is the light tent
//! (the default preset, with discrete ring lights that cast a shadow) at yaw 0 and pitch 0; the
//! stone is a standard round brilliant of Diamond or of Ruby (a colored uniaxial stone).
//!
//! Cases:
//!
//! - `build_diamond`, `build_ruby`: one whole map build on one thread, at the smallest
//!   quality the public API has (`TrayShadowQuality::Preview`: 256 texels a side before the
//!   extent scaling, 256 gather directions per texel, 1.5 million photons). The photon budget
//!   cannot be set smaller from outside the crate. The build does not run the code of the
//!   landing evaluation; it is the cost of making the map the landing cases read.
//! - `frame_paper_with_map`, `frame_paper_without_map`: 1 000 samples of a high, wide
//!   frame in which the stone is small and most pixels should see the paper. With the map every
//!   paper pixel lands in it; without it the paper takes the plain lookup. The difference is
//!   the cost of the map landing.
//! - `frame_stone_with_map`, `frame_stone_without_map`: the same on the 400x300 frame of
//!   the `tracer_cpu` bench (stone-dominated), where the landings are the stone's escapes and
//!   the paper around it.
//!
//! The landing evaluation under measurement (`sample_environment_channels_at_with_bases`, in
//! `optics/raytracer/environment/rig/channels.rs`) is crate-private, so no case calls it alone.
//! The frame cases reach it from the tracer: a camera ray that misses the stone reaches
//! `accumulate_miss_radiance`, which calls it with the map attached to the environment; the
//! stone's exit leaves reach it, or its single-channel twin, from the exit split. It evaluates
//! the lighting direction once and finishes each channel with its own tray term. The `with_map`
//! frame cases run it; the `without_map` ones and the build cases run none of it.
//!
//! Run: `cargo bench -p pleochroma --bench shadow_build --features stone-shadow`; one case:
//! `cargo bench -p pleochroma --bench shadow_build --features stone-shadow -- <case name>`.
//! The frame cases build their map once before the timing (on every core), which takes a while.
//!
//! Profile, on the Linux server:
//! `cargo bench -p pleochroma --bench shadow_build --features stone-shadow --no-run` (cargo
//! prints the path of the bench binary), then
//! `perf record -g -- <path of the bench binary> --bench <case name>`.

use std::{num::NonZeroUsize, sync::atomic::AtomicBool};

use divan::black_box;
use glam::Vec3;
use pleochroma::{
    geometry::{StandardGemCuts, tool::StoneGeometry},
    optics::{
        GemMaterial,
        raytracer::{
            BACKDROP_GREY, Camera, DEFAULT_MAX_BOUNCES, Estimator, LightingPreset, build_plane_soa,
            environment::tray_shadow::{
                TrayShadowInput, TrayShadowMap, TrayShadowQuality, build_tray_shadow,
                build_tray_shadow_with_threads,
            },
            set_default_estimator,
        },
    },
    renderer::{cpu_frame::trace_pixels_interleaved, frame_scene::FrameScene},
};

fn main() {
    divan::main();
}

const WIDTH: u32 = 400;
const HEIGHT: u32 = 300;
/// Every 120th pixel of the 120 000: 1 000 pixels, one sample each.
const STRIDE: u32 = 120;

/// The build request for `planes` and `material` under the light tent at yaw 0, pitch 0.
const fn request<'a>(
    planes: &'a [pleochroma::geometry::GpuFacetPlane],
    material: &'a GemMaterial,
) -> TrayShadowInput<'a> {
    TrayShadowInput {
        geom: StoneGeometry::planes_only(planes),
        material,
        preset: LightingPreset::LightTent,
        yaw: 0.0,
        pitch: 0.0,
        max_bounces: DEFAULT_MAX_BOUNCES,
    }
}

/// Times one whole map build of a standard round brilliant of `material` on one thread.
fn build(bencher: divan::Bencher, material: &GemMaterial) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let input = request(&planes, material);
    let cancel = AtomicBool::new(false);
    bencher.bench_local(|| {
        black_box(
            build_tray_shadow_with_threads(
                black_box(&input),
                TrayShadowQuality::Preview,
                &cancel,
                &mut |_| {},
                NonZeroUsize::MIN,
            )
            .expect("the standard round brilliant is a usable stone"),
        )
    });
}

/// Times 1 000 samples of a frame seen by `camera`, with the stone's map on the paper when
/// `shadow` is set and the plain tray otherwise.
fn frame(bencher: divan::Bencher, camera: &Camera, shadow: bool) {
    set_default_estimator(Estimator::APP_DEFAULT);
    let material = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let map: Option<TrayShadowMap> = shadow.then(|| {
        build_tray_shadow(
            &request(&planes, &material),
            TrayShadowQuality::Preview,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .expect("the standard round brilliant is a usable stone")
    });
    let environment = LightingPreset::LightTent
        .studio(1.0, 0.0, 0.0)
        .with_backdrop(BACKDROP_GREY)
        .with_tray_shadow(map.as_ref());
    let scene = FrameScene {
        camera,
        width: WIDTH,
        height: HEIGHT,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: DEFAULT_MAX_BOUNCES,
        environment,
    };
    // One untimed batch at the first pixel and sample index checks the workload's output: a
    // frame that traces nothing would read as a fast one.
    let first =
        trace_pixels_interleaved(&scene, &soa, 0, STRIDE, 0, 1).expect("the bench frame is valid");
    assert!(
        first.iter().all(|sum| sum.is_finite()) && first.iter().any(|sum| *sum != Vec3::ZERO),
        "the traced batch must be finite and not black in every pixel"
    );
    let mut iteration = 0u32;
    bencher.bench_local(|| {
        iteration = iteration.wrapping_add(1);
        black_box(
            trace_pixels_interleaved(
                black_box(&scene),
                black_box(&soa),
                black_box(iteration % STRIDE),
                black_box(STRIDE),
                black_box(iteration),
                black_box(1),
            )
            .expect("the bench frame is valid"),
        )
    });
}

/// The camera of the `tracer_cpu` bench: the stone fills the frame.
fn stone_camera() -> Camera {
    Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera")
}

/// A high, wide camera: the stone is small and most pixels see the paper.
fn paper_camera() -> Camera {
    Camera::new(0.60, 0.90, 3.0, 75.0).expect("a fixed pose is a valid camera")
}

/// One whole map build of a Diamond round brilliant.
///
/// Measures the cost of the map itself; the build does not run the code of the landing
/// evaluation.
#[divan::bench(sample_count = 3)]
fn build_diamond(bencher: divan::Bencher) {
    build(bencher, &GemMaterial::diamond());
}

/// One whole map build of a Ruby round brilliant (colored, uniaxial: absorption and two
/// indices enter the photon trace).
///
/// Measures the cost of the map itself; the build does not run the code of the landing
/// evaluation.
#[divan::bench(sample_count = 3)]
fn build_ruby(bencher: divan::Bencher) {
    build(bencher, &GemMaterial::ruby());
}

/// Paper-dominated frame with the map attached.
///
/// Measures the landing evaluation: every paper pixel lands in the map, which evaluates
/// the lighting direction once and finishes each channel with its own tray term. The difference
/// to [`frame_paper_without_map`] is the cost of the landing.
#[divan::bench(sample_count = 30)]
fn frame_paper_with_map(bencher: divan::Bencher) {
    frame(bencher, &paper_camera(), true);
}

/// Paper-dominated frame with the plain tray and no map.
///
/// The reference of [`frame_paper_with_map`]: the same pixels without the landing.
#[divan::bench(sample_count = 30)]
fn frame_paper_without_map(bencher: divan::Bencher) {
    frame(bencher, &paper_camera(), false);
}

/// Stone-dominated frame with the map attached.
///
/// Measures the landing evaluation in the frame the applications run: the escapes of the
/// stone and the paper around it land in the map. The difference to
/// [`frame_stone_without_map`] is the share the landings have in the frame.
#[divan::bench(sample_count = 30)]
fn frame_stone_with_map(bencher: divan::Bencher) {
    frame(bencher, &stone_camera(), true);
}

/// Stone-dominated frame with the plain tray and no map.
///
/// The reference of [`frame_stone_with_map`]: the same pixels without the landing.
#[divan::bench(sample_count = 30)]
fn frame_stone_without_map(bencher: divan::Bencher) {
    frame(bencher, &stone_camera(), false);
}
