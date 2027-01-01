// Environment-sampling and CMF-integration kernels -- driven by
// `renderer::gpu::environment_check`.
//
// The five kernels behind the five environment checks, each the twin of one CPU function:
// `cmf_main`: `color::cie1931::cie_1931_cmf` (the single source of
// truth for the CIE 1931 CMF, tabulated at 5nm and linearly interpolated -- see that
// module's doc comment for why it is a table, not a fit) and
// `optics::raytracer::environment::d65_relative_spectral_power`;
// `blackbody_main`: `optics::raytracer::blackbody_spectrum`;
// `studio_env_main`: `optics::raytracer::sample_studio_environment`
// (plus the `optics::studio_rig::StudioRig` key/fill/ring directions it depends on);
// `sun_nee_main`: the analytic sun's NEE sampler, pdf and radiance factor, against the
// twins in `optics::raytracer::environment::rig`;
// `hdr_env_radiance_main` (in `environment_b.wgsl`, the same unit):
// `renderer::env_map::EnvironmentMap::radiance_at`.
//
// Every output is a flat `array<f32>` (never `array<vec3<f32>>`/`array<vec2<f32>>`)
// specifically to sidestep WGSL's storage-array element-stride rounding for vec2/vec3
// (`roundUp(align, size)`, which does NOT match a tightly-packed Rust `[f32; N]`) --
// see `renderer::buffers`' module doc comment for the bug class that kind of mismatch
// causes. Multi-component results are written at `idx * N + component`.

const PI: f32 = 3.14159265358979323846;
const RING_LIGHT_COUNT: u32 = 16u;

// Rust's `f32::powi(n)` lowers to exponentiation-by-squaring (LLVM's `llvm.powi`
// intrinsic), not the general `exp(log(x) * n)` path WGSL's `pow()` builtin normally
// takes for a non-integer exponent. Every `powi` call site in the ported CPU code
// (`blackbody_spectrum`'s `.powi(5)`, `sample_studio_environment`'s `.powi(28)`
// /`.powi(18)`/`.powi(6)`) uses this instead of `pow()`, to keep the GPU port on the
// same, tighter-rounding algorithm rather than introducing an avoidable extra source of
// ULP divergence.
fn powi_u(base: f32, exp: u32) -> f32 {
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

// ---------------------------------------------------------------------------------
// cie_1931_cmf
// ---------------------------------------------------------------------------------
//
// CIE 1931 2-degree observer, tabulated at 5nm (CIE 15:2004 Table T.4, 380-780nm)
// and linearly interpolated -- ported identically to shaders/furnace.wgsl and the CMF
// region of shaders/spectral_transport.wgsl. The table is not copied: `build.rs` writes it
// from `color::cie1931::CIE_1931_TABLE`'s data file into every unit that uses it, so only the
// lookup is a copy. Uses the real tabulated observer rather than a Wyman/Sloan/Shirley
// Gaussian-lobe fit, which carries 1-3% XYZ error against it -- see `color::cie1931`'s
// module doc comment. Deliberately plain f32 arithmetic in the same fixed order as that
// Rust function (floor, fraction, `lo + (hi - lo) * t`), no mul_add/fma, no f64
// intermediate anywhere, so this reproduces it bit-for-bit modulo ordinary driver-level
// f32 rounding.

const CIE_15_2004_CMF_START_NM: f32 = 380.0;
const CIE_15_2004_CMF_STEP_NM: f32 = 5.0;
const CIE_15_2004_CMF_LAST_INDEX: u32 = 80u;
// CIE_15_2004_CMF_START_NM + 80.0 * CIE_15_2004_CMF_STEP_NM, precomputed since WGSL
// `const` initializers can't take the table length the way Rust's `CIE_1931_TABLE.len()` can.
const CIE_15_2004_CMF_END_NM: f32 = 780.0;

// The observer table is `cie_tables.cmf` (`@group(0) @binding(220)`); `build.rs` writes the
// declaration into `environment.generated.wgsl` and the host fills the buffer from
// `color/cie1931/table.rs`.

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

@group(0) @binding(0) var<storage, read> cmf_lambdas: array<f32>;
@group(0) @binding(1) var<storage, read_write> cmf_out: array<f32>;
@group(0) @binding(15) var<storage, read_write> d65_out: array<f32>;

// Both table lookups of the `cie_tables` binding for each wavelength: the observer into
// `cmf_out` (three floats each) and the D65 relative power into `d65_out`.
@compute @workgroup_size(64)
fn cmf_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&cmf_lambdas)) {
        return;
    }
    let xyz = cie_1931_cmf(cmf_lambdas[idx]);
    cmf_out[idx * 3u + 0u] = xyz.x;
    cmf_out[idx * 3u + 1u] = xyz.y;
    cmf_out[idx * 3u + 2u] = xyz.z;
    d65_out[idx] = d65_relative_spectral_power(cmf_lambdas[idx]);
}

// ---------------------------------------------------------------------------------
// blackbody_spectrum
// ---------------------------------------------------------------------------------

fn blackbody_spectrum(lambda_nm: f32, temp_k: f32) -> f32 {
    let t_k = max(temp_k, 1000.0);
    let h_c_k: f32 = 14388000.0;
    let exp_val = exp(min(h_c_k / (lambda_nm * t_k), 80.0));
    let exp_560 = exp(min(h_c_k / (560.0 * t_k), 80.0));
    let denom = max(exp_val - 1.0, 1e-6);
    let denom_560 = max(exp_560 - 1.0, 1e-6);
    let ratio = denom_560 / denom;
    return clamp(powi_u(560.0 / lambda_nm, 5u) * ratio, 0.01, 20.0);
}

// The D65 lookup needs correctly rounded division where a floating divide may use a
// rounded reciprocal. The divisor is odd_divisor * 2^binary_shift. The input is zero
// or positive normal and the quotient, when nonzero, is normal in this lookup.
fn d65_divide(value: f32, odd_divisor: u32, base_shift: u32, binary_shift: u32) -> f32 {
    if (value == 0.0) {
        return value;
    }
    let bits = bitcast<u32>(value);
    let implicit_bit = 0x00800000u;
    let significand = (bits & 0x007fffffu) | implicit_bit;
    // Shift just enough to normalize the quotient. Even /100 needs at most 29 numerator bits.
    let needs_bit = (significand << base_shift) < odd_divisor * implicit_bit;
    let shift = base_shift + select(0u, 1u, needs_bit);
    let numerator = significand << shift;
    let quotient = numerator / odd_divisor;
    let remainder = numerator - quotient * odd_divisor;
    // The odd divisor rules out a tie. Addition into the exponent handles a rounding carry.
    let rounded = quotient + select(0u, 1u, 2u * remainder > odd_divisor);
    let exponent = (bits >> 23u) - shift - binary_shift;
    return bitcast<f32>((exponent << 23u) + (rounded - implicit_bit));
}

fn d65_interpolate(frac: f32, v0: f32, v1: f32) -> f32 {
    let power = fma(frac, v1 - v0, v0);
    return d65_divide(power, 25u, 4u, 2u);
}

// CIE 15:2004 table T.3 in the same two segments as the Rust lookup. Each segment has
// its own coordinate origin, and the 560 nm normalization is applied after interpolation.
fn d65_relative_spectral_power(lambda_nm: f32) -> f32 {
    if (lambda_nm < 380.0) {
        let clamped = max(lambda_nm, 300.0);
        let position = d65_divide(clamped - 300.0, 5u, 2u, 1u);
        let index = min(u32(floor(position)), 7u);
        let frac = position - f32(index);
        return d65_interpolate(frac, cie_tables.d65_uv[index].x, cie_tables.d65_uv[index + 1u].x);
    }
    let clamped = clamp(lambda_nm, 380.0, 780.0);
    let position = d65_divide(clamped - 380.0, 5u, 2u, 1u);
    let index = min(u32(floor(position)), 39u);
    let frac = position - f32(index);
    return d65_interpolate(frac, cie_tables.d65[index].x, cie_tables.d65[index + 1u].x);
}

struct BlackbodyCase {
    lambda_nm: f32,
    temp_k: f32,
}

@group(0) @binding(2) var<storage, read> blackbody_cases: array<BlackbodyCase>;
@group(0) @binding(3) var<storage, read_write> blackbody_out: array<f32>;

@compute @workgroup_size(64)
fn blackbody_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&blackbody_cases)) {
        return;
    }
    let c = blackbody_cases[idx];
    blackbody_out[idx] = blackbody_spectrum(c.lambda_nm, c.temp_k);
}

// ---------------------------------------------------------------------------------
// sample_studio_environment (+ StudioRig)
// ---------------------------------------------------------------------------------

struct StudioEnvCase {
    dir_x: f32,
    dir_y: f32,
    dir_z: f32,
    lambda_nm: f32,
    temp_k: f32,
    spot_mult: f32,
    exposure: f32,
    light_yaw: f32,
    light_pitch: f32,
    model: f32,
    // Backdrop tray radiance at exposure 1 (`EnvironmentSource::Studio::backdrop`); 0 = As Lit.
    tray: f32,
    // Non-zero: tabulated D65 spectrum, zero: Planckian law (the `LightingPreset::Daylight`
    // choice); see `renderer::gpu::environment_check::build_studio_env_cases`.
    use_d65: f32,
    // Unit direction towards the eye for the lit models' head shadow; zero disables it.
    observer_x: f32,
    observer_y: f32,
    observer_z: f32,
    _pad2: f32,
    // Head-shadow cone as two cosines (`head_shadow_cosines`), evaluated on the CPU.
    head_shadow_outer_cos: f32,
    head_shadow_inner_cos: f32,
    // CPU-only: the degrees the cosines came from (the shader never reads it).
    head_shadow_deg: f32,
    _pad3: f32,
    // The light tent's per-preset knobs (`TentParams`): walls scale, card strength, spark
    // flag, ground radiance.
    tent_walls: f32,
    tent_cards: f32,
    tent_spark: f32,
    tent_ground: f32,
    // `TentParams::flat`.
    tent_flat: f32,
    // The unit zenith of the two viewer lightings (`EnvironmentSource::sky_axis`), at
    // offsets 100, 104 and 108.
    sky_axis_x: f32,
    sky_axis_y: f32,
    sky_axis_z: f32,
}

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

// optics::raytracer::environment -- the lit lighting models (`LightingModel::
// IsoHemisphere` / `LightTent` / `DaylightDome`), transcribed operation for operation
// (`fma` for `mul_add`, explicit squarings where the CPU squares, the literal
// `smoothstep`) so `run_studio_env` holds its ULP budget. The cone cosines
// are the same decimal literals as the Rust constants. The head-shadow cone is a scene
// parameter threaded in as `shadow` = (outer, inner).
const TENT_KEY_OUTER_COS: f32 = 0.7660444;
const TENT_KEY_INNER_COS: f32 = 0.9396926;
const SPARK_OUTER_COS: f32 = 0.9961947;
const SPARK_INNER_COS: f32 = 0.9993908;
const CARD_OUTER_COS: f32 = 0.898794;
const CARD_INNER_COS: f32 = 0.9612617;

fn smoothstep_f32(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * fma(-2.0, t, 3.0);
}

// 1.0 where `d` sees past the observer, 0.0 inside the head-shadow cone around
// `observer` (the unit direction towards the eye; a zero vector disables it).
fn observer_visibility(d: vec3<f32>, observer: vec3<f32>, shadow: vec2<f32>) -> f32 {
    return 1.0 - smoothstep_f32(shadow.x, shadow.y, dot(d, observer));
}

// `rig::horizon_blend_cos`: the blend of a direction whose cosine to the zenith is `c`.
fn horizon_blend_cos(c: f32) -> f32 {
    return smoothstep_f32(-0.05, 0.05, c);
}

// The blend about the table's zenith `+y`, for the lightings that do not follow the viewer.
fn horizon_blend(d: vec3<f32>) -> f32 {
    return horizon_blend_cos(d.y);
}

// `sky_axis` is the unit zenith of the dome (`rig::height_about`).
fn sample_iso_hemisphere(d: vec3<f32>, spec_power: f32, exposure: f32, observer: vec3<f32>, shadow: vec2<f32>, tray: f32, sky_axis: vec3<f32>) -> f32 {
    let horizon = horizon_blend_cos(dot(d, sky_axis));
    let vis = observer_visibility(d, observer, shadow);
    if (tray > 0.0) {
        // Lit tray below the horizon: `fma((1 - h) * vis, tray, h * vis)`.
        let factor = fma((1.0 - horizon) * vis, tray, horizon * vis);
        return factor * (spec_power * exposure);
    }
    return (horizon * vis) * (spec_power * exposure);
}

fn sample_daylight_dome(
    d: vec3<f32>,
    spec_power: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tray: f32,
) -> f32 {
    let horizon = horizon_blend(d);
    let sun_dot = dot(d, key_dir);
    let sky = fma(0.08, 1.0 - max(d.y, 0.0), 0.10);
    let glow = max(sun_dot, 0.0);
    let glow2 = glow * glow;
    let glow4 = glow2 * glow2;
    let aureole = (glow4 * glow4) * 0.30;
    let vis = observer_visibility(d, observer, shadow);
    let above = (sky + aureole) * (horizon * vis);
    var ground: f32 = 0.04 * (1.0 - horizon);
    if (tray > 0.0) {
        // The lit tray replaces the ground term (same observer treatment as the sky).
        ground = ((1.0 - horizon) * vis) * tray;
    }
    return (above + ground) * (spec_power * exposure);
}

// ASET-style contrast view (model id 4): `optics::raytracer::environment::rig::aset_radiance`.
// `spec_power` is the wavelength in nm here (the callers pass it for model 4), not an
// illuminant power. Zones by `dot(d, sky_axis)` = sin(elevation) about the sky axis: green
// 0-45, red 45-75, blue 75-90.
const ASET_RED_NM: f32 = 610.0;
const ASET_GREEN_NM: f32 = 540.0;
const ASET_BLUE_NM: f32 = 460.0;
const ASET_SIGMA_NM: f32 = 8.493218;
const ASET_RED_GAIN: f32 = 8.0;
const ASET_GREEN_GAIN: f32 = 5.0;
const ASET_BLUE_GAIN: f32 = 16.0;
const ASET_EDGE_45_LO: f32 = 0.6871068;
const ASET_EDGE_45_HI: f32 = 0.7271068;
const ASET_EDGE_75_LO: f32 = 0.9459258;
const ASET_EDGE_75_HI: f32 = 0.9859258;

fn aset_band(lambda_nm: f32, centre_nm: f32) -> f32 {
    let z = (lambda_nm - centre_nm) / ASET_SIGMA_NM;
    return exp(-0.5 * z * z);
}

fn aset_radiance(
    d: vec3<f32>,
    spec_power: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tray: f32,
    d65: f32,
    sky_axis: vec3<f32>,
) -> f32 {
    let height = dot(d, sky_axis);
    let horizon = horizon_blend_cos(height);
    let s45 = smoothstep_f32(ASET_EDGE_45_LO, ASET_EDGE_45_HI, height);
    let s75 = smoothstep_f32(ASET_EDGE_75_LO, ASET_EDGE_75_HI, height);
    let red = (s45 * (1.0 - s75)) * horizon;
    let green = (1.0 - s45) * horizon;
    let blue = s75 * horizon;
    let r = (red * aset_band(spec_power, ASET_RED_NM)) * ASET_RED_GAIN;
    let g = (green * aset_band(spec_power, ASET_GREEN_NM)) * ASET_GREEN_GAIN;
    let b = (blue * aset_band(spec_power, ASET_BLUE_NM)) * ASET_BLUE_GAIN;
    let banded = ((r + g) + b) * exposure;
    if (tray > 0.0) {
        // A neutral D65 tray (`d65` = `d65_relative_spectral_power(lambda)`, supplied by the
        // caller so this prelude unit stays self-contained); ASET ignores the observer.
        let tray_ground = (1.0 - horizon) * tray;
        return fma(tray_ground * d65, exposure, banded);
    }
    return banded;
}

// Daylight sky plus a physically bright direct sun (model id 5):
// `optics::raytracer::environment::rig::daylight_sun_radiance`, see the derivation of the
// disc constants above `SUN_DISC_COS` there. The sky is `sample_daylight_dome`'s, the sun a
// hard-edged 0.27 degree disc of radiance 40000 (fading with the horizon at the key
// direction, not with the head shadow). The constants are the same literals as the Rust
// ones: `SUN_DISC_COS` is cos(0.27 deg) as an f32 (= 1 - 186 * 2^-24).
const SUN_DISC_COS: f32 = 0.9999889;
const SUN_ONE_MINUS_COS: f32 = 0.0000110864639;
const SUN_SOLID_ANGLE: f32 = 0.000069658306;
const SUN_RADIANCE: f32 = 40000.0;

// `rig::sun_radiance_factor`.
fn daylight_sun_factor(key_dir: vec3<f32>) -> f32 {
    return SUN_RADIANCE * smoothstep_f32(0.0, 0.05, key_dir.y);
}

fn daylight_sun_radiance(
    d: vec3<f32>,
    spec_power: f32,
    exposure: f32,
    key_dir: vec3<f32>,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tray: f32,
) -> f32 {
    let horizon = horizon_blend(d);
    let sun_dot = dot(d, key_dir);
    let sky = fma(0.08, 1.0 - max(d.y, 0.0), 0.10);
    let glow = max(sun_dot, 0.0);
    let glow2 = glow * glow;
    let glow4 = glow2 * glow2;
    let aureole = (glow4 * glow4) * 0.30;
    let vis = observer_visibility(d, observer, shadow);
    let above = (sky + aureole) * (horizon * vis);
    var ground: f32 = 0.04 * (1.0 - horizon);
    if (tray > 0.0) {
        // The lit tray replaces the ground term; the sun disc below is unchanged.
        ground = ((1.0 - horizon) * vis) * tray;
    }
    var sun: f32 = 0.0;
    if (sun_dot >= SUN_DISC_COS) {
        sun = daylight_sun_factor(key_dir);
    }
    return ((above + ground) + sun) * (spec_power * exposure);
}

// `rig::sun_cone_direction`: a direction uniform over the sun disc about `key_dir`
// (equal-area cone sampling) from two uniform [0, 1] randoms. Self-contained (no other
// piece's basis helper), so the copy in the megakernel is textually identical.
fn daylight_sun_cone_direction(key_dir: vec3<f32>, u0: f32, u1: f32) -> vec3<f32> {
    let one_minus_cos = u0 * SUN_ONE_MINUS_COS;
    let cos_t = 1.0 - one_minus_cos;
    let sin_t = sqrt(max(one_minus_cos * (2.0 - one_minus_cos), 0.0));
    let phi = 2.0 * 3.14159265358979323846 * u1;
    let sin_p = sin(phi);
    let cos_p = cos(phi);
    var a = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(key_dir.x) > 0.9) {
        a = vec3<f32>(0.0, 1.0, 0.0);
    }
    let perp = a - key_dir * dot(key_dir, a);
    let perp_len = length(perp);
    var t = vec3<f32>(0.0, 0.0, 0.0);
    if (perp_len > 0.0) {
        t = perp / perp_len;
    }
    let b = cross(key_dir, t);
    let dir = t * (sin_t * cos_p) + b * (sin_t * sin_p) + key_dir * cos_t;
    let dir_len = length(dir);
    if (dir_len > 0.0) {
        return dir / dir_len;
    }
    return vec3<f32>(0.0, 0.0, 0.0);
}

// `rig::sun_nee_pdf`: the solid-angle pdf of `daylight_sun_cone_direction` at the unit
// direction `dir` -- 1 / solid angle inside the disc, 0 outside it and while the horizon fade has
// switched the sun off (no light-sampling technique then).
fn daylight_sun_nee_pdf(dir: vec3<f32>, key_dir: vec3<f32>) -> f32 {
    if (dot(dir, key_dir) >= SUN_DISC_COS && daylight_sun_factor(key_dir) > 0.0) {
        return 1.0 / SUN_SOLID_ANGLE;
    }
    return 0.0;
}

// `rig::daylight_sun_effective_mis`: the weight a path-sampled escape along the unit
// direction `d` gives its radiance in the daylight-sun model when the sun's light sampling has the
// balance weight `light_weight`. Light sampling draws the sun disc only, so only the sun's share
// of the radiance takes it: (rest + w * sun) / (rest + sun), with rest = sky + aureole + ground.
// Outside the disc, or with the sun switched off by the horizon fade, the weight is 1.
fn daylight_sun_effective_mis(
    light_weight: f32,
    d: vec3<f32>,
    key_dir: vec3<f32>,
    observer: vec3<f32>,
    shadow: vec2<f32>,
) -> f32 {
    let sun_dot = dot(d, key_dir);
    if (sun_dot < SUN_DISC_COS) {
        return 1.0;
    }
    let sun = daylight_sun_factor(key_dir);
    if (sun <= 0.0) {
        return 1.0;
    }
    let horizon = horizon_blend(d);
    let sky = fma(0.08, 1.0 - max(d.y, 0.0), 0.10);
    let glow = max(sun_dot, 0.0);
    let glow2 = glow * glow;
    let glow4 = glow2 * glow2;
    let aureole = (glow4 * glow4) * 0.30;
    let vis = observer_visibility(d, observer, shadow);
    let above = (sky + aureole) * (horizon * vis);
    let ground = 0.04 * (1.0 - horizon);
    let rest = above + ground;
    return fma(light_weight, sun, rest) / (rest + sun);
}

// optics::raytracer::environment::sample_light_tent -- needs `studio_rig_ring_dir` for
// the three black cards on ring slots 4/8/12, so it lives here rather than in the shared
// prelude with the other lit models.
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

// The unit direction of a studio lookup; a zero or non-finite one is looked up as the zero
// vector (the CPU twin is `normalize_or_zero` in `rig::direction_lighting_base`).
fn studio_direction(v: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    if (l2 > 0.0 && l2 <= 3.402823e38) {
        return normalize(v);
    }
    return vec3<f32>(0.0);
}

fn sample_studio_environment(
    dir_in: vec3<f32>,
    lambda_nm: f32,
    temp_k: f32,
    spot_mult: f32,
    exposure: f32,
    light_yaw: f32,
    light_pitch: f32,
    use_d65: f32,
    model: f32,
    observer: vec3<f32>,
    shadow: vec2<f32>,
    tent: vec4<f32>,
    tent_flat: f32,
    tray: f32,
    sky_axis: vec3<f32>,
) -> f32 {
    let d = studio_direction(dir_in);
    var spec_power: f32 = 0.0;
    if (use_d65 != 0.0) {
        spec_power = d65_relative_spectral_power(lambda_nm);
    } else {
        spec_power = blackbody_spectrum(lambda_nm, temp_k);
    }
    if (u32(model) == 4u) {
        // The ASET model reads the wavelength itself (`rig::aset_spec_input`).
        spec_power = lambda_nm;
    }

    let key_dir = studio_rig_key_dir(light_yaw, light_pitch);
    let fill_dir = studio_rig_fill_dir(light_yaw, light_pitch);
    let sin_lp = sin(light_pitch);

    return studio_dispatch(
        u32(model),
        d,
        spec_power,
        spot_mult,
        exposure,
        key_dir,
        fill_dir,
        sin_lp,
        light_yaw,
        observer,
        shadow,
        tent,
        tent_flat,
        tray,
        sky_axis,
    );
}

