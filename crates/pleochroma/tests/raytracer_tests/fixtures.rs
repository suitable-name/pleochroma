//! Shared test fixtures for the girdle-finish and white-furnace tests.

use glam::Vec3;
use pleochroma::{
    color::cie1931::CIE_1931_Y_INTEGRAL_5NM,
    geometry::{GpuFacetPlane, ToolPrimitive, cuts::STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS},
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, FacetFinish, LightingPreset, Ray, cie_1931_cmf, hash_u32, trace_spectral_ray,
        },
    },
    renderer::env_map::rgb_to_spectral_radiance,
};

/// Whether this build runs on the platform the bit goldens are pinned on: x86_64 Windows with
/// the MSVC toolchain. Another toolchain or libm rounds a `powf` or `exp` a few ULP differently
/// without any physics change. The optimisation level cannot be detected with `cfg!`; the
/// goldens hold for the optimised test profile (`[profile.test.package.pleochroma]`).
pub const GOLDENS_PINNED_HERE: bool = cfg!(all(
    target_arch = "x86_64",
    target_os = "windows",
    target_env = "msvc"
));

/// Asserts a golden comparison on the pinned platform; elsewhere prints the outcome and skips
/// the bit comparison (the caller asserts finiteness on every platform).
pub fn assert_golden(matches: bool, message: &str) {
    if GOLDENS_PINNED_HERE {
        assert!(matches, "{message}");
    } else {
        println!("goldens pinned on x86_64-windows-msvc; skipped (matches: {matches})\n{message}");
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
    let mut xyz_sum = Vec3::ZERO;
    for i in 0..samples {
        let seed = hash_u32(seed_salt ^ hash_u32(i ^ 0x9E37_79B9));
        xyz_sum += trace_spectral_ray(
            ray,
            planes,
            material,
            12,
            preset.studio(1.0, 0.85, 0.95),
            seed,
            (hash_u32(seed) as f32) / 4_294_967_295.0,
            None,
        );
    }
    xyz_sum / samples as f32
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
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let grid = FURNACE_GRID;
    let mut sum = Vec3::ZERO;
    let mut count = 0u32;
    for iy in 0..grid {
        for ix in 0..grid {
            let ray = camera.generate_ray(ix as f32, iy as f32, grid as f32, grid as f32, 0.5, 0.5);
            for s in 0..samples_per_pixel {
                let pixel_id = u32::try_from(iy * grid + ix).expect("a pixel id fits in u32");
                let seed = hash_u32(pixel_id ^ hash_u32(s ^ seed_salt));
                sum += trace(ray, seed, (hash_u32(seed) as f32) / 4_294_967_295.0);
                count += 1;
            }
        }
    }
    (sum / count as f32, count)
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
    mut trace: impl FnMut(Ray, u32, f32) -> Vec3,
) -> FurnaceRun {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
    let grid = FURNACE_GRID;
    let mut sum = Vec3::ZERO;
    let mut samples = 0u32;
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
                sum += trace(ray, seed, (hash_u32(seed) as f32) / 4_294_967_295.0);
                samples += 1;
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
        mean: sum / samples as f32,
        samples,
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
