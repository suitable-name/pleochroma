const RING_LIGHT_COUNT: u32 = 16u;

fn studio_rig_key_dir(light_yaw: f32, light_pitch: f32) -> vec3<f32> {
    let cos_lp = cos(light_pitch);
    let sin_lp = sin(light_pitch);
    let cos_ly = cos(light_yaw);
    let sin_ly = sin(light_yaw);
    return normalize(vec3<f32>(cos_lp * sin_ly, sin_lp, cos_lp * cos_ly));
}

fn studio_rig_fill_dir(light_yaw: f32, light_pitch: f32) -> vec3<f32> {
    let fill_yaw = fma(PI, 0.78, light_yaw);
    let fill_pitch = clamp(light_pitch * 0.65, 0.15, 1.2);
    return normalize(vec3<f32>(cos(fill_pitch) * sin(fill_yaw), sin(fill_pitch), cos(fill_pitch) * cos(fill_yaw)));
}

fn studio_rig_ring_dir(i: u32, light_yaw: f32, sin_lp: f32) -> vec3<f32> {
    let angle = fma(f32(i), PI * 2.0 / f32(RING_LIGHT_COUNT), light_yaw);
    return normalize(vec3<f32>(sin(angle) * 0.75, sin_lp * 0.8, cos(angle) * 0.75));
}

// `optics::raytracer::environment::sample_light_tent`. It needs `studio_rig_ring_dir` for the
// black cards on ring slots 4, 8 and 12, so it lives here, not with the other lit models.
// The direction-only part of the tent (everything except `spec_power * exposure`).
fn light_tent_geometry(
    d: vec3<f32>,
    spot_mult: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    light_yaw: f32,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tent: vec4<f32>,
    tent_flat: f32,
    tray: f32,
) -> f32 {
    // `tent` = (walls, cards, spark, ground) from `TentParams`; at the light tent's own values
    // the products are exact identities (x * 1.0, ground literal 0.02), see the CPU twin.
    // `tent_flat` blends the wall gradient towards its 30-degree value; 0 skips the blend.
    let horizon = horizon_blend(d);
    var walls = fma(0.08, max(d.y, 0.0), 0.14) * tent.x;
    if (tent_flat > 0.0) {
        walls = fma(0.18 * tent.x, tent_flat, walls * (1.0 - tent_flat));
    }
    var card: f32 = 0.0;
    for (var slot: u32 = 4u; slot < RING_LIGHT_COUNT; slot = slot + 4u) {
        let card_dir = studio_rig_ring_dir(slot, light_yaw, sin_lp);
        card = max(card, smoothstep_f32(CARD_OUTER_COS, CARD_INNER_COS, dot(d, card_dir)));
    }
    walls = walls * fma(card * tent.y, -0.9, 1.0);
    let key = smoothstep_f32(TENT_KEY_OUTER_COS, TENT_KEY_INNER_COS, dot(d, key_dir)) * (1.4 * spot_mult);
    let spark = smoothstep_f32(SPARK_OUTER_COS, SPARK_INNER_COS, dot(d, fill_dir)) * (5.0 * spot_mult) * tent.z;
    let vis = observer_visibility(d, observer, shadow);
    let above = ((walls + key) + spark) * (horizon * vis);
    var ground: f32 = tent.w * (1.0 - horizon);
    if (tray > 0.0) {
        // The lit tray replaces the tent's own ground term.
        ground = ((1.0 - horizon) * vis) * tray;
    }
    return above + ground;
}

fn sample_light_tent(
    d: vec3<f32>,
    spec_power: f32,
    spot_mult: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    light_yaw: f32,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tent: vec4<f32>,
    tent_flat: f32,
    tray: f32,
) -> f32 {
    return light_tent_geometry(d, spot_mult, key_dir, fill_dir, sin_lp, light_yaw, observer, shadow, tent, tent_flat, tray)
        * (spec_power * exposure);
}

// The studio rig's wavelength-free terms for one unit direction: the background, the softbox, the
// fill and each ring light the direction hits, in the order the radiance chain adds them (slot 0
// is the background), plus the tray blend. `studio_rig_geometry` is the one writer and resets the
// count on every call; `studio_rig_radiance` reads them; nothing passes them to a function.
const RIG_TERM_SLOTS: u32 = 3u + RING_LIGHT_COUNT;
var<private> RIG_TERM: array<f32, RIG_TERM_SLOTS> = array<f32, RIG_TERM_SLOTS>();
var<private> RIG_TERM_COUNT: u32 = 0u;
var<private> RIG_TRAY_ON: bool = false;
var<private> RIG_HORIZON: f32 = 0.0;
var<private> RIG_TRAY_TERM: f32 = 0.0;

// The direction-only part of `sample_studio_rig`, into `RIG_TERM` and the tray scalars.
fn studio_rig_geometry(
    d: vec3<f32>,
    spot_mult: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    light_yaw: f32,
    tray: f32,
) {
    RIG_TERM_COUNT = 0u;
    RIG_TRAY_ON = false;
    RIG_TERM[0] = max(fma(0.012, fma(d.y, 0.5, 0.5), 0.015), 0.005) * exposure;
    RIG_TERM_COUNT = 1u;

    let key_dot = max(dot(d, key_dir), 0.0);
    if (key_dot > 0.0) {
        RIG_TERM[RIG_TERM_COUNT] = powi_u(key_dot, 28u) * 12.0 * spot_mult * exposure;
        RIG_TERM_COUNT = RIG_TERM_COUNT + 1u;
    }

    let fill_dot = max(dot(d, fill_dir), 0.0);
    if (fill_dot > 0.0) {
        RIG_TERM[RIG_TERM_COUNT] = powi_u(fill_dot, 18u) * 4.5 * exposure;
        RIG_TERM_COUNT = RIG_TERM_COUNT + 1u;
    }

    for (var i: u32 = 0u; i < RING_LIGHT_COUNT; i = i + 1u) {
        let ring_dir = studio_rig_ring_dir(i, light_yaw, sin_lp);
        let ring_dot = max(dot(d, ring_dir), 0.0);
        if (ring_dot > 0.96) {
            let spark = (ring_dot - 0.96) / 0.04;
            RIG_TERM[RIG_TERM_COUNT] = powi_u(spark, 6u) * 22.0 * spot_mult * exposure;
            RIG_TERM_COUNT = RIG_TERM_COUNT + 1u;
        }
    }

    if (tray > 0.0) {
        // The lit tray replaces everything below the horizon:
        // `fma(h, rig, ((g * tray) * exposure) * S)`.
        let horizon = horizon_blend(d);
        RIG_HORIZON = horizon;
        RIG_TRAY_TERM = ((1.0 - horizon) * tray) * exposure;
        RIG_TRAY_ON = true;
    }
}

// The wavelength-dependent chain of `sample_studio_rig` over the terms `studio_rig_geometry`
// left: the same fma steps in the same order.
fn studio_rig_radiance(spec_power: f32) -> f32 {
    var radiance = RIG_TERM[0] * spec_power;
    for (var i: u32 = 1u; i < RIG_TERM_COUNT; i = i + 1u) {
        radiance = fma(RIG_TERM[i], spec_power, radiance);
    }
    if (RIG_TRAY_ON) {
        radiance = fma(RIG_HORIZON, radiance, RIG_TRAY_TERM * spec_power);
    }
    return radiance;
}

fn sample_studio_rig(
    d: vec3<f32>,
    spec_power: f32,
    spot_mult: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    light_yaw: f32,
    tray: f32,
) -> f32 {
    studio_rig_geometry(d, spot_mult, exposure, key_dir, fill_dir, sin_lp, light_yaw, tray);
    return studio_rig_radiance(spec_power);
}

fn studio_dispatch(
    model: u32,
    d: vec3<f32>,
    spec_power: f32,
    spot_mult: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    light_yaw: f32,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tent: vec4<f32>,
    tent_flat: f32,
    tray: f32,
    sky_axis: vec3<f32>,
) -> f32 {
    switch (model) {
        case 1u: {
            return sample_iso_hemisphere(d, spec_power, exposure, observer, shadow, tray, sky_axis);
        }
        case 2u: {
            return sample_light_tent(d, spec_power, spot_mult, exposure, key_dir, fill_dir, sin_lp, light_yaw, observer, shadow, tent, tent_flat, tray);
        }
        case 3u: {
            return sample_daylight_dome(d, spec_power, exposure, key_dir, observer, shadow, tray);
        }
        case 4u: {
            var d65: f32 = 0.0;
            if (tray > 0.0) {
                d65 = d65_relative_spectral_power(spec_power);
            }
            return aset_radiance(d, spec_power, exposure, key_dir, observer, shadow, tray, d65, sky_axis);
        }
        case 5u: {
            return daylight_sun_radiance(d, spec_power, exposure, key_dir, observer, shadow, tray);
        }
        default: {
            return sample_studio_rig(d, spec_power, spot_mult, exposure, key_dir, fill_dir, sin_lp, light_yaw, tray);
        }
    }
}

// `LightingPreset::spectral_power`: the tabulated CIE D65 curve for the D65 presets,
// else a Planckian fit at `studio_temp_k`.
fn studio_spectral_power(lambda_nm: f32) -> f32 {
    if (params.studio_use_d65 != 0u) {
        return d65_relative_spectral_power(lambda_nm);
    }
    return blackbody_spectrum(lambda_nm, params.studio_temp_k);
}

// The unit direction of a studio lookup; a zero or non-finite one is looked up as the zero
// vector (the CPU twin is `normalize_or_zero` in `rig::direction_lighting_base`).
fn studio_direction(v: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    if (l2 > 0.0 && l2 <= 3.402823e38) {
        return normalize(v);
    }
    return vec3<f32>(0.0);
}

// `key_dir`, `fill_dir` and `sin_lp` are constant for a whole ray. The caller computes them once
// per ray and passes them in, rather than once per channel.
fn sample_studio_environment_with_rig(
    dir_in: vec3<f32>,
    lambda_nm: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    observer: vec3<f32>,
) -> f32 {
    let d = studio_direction(dir_in);
    var spec_power = studio_spectral_power(lambda_nm);
    if (params.studio_model == 4u) {
        // The ASET model reads the wavelength itself (`rig::aset_spec_input`).
        spec_power = lambda_nm;
    }

    return studio_dispatch(
        params.studio_model,
        d,
        spec_power,
        params.studio_spot_mult,
        params.studio_exposure,
        key_dir,
        fill_dir,
        sin_lp,
        params.studio_light_yaw,
        observer,
        vec2<f32>(params.head_shadow_outer_cos, params.head_shadow_inner_cos),
        vec4<f32>(params.tent_walls, params.tent_cards, params.tent_spark, params.tent_ground),
        params.tent_flat,
        params.backdrop,
        params.sky_axis.xyz,
    );
}

// `renderer::env_map::EnvironmentMap::{direction_to_uv, sample_bilinear, radiance_at}`, ported op
// for op, including the `fma` chains, to stay within the ULP budget of `environment_check`.

// `hdr_wrap_x`, `hdr_clamp_y` and `hdr_direction_to_uv` are in
// `transport_physics/05_nee_env_sampling.wgsl`.

fn hdr_texel(x: u32, y: u32, width: u32) -> vec3<f32> {
    return hdr_texels[y * width + x].xyz;
}

// `EnvironmentMap::sample_bilinear`: same half-texel offset, wrap/clamp neighbour selection and
// interpolation order.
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

// An HDR texel's RGB at the map's exposure (`params.hdr_exposure`). An exposure of exactly 1.0
// returns the texel untouched. Callers lift the result with `rgb_to_spectral_radiance`. It applies
// to every HDR radiance read: the miss lookup below and the three NEE draws in
// `06_nee_sampling.wgsl`. The pdfs are unchanged.
fn hdr_rgb_at_exposure(rgb: vec3<f32>) -> vec3<f32> {
    let exposure = params.hdr_exposure;
    if (exposure == 1.0) {
        return rgb;
    }
    return rgb * exposure;
}

// The HDR map's yaw as (cos, sin), from `params.hdr_rot_cos` and `hdr_rot_sin`. World-direction
// lookups go through `hdr_world_to_map(.., hdr_rot())`, and directions drawn from the map through
// `hdr_map_to_world(.., hdr_rot())`. The identity (1.0, 0.0) is skipped.
fn hdr_rot() -> vec2<f32> {
    return vec2<f32>(params.hdr_rot_cos, params.hdr_rot_sin);
}

// The HDR map arm of the environment lookup: world direction into the map frame, bilinear RGB,
// the exposure, then the spectral lift with `rgb_to_spectral_radiance`.
fn hdr_env_radiance_at(dir: vec3<f32>, lambda_nm: f32) -> f32 {
    let uv = hdr_direction_to_uv(hdr_world_to_map(dir, hdr_rot()));
    let rgb = hdr_rgb_at_exposure(hdr_env_sample_bilinear(uv.x, uv.y));
    return rgb_to_spectral_radiance(rgb.x, rgb.y, rgb.z, lambda_nm);
}

fn sample_environment_with_rig(
    dir: vec3<f32>,
    lambda_nm: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    observer: vec3<f32>,
) -> f32 {
    if (params.env_mode == 0u) {
        return rgb_to_spectral_radiance(params.l0, params.l0, params.l0, lambda_nm);
    } else if (params.env_mode == 2u) {
        return hdr_env_radiance_at(dir, lambda_nm);
    }
    return sample_studio_environment_with_rig(dir, lambda_nm, key_dir, fill_dir, sin_lp, observer);
}

// One direction, many wavelengths: `sample_environment_geometry` evaluates what does not depend on
// the wavelength once and `sample_environment_radiance` finishes each channel, with the value
// `sample_environment_with_rig` returns for that direction and wavelength. The geometry call is
// the one writer of these scratch values; nothing passes them to a function.
var<private> ENV_DIR: vec3<f32> = vec3<f32>(0.0, 0.0, 0.0);
var<private> ENV_KEY_DIR: vec3<f32> = vec3<f32>(0.0, 0.0, 0.0);
var<private> ENV_FILL_DIR: vec3<f32> = vec3<f32>(0.0, 0.0, 0.0);
var<private> ENV_SIN_LP: f32 = 0.0;
var<private> ENV_OBSERVER: vec3<f32> = vec3<f32>(0.0, 0.0, 0.0);
var<private> ENV_TENT_GEOMETRY: f32 = 0.0;

// True for the studio models that fall to the rig arm of `studio_dispatch`.
fn studio_model_is_rig(model: u32) -> bool {
    return model == 0u || model > 5u;
}

fn sample_environment_geometry(
    dir: vec3<f32>,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    observer: vec3<f32>,
) {
    ENV_DIR = dir;
    ENV_KEY_DIR = key_dir;
    ENV_FILL_DIR = fill_dir;
    ENV_SIN_LP = sin_lp;
    ENV_OBSERVER = observer;
    if (params.env_mode == 0u || params.env_mode == 2u) {
        return;
    }
    let d = studio_direction(dir);
    if (params.studio_model == 2u) {
        ENV_TENT_GEOMETRY = light_tent_geometry(
            d,
            params.studio_spot_mult,
            key_dir,
            fill_dir,
            sin_lp,
            params.studio_light_yaw,
            observer,
            vec2<f32>(params.head_shadow_outer_cos, params.head_shadow_inner_cos),
            vec4<f32>(params.tent_walls, params.tent_cards, params.tent_spark, params.tent_ground),
            params.tent_flat,
            params.backdrop,
        );
    } else if (studio_model_is_rig(params.studio_model)) {
        studio_rig_geometry(
            d,
            params.studio_spot_mult,
            params.studio_exposure,
            key_dir,
            fill_dir,
            sin_lp,
            params.studio_light_yaw,
            params.backdrop,
        );
    }
}

// The radiance of wavelength `lambda_nm` along the direction of the last
// `sample_environment_geometry` call. The models whose wavelength use is not a plain spectral
// power factor (iso hemisphere, daylight dome, ASET, sun) run in full per call.
fn sample_environment_radiance(lambda_nm: f32) -> f32 {
    if (params.env_mode == 0u) {
        return rgb_to_spectral_radiance(params.l0, params.l0, params.l0, lambda_nm);
    } else if (params.env_mode == 2u) {
        return hdr_env_radiance_at(ENV_DIR, lambda_nm);
    }
    if (params.studio_model == 2u) {
        return ENV_TENT_GEOMETRY * (studio_spectral_power(lambda_nm) * params.studio_exposure);
    }
    if (studio_model_is_rig(params.studio_model)) {
        return studio_rig_radiance(studio_spectral_power(lambda_nm));
    }
    return sample_studio_environment_with_rig(ENV_DIR, lambda_nm, ENV_KEY_DIR, ENV_FILL_DIR, ENV_SIN_LP, ENV_OBSERVER);
}

// The dispersion, absorption and polarization helpers (`absorption_band_term`,
// `electric_field_direction`, `isotropic_channel_alpha`, ...) are in `transport_physics/`, which
// `build.rs` concatenates ahead of this file.

