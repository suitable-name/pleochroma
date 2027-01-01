// ---------------------------------------------------------------------------------
// Next-event estimation: optics::raytracer::scattering::balance_heuristic.
//
// The NEE functions that read scene or environment bindings (direction sampling, shadow-ray
// contributions, `hdr_env_radiance_at`, `intersect_ray`, `try_split_exit_channel`,
// `shading_normal_near_edge`) are not here. A binding declared in this prelude would collide
// with the binding numbers of the units it is concatenated into. Those functions live in the
// per-unit pieces of `transport_bounce/`; the Tier 2 checks call them through
// `shaders/nee_probe.wgsl`. `balance_heuristic` takes two scalars and
// needs no binding, so it alone is shared.
// ---------------------------------------------------------------------------------

// optics::raytracer::scattering::balance_heuristic
fn balance_heuristic(pdf_a: f32, pdf_b: f32) -> f32 {
    let denom = pdf_a + pdf_b;
    if (denom > 1e-12) {
        return pdf_a / denom;
    }
    return 0.0;
}

// ---------------------------------------------------------------------------------
// Environment map spherical direction and UV conversions, solid-angle
// Jacobian, and spectral conversion.
// Mirrors optics::raytracer::environment::EnvironmentMap::{uv_to_direction, direction_to_uv,
// pdf_uv_to_solid_angle}.
// ---------------------------------------------------------------------------------

fn hdr_direction_to_uv(dir: vec3<f32>) -> vec2<f32> {
    // Scaling preserves the angles and keeps length calculations in range.
    let magnitude = abs(dir);
    let scale = max(magnitude.x, max(magnitude.y, magnitude.z));
    if (!(scale > 0.0 && all(magnitude <= vec3<f32>(3.402823466e38)))) {
        return vec2<f32>(0.0, 0.5);
    }
    let d = dir / scale;
    // The horizontal components retain the polar angle even when d.y rounds to ±1.
    let theta = atan2(length(d.xz), d.y);
    // At a pole `atan2(0, 0)` is undefined on the GPU; Rust's `atan2(+-0, +0)` is +-0 and
    // `atan2(+-0, -0)` is +-PI, so the pole reads u = 0, or u = 0.5 under a negative-zero z.
    var phi = 0.0;
    if (d.x != 0.0 || d.z != 0.0) {
        phi = atan2(d.x, d.z);
    } else if ((bitcast<u32>(d.z) >> 31u) == 1u) {
        phi = PI;
    }
    let v = theta / PI;
    let u = fract(phi / (2.0 * PI));
    return vec2<f32>(u, v);
}

fn hdr_uv_to_direction(u_in: f32, v_in: f32) -> vec3<f32> {
    let u = fract(u_in);
    let v = clamp(v_in, 0.0, 1.0);
    let theta = v * PI;
    let phi = u * 2.0 * PI;
    // `sin` of the reflected argument, `cos` of the direct one -- exactly as
    // `EnvironmentMap::uv_to_direction`; see `pdf_uv_to_solid_angle` below for why.
    let sin_theta = sin(min(v, 1.0 - v) * PI);
    let cos_theta = cos(theta);
    let sin_phi = sin(phi);
    let cos_phi = cos(phi);
    return vec3<f32>(sin_theta * sin_phi, cos_theta, sin_theta * cos_phi);
}

// renderer::env_map::EnvRotation::to_map: a world direction into the HDR map's frame (a turn by
// -yaw about +Y). `rot` = (cos, sin) of the map's yaw, computed on the CPU; exactly (1, 0) returns
// `dir` untouched, so an unrotated map keeps its bits.
fn hdr_world_to_map(dir: vec3<f32>, rot: vec2<f32>) -> vec3<f32> {
    if (rot.x == 1.0 && rot.y == 0.0) {
        return dir;
    }
    return vec3<f32>(fma(rot.x, dir.x, -(rot.y * dir.z)), dir.y, fma(rot.x, dir.z, rot.y * dir.x));
}

// EnvRotation::to_world: a map-frame direction (an importance draw) into the world.
fn hdr_map_to_world(dir: vec3<f32>, rot: vec2<f32>) -> vec3<f32> {
    if (rot.x == 1.0 && rot.y == 0.0) {
        return dir;
    }
    return vec3<f32>(fma(rot.x, dir.x, rot.y * dir.z), dir.y, fma(rot.x, dir.z, -(rot.y * dir.x)));
}

// `min(v, 1.0 - v)`: the reflection `sin(PI - x) == sin(x)` folded in BEFORE the
// multiply, exactly as `renderer::env_map::pdf_uv_to_solid_angle` does -- see that
// function's own doc comment ("Why `sin(min(v, 1-v) * PI)`") for the measured
// near-south-pole error the plain `sin(v * PI)` form carries on both CPU and GPU.
fn pdf_uv_to_solid_angle(pdf_uv: f32, v: f32) -> f32 {
    let theta = min(v, 1.0 - v) * PI;
    return pdf_uv_to_solid_angle_from_sin(pdf_uv, sin(theta));
}

// renderer::env_map::pdf_uv_to_solid_angle_from_sin -- the Jacobian division with
// `sin(theta)` supplied by the caller (`dist2d_pdf` takes it straight off the direction,
// see `EnvironmentMap::pdf`'s own comment for the `acos` conditioning argument).
fn pdf_uv_to_solid_angle_from_sin(pdf_uv: f32, sin_theta: f32) -> f32 {
    if (sin_theta <= 1e-6) {
        return 0.0;
    }
    return pdf_uv / (2.0 * PI * PI * sin_theta);
}

fn hdr_wrap_x(x: i32, width: i32) -> u32 {
    let w = max(width, 1);
    return u32(((x % w) + w) % w);
}

fn hdr_clamp_y(y: i32, height: i32) -> u32 {
    return u32(clamp(y, 0, max(height, 1) - 1));
}

fn asymmetric_gaussian(x: f32, mu: f32, sigma_lo: f32, sigma_hi: f32) -> f32 {
    var sigma: f32 = sigma_hi;
    if (x < mu) {
        sigma = sigma_lo;
    } else {
        sigma = sigma_hi;
    }
    let t = (x - mu) / sigma;
    return exp(-0.5 * t * t);
}

fn rgb_to_spectral_radiance(r: f32, g: f32, b: f32, lambda_nm: f32) -> f32 {
    let rc = max(r, 0.0);
    let gc = max(g, 0.0);
    let bc = max(b, 0.0);
    // Neutral part min(r, g, b) on the wide bumps; chroma remainder on the narrow bumps.
    let w = min(min(rc, gc), bc);
    let cr = rc - w;
    let cg = gc - w;
    let cb = bc - w;
    // 3x3 correction so the wide bump basis reproduces the neutral part under the CMFs.
    let n_r = fma(0.823989868, w, fma(-0.305067778, w, 0.263915569 * w));
    let n_g = fma(-0.297157794, w, fma(1.25289488, w, -0.461147606 * w));
    let n_b = fma(0.0788375437, w, fma(-0.122806296, w, 1.23178256 * w));
    let neutral = fma(
        n_r, asymmetric_gaussian(lambda_nm, 615.0, 45.0, 65.0),
        fma(
            n_g, asymmetric_gaussian(lambda_nm, 545.0, 45.0, 45.0),
            n_b * asymmetric_gaussian(lambda_nm, 465.0, 40.0, 45.0),
        ),
    );
    // Entrywise-positive 3x3 for the narrow bumps: non-negative chroma gives
    // non-negative coefficients, so the chroma spectrum is exact.
    let k_r = fma(1.0995291, cr, fma(0.08711245, cg, 0.01771266 * cb));
    let k_g = fma(0.007455747, cr, fma(1.3345385, cg, 0.014020192 * cb));
    let k_b = fma(0.02487475, cr, fma(0.058899768, cg, 1.2609048 * cb));
    let saturated = fma(
        k_r, asymmetric_gaussian(lambda_nm, 635.0, 28.0, 39.2),
        fma(
            k_g, asymmetric_gaussian(lambda_nm, 540.0, 28.0, 28.0),
            k_b * asymmetric_gaussian(lambda_nm, 450.0, 25.2, 28.0),
        ),
    );
    return max(0.0, neutral + saturated);
}

struct HdrEnvDims {
    width: u32,
    height: u32,
    _pad0: u32,
    _pad1: u32,
}

struct GpuDistDims {
    width: u32,
    height: u32,
    marginal_func_int: f32,
    _pad0: f32,
}

struct Dist1dSample {
    sample: f32,
    pdf: f32,
    offset: u32,
}

struct Dist2dSample {
    dir: vec3<f32>,
    rgb: vec3<f32>,
    pdf: f32,
}


// ---------------------------------------------------------------------------------
// Spectral-to-XYZ integration shared by the megakernel, the wavefront pipeline and the
// standalone transport-function kernels.
// ---------------------------------------------------------------------------------

const NUM_CHANNELS: u32 = 8u;
const NORM_FACTOR: f32 = (400.0 / 8.0) / 106.85547;

// cie_1931_cmf -- color::cie1931::cie_1931_cmf: CIE 1931 2-degree observer, tabulated at
// 5nm (380-780nm, `cie_tables.cmf`) and linearly interpolated -- ported identically
// to shaders/environment.wgsl / shaders/furnace.wgsl. See that Rust function's own doc
// comment for why a WGSL port must stay bit-identical: plain f32 arithmetic in a fixed
// order (floor, fraction, `lo + (hi - lo) * t`), no mul_add/fma, no f64 intermediate
// anywhere. This uses the real tabulated observer rather than a Wyman/Sloan/Shirley
// Gaussian-lobe fit, which carries 1-3% XYZ error against it (worst in the x_bar trough
// around 495-510nm) -- see `color::cie1931`'s module doc comment.

const CIE_15_2004_CMF_START_NM: f32 = 380.0;
const CIE_15_2004_CMF_STEP_NM: f32 = 5.0;
const CIE_15_2004_CMF_LAST_INDEX: u32 = 80u;
// CIE_15_2004_CMF_START_NM + 80.0 * CIE_15_2004_CMF_STEP_NM, precomputed since WGSL
// `const` initializers can't take the table length the way Rust's `CIE_1931_TABLE.len()` can.
const CIE_15_2004_CMF_END_NM: f32 = 780.0;

// The observer table (CIE 15:2004 Table T.4, 81 entries) is `cie_tables.cmf`, a uniform buffer at
// `@group(0) @binding(220)`. `build.rs` declares it as the first piece of every unit built on this
// prelude; the host fills it from `color/cie1931/table.rs`, the data file of
// `color::cie1931::CIE_1931_TABLE`.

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

// optics::raytracer::color::integrate_channels_to_xyz_families. Channel `k` is weighted by the
// balance heuristic over its own MIS family (`RAY_COMPAT[k]`: the hero choices under which
// channel `k` would have stayed alive on this path), not over the hero's family. It reads the
// per-channel radiance from `INTEGRATE_IN`, which its caller fills right before the call.
// Shared by `nee_contribution_hg_scatter`, which integrates a scattering-point deposit at that
// moment's `RAY_PATH_PDF`/`RAY_COMPAT`, and by `transport_finalize_ray` at the end of the trace.
fn integrate_channels_to_xyz_family() -> vec3<f32> {
    var xyz = vec3<f32>(0.0, 0.0, 0.0);
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        var family_pdf: f32 = 0.0;
        for (var j: u32 = 0u; j < NUM_CHANNELS; j = j + 1u) {
            if ((RAY_COMPAT[k] & (1u << j)) != 0u) {
                family_pdf = family_pdf + RAY_PATH_PDF[j];
            }
        }
        // Same "should not happen" fallback as the shared `spectral_mis_weight`.
        var weight_k: f32 = 1.0;
        if (family_pdf > 1e-12) {
            weight_k = f32(NUM_CHANNELS) * RAY_PATH_PDF[0] / family_pdf;
        }
        let cmf = cie_1931_cmf(RAY_LAMBDAS[k]);
        let weighted = INTEGRATE_IN[k] * weight_k;
        xyz = xyz + cmf * (weighted * NORM_FACTOR);
    }
    return xyz;
}

// optics::raytracer::color::normalise_path_densities (the hero is channel 0): rescales the
// spectral-MIS densities so the hero's is 1. A hero density that is zero or not finite leaves
// them as they are.
fn normalise_path_densities() {
    let hero = RAY_PATH_PDF[0];
    if (hero > 0.0 && hero <= 3.402823466e38) {
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            RAY_PATH_PDF[k] = RAY_PATH_PDF[k] / hero;
        }
    }
}
