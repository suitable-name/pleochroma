//! CPU frame tracer throughput, in samples per core.
//!
//! Each iteration traces 1 000 samples through `trace_pixels_interleaved` on a 400x300
//! frame: 1 000 pixels (every 120th, starting one pixel later each iteration) at 1 sample each,
//! at a sample index that changes every iteration, so the branch predictor cannot learn one
//! replayed sequence. This is the per-sample path the cut viewport and the workers run (stone
//! bounces, environment sampling, and the index lookup of the uniaxial stone). It is
//! single-threaded. Isotropic is Diamond, uniaxial is Ruby; Studio is the ring-light rig, HDR is
//! a procedural 64x32 sky map with one bright sun texel.
//!
//! The estimator is the process default, which each case sets itself: `Branching` for the
//! plain cases, and `ExitCollection`, the estimator the applications run for a studio rig, for
//! the `_collect` cases. An HDR map turns next-event estimation on, so those frames run
//! `Branching` under either default.
//!
//! Run: `cargo bench -p pleochroma --bench tracer_cpu`.
//!
//! # Cases
//!
//! The six baseline cases are `studio_isotropic`, `studio_uniaxial`, `studio_isotropic_collect`,
//! `studio_uniaxial_collect`, `hdr_isotropic` and `hdr_uniaxial`. The cases below give each parked
//! performance item of the review a workload that reaches the code it names. They all use the same
//! scene as the baseline (same planes, camera, map, rig, sample walk) and change only the stone
//! and, where named, the bounce cap.
//!
//! * `o16_colored_isotropic`, `o16_colored_isotropic_collect`: a red spinel, the eigen-mode
//!   absorption path on every interior segment of an isotropic stone with color.
//! * `o17_biaxial`, `o17_biaxial_collect`, `o17_biaxial_hdr`: a tanzanite, the indicatrix solves
//!   of a biaxial stone.
//! * `la5_uniaxial_boundary`, `la5_uniaxial_boundary_zircon`: a ruby and a zircon at a bounce cap
//!   of 24, many uniaxial boundary solves per path.
//! * `la6_zoned_sapphire`, `la6_zoned_sapphire_collect`, `la6_zoned_sapphire_hdr`,
//!   `la6_zoned_sapphire_setup`: a sapphire with three zones. `la6_sapphire_plain` and
//!   `la6_sapphire_plain_setup` are the same stone without zones, the control.
//! * `lb12_opal`, `lb12_opal_hdr`, `lb12_opal_pinfire`: a precious opal with its play-of-color
//!   structure (delta tracking). `lb12_hazy`, `lb12_hazy_hdr`: the same host with plain haze and no
//!   structure, the control.
//!
//! Run one case: `cargo bench -p pleochroma --bench tracer_cpu -- <case name>`, for example
//! `-- o16_colored_isotropic`. A name filter matches every case that contains it.
//!
//! Profile on the Linux server: `cargo bench -p pleochroma --bench tracer_cpu --no-run` (cargo
//! prints the path of the bench binary), then
//! `perf record -g -- <path of the bench binary> --bench <case name>`.
//!
//! The material of each case is built outside the timed closure. Each timed call builds the
//! frame's `PreparedMaterial` once (the zone kernels of a zoned stone), as the baseline does.

use divan::black_box;
use glam::{DVec3, Vec3};
use pleochroma::{
    geometry::StandardGemCuts,
    optics::{
        GemMaterial,
        absorption::AbsorptionTensor,
        inclusions::bragg::{StructurePattern, StructureSpec},
        raytracer::{
            Camera, DEFAULT_MAX_BOUNCES, EnvironmentSource, Estimator, LightingPreset,
            build_plane_soa, set_default_estimator,
        },
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved, env_map::EnvironmentMap, frame_scene::FrameScene,
    },
};

fn main() {
    divan::main();
}

const WIDTH: u32 = 400;
const HEIGHT: u32 = 300;
/// Every 120th pixel of the 120 000: 1 000 pixels, one sample each.
const STRIDE: u32 = 120;

/// A procedural equirectangular sky: a vertical gradient plus one bright sun texel.
fn procedural_hdr() -> EnvironmentMap {
    let (w, h) = (64usize, 32usize);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        let t = y as f32 / (h - 1) as f32;
        for x in 0..w {
            let sun = if x == 40 && y == 8 { 400.0 } else { 0.0 };
            pixels.push([
                0.6f32.mul_add(1.0 - t, 0.2) + sun,
                0.5f32.mul_add(1.0 - t, 0.25) + sun,
                0.7f32.mul_add(1.0 - t, 0.3) + sun,
            ]);
        }
    }
    EnvironmentMap::from_rgb(w, h, pixels).expect("pixel count matches the dimensions")
}

/// Stops the bench when the untimed first batch is broken: a case that traces nothing would
/// read as a fast one.
fn assert_workload_valid(sums: &[Vec3]) {
    assert!(
        sums.iter().all(|sum| sum.is_finite()),
        "the traced batch has a non-finite pixel sum"
    );
    assert!(
        sums.iter().any(|sum| *sum != Vec3::ZERO),
        "the traced batch is black in every pixel"
    );
}

/// Traces the 1 000-sample batch against `environment` for `material` with `estimator` as the
/// process default.
fn run(bencher: divan::Bencher, material: &GemMaterial, hdr: bool, estimator: Estimator) {
    run_capped(bencher, material, hdr, estimator, DEFAULT_MAX_BOUNCES);
}

/// [`run`] with the bounce cap `max_bounces`; everything else of the scene is the same.
fn run_capped(
    bencher: divan::Bencher,
    material: &GemMaterial,
    hdr: bool,
    estimator: Estimator,
    max_bounces: u32,
) {
    set_default_estimator(estimator);
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0);
    let map = procedural_hdr();
    let environment = if hdr {
        EnvironmentSource::hdr(&map)
    } else {
        LightingPreset::RingLights.studio(1.0, 0.85, 0.95)
    };
    let scene = FrameScene {
        camera: &camera,
        width: WIDTH,
        height: HEIGHT,
        planes: &planes,
        facet_finishes: &[],
        material,
        max_bounces,
        environment,
    };
    // One untimed batch at the first pixel and sample index checks the workload's output.
    assert_workload_valid(&trace_pixels_interleaved(&scene, &soa, 0, STRIDE, 0, 1));
    let mut iteration = 0u32;
    bencher.bench_local(|| {
        iteration = iteration.wrapping_add(1);
        black_box(trace_pixels_interleaved(
            black_box(&scene),
            black_box(&soa),
            black_box(iteration % STRIDE),
            black_box(STRIDE),
            black_box(iteration),
            black_box(1),
        ))
    });
}

/// Studio rig, isotropic stone, `Branching`.
#[divan::bench(sample_count = 30)]
fn studio_isotropic(bencher: divan::Bencher) {
    run(
        bencher,
        &GemMaterial::diamond(),
        false,
        Estimator::Branching,
    );
}

/// Studio rig, uniaxial stone, `Branching`.
#[divan::bench(sample_count = 30)]
fn studio_uniaxial(bencher: divan::Bencher) {
    run(bencher, &GemMaterial::ruby(), false, Estimator::Branching);
}

/// Studio rig, isotropic stone, exit collection (what the applications run).
#[divan::bench(sample_count = 30)]
fn studio_isotropic_collect(bencher: divan::Bencher) {
    run(
        bencher,
        &GemMaterial::diamond(),
        false,
        Estimator::APP_DEFAULT,
    );
}

/// Studio rig, uniaxial stone, exit collection (what the applications run).
#[divan::bench(sample_count = 30)]
fn studio_uniaxial_collect(bencher: divan::Bencher) {
    run(bencher, &GemMaterial::ruby(), false, Estimator::APP_DEFAULT);
}

/// HDR map, isotropic stone (next-event estimation: `Branching` under either default).
#[divan::bench(sample_count = 30)]
fn hdr_isotropic(bencher: divan::Bencher) {
    run(
        bencher,
        &GemMaterial::diamond(),
        true,
        Estimator::APP_DEFAULT,
    );
}

/// HDR map, uniaxial stone (next-event estimation: `Branching` under either default).
#[divan::bench(sample_count = 30)]
fn hdr_uniaxial(bencher: divan::Bencher) {
    run(bencher, &GemMaterial::ruby(), true, Estimator::APP_DEFAULT);
}

/// The bounce cap of the cases that want many boundary events per path.
const LONG_PATH_BOUNCES: u32 = 24;

/// The bounce cap of the set-up cases: a path ends after its first interior bounce, so the
/// per-sample set-up is most of the time.
const SHORT_PATH_BOUNCES: u32 = 1;

/// The name of the precious opal the structure cases use.
const OPAL_NAME: &str = "Precious Opal (White)";

/// Millimetres per model unit of the zoned sapphire: a 7 mm stone of the cuts' 2 model units.
const ZONED_MM_PER_UNIT: f32 = 3.5;

/// The built-in material called `name`.
fn built_in(name: &str) -> GemMaterial {
    GemMaterial::by_name(name).expect("the name is a built-in material")
}

/// A sapphire with three color zones, built from the public zoning types.
///
/// The base zone is the built-in sapphire blue, per millimetre (the model-unit tensor divided by
/// `ZONED_MM_PER_UNIT`, so one model unit of base zone absorbs as it does in the plain sapphire).
/// Zone 1 is a colorless slab, 2 mm wide, across the X axis; zone 2 is the built-in ruby's
/// absorption on the `y >= 1 mm` side. The material is per-millimetre with
/// `absorption_path_scale` set to `ZONED_MM_PER_UNIT`, which is what the render setup does.
fn zoned_sapphire() -> GemMaterial {
    let sapphire = built_in("Sapphire");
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
        absorption: per_mm(built_in("Ruby").absorption),
    });
    let mut material = sapphire.with_zoning(zoning);
    material.absorption_path_scale = ZONED_MM_PER_UNIT;
    material
}

/// The Precious Opal (White) built-in as a design turns it on: its species haze and the default
/// play-of-color structure with the layout `pattern`.
fn precious_opal(pattern: StructurePattern) -> GemMaterial {
    let spec = StructureSpec {
        pattern,
        ..StructureSpec::default_for(OPAL_NAME).expect("the opal has a default structure")
    };
    built_in(OPAL_NAME)
        .with_recommended_scattering()
        .with_structure_spec(&spec)
}

/// The same opal host and haze as [`precious_opal`], with no structure: plain haze only.
fn hazy_opal() -> GemMaterial {
    built_in(OPAL_NAME).with_recommended_scattering()
}

/// O16 (rest): Studio rig, isotropic stone with color, `Branching`.
///
/// The material is the built-in `"Spinel"` (red, `Cr3+`): cubic, so isotropic, and four absorption
/// bands, so it is not colorless. Every interior segment of every path runs
/// `channel_absorption_alphas_assigned`: two eigen directions, eight quadratic forms per
/// direction pair, then the exponential. The colorless Diamond of `studio_isotropic` skips that
/// (`cache.colorless`). A plain `exp(-alpha * length)` for isotropic stones should cut this case's
/// time; the Diamond case should not move.
#[divan::bench(sample_count = 30)]
fn o16_colored_isotropic(bencher: divan::Bencher) {
    run(bencher, &built_in("Spinel"), false, Estimator::Branching);
}

/// O16 (rest): Studio rig, isotropic stone with color, exit collection (what the applications
/// run).
///
/// The same red spinel as `o16_colored_isotropic`, under the estimator the applications run. The
/// interior segments are the same code; a fix should cut this case's time too.
#[divan::bench(sample_count = 30)]
fn o16_colored_isotropic_collect(bencher: divan::Bencher) {
    run(bencher, &built_in("Spinel"), false, Estimator::APP_DEFAULT);
}

/// O17 (rest): Studio rig, biaxial stone, `Branching`.
///
/// The material is the built-in `"Tanzanite"`: orthorhombic, `BiaxialPositive`, with a
/// pleochroic three-set absorption, so every bounce solves the indicatrix (`wave_indices`,
/// `mode_poynting_dir`, `assigned_mode_e_field`). Carrying the solved E-field and energy direction
/// between bounces should cut this case's time; `studio_uniaxial` should not move.
#[divan::bench(sample_count = 30)]
fn o17_biaxial(bencher: divan::Bencher) {
    run(bencher, &built_in("Tanzanite"), false, Estimator::Branching);
}

/// O17 (rest): Studio rig, biaxial stone, exit collection (what the applications run).
///
/// The same tanzanite as `o17_biaxial`, under the estimator the applications run. The exit
/// leaves are traced through the same interface solves.
#[divan::bench(sample_count = 30)]
fn o17_biaxial_collect(bencher: divan::Bencher) {
    run(
        bencher,
        &built_in("Tanzanite"),
        false,
        Estimator::APP_DEFAULT,
    );
}

/// O17 (rest): HDR map, biaxial stone (next-event estimation: `Branching` under either default).
///
/// The same tanzanite as `o17_biaxial`, lit by the map. The solves per interface are the same
/// code; a fix should show here as in the Studio cases.
#[divan::bench(sample_count = 30)]
fn o17_biaxial_hdr(bencher: divan::Bencher) {
    run(
        bencher,
        &built_in("Tanzanite"),
        true,
        Estimator::APP_DEFAULT,
    );
}

/// LA-5: Studio rig, uniaxial ruby at a bounce cap of 24, `Branching`.
///
/// The built-in `"Ruby"` is trigonal and `UniaxialNegative`, so every internal bounce calls
/// `uniaxial_fresnel::internal_solve` (`refraction::uniaxial_internal`) and so `solve2`, the
/// 2x2 complex solve of the two reflected crystal modes. The cap of 24 (the baseline's is 12)
/// lets paths that stay in the stone run more boundary events, where the solve dominates. The
/// solve itself is `pub(crate)`, so this is the nearest case through a frame; `studio_uniaxial`
/// is the control at the baseline cap.
#[divan::bench(sample_count = 30)]
fn la5_uniaxial_boundary(bencher: divan::Bencher) {
    run_capped(
        bencher,
        &GemMaterial::ruby(),
        false,
        Estimator::Branching,
        LONG_PATH_BOUNCES,
    );
}

/// LA-5: Studio rig, uniaxial zircon at a bounce cap of 24, `Branching`.
///
/// The built-in `"Zircon"` is tetragonal, `UniaxialPositive`, with an index near 1.9 (a critical
/// angle near 31 degrees, so paths reflect inside for many bounces) and only weak absorption
/// lines, so little light is lost to absorption before the cap. More boundary solves per sample
/// than `la5_uniaxial_boundary`; the same fix should cut this case's time most.
#[divan::bench(sample_count = 30)]
fn la5_uniaxial_boundary_zircon(bencher: divan::Bencher) {
    run_capped(
        bencher,
        &built_in("Zircon"),
        false,
        Estimator::Branching,
        LONG_PATH_BOUNCES,
    );
}

/// LA-6 (rest) and the CPU side of LI-3: Studio rig, zoned sapphire, `Branching`.
///
/// The material is `zoned_sapphire` (a built-in sapphire host with three zones, installed with
/// `with_zoning`). A zoned stone builds a `ZonedCache` per sample (a heap `Vec` of tensors and
/// an `Arc` clone of the shared kernels) and on every interior segment evaluates the per-zone
/// alphas and the zone lengths (`zoned::segment_optical_depths`). Borrowing the kernels and
/// fixed arrays should cut this case's time; `la6_sapphire_plain` is the control. The GPU side of
/// LI-3 (the zone band evaluation in the shader) is not reached by a CPU bench.
#[divan::bench(sample_count = 30)]
fn la6_zoned_sapphire(bencher: divan::Bencher) {
    run(bencher, &zoned_sapphire(), false, Estimator::Branching);
}

/// LA-6 (rest): Studio rig, zoned sapphire, exit collection (what the applications run).
///
/// The same stone as `la6_zoned_sapphire`, under the estimator the applications run.
#[divan::bench(sample_count = 30)]
fn la6_zoned_sapphire_collect(bencher: divan::Bencher) {
    run(bencher, &zoned_sapphire(), false, Estimator::APP_DEFAULT);
}

/// LA-6 (rest): HDR map, zoned sapphire (next-event estimation: `Branching` under either
/// default).
///
/// The same stone as `la6_zoned_sapphire`, with the map's lighting.
#[divan::bench(sample_count = 30)]
fn la6_zoned_sapphire_hdr(bencher: divan::Bencher) {
    run(bencher, &zoned_sapphire(), true, Estimator::APP_DEFAULT);
}

/// LA-6 (rest): zoned sapphire at a bounce cap of 1, `Branching`.
///
/// Paths end after the first interior bounce, so the per-sample set-up (the `ZonedCache`, its
/// heap `Vec` and the atomic reference-count steps on the shared kernels) is most of the time.
/// Compare with `la6_sapphire_plain_setup`; a fix should cut the difference.
#[divan::bench(sample_count = 30)]
fn la6_zoned_sapphire_setup(bencher: divan::Bencher) {
    run_capped(
        bencher,
        &zoned_sapphire(),
        false,
        Estimator::Branching,
        SHORT_PATH_BOUNCES,
    );
}

/// LA-6 (rest), the control: Studio rig, the same sapphire host without zones, `Branching`.
///
/// Homogeneous Beer-Lambert absorption on the same host and walk. The zoned cases minus this one
/// is the cost of the zones; a fix of LA-6 should not move this case.
#[divan::bench(sample_count = 30)]
fn la6_sapphire_plain(bencher: divan::Bencher) {
    run(
        bencher,
        &GemMaterial::sapphire(),
        false,
        Estimator::Branching,
    );
}

/// LA-6 (rest), the control of the set-up case: the plain sapphire at a bounce cap of 1.
#[divan::bench(sample_count = 30)]
fn la6_sapphire_plain_setup(bencher: divan::Bencher) {
    run_capped(
        bencher,
        &GemMaterial::sapphire(),
        false,
        Estimator::Branching,
        SHORT_PATH_BOUNCES,
    );
}

/// LB-12 (rest): Studio rig, precious opal with its Harlequin play-of-color structure.
///
/// The material is `precious_opal`: the built-in `"Precious Opal (White)"` with its species
/// haze and the default structure (`StructureSpec::default_for`), so the stone scatters
/// through `maybe_scatter_oriented_bragg` (delta tracking: one `domain_at` of 27 cells per
/// tentative collision, `kappa` eight times per active cell, the majorant at the profile's own
/// upper bound). `lb12_hazy` is the control. The application default is the estimator here.
#[divan::bench(sample_count = 30)]
fn lb12_opal(bencher: divan::Bencher) {
    run(
        bencher,
        &precious_opal(StructurePattern::Harlequin),
        false,
        Estimator::APP_DEFAULT,
    );
}

/// LB-12 (rest): HDR map, precious opal with its Harlequin structure.
///
/// The same stone as `lb12_opal`. A structure turns direct light at a scatter off, so the map's
/// lighting changes only the exit and escape lookups; the delta tracking is the same.
#[divan::bench(sample_count = 30)]
fn lb12_opal_hdr(bencher: divan::Bencher) {
    run(
        bencher,
        &precious_opal(StructurePattern::Harlequin),
        true,
        Estimator::APP_DEFAULT,
    );
}

/// LB-12 (rest): Studio rig, precious opal with the Pinfire structure.
///
/// The same stone as `lb12_opal` with the smallest cells (0.05 model units), where the review
/// counts 18 to 55 `domain_at` calls per segment. This is the worst case of the item: a fix
/// should show here first.
#[divan::bench(sample_count = 30)]
fn lb12_opal_pinfire(bencher: divan::Bencher) {
    run(
        bencher,
        &precious_opal(StructurePattern::Pinfire),
        false,
        Estimator::APP_DEFAULT,
    );
}

/// LB-12 (rest), the control: Studio rig, the opal host with plain haze and no structure.
///
/// The material is `hazy_opal`: the same host and haze as `lb12_opal`, set with
/// `with_scattering` (through `with_recommended_scattering`), so `maybe_scatter_or_extinguish`
/// runs the Henyey-Greenstein haze and no delta tracking. The opal cases minus this one is the
/// cost of the structure; a fix of LB-12 should not move this case.
#[divan::bench(sample_count = 30)]
fn lb12_hazy(bencher: divan::Bencher) {
    run(bencher, &hazy_opal(), false, Estimator::APP_DEFAULT);
}

/// LB-12 (rest), the control: HDR map, the opal host with plain haze and no structure.
///
/// The same stone as `lb12_hazy`. With the map, a plain-haze scatter may take a direct-light
/// sample, which the structure cases leave out.
#[divan::bench(sample_count = 30)]
fn lb12_hazy_hdr(bencher: divan::Bencher) {
    run(bencher, &hazy_opal(), true, Estimator::APP_DEFAULT);
}
