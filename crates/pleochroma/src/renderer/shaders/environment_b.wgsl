struct HdrEnvDims {
    width: u32,
    height: u32,
    _pad0: u32,
    _pad1: u32,
}

struct HdrEnvCase {
    dir_x: f32,
    dir_y: f32,
    dir_z: f32,
    lambda_nm: f32,
}

// ---------------------------------------------------------------------------------
// renderer::env_map::EnvironmentMap::{direction_to_uv, sample_bilinear,
// radiance_at}, plus renderer::env_map_spectrum::rgb_to_spectral_radiance.
//
// A separate copy of `shaders/spectral_transport.wgsl`'s `hdr_direction_to_uv`,
// `hdr_env_sample_bilinear`, `hdr_env_radiance_at`, `asymmetric_gaussian` and
// `rgb_to_spectral_radiance`. This module and the megakernel share no include mechanism, so
// the copies are kept in sync by hand, like the other duplicated functions here
// (`blackbody_spectrum`, the CMF table, `d65_relative_spectral_power`). Each copy keeps the
// megakernel's function name: `renderer::gpu::shader_validation_tests::copies::
// same_named_functions_agree_everywhere_they_are_defined` compares same-named bodies, and an
// `hdr_`-prefixed private name would opt the copy out of that check.
// `renderer::gpu::environment_check::run_hdr_env_radiance` tests this copy against the CPU.
// ---------------------------------------------------------------------------------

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

@group(0) @binding(8) var<storage, read> hdr_env_cases: array<HdrEnvCase>;
@group(0) @binding(9) var<storage, read_write> hdr_env_out: array<f32>;
@group(0) @binding(10) var<storage, read> hdr_texels: array<vec4<f32>>;
@group(0) @binding(11) var<uniform> hdr_env_dims: HdrEnvDims;

fn hdr_wrap_x(x: i32, width: i32) -> u32 {
    let w = max(width, 1);
    return u32(((x % w) + w) % w);
}

fn hdr_clamp_y(y: i32, height: i32) -> u32 {
    return u32(clamp(y, 0, max(height, 1) - 1));
}

fn hdr_texel(x: u32, y: u32, width: u32) -> vec3<f32> {
    return hdr_texels[y * width + x].xyz;
}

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

// renderer::env_map::EnvRotation::to_map: a world direction into the HDR map's frame (a turn by
// -yaw about +Y). `rot` = (cos, sin) of the map's yaw, computed on the CPU; exactly (1, 0) returns
// `dir` untouched, so an unrotated map keeps its bits.
fn hdr_world_to_map(dir: vec3<f32>, rot: vec2<f32>) -> vec3<f32> {
    if (rot.x == 1.0 && rot.y == 0.0) {
        return dir;
    }
    return vec3<f32>(fma(rot.x, dir.x, -(rot.y * dir.z)), dir.y, fma(rot.x, dir.z, rot.y * dir.x));
}

fn hdr_env_sample_bilinear(u_in: f32, v_in: f32) -> vec3<f32> {
    // A bound map is never empty; the floor keeps the wrap's `%` away from a zero width.
    let width = max(hdr_env_dims.width, 1u);
    let height = max(hdr_env_dims.height, 1u);
    let width_i = i32(width);
    let height_i = i32(height);

    let u_wrapped = fract(u_in);
    let v_clamped = clamp(v_in, 0.0, 1.0);
    let fx = fma(u_wrapped, f32(width), -0.5);
    let fy = fma(v_clamped, f32(height), -0.5);

    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;

    let x0i = hdr_wrap_x(i32(x0), width_i);
    let x1i = hdr_wrap_x(i32(x0) + 1, width_i);
    let y0i = hdr_clamp_y(i32(y0), height_i);
    let y1i = hdr_clamp_y(i32(y0) + 1, height_i);

    let p00 = hdr_texel(x0i, y0i, width);
    let p10 = hdr_texel(x1i, y0i, width);
    let p01 = hdr_texel(x0i, y1i, width);
    let p11 = hdr_texel(x1i, y1i, width);

    let top = fma(p10, vec3<f32>(tx), p00 * (1.0 - tx));
    let bottom = fma(p11, vec3<f32>(tx), p01 * (1.0 - tx));
    return fma(bottom, vec3<f32>(ty), top * (1.0 - ty));
}

// The megakernel reads the map's exposure and yaw from its transport uniform
// (`params.hdr_exposure`, `params.hdr_rot_cos`, `params.hdr_rot_sin` in
// `transport_bounce/02_scene_bindings.wgsl`). This module carries just those three fields in
// its own uniform (binding 14), so `hdr_rgb_at_exposure`, `hdr_rot` and `hdr_env_radiance_at`
// keep the megakernel's text. At exposure 1.0 and rotation (1, 0) the texel and the direction
// pass through untouched, as `EnvironmentMap::radiance_at` on the CPU.
struct HdrEnvCheckParams {
    hdr_exposure: f32,
    hdr_rot_cos: f32,
    hdr_rot_sin: f32,
    _pad0: f32,
}

@group(0) @binding(14) var<uniform> params: HdrEnvCheckParams;

fn hdr_rgb_at_exposure(rgb: vec3<f32>) -> vec3<f32> {
    let exposure = params.hdr_exposure;
    if (exposure == 1.0) {
        return rgb;
    }
    return rgb * exposure;
}

fn hdr_rot() -> vec2<f32> {
    return vec2<f32>(params.hdr_rot_cos, params.hdr_rot_sin);
}

fn hdr_env_radiance_at(dir: vec3<f32>, lambda_nm: f32) -> f32 {
    let uv = hdr_direction_to_uv(hdr_world_to_map(dir, hdr_rot()));
    let rgb = hdr_rgb_at_exposure(hdr_env_sample_bilinear(uv.x, uv.y));
    return rgb_to_spectral_radiance(rgb.x, rgb.y, rgb.z, lambda_nm);
}

@compute @workgroup_size(64)
fn hdr_env_radiance_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&hdr_env_cases)) {
        return;
    }
    let c = hdr_env_cases[idx];
    hdr_env_out[idx] = hdr_env_radiance_at(vec3<f32>(c.dir_x, c.dir_y, c.dir_z), c.lambda_nm);
}
