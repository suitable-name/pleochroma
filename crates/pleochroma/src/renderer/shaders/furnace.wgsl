// Furnace-anchor kernel, driven by `renderer::gpu::furnace_check`.
//
// Runs camera ray generation, the hero-wavelength comb and CIE 1931 CMF integration against a
// uniform constant-radiance environment (independent of direction and wavelength) with no
// facets. The XYZ is then analytic from the CMF integral alone, so the pipeline is checked
// against true values and not only against the CPU, where a shared porting mistake would hide.
//
// The kernel never calls `intersect_polyhedron`: with zero planes the CPU returns a sentinel hit
// at `t = 1e30` (the "inside" exit branch), not a miss. Every ray therefore reaches the
// environment, so the environment is sampled unconditionally. The CPU behavior is pinned by
// `empty_planes_intersect_returns_the_sentinel_hit_not_a_miss` in `renderer::gpu::furnace_check`.

struct GpuCameraParams {
    origin: vec3<f32>,
    fov_tan: f32,
    forward: vec3<f32>,
    width: f32,
    right: vec3<f32>,
    height: f32,
    up: vec3<f32>,
    num_samples: u32,
}

struct FurnaceExtra {
    l0: f32,
    num_pixels: u32,
    _pad0: u32,
    _pad1: u32,
}

@group(0) @binding(0) var<uniform> camera: GpuCameraParams;
@group(0) @binding(1) var<uniform> extra: FurnaceExtra;
@group(0) @binding(2) var<storage, read_write> out_persample: array<f32>;
@group(0) @binding(3) var<storage, read_write> out_pixel_sum: array<f32>;

const SPECTRUM_MIN: f32 = 380.0;
const SPECTRUM_SPAN: f32 = 400.0;
const NUM_CHANNELS: u32 = 8u;
// `norm_factor` of `optics::raytracer::integrate_channels_to_xyz`. Written as the same division
// rather than a decimal literal, so the f32 value is exactly the one the CPU computes. 106.85547
// is `color::cie1931::CIE_1931_Y_INTEGRAL_5NM`; a test in `shader_validation_tests` pins the
// literal to the constant bit for bit.
const NORM_FACTOR: f32 = (400.0 / 8.0) / 106.85547;

fn hash_u32(x_in: u32) -> u32 {
    var x = x_in;
    x = x * 0x85ebca6bu;
    x = x ^ (x >> 13u);
    x = x * 0xc2b2ae35u;
    x = x ^ (x >> 16u);
    return x;
}

const LARGEST_BELOW_ONE: f32 = 0.99999994;

fn below_one(x: f32) -> f32 {
    return select(LARGEST_BELOW_ONE, x, x < LARGEST_BELOW_ONE);
}

// optics::raytracer::sampling::unit_from_u32.
fn unit_from_u32(h: u32) -> f32 {
    return below_one(f32(h) / 4294967295.0);
}

// CIE 1931 2-degree observer, tabulated at 5 nm (CIE 15:2004 Table T.4, 380-780 nm), linearly
// interpolated. The real tabulated observer is used, not a Gaussian fit (1-3 % XYZ error).
// The table is not copied: `build.rs` writes it from `color::cie1931::CIE_1931_TABLE`'s data
// file into every unit that uses it. Plain f32 in the same order
// as the Rust function (no fma, no f64), so the results match up to driver-level rounding.

const CIE_15_2004_CMF_START_NM: f32 = 380.0;
const CIE_15_2004_CMF_STEP_NM: f32 = 5.0;
const CIE_15_2004_CMF_LAST_INDEX: u32 = 80u;
// START + 80 * STEP, written out because WGSL const initializers cannot take the table length.
const CIE_15_2004_CMF_END_NM: f32 = 780.0;

// The observer table is `cie_tables.cmf` (`@group(0) @binding(220)`), declared by `build.rs`
// (`furnace.generated.wgsl`).

fn cie_1931_cmf(l: f32) -> vec3<f32> {
    if (!(CIE_15_2004_CMF_START_NM <= l && l <= CIE_15_2004_CMF_END_NM)) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let position = (l - CIE_15_2004_CMF_START_NM) / CIE_15_2004_CMF_STEP_NM;
    let index0 = min(u32(floor(position)), CIE_15_2004_CMF_LAST_INDEX - 1u);
    let index1 = index0 + 1u;
    let t = position - f32(index0);
    let lo = cie_tables.cmf[index0].xyz;
    let hi = cie_tables.cmf[index1].xyz;
    return lo + (hi - lo) * t;
}

// The megakernel's `RayGen` and `generate_camera_ray` of
// `transport_bounce/07_camera_and_mode_selection.wgsl`, with the same text (the host test
// `same_named_functions_agree_everywhere_they_are_defined` compares the two bodies).
struct RayGen {
    origin: vec3<f32>,
    dir: vec3<f32>,
}

fn generate_camera_ray(pixel: u32, jx: f32, jy: f32) -> RayGen {
    let x = f32(pixel % u32(camera.width));
    let y = f32(pixel / u32(camera.width));
    let aspect = camera.width / camera.height;
    let u = ((x + jx) / camera.width - 0.5) * 2.0 * aspect * camera.fov_tan;
    let v = (0.5 - (y + jy) / camera.height) * 2.0 * camera.fov_tan;
    let dir = normalize(camera.forward + camera.right * u + camera.up * v);
    return RayGen(camera.origin, dir);
}

/// XYZ estimate of one (pixel, sample) tuple: jittered camera ray, hero-wavelength comb and CMF
/// integration against the uniform environment. Used by both entry points below.
fn furnace_sample_xyz(pixel: u32, sample: u32) -> vec3<f32> {
    let seed = hash_u32((pixel * 0x9e3779b9u) ^ (sample * 0x85ebca6bu));
    let jx = f32(hash_u32(seed) % 10000u) / 10000.0 - 0.5;
    let jy = f32(hash_u32(seed + 0x7feb352du) % 10000u) / 10000.0 - 0.5;

    // Camera ray generation through the megakernel's function, kept for pipeline fidelity; the
    // environment ignores the ray.
    let ray = generate_camera_ray(pixel, jx, jy);
    _ = ray;

    let hero_hash = hash_u32(seed);
    let hero_rand = unit_from_u32(hero_hash);
    let channel_width = SPECTRUM_SPAN / f32(NUM_CHANNELS);
    let lambda_hero = fma(hero_rand, SPECTRUM_SPAN, SPECTRUM_MIN);

    var xyz = vec3<f32>(0.0, 0.0, 0.0);
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        let offset = fma(f32(k), channel_width, lambda_hero - SPECTRUM_MIN);
        let wrapped = offset % SPECTRUM_SPAN;
        let lambda = SPECTRUM_MIN + wrapped;
        // Uniform environment: `extra.l0` for every `lambda`. The spectral MIS weight is 1.0,
        // as in `integrate_channels_to_xyz` when all channels share one path pdf.
        xyz = xyz + cie_1931_cmf(lambda) * (extra.l0 * NORM_FACTOR);
    }
    return xyz;
}

@compute @workgroup_size(64)
fn furnace_samples_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    let total = extra.num_pixels * camera.num_samples;
    if (idx >= total) {
        return;
    }
    let pixel = idx / camera.num_samples;
    let sample = idx % camera.num_samples;
    let xyz = furnace_sample_xyz(pixel, sample);
    out_persample[idx * 3u + 0u] = xyz.x;
    out_persample[idx * 3u + 1u] = xyz.y;
    out_persample[idx * 3u + 2u] = xyz.z;
}

// Sequential per-thread sum over `camera.num_samples`, the pattern of `self_determinism.wgsl`:
// no atomics or cross-thread reduction, so the sum is bit-reproducible under any scheduling.
@compute @workgroup_size(64)
fn furnace_accumulate_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let pixel = gid.x;
    if (pixel >= extra.num_pixels) {
        return;
    }
    var sum = vec3<f32>(0.0, 0.0, 0.0);
    for (var s: u32 = 0u; s < camera.num_samples; s = s + 1u) {
        sum = sum + furnace_sample_xyz(pixel, s);
    }
    out_pixel_sum[pixel * 3u + 0u] = sum.x;
    out_pixel_sum[pixel * 3u + 1u] = sum.y;
    out_pixel_sum[pixel * 3u + 2u] = sum.z;
}
