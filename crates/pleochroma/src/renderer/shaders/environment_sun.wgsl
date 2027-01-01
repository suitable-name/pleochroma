@group(0) @binding(4) var<storage, read> studio_cases: array<StudioEnvCase>;
@group(0) @binding(5) var<storage, read_write> studio_out: array<f32>;

@compute @workgroup_size(64)
fn studio_env_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&studio_cases)) {
        return;
    }
    let c = studio_cases[idx];
    studio_out[idx] = sample_studio_environment(
        vec3<f32>(c.dir_x, c.dir_y, c.dir_z),
        c.lambda_nm,
        c.temp_k,
        c.spot_mult,
        c.exposure,
        c.light_yaw,
        c.light_pitch,
        c.use_d65,
        c.model,
        vec3<f32>(c.observer_x, c.observer_y, c.observer_z),
        vec2<f32>(c.head_shadow_outer_cos, c.head_shadow_inner_cos),
        vec4<f32>(c.tent_walls, c.tent_cards, c.tent_spark, c.tent_ground),
        c.tent_flat,
        c.tray,
        vec3<f32>(c.sky_axis_x, c.sky_axis_y, c.sky_axis_z),
    );
}

// ---------------------------------------------------------------------------------
// Analytic sun NEE: `daylight_sun_cone_direction` / `daylight_sun_nee_pdf` /
// `daylight_sun_factor` against `optics::raytracer::environment::rig`'s `sun_cone_direction` /
// `sun_nee_pdf` / `sun_radiance_factor` -- driven by `environment_check::run_sun_nee`.
// Eight floats per case in, eight out: (sample.xyz, pdf at the sample, pdf at the probe
// direction, sun factor, effective MIS weight at the probe, 0).
// ---------------------------------------------------------------------------------

struct SunNeeCase {
    key_yaw: f32,
    key_pitch: f32,
    u0: f32,
    u1: f32,
    probe_x: f32,
    probe_y: f32,
    probe_z: f32,
    _pad0: f32,
}

@group(0) @binding(12) var<storage, read> sun_nee_cases: array<SunNeeCase>;
@group(0) @binding(13) var<storage, read_write> sun_nee_out: array<f32>;

@compute @workgroup_size(64)
fn sun_nee_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&sun_nee_cases)) {
        return;
    }
    let c = sun_nee_cases[idx];
    let key_dir = studio_rig_key_dir(c.key_yaw, c.key_pitch);
    let dir = daylight_sun_cone_direction(key_dir, c.u0, c.u1);
    let probe = normalize(vec3<f32>(c.probe_x, c.probe_y, c.probe_z));
    let base = idx * 8u;
    sun_nee_out[base + 0u] = dir.x;
    sun_nee_out[base + 1u] = dir.y;
    sun_nee_out[base + 2u] = dir.z;
    sun_nee_out[base + 3u] = daylight_sun_nee_pdf(dir, key_dir);
    sun_nee_out[base + 4u] = daylight_sun_nee_pdf(probe, key_dir);
    sun_nee_out[base + 5u] = daylight_sun_factor(key_dir);
    // The effective MIS weight at the probe for a light weight of 0.25, with no observer and the
    // head shadow off (`[2, 3]` cosines): inside the disc a mix of the sky and the sun, outside
    // it exactly 1.
    sun_nee_out[base + 6u] = daylight_sun_effective_mis(
        0.25, probe, key_dir, vec3<f32>(0.0, 0.0, 0.0), vec2<f32>(2.0, 3.0),
    );
    sun_nee_out[base + 7u] = 0.0;
}

