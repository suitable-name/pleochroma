// ---------------------------------------------------------------------------------
// Test environment & distribution buffers for Tier 2 NEE kernels
// ---------------------------------------------------------------------------------

@group(0) @binding(62) var<storage, read> dist_test_func: array<f32>;
@group(0) @binding(63) var<storage, read> dist_test_cdf: array<f32>;
@group(0) @binding(64) var<uniform> dist_test_dims: GpuDistDims;
@group(0) @binding(65) var<storage, read> dist_test_hdr_texels: array<vec4<f32>>;
@group(0) @binding(66) var<uniform> dist_test_hdr_dims: HdrEnvDims;

// The `tf_dist*` functions below are the megakernel's `dist1d_*` / `dist2d_*` functions of
// `transport_bounce/06_nee_sampling.wgsl` with this unit's own bindings. A host test
// (`transport_check::nee::twin_text_tests`) holds their statements equal to the production text
// after renaming the bindings and the `tf_` names, and `rot` for `hdr_rot()`.

fn tf_dist1d_find_bucket(cdf_start: u32, n: u32, u: f32) -> u32 {
    var first: u32 = 0u;
    var len: u32 = n + 1u;
    while (len > 0u) {
        let half = len / 2u;
        let middle = first + half;
        if (dist_test_cdf[cdf_start + middle] <= u) {
            first = middle + 1u;
            len = len - (half + 1u);
        } else {
            len = half;
        }
    }
    // Saturate `first - 1` at 0. Clamping `first - 1u` directly would wrap to `u32::MAX`
    // when `first == 0u` and select the last bucket. Matches
    // `renderer::env_map_distribution::Distribution1D::find_bucket` and the megakernel's
    // `dist1d_find_bucket` in `transport_bounce/06_nee_sampling.wgsl`.
    var offset: u32 = 0u;
    if (first > 0u) {
        offset = first - 1u;
    }
    return min(offset, n - 1u);
}

fn tf_dist1d_bucket_pdf(func_start: u32, offset: u32, func_int: f32) -> f32 {
    if (func_int > 0.0) {
        return max(dist_test_func[func_start + offset], 0.0) / func_int;
    }
    return 1.0;
}

fn tf_dist1d_sample_continuous(cdf_start: u32, func_start: u32, n: u32, func_int: f32, u_in: f32) -> Dist1dSample {
    let u = clamp(u_in, 0.0, 0.99999994);
    let offset = tf_dist1d_find_bucket(cdf_start, n, u);
    let cdf0 = dist_test_cdf[cdf_start + offset];
    let cdf1 = dist_test_cdf[cdf_start + offset + 1u];
    let span = cdf1 - cdf0;
    var du: f32 = 0.0;
    if (span > 0.0) {
        du = (u - cdf0) / span;
    }
    let sample = clamp((f32(offset) + du) / f32(n), 0.0, 0.99999994);
    let pdf = tf_dist1d_bucket_pdf(func_start, offset, func_int);
    return Dist1dSample(sample, pdf, offset);
}

fn tf_dist1d_pdf(func_start: u32, n: u32, func_int: f32, x: f32) -> f32 {
    let offset = min(u32(clamp(x, 0.0, 0.99999994) * f32(n)), n - 1u);
    return tf_dist1d_bucket_pdf(func_start, offset, func_int);
}

fn tf_hdr_texel(x: u32, y: u32, width: u32) -> vec3<f32> {
    return dist_test_hdr_texels[y * width + x].xyz;
}

fn tf_hdr_env_sample_bilinear(u_in: f32, v_in: f32) -> vec3<f32> {
    let width = max(dist_test_hdr_dims.width, 1u);
    let height = max(dist_test_hdr_dims.height, 1u);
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

    let p00 = tf_hdr_texel(x0i, y0i, width);
    let p10 = tf_hdr_texel(x1i, y0i, width);
    let p01 = tf_hdr_texel(x0i, y1i, width);
    let p11 = tf_hdr_texel(x1i, y1i, width);

    // Same blend order as `hdr_env_sample_bilinear` in the megakernel and
    // `EnvironmentMap::radiance_at`, so a mismatch can only come from the shared math.
    let top = fma(p10, vec3<f32>(tx), p00 * (1.0 - tx));
    let bottom = fma(p11, vec3<f32>(tx), p01 * (1.0 - tx));
    return fma(bottom, vec3<f32>(ty), top * (1.0 - ty));
}

// The HDR map's yaw as (cos, sin) -- the twin of the megakernel's `hdr_rot()`, passed in because
// these standalone checks have no transport uniform. (1, 0) is the identity.
const TF_HDR_IDENTITY_ROT = vec2<f32>(1.0, 0.0);

fn tf_dist2d_sample(u0: f32, u1: f32, rot: vec2<f32>) -> Dist2dSample {
    let width = dist_test_dims.width;
    let height = dist_test_dims.height;
    let marginal_cdf_start = height * (width + 1u);
    let marginal_func_start = width * height;
    let marginal_func_int = dist_test_dims.marginal_func_int;

    let s_v = tf_dist1d_sample_continuous(marginal_cdf_start, marginal_func_start, height, marginal_func_int, u1);
    let row = s_v.offset;
    let v = s_v.sample;
    let pdf_v = s_v.pdf;

    let cond_cdf_start = row * (width + 1u);
    let cond_func_start = row * width;
    let cond_func_int = dist_test_func[marginal_func_start + row];

    let s_u = tf_dist1d_sample_continuous(cond_cdf_start, cond_func_start, width, cond_func_int, u0);
    let u = s_u.sample;
    let pdf_u = s_u.pdf;

    let dir = hdr_map_to_world(hdr_uv_to_direction(u, v), rot);
    let rgb = tf_hdr_env_sample_bilinear(u, v);
    let pdf = pdf_uv_to_solid_angle(pdf_u * pdf_v, v);

    return Dist2dSample(dir, rgb, pdf);
}

fn tf_dist2d_pdf_uv(u: f32, v: f32) -> f32 {
    let width = dist_test_dims.width;
    let height = dist_test_dims.height;
    let marginal_func_start = width * height;
    let marginal_func_int = dist_test_dims.marginal_func_int;

    let row = min(u32(clamp(v, 0.0, 0.99999994) * f32(height)), height - 1u);
    let pdf_v = tf_dist1d_pdf(marginal_func_start, height, marginal_func_int, v);

    let cond_func_start = row * width;
    let cond_func_int = dist_test_func[marginal_func_start + row];
    let pdf_u = tf_dist1d_pdf(cond_func_start, width, cond_func_int, u);

    return pdf_u * pdf_v;
}

// Same sin(theta) form as the megakernel's `dist2d_pdf` and `EnvironmentMap::pdf`.
fn tf_dist2d_pdf(dir: vec3<f32>, rot: vec2<f32>) -> f32 {
    let m = hdr_world_to_map(dir, rot);
    let uv = hdr_direction_to_uv(m);
    let pdf_uv = tf_dist2d_pdf_uv(uv.x, uv.y);
    let d = normalize(m);
    let sin_theta = length(vec2<f32>(d.x, d.z));
    return pdf_uv_to_solid_angle_from_sin(pdf_uv, sin_theta);
}

// ---------------------------------------------------------------------------------
// dist1d_find_bucket_main
// ---------------------------------------------------------------------------------

struct Dist1dFindBucketCase {
    cdf_start: u32,
    count: u32,
    u: f32,
    _pad0: f32,
}

@group(0) @binding(67) var<storage, read> dist1d_find_bucket_cases: array<Dist1dFindBucketCase>;
@group(0) @binding(68) var<storage, read_write> dist1d_find_bucket_out: array<u32>;

@compute @workgroup_size(64)
fn dist1d_find_bucket_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&dist1d_find_bucket_cases)) {
        return;
    }
    let c = dist1d_find_bucket_cases[idx];
    dist1d_find_bucket_out[idx] = tf_dist1d_find_bucket(c.cdf_start, c.count, c.u);
}

// ---------------------------------------------------------------------------------
// dist2d_sample_main
// ---------------------------------------------------------------------------------

struct Dist2dSampleCase {
    u0: f32,
    u1: f32,
    // The HDR map's yaw (cos, sin); (1, 0) is the identity.
    rot_cos: f32,
    rot_sin: f32,
}

@group(0) @binding(69) var<storage, read> dist2d_sample_cases: array<Dist2dSampleCase>;
@group(0) @binding(70) var<storage, read_write> dist2d_sample_out: array<f32>;

@compute @workgroup_size(64)
fn dist2d_sample_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&dist2d_sample_cases)) {
        return;
    }
    let c = dist2d_sample_cases[idx];
    let sample = tf_dist2d_sample(c.u0, c.u1, vec2<f32>(c.rot_cos, c.rot_sin));
    let base = idx * 7u;
    dist2d_sample_out[base + 0u] = sample.dir.x;
    dist2d_sample_out[base + 1u] = sample.dir.y;
    dist2d_sample_out[base + 2u] = sample.dir.z;
    dist2d_sample_out[base + 3u] = sample.rgb.x;
    dist2d_sample_out[base + 4u] = sample.rgb.y;
    dist2d_sample_out[base + 5u] = sample.rgb.z;
    dist2d_sample_out[base + 6u] = sample.pdf;
}

// ---------------------------------------------------------------------------------
// dist2d_pdf_main
// ---------------------------------------------------------------------------------

struct Dist2dPdfCase {
    dir: vec3<f32>,
    _pad0: f32,
    // The HDR map's yaw as (cos, sin, 0, 0); (1, 0) is the identity.
    rot: vec4<f32>,
}

@group(0) @binding(71) var<storage, read> dist2d_pdf_cases: array<Dist2dPdfCase>;
@group(0) @binding(72) var<storage, read_write> dist2d_pdf_out: array<f32>;

@compute @workgroup_size(64)
fn dist2d_pdf_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&dist2d_pdf_cases)) {
        return;
    }
    let c = dist2d_pdf_cases[idx];
    dist2d_pdf_out[idx] = tf_dist2d_pdf(c.dir, c.rot.xy);
}

