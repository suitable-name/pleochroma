// Lighting twins copied from the spectral rig; independent bindings.
fn wt_powi_u(base: f32, exp: u32) -> f32 {
    var result: f32 = 1.0;
    var b: f32 = base;
    var e: u32 = exp;
    loop {
        if (e == 0u) {
            break;
        }
        if ((e & 1u) == 1u) {
            result = result * b;
        }
        b = b * b;
        e = e >> 1u;
    }
    return result;
}

// optics::raytracer::environment -- the lit lighting models (`LightingModel::
// IsoHemisphere` / `LightTent` / `DaylightDome`), transcribed operation for operation
// (`fma` for `mul_add`, explicit squarings where the CPU squares, the literal
// `smoothstep`) so `run_studio_env` holds its ULP budget. The cone cosines
// are the same decimal literals as the Rust constants. The head-shadow cone is a scene
// parameter (`EnvironmentSource::Studio::head_shadow_deg`), evaluated to two cosines on the
// CPU (`head_shadow_cosines`) and threaded in as `shadow` = (outer, inner).
const wt_TENT_KEY_OUTER_COS: f32 = 0.7660444;
const wt_TENT_KEY_INNER_COS: f32 = 0.9396926;
const wt_SPARK_OUTER_COS: f32 = 0.9961947;
const wt_SPARK_INNER_COS: f32 = 0.9993908;
const wt_CARD_OUTER_COS: f32 = 0.898794;
const wt_CARD_INNER_COS: f32 = 0.9612617;

fn wt_smoothstep_f32(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * fma(-2.0, t, 3.0);
}

// 1.0 where `d` sees past the observer, 0.0 inside the head-shadow cone around
// `observer` (the unit direction towards the eye; a zero vector disables it).
fn wt_observer_visibility(d: vec3<f32>, observer: vec3<f32>, shadow: vec2<f32>) -> f32 {
    return 1.0 - wt_smoothstep_f32(shadow.x, shadow.y, dot(d, observer));
}

// `rig::horizon_blend_cos`: the blend of a direction whose cosine to the zenith is `c`.
fn wt_horizon_blend_cos(c: f32) -> f32 {
    return wt_smoothstep_f32(-0.05, 0.05, c);
}

fn wt_horizon_blend(d: vec3<f32>) -> f32 {
    return wt_horizon_blend_cos(d.y);
}

// `rig::height_about`: the height of `d` above the horizon of the sky about `axis`. Over the
// table it is `d.y` itself, as on the CPU: a `dot` with (0, 1, 0) would turn a -0.0 into +0.0
// and a non-finite `d.x` or `d.z` into NaN.
fn wt_height_about(d: vec3<f32>, axis: vec3<f32>) -> f32 {
    if (all(axis == vec3<f32>(0.0, 1.0, 0.0))) {
        return d.y;
    }
    return dot(d, axis);
}

// `tray` is the backdrop tray radiance at exposure 1 (`EnvironmentSource::Studio::backdrop`,
// uploaded in `values.z`; 0 = As Lit, the preset's own ground). The `tray > 0.0` branches
// mirror the CPU `_tray` expressions (and the transport units' twins) operation for
// operation; the As Lit expressions are untouched.
fn wt_sample_iso_hemisphere(d: vec3<f32>, spec_power: f32, exposure: f32, observer: vec3<f32>, shadow: vec2<f32>, tray: f32, axis: vec3<f32>) -> f32 {
    let horizon = wt_horizon_blend_cos(wt_height_about(d, axis));
    let vis = wt_observer_visibility(d, observer, shadow);
    if (tray > 0.0) {
        // Lit tray below the horizon: `fma((1 - h) * vis, tray, h * vis)`.
        let factor = fma((1.0 - horizon) * vis, tray, horizon * vis);
        return factor * (spec_power * exposure);
    }
    return (horizon * vis) * (spec_power * exposure);
}

fn wt_sample_daylight_dome(
    d: vec3<f32>,
    spec_power: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tray: f32,
) -> f32 {
    let horizon = wt_horizon_blend(d);
    let sun_dot = dot(d, key_dir);
    let sky = fma(0.08, 1.0 - max(d.y, 0.0), 0.10);
    let glow = max(sun_dot, 0.0);
    let glow2 = glow * glow;
    let glow4 = glow2 * glow2;
    let aureole = (glow4 * glow4) * 0.30;
    let vis = wt_observer_visibility(d, observer, shadow);
    let above = (sky + aureole) * (horizon * vis);
    var ground: f32 = 0.04 * (1.0 - horizon);
    if (tray > 0.0) {
        // The lit tray replaces the ground term (same observer treatment as the sky).
        ground = ((1.0 - horizon) * vis) * tray;
    }
    return (above + ground) * (spec_power * exposure);
}

// Daylight sky plus a physically bright direct sun (model id 5):
// `optics::raytracer::environment::rig::daylight_sun_radiance`, see the derivation of the
// disc constants above `wt_SUN_DISC_COS` there. The sky is `wt_sample_daylight_dome`'s, the sun a
// hard-edged 0.27 degree disc of radiance 40000 (fading with the horizon at the key
// direction, not with the head shadow). The constants are the same literals as the Rust
// ones: `wt_SUN_DISC_COS` is cos(0.27 deg) as an f32 (= 1 - 186 * 2^-24).
const wt_SUN_DISC_COS: f32 = 0.9999889;
const wt_SUN_RADIANCE: f32 = 40000.0;

// `rig::sun_radiance_factor`.
fn wt_daylight_sun_factor(key_dir: vec3<f32>) -> f32 {
    return wt_SUN_RADIANCE * wt_smoothstep_f32(0.0, 0.05, key_dir.y);
}

fn wt_daylight_sun_radiance(
    d: vec3<f32>,
    spec_power: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tray: f32,
) -> f32 {
    let horizon = wt_horizon_blend(d);
    let sun_dot = dot(d, key_dir);
    let sky = fma(0.08, 1.0 - max(d.y, 0.0), 0.10);
    let glow = max(sun_dot, 0.0);
    let glow2 = glow * glow;
    let glow4 = glow2 * glow2;
    let aureole = (glow4 * glow4) * 0.30;
    let vis = wt_observer_visibility(d, observer, shadow);
    let above = (sky + aureole) * (horizon * vis);
    var ground: f32 = 0.04 * (1.0 - horizon);
    if (tray > 0.0) {
        // The lit tray replaces the ground term; the sun disc below is unchanged.
        ground = ((1.0 - horizon) * vis) * tray;
    }
    var sun: f32 = 0.0;
    if (sun_dot >= wt_SUN_DISC_COS) {
        sun = wt_daylight_sun_factor(key_dir);
    }
    return ((above + ground) + sun) * (spec_power * exposure);
}

const wt_RING_LIGHT_COUNT: u32 = 16u;

fn wt_studio_rig_ring_dir(i: u32) -> vec3<f32> {
    // CPU-prepared directions eliminate cross-device trig variation in the rig.
    return wt.ring_dirs[i].xyz;
}

// Light-tent model (`LightingModel::LightTent`). Needs `wt_studio_rig_ring_dir` for the three
// black cards on ring slots 4/8/12, so it lives here rather than in the shared lighting prelude.
fn wt_sample_light_tent(
    d: vec3<f32>,
    spec_power: f32,
    spot_mult: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tent: vec4<f32>,
    tent_flat: f32,
    tray: f32,
) -> f32 {
    // `tent` = (walls, cards, spark, ground) = `TentParams`: exact identities at the light
    // tent's own values (x * 1.0, and the ground literal 0.02), see the CPU twin.
    // `tent_flat` blends the wall gradient towards its 30-degree value (0 = skipped).
    let horizon = wt_horizon_blend(d);
    var walls = fma(0.08, max(d.y, 0.0), 0.14) * tent.x;
    if (tent_flat > 0.0) {
        walls = fma(0.18 * tent.x, tent_flat, walls * (1.0 - tent_flat));
    }
    var card: f32 = 0.0;
    for (var slot: u32 = 4u; slot < wt_RING_LIGHT_COUNT; slot = slot + 4u) {
        let card_dir = wt_studio_rig_ring_dir(slot);
        card = max(card, wt_smoothstep_f32(wt_CARD_OUTER_COS, wt_CARD_INNER_COS, dot(d, card_dir)));
    }
    walls = walls * fma(card * tent.y, -0.9, 1.0);
    let key = wt_smoothstep_f32(wt_TENT_KEY_OUTER_COS, wt_TENT_KEY_INNER_COS, dot(d, key_dir)) * (1.4 * spot_mult);
    let spark = wt_smoothstep_f32(wt_SPARK_OUTER_COS, wt_SPARK_INNER_COS, dot(d, fill_dir)) * (5.0 * spot_mult) * tent.z;
    let vis = wt_observer_visibility(d, observer, shadow);
    let above = ((walls + key) + spark) * (horizon * vis);
    var ground: f32 = tent.w * (1.0 - horizon);
    if (tray > 0.0) {
        // The lit tray replaces the tent's own ground term.
        ground = ((1.0 - horizon) * vis) * tray;
    }
    return (above + ground) * (spec_power * exposure);
}

fn wt_sample_studio_rig(
    d: vec3<f32>,
    spec_power: f32,
    spot_mult: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    tray: f32,
) -> f32 {
    let bg_val = max(fma(0.012, fma(d.y, 0.5, 0.5), 0.015), 0.005) * exposure;
    var radiance = bg_val * spec_power;

    let key_dot = max(dot(d, key_dir), 0.0);
    if (key_dot > 0.0) {
        let softbox = wt_powi_u(key_dot, 28u) * 12.0 * spot_mult * exposure;
        radiance = fma(softbox, spec_power, radiance);
    }

    let fill_dot = max(dot(d, fill_dir), 0.0);
    if (fill_dot > 0.0) {
        let fill = wt_powi_u(fill_dot, 18u) * 4.5 * exposure;
        radiance = fma(fill, spec_power, radiance);
    }

    for (var i: u32 = 0u; i < wt_RING_LIGHT_COUNT; i = i + 1u) {
        let ring_dir = wt_studio_rig_ring_dir(i);
        let ring_dot = max(dot(d, ring_dir), 0.0);
        if (ring_dot > 0.96) {
            let spark = (ring_dot - 0.96) / 0.04;
            let intensity = wt_powi_u(spark, 6u) * 22.0 * spot_mult * exposure;
            radiance = fma(intensity, spec_power, radiance);
        }
    }

    if (tray > 0.0) {
        // The lit tray replaces everything below the horizon:
        // `fma(h, rig, ((g * tray) * exposure) * S)`.
        let horizon = wt_horizon_blend(d);
        radiance = fma(horizon, radiance, (((1.0 - horizon) * tray) * exposure) * spec_power);
    }

    return radiance;
}

fn wt_studio_dispatch(
    model: u32,
    d: vec3<f32>,
    spec_power: f32,
    spot_mult: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tent: vec4<f32>,
    tent_flat: f32,
    tray: f32,
    axis: vec3<f32>,
) -> f32 {
    // Model 4 (ASET) never reaches this function in the Ray-Traced unit: its environment is the
    // CPU-built 1024-row table (`wt.modes.y == 1`), which the CPU builds from the tray-aware
    // lookup, so the tray needs no shader arithmetic here.
    switch (model) {
        case 1u: {
            return wt_sample_iso_hemisphere(d, spec_power, exposure, observer, shadow, tray, axis);
        }
        case 2u: {
            return wt_sample_light_tent(d, spec_power, spot_mult, exposure, key_dir, fill_dir, observer, shadow, tent, tent_flat, tray);
        }
        case 3u: {
            return wt_sample_daylight_dome(d, spec_power, exposure, key_dir, observer, shadow, tray);
        }
        case 5u: {
            return wt_daylight_sun_radiance(d, spec_power, exposure, key_dir, observer, shadow, tray);
        }
        default: {
            return wt_sample_studio_rig(d, spec_power, spot_mult, exposure, key_dir, fill_dir, tray);
        }
    }
}

