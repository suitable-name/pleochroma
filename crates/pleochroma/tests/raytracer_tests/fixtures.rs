//! Shared test fixtures for the girdle-finish and white-furnace tests.

use glam::{DVec3, Vec3};
use pleochroma::{
    color::cie1931::CIE_1931_Y_INTEGRAL_5NM,
    geometry::{GpuFacetPlane, ToolPrimitive, cuts::STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS},
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, FacetFinish, LightingPreset, Ray, TraceRay, cie_1931_cmf, hash_u32,
            pixel_rotations, sample_draws, trace_spectral_ray, unit_from_u32,
        },
    },
    renderer::env_map::rgb_to_spectral_radiance,
};

/// Whether this build runs on the platform the bit goldens are pinned on: x86_64 Linux with
/// glibc. Another toolchain or libm rounds a `powf` or `exp` a few ULP differently without any
/// physics change. The optimisation level cannot be detected with `cfg!`; the goldens hold for
/// the optimised test profile (`[profile.test.package.pleochroma]`).
pub const PINNED_PLATFORM: bool = cfg!(all(
    target_arch = "x86_64",
    target_os = "linux",
    target_env = "gnu"
));

/// Asserts a golden comparison on the pinned platform; elsewhere reports a skip and prints the
/// outcome, without the bit comparison (the caller asserts finiteness on every platform).
pub fn assert_golden(matches: bool, message: &str) {
    if PINNED_PLATFORM {
        assert!(matches, "{message}");
    } else {
        pleochroma_vault::test_designs::report_skip(&format!(
            "{}: the pictures are pinned on x86_64 Linux with glibc (matches: {matches})",
            std::thread::current().name().unwrap_or("a golden")
        ));
        println!("{message}");
    }
}

/// The running mean of XYZ samples, summed in `f64`.
///
/// An `f32` sum of a million samples of about 2.5 has a step of 0.25, a tenth of a sample, and
/// the rounding of each add leaves a bias of some percent of that step. In `f64` the step is
/// below 1e-9 for every run of these tests.
#[derive(Clone, Copy, Default)]
pub struct XyzMean {
    sum: DVec3,
    count: u32,
}

impl XyzMean {
    /// Adds one sample.
    pub fn add(&mut self, sample: Vec3) {
        self.sum += sample.as_dvec3();
        self.count += 1;
    }

    /// Samples added.
    pub const fn count(&self) -> u32 {
        self.count
    }

    /// The mean of the samples; NaN when none was added.
    pub fn mean(&self) -> Vec3 {
        (self.sum / f64::from(self.count)).as_vec3()
    }
}

/// Mean XYZ of `material` through one fixed `ray` under `preset`'s studio light, over `samples`
/// spectral samples.
///
/// The seed of sample `i` is `hash_u32(seed_salt ^ hash_u32(i ^ 0x9E37_79B9))` and the hero
/// random its hash; callers compare two lights with one `seed_salt`, so both draw the same seeds.
pub fn fixed_ray_mean_xyz(
    material: &GemMaterial,
    planes: &[GpuFacetPlane],
    ray: Ray,
    preset: LightingPreset,
    samples: u32,
    seed_salt: u32,
) -> Vec3 {
    let mut mean = XyzMean::default();
    for i in 0..samples {
        let seed = hash_u32(seed_salt ^ hash_u32(i ^ 0x9E37_79B9));
        mean.add(trace_spectral_ray(
            TraceRay {
                initial_ray: ray,
                max_bounces: 12,
                environment: preset.studio(1.0, 0.85, 0.95),
                rng_seed: seed,
                hero_rand: pleochroma::optics::raytracer::unit_from_u32(hash_u32(seed)),
            },
            planes,
            material,
            None,
        ));
    }
    mean.mean()
}

/// Pixels per side of the square furnace grid.
pub const FURNACE_GRID: usize = 12;

/// Builds a `facet_finishes` slice sized to `planes.len()`, `Polished` everywhere except
/// the girdle band (`STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS`), which is `Frosted`.
pub fn bruted_girdle_finishes(num_planes: usize) -> Vec<FacetFinish> {
    let mut finishes = vec![FacetFinish::Polished; num_planes];
    for i in STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS {
        finishes[i] = FacetFinish::Frosted;
    }
    finishes
}

/// Mean XYZ over the square `FURNACE_GRID`-sided furnace camera grid with
/// `samples_per_pixel` samples per pixel, plus the sample count.
///
/// `seed_salt` is combined by `^` into the per-sample seed hash; `trace(ray, seed,
/// hero_rand)` traces one sample.
pub fn furnace_mean_xyz(
    samples_per_pixel: u32,
    seed_salt: u32,
    mut trace: impl FnMut(Ray, u32, f32) -> Vec3,
) -> (Vec3, u32) {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let grid = FURNACE_GRID;
    let mut mean = XyzMean::default();
    for iy in 0..grid {
        for ix in 0..grid {
            let ray = camera.generate_ray(ix as f32, iy as f32, grid as f32, grid as f32, 0.5, 0.5);
            for s in 0..samples_per_pixel {
                let pixel_id = u32::try_from(iy * grid + ix).expect("a pixel id fits in u32");
                let seed = hash_u32(pixel_id ^ hash_u32(s ^ seed_salt));
                mean.add(trace(
                    ray,
                    seed,
                    pleochroma::optics::raytracer::unit_from_u32(hash_u32(seed)),
                ));
            }
        }
    }
    (mean.mean(), mean.count())
}

/// The `x` with `hash_u32(x) == target`: the hash is a bijection, undone step by step.
fn hash_preimage(target: u32) -> u32 {
    fn inverse(a: u32) -> u32 {
        let mut inv = a;
        for _ in 0..5 {
            inv = inv.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(inv)));
        }
        inv
    }
    let mut x = target;
    x ^= x >> 16;
    x = x.wrapping_mul(inverse(0xc2b2_ae35));
    x ^= x >> 13;
    x ^= x >> 26;
    x.wrapping_mul(inverse(0x85eb_ca6b))
}

/// The furnace helper hands its trace
/// `unit_from_u32` of the seed hash, so a sample whose hash is the largest `u32` gets a draw
/// below `1.0` (the bare quotient gives exactly `1.0`).
#[test]
fn the_shared_test_draw_is_below_one_for_the_largest_hash() {
    // `seed = hash(pixel_id ^ hash(s ^ salt))` for pixel 0, sample 0, is `hash(hash(salt))`.
    let seed = hash_preimage(u32::MAX);
    assert_eq!(hash_u32(seed), u32::MAX, "the preimage inverts the hash");
    let salt = hash_preimage(hash_preimage(seed));
    let mut captured = None;
    let _ = furnace_mean_xyz(1, salt, |_, s, hero| {
        if s == seed {
            captured = Some(hero);
        }
        Vec3::ZERO
    });
    let draw = captured.expect("the first furnace sample has the chosen seed");
    assert!(draw < 1.0, "the largest hash gave {draw}");
    assert_eq!(
        draw.to_bits(),
        pleochroma::optics::raytracer::unit_from_u32(hash_u32(seed)).to_bits()
    );
}

/// The largest deviation of the cyclic gaps between the sorted `values` from `1 / values.len()`.
fn largest_stratum_gap_error(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    let ideal = 1.0 / values.len() as f32;
    let wrap = values[0] + 1.0 - values[values.len() - 1];
    values
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .chain([wrap])
        .map(|gap| (gap - ideal).abs())
        .fold(0.0, f32::max)
}

/// The stratified furnace hero fills every one of 125 strata once per pixel (so the base-5
/// sequence is the production one), the hashed hero does not, the stratified draw is
/// production's `sample_draws` under the pixel's rotation, and two salts rotate differently.
#[test]
fn a_stratified_furnace_hero_fills_every_stratum_once() {
    const PIXEL: u32 = 17;
    const SALT: u32 = 0xD15D_A1A1;
    let draws = |mode: FurnaceHero, salt: u32| -> Vec<f32> {
        (0..125)
            .map(|s| furnace_hero(mode, PIXEL, s, hash_u32(PIXEL ^ hash_u32(s ^ salt)), salt))
            .collect()
    };
    let stratified = draws(FurnaceHero::Stratified, SALT);
    assert!(
        largest_stratum_gap_error(stratified.clone()) < 1e-4,
        "a stratified hero leaves a stratum empty"
    );
    assert!(
        largest_stratum_gap_error(draws(FurnaceHero::Hashed, SALT)) > 1e-3,
        "a hashed hero must not pass the stratum check"
    );
    let rotations = pleochroma::optics::raytracer::pixel_rotations(PIXEL ^ hash_u32(SALT));
    for (s, draw) in (0..125u32).zip(&stratified) {
        let production = pleochroma::optics::raytracer::sample_draws(PIXEL, s, &rotations);
        assert_eq!(
            draw.to_bits(),
            production.hero_rand.to_bits(),
            "sample {s} differs from production's draw"
        );
    }
    let other = draws(FurnaceHero::Stratified, SALT ^ 0x0001_0000);
    assert!(
        stratified
            .iter()
            .zip(&other)
            .any(|(a, b)| a.to_bits() != b.to_bits()),
        "two salts must rotate the strata differently"
    );
}

/// The table groove of the concave furnace fixture: a [`ToolPrimitive::cylinder`] along X
/// whose axis is 0.12 above the table plane (y = 0.32), radius 0.3, removing a 0.18-deep,
/// about 0.55-wide channel across the table.
pub fn concave_groove_tools() -> [ToolPrimitive; 1] {
    [ToolPrimitive::cylinder(
        Vec3::new(0.0, 0.32 + 0.12, 0.0),
        Vec3::X,
        0.3,
        2.0,
    )]
}

/// The furnace camera's samples, restricted to the pixels whose primary ray enters the stone.
pub struct FurnaceRun {
    /// Mean XYZ over the samples of the stone pixels.
    pub mean: Vec3,
    /// Samples averaged: stone pixels times samples per pixel.
    pub samples: u32,
    /// Pixels whose primary ray enters the stone.
    pub stone_pixels: u32,
    /// Of those, the pixels whose primary ray enters through a girdle facet.
    pub girdle_pixels: u32,
}

/// Fewest stone pixels of the 12 x 12 furnace grid a run must reach. The camera looks from 16
/// degrees above the horizon, so a good share of the grid passes the stone; this floor is
/// well below that share.
pub const MIN_STONE_PIXELS: u32 = 40;

/// Fewest girdle-entry pixels a frosted-girdle run must reach for its mean to say anything
/// about the girdle.
pub const MIN_GIRDLE_PIXELS: u32 = 3;

/// Mean XYZ over the samples of the furnace-grid pixels whose primary ray enters the stone.
/// The furnace tests gate on this run's stone-pixel count, so a run that misses the
/// stone cannot pass on the environment alone.
///
/// A ray that misses returns the environment exactly and dilutes any energy error of the
/// stone, so those pixels are left out. `entry(ray)` gives the facet index of the primary
/// ray's entry, or `None` for a miss; the number of stone pixels and of girdle-entry pixels
/// (`STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS`) is returned with the mean. `seed_salt` and
/// `trace` are as in [`furnace_mean_xyz`], and the per-sample seeds are the same.
pub fn furnace_stone_run(
    samples_per_pixel: u32,
    seed_salt: u32,
    entry: impl Fn(Ray) -> Option<usize>,
    trace: impl FnMut(Ray, u32, f32) -> Vec3,
) -> FurnaceRun {
    furnace_stone_run_with_hero(
        samples_per_pixel,
        seed_salt,
        FurnaceHero::Hashed,
        entry,
        trace,
    )
}

/// How a furnace run draws the hero wavelength of a sample.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FurnaceHero {
    /// `unit_from_u32(hash_u32(seed))`: independent draws, as every anchor used so far.
    Hashed,
    /// Stratified as in production: the base-5 radical inverse of the sample index, rotated per
    /// pixel (the rotation also depends on the salt, so that seeds differ).
    Stratified,
}

/// The hero draw of sample `s` of pixel `pixel_id` whose trace seed is `seed`.
///
/// The stratified mode is production's own draw (`sample_draws`) with the pixel's rotation taken
/// from `pixel_rotations` of the pixel id mixed with the salt.
pub fn furnace_hero(mode: FurnaceHero, pixel_id: u32, s: u32, seed: u32, seed_salt: u32) -> f32 {
    match mode {
        FurnaceHero::Hashed => unit_from_u32(hash_u32(seed)),
        FurnaceHero::Stratified => {
            let rotations = pixel_rotations(pixel_id ^ hash_u32(seed_salt));
            sample_draws(pixel_id, s, &rotations).hero_rand
        }
    }
}

/// [`furnace_stone_run`] with the hero drawn as `hero` says.
pub fn furnace_stone_run_with_hero(
    samples_per_pixel: u32,
    seed_salt: u32,
    hero: FurnaceHero,
    entry: impl Fn(Ray) -> Option<usize>,
    mut trace: impl FnMut(Ray, u32, f32) -> Vec3,
) -> FurnaceRun {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let grid = FURNACE_GRID;
    let mut mean = XyzMean::default();
    let mut stone_pixels = 0u32;
    let mut girdle_pixels = 0u32;
    for iy in 0..grid {
        for ix in 0..grid {
            let ray = camera.generate_ray(ix as f32, iy as f32, grid as f32, grid as f32, 0.5, 0.5);
            let Some(facet) = entry(ray) else {
                continue;
            };
            stone_pixels += 1;
            if STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS.contains(&facet) {
                girdle_pixels += 1;
            }
            for s in 0..samples_per_pixel {
                let pixel_id = u32::try_from(iy * grid + ix).expect("a pixel id fits in u32");
                let seed = hash_u32(pixel_id ^ hash_u32(s ^ seed_salt));
                mean.add(trace(
                    ray,
                    seed,
                    furnace_hero(hero, pixel_id, s, seed, seed_salt),
                ));
            }
        }
    }
    assert!(
        stone_pixels >= MIN_STONE_PIXELS,
        "only {stone_pixels} of {} furnace pixels enter the stone: the furnace would not \
         exercise the stone",
        grid * grid
    );
    FurnaceRun {
        mean: mean.mean(),
        samples: mean.count(),
        stone_pixels,
        girdle_pixels,
    }
}

/// Analytic XYZ of a uniform environment of radiance `[l0; 3]`: the CMF-weighted spectral
/// reconstruction over 380..=780 nm, normalised by the CIE 1931 Y integral.
pub fn uniform_furnace_target(l0: f32) -> Vec3 {
    // 106.85546875 is exactly representable in f32 (219/256 above 106).
    assert_eq!(
        CIE_1931_Y_INTEGRAL_5NM.to_bits(),
        106.855_47_f32.to_bits(),
        "CIE_1931_Y_INTEGRAL_5NM drifted from the tabulated 106.85546875"
    );
    let mut target = Vec3::ZERO;
    for step in 0..=(780 - 380) {
        let lambda = 380.0f32 + step as f32;
        let spec = rgb_to_spectral_radiance([l0, l0, l0], lambda);
        target += cie_1931_cmf(lambda) * spec;
    }
    target / CIE_1931_Y_INTEGRAL_5NM
}

/// A stone energy error is not diluted by the rays that miss the stone. The stone
/// pixels read 0.98 of the environment and the miss pixels exactly 1.0 on the 144-pixel grid
/// (84 of them stone): the all-pixel mean is off by only 0.0117, inside a 0.02 tolerance,
/// while the stone-only error is the full 0.02 and fails the 0.010 tolerance. Fails when
/// `furnace_stone_run` averages over all pixels instead of the stone pixels.
#[test]
fn a_stone_energy_error_is_not_diluted() {
    let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let enters = |ray: Ray| pleochroma::optics::raytracer::intersect_polyhedron(ray, &planes);
    let reading = |ray: Ray| {
        if enters(ray).is_some() {
            Vec3::splat(0.98)
        } else {
            Vec3::splat(1.0)
        }
    };
    let (all_mean, all_count) = furnace_mean_xyz(1, 0, |ray, _, _| reading(ray));
    let run = furnace_stone_run(
        1,
        0,
        |ray| enters(ray).map(|hit| hit.facet_idx),
        |ray, _, _| reading(ray),
    );
    assert_eq!(all_count, 144, "the grid is 12 x 12");
    assert_eq!(run.stone_pixels, 84, "84 of the 144 pixels enter the stone");
    let all_error = (all_mean.x - 1.0).abs();
    let stone_error = (run.mean.x - 1.0).abs();
    assert!(
        (all_error - 0.0117).abs() < 5e-4 && all_error < 0.02,
        "the all-pixel error {all_error} is diluted to about 0.0117, inside a 0.02 tolerance"
    );
    assert!(
        (stone_error - 0.02).abs() < 1e-5
            && stone_error > crate::white_furnace_stone_anchors::EDGE_ROUNDING_TOLERANCE,
        "the stone-only error {stone_error} is the full 0.02, outside 0.010"
    );
}

/// A run whose sum passes 2^21 returns a constant sample bit for bit. An
/// `f32` sum rounds every add to a step of 0.25 there and moves the mean by percent.
#[test]
fn a_long_furnace_run_returns_a_constant_sample_exactly() {
    const SAMPLES_PER_PIXEL: u32 = 16_384;
    let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let value = uniform_furnace_target(2.5);
    let bits = |v: Vec3| v.to_array().map(f32::to_bits);
    let run = furnace_stone_run(
        SAMPLES_PER_PIXEL,
        0,
        |ray| {
            pleochroma::optics::raytracer::intersect_polyhedron(ray, &planes)
                .map(|hit| hit.facet_idx)
        },
        |_, _, _| value,
    );
    assert!(
        f64::from(run.samples) * f64::from(value.min_element()) > 2_097_152.0,
        "test premise: every component's sum passes 2^21"
    );
    assert_eq!(
        bits(run.mean),
        bits(value),
        "stone run: {:?} for {value:?}",
        run.mean
    );
    let (all_mean, count) = furnace_mean_xyz(SAMPLES_PER_PIXEL, 0, |_, _, _| value);
    assert_eq!(count, 144 * SAMPLES_PER_PIXEL, "the grid is 12 x 12");
    assert_eq!(
        bits(all_mean),
        bits(value),
        "all pixels: {all_mean:?} for {value:?}"
    );
}

/// The accumulator behind every mean of this file is exact for three
/// million equal samples off the 0.25 grid.
#[test]
fn the_sample_mean_is_exact_past_two_million_samples() {
    let value = Vec3::new(2.376, 2.5, 2.722);
    let mut mean = XyzMean::default();
    for _ in 0..3_000_000 {
        mean.add(value);
    }
    assert_eq!(mean.count(), 3_000_000);
    assert_eq!(
        mean.mean().to_array().map(f32::to_bits),
        value.to_array().map(f32::to_bits),
        "{:?} for {value:?}",
        mean.mean()
    );
}
