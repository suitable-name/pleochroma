// Tier 2 probe of the megakernel's environment distribution and next-event estimation. Not a
// standalone shader: the host (`renderer::gpu::transport_check::nee`) appends it to the generated
// megakernel source (`spectral_transport.generated.wgsl`), so every kernel below calls the SHIPPED
// `dist1d_find_bucket`, `dist2d_sample`, `dist2d_pdf` and `nee_contribution_hg_scatter` (and,
// through them, `intersect_ray` and `hdr_env_sample_bilinear`) on the real bindings: `params` = 1
// (the HDR map's yaw and exposure), `material` = 2 (`scattering_sigma_s`,
// `absorption_path_scale`), `planes` = 3, `facet_finishes` = 8, `hdr_texels` = 10,
// `hdr_env_dims` = 11, `dist_func` = 12, `dist_cdf` = 13, `dist_dims` = 14. There is no second
// copy of these functions in the Tier 2 unit. The probe's own bindings are 67 to 72 and 76 to 79.
//
// A case record keeps the host's field layout; the fields the shipped functions read from the
// bindings above (the yaw of a distribution case, `sigma_s`, `absorption_path_scale` and
// `frosted_exit` of an NEE case) are not read from the record here: the host sets them in the
// uniform, the material and the facet finishes of the dispatch that holds the case.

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
    dist1d_find_bucket_out[idx] = dist1d_find_bucket(c.cdf_start, c.count, c.u);
}

// ---------------------------------------------------------------------------------
// dist2d_sample_main
// ---------------------------------------------------------------------------------

struct Dist2dSampleCase {
    u0: f32,
    u1: f32,
    // The HDR map's yaw (cos, sin); the host puts it in `params`, where `hdr_rot()` reads it.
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
    let sample = dist2d_sample(c.u0, c.u1);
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
    // The HDR map's yaw as (cos, sin, 0, 0); the host puts it in `params`.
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
    dist2d_pdf_out[idx] = dist2d_pdf(c.dir);
}

// ---------------------------------------------------------------------------------
// nee_hg_scatter_main
// ---------------------------------------------------------------------------------

struct NeeHgScatterCase {
    scatter_point: vec3<f32>,
    n_inside_hero: f32,
    scatter_dir_in: vec3<f32>,
    g: f32,
    rng_seed: u32,
    bounce: u32,
    // Held by `material.scattering_sigma_s`, `material.absorption_path_scale` and
    // `facet_finishes` of the dispatch.
    sigma_s: f32,
    absorption_path_scale: f32,
    frosted_exit: u32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
    alphas: array<f32, 8>,
    lambdas: array<f32, 8>,
    stokes: array<vec4<f32>, 8>,
    path_pdf: array<f32, 8>,
    compat: array<u32, 8>,
}

@group(0) @binding(76) var<storage, read> nee_hg_cases: array<NeeHgScatterCase>;
@group(0) @binding(77) var<storage, read_write> nee_hg_out: array<f32>;

// The shipped function on an isotropic material (`is_extraordinary` is not read there), with the
// plane cache of `transport_main` filled first: `intersect_ray` reads it for a small stone.
@compute @workgroup_size(64)
fn nee_hg_scatter_main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    let plane_count = scene_plane_count();
    if (plane_count <= PLANES_SHARED_CAPACITY) {
        var fill_i = local_index;
        loop {
            if (fill_i >= plane_count) {
                break;
            }
            planes_shared[fill_i] = planes[fill_i];
            fill_i = fill_i + 64u;
        }
    }
    workgroupBarrier();

    let idx = gid.x;
    if (idx >= arrayLength(&nee_hg_cases)) {
        return;
    }
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        RAY_LAMBDAS[k] = nee_hg_cases[idx].lambdas[k];
        RAY_STOKES[k] = nee_hg_cases[idx].stokes[k];
        RAY_PATH_PDF[k] = nee_hg_cases[idx].path_pdf[k];
        RAY_COMPAT[k] = nee_hg_cases[idx].compat[k];
        SEG_ALPHAS[k] = nee_hg_cases[idx].alphas[k];
    }
    let rc = transport_hoist_ray_constants(HOIST_ALL);
    let nee_xyz = nee_contribution_hg_scatter(
        nee_hg_cases[idx].n_inside_hero, nee_hg_cases[idx].scatter_point,
        nee_hg_cases[idx].scatter_dir_in, nee_hg_cases[idx].g, nee_hg_cases[idx].rng_seed,
        nee_hg_cases[idx].bounce, rc, false, oriented_medium(), HG_NEE_MAX_CROSSINGS, false,
    );
    nee_hg_out[idx * 3u + 0u] = nee_xyz.x;
    nee_hg_out[idx * 3u + 1u] = nee_xyz.y;
    nee_hg_out[idx * 3u + 2u] = nee_xyz.z;
}

// ---------------------------------------------------------------------------------
// nee_ground_main
// ---------------------------------------------------------------------------------

// The shipped ground NEE of the frosted arm (`nee_contribution_ground`), on the context the arm
// builds: `ground_ctx_new` plus the `ground_albedo` compensation. HDR mode (`params.env_mode`
// is 2), no tools, so the shadow probe is never taken.
struct NeeGroundCase {
    normal: vec3<f32>,
    alpha_x: f32,
    k_in: vec3<f32>,
    alpha_y: f32,
    across: vec3<f32>,
    has_across: u32,
    origin: vec3<f32>,
    is_refl: u32,
    n1: f32,
    n2: f32,
    cos_i: f32,
    sin2_t: f32,
    rng_seed: u32,
    bounce: u32,
    _pad0: f32,
    _pad1: f32,
    lambdas: array<f32, 8>,
    stokes: array<vec4<f32>, 8>,
}

@group(0) @binding(78) var<storage, read> nee_ground_cases: array<NeeGroundCase>;
@group(0) @binding(79) var<storage, read_write> nee_ground_out: array<f32>;

@compute @workgroup_size(64)
fn nee_ground_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&nee_ground_cases)) {
        return;
    }
    let normal = nee_ground_cases[idx].normal;
    let k_in = nee_ground_cases[idx].k_in;
    let across = nee_ground_cases[idx].across;
    let origin = nee_ground_cases[idx].origin;
    let is_refl = nee_ground_cases[idx].is_refl;
    let rng_seed = nee_ground_cases[idx].rng_seed;
    let bounce = nee_ground_cases[idx].bounce;
    var ground = ground_ctx_new(
        normal, k_in,
        vec2<f32>(nee_ground_cases[idx].alpha_x, nee_ground_cases[idx].alpha_y),
        across, nee_ground_cases[idx].has_across != 0u,
        nee_ground_cases[idx].n1, nee_ground_cases[idx].n2,
        nee_ground_cases[idx].cos_i, nee_ground_cases[idx].sin2_t,
    );
    ground.compensation = 1.0 / ground_albedo(ggx_alpha_mean(ground.lobe), ground.i.z, ground.n2 / ground.n1);
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        RAY_LAMBDAS[k] = nee_ground_cases[idx].lambdas[k];
        RAY_STOKES[k] = nee_ground_cases[idx].stokes[k];
        RAY_RADIANCE[k] = 0.0;
    }
    nee_contribution_ground(
        ground, is_refl != 0u, origin, rng_seed, bounce,
        vec3<f32>(0.0, 1.0, 0.0),
    );
    let base = idx * 8u;
    nee_ground_out[base + 0u] = RAY_RADIANCE[0];
    nee_ground_out[base + 1u] = RAY_RADIANCE[1];
    nee_ground_out[base + 2u] = RAY_RADIANCE[2];
    nee_ground_out[base + 3u] = RAY_RADIANCE[3];
    nee_ground_out[base + 4u] = RAY_RADIANCE[4];
    nee_ground_out[base + 5u] = RAY_RADIANCE[5];
    nee_ground_out[base + 6u] = RAY_RADIANCE[6];
    nee_ground_out[base + 7u] = RAY_RADIANCE[7];
}

// ---------------------------------------------------------------------------------
// bounce_carry_probe_main
// ---------------------------------------------------------------------------------

// The light-MIS carry (`pending_light_mis`: negative `-pdf` after a scatter, positive `+pdf` after a
// ground lobe, zero none) of every bounce of real camera paths, for the CPU parity check. It is `transport_main`'s plain loop (the shipped `transport_bounce_step` on the
// real bindings), with the state after each surviving step written to the debug output slots
// `idx * 8 + bounce`: `out_radiance` the carry; and, independent of any density, the arm taken:
// `out_lambdas` 1.0 when the ray is inside the stone, plus 2.0 when it is extraordinary,
// `out_path_pdf` the x and `out_compat` the packed y and z of the direction. A slot of a bounce
// that ended the path keeps the sentinel. The host clears `write_debug_buffers` bit 0, so
// `transport_finalize_ray` leaves these slots alone.
const CARRY_PROBE_SENTINEL: f32 = 1.0e30;
const CARRY_PROBE_SLOTS: u32 = 8u;

@compute @workgroup_size(64)
fn bounce_carry_probe_main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    let plane_count = scene_plane_count();
    if (plane_count <= PLANES_SHARED_CAPACITY) {
        var fill_i = local_index;
        loop {
            if (fill_i >= plane_count) {
                break;
            }
            planes_shared[fill_i] = planes[fill_i];
            fill_i = fill_i + 64u;
        }
    }
    workgroupBarrier();

    let idx = gid.x;
    let total = params.num_pixels * camera.num_samples;
    if (idx >= total) {
        return;
    }

    let gen = transport_generate_ray(idx);
    let seed0 = gen.seed0;
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        RAY_STOKES[k] = vec4<f32>(1.0, 0.0, 0.0, 0.0);
        RAY_RADIANCE[k] = 0.0;
        RAY_PATH_PDF[k] = 1.0;
        RAY_SPLIT_RADIANCE[k] = 0.0;
        RAY_COMPAT[k] = 0xFFu;
    }
    let rc = transport_hoist_ray_constants(HOIST_ALL);

    var current_origin = gen.origin;
    var current_dir = gen.dir;
    let observer = -gen.dir;
    var current_k = gen.dir;
    var inside_gem = false;
    var is_extraordinary = false;
    var prev_plane_normal = vec3<f32>(0.0, 0.0, 0.0);
    var have_prev_plane_normal = false;
    var path_escaped = false;
    var nee_xyz = vec3<f32>(0.0, 0.0, 0.0);
    var pending_light_mis: f32 = 0.0;
    var pending_light_mis_dir = vec3<f32>(0.0, 0.0, 0.0);

    for (var slot: u32 = 0u; slot < CARRY_PROBE_SLOTS; slot = slot + 1u) {
        out_radiance[idx * 8u + slot] = CARRY_PROBE_SENTINEL;
        out_lambdas[idx * 8u + slot] = CARRY_PROBE_SENTINEL;
    }
    let limit = min(params.max_bounces, CARRY_PROBE_SLOTS);
    for (var bounce: u32 = 0u; bounce < limit; bounce = bounce + 1u) {
        let status = transport_bounce_step(
            bounce, seed0, rc, observer,
            &current_origin, &current_dir, &current_k,
            &inside_gem, &is_extraordinary, &prev_plane_normal, &have_prev_plane_normal,
            &nee_xyz, &path_escaped, &pending_light_mis, &pending_light_mis_dir,
        );
        if (status == BOUNCE_STATUS_TERMINATE) {
            break;
        }
        out_radiance[idx * 8u + bounce] = pending_light_mis;
        out_lambdas[idx * 8u + bounce] =
            select(0.0, 1.0, inside_gem) + select(0.0, 2.0, is_extraordinary);
        out_path_pdf[idx * 8u + bounce] = current_dir.x;
        out_compat[idx * 8u + bounce] = pack2x16snorm(current_dir.yz);
    }
    transport_finalize_ray(idx, path_escaped, nee_xyz);
}
