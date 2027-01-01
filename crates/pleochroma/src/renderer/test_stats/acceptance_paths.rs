//! Operational acceptance through the real frame entry points.

use std::io::{self, Write};

use glam::{DVec3, Vec3};

use crate::{
    color::cie1931::CIE_1931_TABLE,
    geometry::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, build_plane_soa, pixel_rotations, sample_draws,
            transport::PreparedMaterial,
        },
    },
    renderer::{
        cpu_frame::{trace_pixels_interleaved_surface, trace_pixels_interleaved_surface_cached},
        env_map::EnvironmentMap,
        frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame},
    },
};

const SAMPLE_OFFSET: u32 = 7;
const SAMPLE_COUNT: u32 = 64;
const PIXELS: usize = 4;
const LIGHT_LEVELS: [f32; 3] = [0.0, 0.5, 1.0];
const CACHE_BYTES: usize = 64 * 1024;

struct GlassCube {
    camera: Camera,
    planes: [GpuFacetPlane; 6],
    material: GemMaterial,
    map: EnvironmentMap,
}

impl GlassCube {
    fn new() -> Self {
        Self::absorbing([0.0; 3])
    }

    /// The cube of glass with the absorption `rgb` (zero is lossless).
    fn absorbing(rgb: [f32; 3]) -> Self {
        Self {
            camera: Camera::new(0.0, std::f32::consts::FRAC_PI_2, 8.0, 24.0).expect("fixed camera"),
            planes: [
                Vec3::X,
                Vec3::NEG_X,
                Vec3::Y,
                Vec3::NEG_Y,
                Vec3::Z,
                Vec3::NEG_Z,
            ]
            .map(|normal| GpuFacetPlane::new(normal, -1.0)),
            material: GemMaterial::new_custom("acceptance glass", 1.6, 0.0, 0.0, rgb),
            map: EnvironmentMap::uniform(16, 8, [1.0; 3]),
        }
    }

    fn scene(&self, exposure: f32, size: u32, max_bounces: u32) -> FrameScene<'_> {
        FrameScene {
            camera: &self.camera,
            width: size,
            height: size,
            planes: &self.planes,
            facet_finishes: &[],
            material: &self.material,
            max_bounces,
            environment: EnvironmentSource::hdr_at(&self.map, exposure),
        }
    }
}

fn cpu_flux(rig: &GlassCube) -> [Vec<Vec3>; 3] {
    let arena = build_plane_soa(&rig.planes);
    LIGHT_LEVELS.map(|exposure| {
        trace_pixels_interleaved_surface(
            &rig.scene(exposure, 2, 8),
            StoneExtras::plain(),
            &arena,
            0,
            1,
            SAMPLE_OFFSET,
            SAMPLE_COUNT,
        )
        .expect("the fixture cube is a valid frame")
    })
}

fn flux_holds(light: &[Vec<Vec3>; 3]) -> bool {
    let [dark, half, full] = light;
    light
        .iter()
        .all(|frame| frame.len() == PIXELS && frame.iter().all(|pixel| pixel.is_finite()))
        && dark.iter().all(|pixel| pixel.abs().max_element() <= 1e-7)
        && full.iter().all(|pixel| pixel.y > 0.0)
        && half.iter().zip(full).all(|(&dim, &bright)| {
            (2.0 * dim - bright)
                .abs()
                .cmple(5e-6 * bright.abs() + Vec3::splat(1e-7))
                .all()
        })
}

fn assert_flux(label: &str, light: &[Vec<Vec3>; 3]) {
    writeln!(
        io::stdout().lock(),
        "{label} summed XYZ by exposure: {light:?}"
    )
    .expect("write fixture evidence");
    assert!(
        flux_holds(light),
        "{label}: black or half exposure violates the flux law"
    );
    for (level, pixel, fault) in [(0, 0, Vec3::splat(0.01)), (1, 1, 0.8 * light[1][1])] {
        let mut biased = light.clone();
        biased[level][pixel] = fault;
        let (reference, candidate) = (&biased, &biased);
        assert_eq!(reference, candidate);
        assert!(!flux_holds(reference), "{label}: shared fault passed");
        assert!(!flux_holds(candidate), "{label}: shared fault passed");
    }
}

fn miss_camera() -> Camera {
    let mut camera =
        Camera::new(0.0, std::f32::consts::FRAC_PI_2, 8.0, 24.0).expect("fixed camera");
    camera.origin.x = 64.0;
    camera
}

fn unit_white_spectrum(lambda: f64) -> f64 {
    // At RGB = (1, 1, 1) the neutral coefficient is each row sum of the documented
    // reconstruction matrix. There is no chromatic remainder.
    [
        (615.0, 45.0, 65.0, 0.782_837_66),
        (545.0, 45.0, 45.0, 0.494_589_5),
        (465.0, 40.0, 45.0, 1.187_813_848),
    ]
    .into_iter()
    .map(|(center, below, above, coefficient)| {
        let width = if lambda < center { below } else { above };
        let z = (lambda - center) / width;
        coefficient * (-0.5 * z * z).exp()
    })
    .sum()
}

fn reference_cmf(lambda: f64) -> DVec3 {
    let coordinate = (lambda - 380.0) / 5.0;
    let low = crate::cast::f64_to_usize(coordinate.floor()).min(CIE_1931_TABLE.len() - 2);
    let offset = coordinate - low as f64;
    let a = DVec3::from_array(CIE_1931_TABLE[low].map(f64::from));
    let b = DVec3::from_array(CIE_1931_TABLE[low + 1].map(f64::from));
    (1.0 - offset) * a + offset * b
}

fn miss_xyz(pixel: u32) -> DVec3 {
    reference_xyz(pixel, SAMPLE_COUNT)
}

/// The XYZ sum of `count` unit-white samples of `pixel` from `SAMPLE_OFFSET`: what a miss pixel
/// (and a lossless furnace pixel) returns.
fn reference_xyz(pixel: u32, count: u32) -> DVec3 {
    let rotation = pixel_rotations(pixel);
    let mut xyz = DVec3::ZERO;
    for sample in SAMPLE_OFFSET..SAMPLE_OFFSET + count {
        let hero = f64::from(sample_draws(pixel, sample, &rotation).hero_rand);
        for channel in 0..8 {
            let lambda = 380.0
                + 400.0_f64
                    .mul_add(hero, 50.0 * f64::from(channel))
                    .rem_euclid(400.0);
            xyz += reference_cmf(lambda) * unit_white_spectrum(lambda);
        }
    }
    let y_integral = 5.0
        * CIE_1931_TABLE
            .iter()
            .map(|row| f64::from(row[1]))
            .sum::<f64>();
    // The 50.0 is the miss path's own per-sample scale; it is per sample, not per frame.
    xyz * (50.0 / y_integral)
}

fn assert_unit_miss(label: &str, values: &[Vec3]) {
    let expected: [DVec3; PIXELS] =
        std::array::from_fn(|pixel| miss_xyz(u32::try_from(pixel).expect("four pixels")));
    let agrees = |actual: &[Vec3]| {
        actual.len() == PIXELS
            && actual.iter().zip(expected).all(|(got, want)| {
                let tolerance = 5e-5 * want.abs() + DVec3::splat(1e-6);
                (got.as_dvec3() - want).abs().cmple(tolerance).all()
            })
    };
    writeln!(
        io::stdout().lock(),
        "{label} unit HDR miss: expected {expected:?}, observed {values:?}"
    )
    .expect("write fixture evidence");
    assert!(agrees(values));
    let biased: Vec<_> = values.iter().map(|&xyz| 0.9 * xyz).collect();
    let (reference, candidate) = (&biased, &biased);
    assert_eq!(reference, candidate);
    assert!(!agrees(reference));
    assert!(!agrees(candidate));
}

/// Bounce budget of the furnace.
const FURNACE_BOUNCES: u32 = 16;
/// Samples per pixel of the furnace rows.
const FURNACE_SAMPLES: u32 = 32_768;
/// Standard deviations of the sample noise the furnace bound allows.
const FURNACE_SIGMAS: f64 = 4.0;

/// The relative bound of the furnace per XYZ channel, derived for the four pixels' sum and held
/// by each pixel as well.
///
/// The environment is uniform white and the wavelengths of every sample are those of the
/// reference (the same draws), so only transport can move a value from the reference. Two terms:
///
/// 1. Bounce truncation. The cube is lossless glass of index 1.6. A ray entering a face meets the
///    side faces beyond the critical angle (asin(1/1.6) = 38.7 degrees; the refracted angle never
///    exceeds it, so the side faces always see more than 51 degrees): total reflection, no loss. It
///    leaves through the top or bottom face, reflecting back with the Fresnel reflectance of the
///    inner side, at most 0.2 for the steep rays the four central pixels see (0.053 at normal
///    incidence). Every such return costs at least two of the 16 bounces, so the energy still
///    inside after 16 bounces is below 0.2^8 = 2.6e-6, taken as 1e-5.
/// 2. Sample noise, the dominant term. A sample is a value in `[0, 1]` times the unit white per
///    wavelength on the uncached and GPU paths (a lossless path returns at most the environment),
///    and `kept + traced / p` on the cached path, where the dropped weight `r` of a position is
///    traced with probability `p = min(1, 8 r)` and a traced path is uncovered with probability at
///    most `r`: its variance is at most `r / p <= 1/8` for `8 r <= 1` and `r (1 - r) <= 1/4`
///    above (`kept` is constant given the position). So the relative standard deviation of one
///    sample is at most 1/2 on every path; a channel is a convex combination of the eight comb
///    wavelengths, whose standard deviation is at most the largest of theirs. The sum of
///    `4 * FURNACE_SAMPLES` samples then has a relative standard deviation of at most
///    `0.5 / sqrt(4 * 32768)` = 0.14 percent, and four of them are 0.55 percent.
///
/// The bound is 1e-5 + 4 sigma = 0.56 percent, so a 10 percent loss fails it by a factor 17.
/// One pixel holds the same bound: 2 sigma of the worst case above for its own samples.
fn furnace_bound() -> f64 {
    const TRUNCATION: f64 = 1e-5;
    TRUNCATION + FURNACE_SIGMAS * 0.5 / (PIXELS as f64 * f64::from(FURNACE_SAMPLES)).sqrt()
}

/// The reference sum of each furnace pixel.
fn furnace_reference() -> [DVec3; PIXELS] {
    std::array::from_fn(|pixel| {
        reference_xyz(u32::try_from(pixel).expect("four pixels"), FURNACE_SAMPLES)
    })
}

fn within_furnace_bound(got: DVec3, want: DVec3) -> bool {
    (got - want).abs().cmple(furnace_bound() * want.abs()).all()
}

/// The pixels that are not finite or break their own bound against the reference.
fn furnace_violations(values: &[Vec3]) -> Vec<usize> {
    values
        .iter()
        .zip(furnace_reference())
        .enumerate()
        .filter(|&(_, (value, want))| {
            !(value.is_finite() && within_furnace_bound(value.as_dvec3(), want))
        })
        .map(|(pixel, _)| pixel)
        .collect()
}

/// The total flux of the four pixels against the reference's.
fn furnace_flux_holds(values: &[Vec3]) -> bool {
    let want: DVec3 = furnace_reference().into_iter().sum();
    let got: DVec3 = values.iter().map(|value| value.as_dvec3()).sum();
    within_furnace_bound(got, want)
}

fn furnace_holds(values: &[Vec3]) -> bool {
    values.len() == PIXELS && furnace_violations(values).is_empty() && furnace_flux_holds(values)
}

/// Which pixels of the 2 x 2 furnace frame see the cube, from geometry alone: some sample ray of
/// the reference draws meets the box from -1 to 1.
fn covered_pixels(rig: &GlassCube) -> [bool; PIXELS] {
    std::array::from_fn(|pixel| {
        let pixel = u32::try_from(pixel).expect("four pixels");
        let rotation = pixel_rotations(pixel);
        (SAMPLE_OFFSET..SAMPLE_OFFSET + FURNACE_SAMPLES).any(|sample| {
            let draws = sample_draws(pixel, sample, &rotation);
            let ray = rig.camera.generate_ray(
                (pixel % 2) as f32,
                (pixel / 2) as f32,
                2.0,
                2.0,
                draws.jitter_x,
                draws.jitter_y,
            );
            let low = (Vec3::NEG_ONE - ray.origin) / ray.dir;
            let high = (Vec3::ONE - ray.origin) / ray.dir;
            let enter = low.min(high).max_element();
            let leave = low.max(high).min_element();
            enter <= leave && leave > 0.0
        })
    })
}

/// A lossless glass cube in a uniform white panorama is a white furnace: what leaves it
/// equals what the environment sends, within [`furnace_bound`], pixel by pixel and in total. The
/// check also rejects a 10 percent loss applied to the result, and flux moved from one pixel to
/// another, which the total alone passes.
fn assert_furnace(label: &str, values: &[Vec3]) {
    writeln!(
        io::stdout().lock(),
        "{label} furnace summed XYZ: {values:?}"
    )
    .expect("write fixture evidence");
    assert_eq!(values.len(), PIXELS, "{label}: the pixel count");
    assert_eq!(
        furnace_violations(values),
        [] as [usize; 0],
        "{label}: pixels of the lossless cube do not return the environment"
    );
    assert!(
        furnace_holds(values),
        "{label}: the lossless cube does not return the environment"
    );
    let moved = (0.1 * furnace_reference()[0]).as_vec3();
    let mut shifted = values.to_vec();
    shifted[0] -= moved;
    shifted[1] += moved;
    assert!(
        furnace_flux_holds(&shifted),
        "{label}: the total is unchanged by the shift"
    );
    assert_eq!(
        furnace_violations(&shifted),
        [0, 1],
        "{label}: flux moved between two pixels"
    );
    let lossy: Vec<Vec3> = values.iter().map(|&xyz| 0.9 * xyz).collect();
    assert!(
        !furnace_holds(&lossy),
        "{label}: a 10 percent loss passed the furnace"
    );
}

/// Fault injection: the same furnace with an absorbing glass (a real energy loss inside the
/// stone, not a scaling of the result) must fail the check. One scene serves every renderer path,
/// the shader paths included, so no hook inside a renderer is needed; the loss is a property of
/// the material that every path must honor.
fn assert_furnace_catches_loss(label: &str, values: &[Vec3]) {
    writeln!(
        io::stdout().lock(),
        "{label} lossy furnace summed XYZ: {values:?}"
    )
    .expect("write fixture evidence");
    assert!(
        !furnace_holds(values),
        "{label}: an absorbing cube passed the furnace"
    );
}

fn cache_work_holds(builds: usize, tiles: usize, bytes: usize) -> bool {
    builds == 1 && tiles == 1 && (1..=CACHE_BYTES).contains(&bytes)
}

fn assert_cpu_cache_miss(rig: &GlassCube) {
    let camera = miss_camera();
    let scene = FrameScene {
        camera: &camera,
        ..rig.scene(1.0, 2, 8)
    };
    let extras = StoneExtras::plain();
    let arena = build_plane_soa(&rig.planes);
    let cache = PathCacheFrame::new(&scene, &arena, extras, CacheOptions::default())
        .expect("cache admitted for a valid cube outside the view");
    let shader = cache
        .current_shader(
            &scene,
            &arena,
            extras,
            &PreparedMaterial::new(scene.material),
        )
        .expect("the cache serves its own scene");
    assert!(
        cache
            .shade_sample(&shader, (1, 1), SAMPLE_OFFSET, &pixel_rotations(3))
            .is_none()
    );
    let uncached =
        trace_pixels_interleaved_surface(&scene, extras, &arena, 0, 1, SAMPLE_OFFSET, SAMPLE_COUNT)
            .expect("the fixture cube is a valid frame");
    let cached = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &arena,
        PixelPartition {
            first_pixel: 0,
            stride: 1,
        },
        SampleRange::new(SAMPLE_OFFSET, SAMPLE_COUNT),
        Some(&cache),
    )
    .expect("the fixture cube is a valid frame");
    assert_unit_miss("uncached CPU", &uncached);
    assert_unit_miss("cached CPU", &cached);
}

#[test]
fn cache_relighting_rejects_shared_bias() {
    let rig = GlassCube::new();
    let source = rig.scene(1.0, 2, 8);
    let arena = build_plane_soa(&rig.planes);
    let extras = StoneExtras::plain();
    let options = CacheOptions {
        settings: BuildSettings {
            k0: 4,
            k_max: 4,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let cache = PathCacheFrame::new(&source, &arena, extras, options).expect("cacheable glass");
    let partition = PixelPartition {
        first_pixel: 0,
        stride: 1,
    };
    let samples = SampleRange::new(SAMPLE_OFFSET, SAMPLE_COUNT);
    assert_eq!(cache.builds(), 0, "phase A starts cold");
    let render = |exposure| {
        trace_pixels_interleaved_surface_cached(
            &rig.scene(exposure, 2, 8),
            extras,
            &arena,
            partition,
            samples,
            Some(&cache),
        )
        .expect("the fixture cube is a valid frame")
    };
    let full = render(1.0);
    let bytes = cache.built_bytes();
    assert!(cache_work_holds(cache.builds(), cache.built_tiles(), bytes));
    let shader = cache
        .current_shader(
            &source,
            &arena,
            extras,
            &PreparedMaterial::new(source.material),
        )
        .expect("the cache serves its own scene");
    assert!(
        cache
            .shade_sample(&shader, (1, 1), SAMPLE_OFFSET, &pixel_rotations(3))
            .is_some(),
        "the covered stone pixel has cached paths"
    );
    let cached = [render(0.0), render(0.5), full];
    assert!(cache_work_holds(
        cache.builds(),
        cache.built_tiles(),
        cache.built_bytes()
    ));
    assert_eq!(
        cache.built_bytes(),
        bytes,
        "relighting reuses the recorded geometry"
    );
    let traced = cpu_flux(&rig);
    assert_flux("uncached CPU", &traced);
    assert_flux("cached CPU", &cached);
    assert_ne!(
        cached[2], traced[2],
        "the cached sums use different quadrature positions"
    );
    assert_ne!(
        cached[1], traced[1],
        "the relit sums also use cached quadrature positions"
    );
    writeln!(
        io::stdout().lock(),
        "cache builds={}, tiles={}, bytes={bytes}",
        cache.builds(),
        cache.built_tiles()
    )
    .expect("write fixture evidence");
    let (reference, candidate) = ((2, 1, bytes), (2, 1, bytes));
    assert_eq!(reference, candidate);
    assert!(!cache_work_holds(reference.0, reference.1, reference.2));
    assert!(!cache_work_holds(candidate.0, candidate.1, candidate.2));
    assert_cpu_cache_miss(&rig);
}

/// The furnace through `rig` on the uncached CPU renderer.
fn furnace_uncached(rig: &GlassCube) -> Vec<Vec3> {
    trace_pixels_interleaved_surface(
        &rig.scene(1.0, 2, FURNACE_BOUNCES),
        StoneExtras::plain(),
        &build_plane_soa(&rig.planes),
        0,
        1,
        SAMPLE_OFFSET,
        FURNACE_SAMPLES,
    )
    .expect("the fixture cube is a valid frame")
}

/// The furnace through `rig` on the cached CPU renderer, residual completion included: the pass
/// shades a pixel from its records and traces the dropped energy of a sample with probability
/// `min(1, 8 r)`, divided by that probability (`SampleParts::total`), so in expectation the cached
/// pass returns the full energy. Returns the sums and the cache, whose use the caller checks.
fn furnace_cached(rig: &GlassCube) -> (Vec<Vec3>, usize) {
    let scene = rig.scene(1.0, 2, FURNACE_BOUNCES);
    let arena = build_plane_soa(&rig.planes);
    let extras = StoneExtras::plain();
    let cache = PathCacheFrame::new(&scene, &arena, extras, CacheOptions::default())
        .expect("cache admitted for the furnace cube");
    let sums = trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &arena,
        PixelPartition {
            first_pixel: 0,
            stride: 1,
        },
        SampleRange::new(SAMPLE_OFFSET, FURNACE_SAMPLES),
        Some(&cache),
    )
    .expect("the fixture cube is a valid frame");
    (sums, cache.builds())
}

/// The CPU renderers return the environment through a lossless cube, the cached one with its
/// residual completion (see [`furnace_cached`]), within the derived [`furnace_bound`]; and an
/// absorbing cube, a real loss inside the stone, fails the same check on both.
///
/// Fails when the bound is held by the four pixels'
/// sum only, which passes flux moved between two covered pixels.
#[test]
fn furnace_through_a_lossless_cube_returns_the_environment() {
    let rig = GlassCube::new();
    assert_eq!(
        covered_pixels(&rig),
        [true; PIXELS],
        "every pixel sees the cube"
    );
    let through = furnace_uncached(&rig);
    assert_furnace("uncached CPU", &through);
    let (cached, builds) = furnace_cached(&rig);
    assert_eq!(builds, 1, "the cached row built and used its cache");
    assert_furnace("cached CPU", &cached);
    // The premise: the cube is in the way of at least one pixel (a miss differs bit for bit).
    let camera = miss_camera();
    let miss = FrameScene {
        camera: &camera,
        ..rig.scene(1.0, 2, FURNACE_BOUNCES)
    };
    let around = trace_pixels_interleaved_surface(
        &miss,
        StoneExtras::plain(),
        &build_plane_soa(&rig.planes),
        0,
        1,
        SAMPLE_OFFSET,
        FURNACE_SAMPLES,
    )
    .expect("the fixture cube is a valid frame");
    assert_ne!(through, around, "the furnace must go through the stone");

    let lossy = GlassCube::absorbing([0.5; 3]);
    assert_furnace_catches_loss("uncached CPU", &furnace_uncached(&lossy));
    assert_furnace_catches_loss("cached CPU", &furnace_cached(&lossy).0);
}

#[cfg(all(feature = "gpu-self-test", not(target_arch = "wasm32")))]
#[test]
fn backend_flux_rejects_shared_bias() {
    use crate::{
        optics::raytracer::Estimator,
        renderer::gpu::frame::{GpuFrameRenderer, GpuPipelineKind, SortedSwitch},
    };

    let rig = GlassCube::new();
    assert_flux("CPU backend", &cpu_flux(&rig));
    let mut renderer = GpuFrameRenderer::new().expect("requires a real adapter");
    let adapter = renderer.context().adapter.get_info();
    writeln!(
        io::stdout().lock(),
        "source={} adapter={adapter:?}",
        crate::SOURCE_HASH
    )
    .expect("write fixture evidence");
    renderer.set_sorted(SortedSwitch::Off);
    renderer.set_stage_ends(Some(Vec::new()));
    renderer.set_estimator(Some(Estimator::Branching));
    for kind in [GpuPipelineKind::Megakernel, GpuPipelineKind::Wavefront] {
        renderer.set_pipeline_kind(kind);
        assert_eq!(
            renderer.pipeline_kind(),
            kind,
            "requested pipeline is required"
        );
        let before = renderer.chunks_dispatched();
        let light = LIGHT_LEVELS.map(|exposure| {
            let mut xyz = vec![Vec3::ZERO; PIXELS];
            renderer
                .accumulate(
                    &rig.scene(exposure, 2, 8),
                    SAMPLE_OFFSET,
                    SAMPLE_COUNT,
                    &mut xyz,
                )
                .expect("physical probe reached GPU dispatch and readback");
            xyz
        });
        let chunks = renderer.chunks_dispatched() - before;
        writeln!(io::stdout().lock(), "{kind:?} chunks={chunks}").expect("write fixture evidence");
        assert_eq!(
            chunks,
            LIGHT_LEVELS.len(),
            "{kind:?} must dispatch each exposure"
        );
        assert_flux(&format!("{kind:?} GPU backend"), &light);
        let furnace_of = |rig: &GlassCube, renderer: &mut GpuFrameRenderer| {
            let mut furnace = vec![Vec3::ZERO; PIXELS];
            renderer
                .accumulate(
                    &rig.scene(1.0, 2, FURNACE_BOUNCES),
                    SAMPLE_OFFSET,
                    FURNACE_SAMPLES,
                    &mut furnace,
                )
                .expect("the furnace reached GPU dispatch and readback");
            furnace
        };
        assert_furnace(
            &format!("{kind:?} GPU backend"),
            &furnace_of(&rig, &mut renderer),
        );
        assert_furnace_catches_loss(
            &format!("{kind:?} GPU backend"),
            &furnace_of(&GlassCube::absorbing([0.5; 3]), &mut renderer),
        );

        let camera = miss_camera();
        let miss = FrameScene {
            camera: &camera,
            ..rig.scene(1.0, 2, 8)
        };
        let mut xyz = vec![Vec3::ZERO; PIXELS];
        let before = renderer.chunks_dispatched();
        renderer
            .accumulate(&miss, SAMPLE_OFFSET, SAMPLE_COUNT, &mut xyz)
            .expect("unit miss reached GPU dispatch and readback");
        assert_eq!(
            renderer.chunks_dispatched() - before,
            1,
            "{kind:?} unit miss"
        );
        assert_unit_miss(&format!("{kind:?} GPU backend"), &xyz);
    }
}
