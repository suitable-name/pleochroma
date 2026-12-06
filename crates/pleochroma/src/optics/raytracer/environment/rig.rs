//! Numerically evaluates radiance for a sampled direction.
//!
//! The analytic studio rig's per-model falloff shapes
//! ([`sample_studio_environment_with_rig`] and its
//! `Studio`/`IsoHemisphere`/`LightTent`/`DaylightDome` arms), the observer head-shadow
//! and horizon blends they share, the lit backdrop tray every escape sees below the
//! horizon (`tray > 0.0`; see `tray.rs`). Next-event-estimation lives in `nee.rs`.
//!
//! The origin-aware lookups ([`sample_environment_channels_at`],
//! [`sample_environment_channel_at`]) add the stone's shadow on the paper: below the horizon
//! and with a tray they scale the tray radiance per channel by the `tray_shadow` map's ratio
//! where the ray lands, and are bit-identical to the directional lookups otherwise.

use super::{
    DEFAULT_HEAD_SHADOW_COSINES, EnvironmentSource, LightingModel, LightingPreset,
    LightingRigParams, d65_relative_spectral_power, head_shadow_cosines,
    sun::{SUN_DISC_COS, sun_radiance_factor},
};
use crate::optics::studio_rig::RING_LIGHT_COUNT;
use glam::Vec3;
use std::cell::Cell;

thread_local! {
    /// The last head-shadow size this thread asked [`head_shadow_cosines_cached`] for, as bits,
    /// with its cosine pair.
    static LAST_HEAD_SHADOW: Cell<Option<(u32, [f32; 2])>> = const { Cell::new(None) };
}

/// [`head_shadow_cosines`], remembered per thread for the size of the last call: a frame looks
/// up every escape with one size, so the two `cos` calls of a non-default size run once, and the
/// pair is the same bits.
fn head_shadow_cosines_cached(deg: f32) -> [f32; 2] {
    let bits = deg.to_bits();
    LAST_HEAD_SHADOW.with(|last| match last.get() {
        Some((cached, pair)) if cached == bits => pair,
        _ => {
            let pair = head_shadow_cosines(deg);
            last.set(Some((bits, pair)));
            pair
        }
    })
}

/// Spectral radiance of channel `lambda_nm` for a missed ray in direction `dir`.
///
/// Keeps the `HdrMap` arm out of `trace_spectral_ray`'s miss branch.
///
/// The `HdrMap` arm is the map's bilinear RGB at `dir` (`EnvironmentMap::radiance_rgb_rotated`)
/// at the source's exposure ([`hdr_rgb_at_exposure`](super::hdr_rgb_at_exposure)), then the
/// spectral lift. This equals `EnvironmentMap::radiance_at` at exposure `1.0` with no
/// rotation. WGSL twin: `hdr_env_radiance_at`.
///
/// `studio_rig` is built once per ray by the trace and borrowed here. `observer` is the unit
/// direction from the stone towards the eye (see
/// [`sample_studio_environment_observed`](super::sample_studio_environment_observed)). Both
/// are unused for `HdrMap`.
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio_rig` is `None`. The trace builds the rig
/// for exactly the `Studio` environments (`transport/inner/bounce_body.rs`), so every caller
/// in the tracer holds it.
#[inline]
pub fn sample_environment_channel(
    environment: EnvironmentSource<'_>,
    dir: Vec3,
    lambda_nm: f32,
    studio_rig: Option<&crate::optics::studio_rig::StudioRig>,
    observer: Vec3,
) -> f32 {
    match environment {
        EnvironmentSource::Studio {
            preset,
            exposure,
            head_shadow_deg,
            backdrop,
            ..
        } => {
            let rig = studio_rig
                .expect("sample_environment_channel: Studio environment needs a pre-built rig");
            sample_studio_environment_with_rig_shadow_tray(
                dir,
                lambda_nm,
                preset,
                exposure,
                rig,
                observer,
                head_shadow_cosines_cached(head_shadow_deg),
                backdrop,
            )
        }
        EnvironmentSource::HdrMap {
            map,
            exposure,
            rotation,
        } => crate::renderer::env_map::rgb_to_spectral_radiance(
            super::hdr_rgb_at_exposure(map.radiance_rgb_rotated(dir, rotation), exposure),
            lambda_nm,
        ),
    }
}

/// Cone-half-angle cosines of the lit models. Literal values, never computed, so the CPU and
/// the WGSL twins use identical bits.
///
/// The observer head shadow is not one of these: it is the scene parameter
/// `EnvironmentSource::Studio::head_shadow_deg` (default 16 degrees), evaluated once to an
/// `[outer, inner]` pair by [`head_shadow_cosines`](super::head_shadow_cosines). The sun disc
/// is `sun::SUN_DISC_COS`.
///
/// Light tent overhead softbox: full within 20 degrees of the key, gone by 40.
const TENT_KEY_OUTER_COS: f32 = 0.766_044_4;
const TENT_KEY_INNER_COS: f32 = 0.939_692_6;
/// Light tent spark light (a bare bulb at the fill position): full within 2 degrees,
/// gone by 5.
const SPARK_OUTER_COS: f32 = 0.996_194_7;
const SPARK_INNER_COS: f32 = 0.999_390_8;
/// Light tent black cards: fully black within 16 degrees of a card centre, gone by 26.
const CARD_OUTER_COS: f32 = 0.898_794;
const CARD_INNER_COS: f32 = 0.961_261_7;
/// The ring positions (see `StudioRig::ring_dirs`) carrying the three black cards: 90,
/// 180 and 270 degrees around from the key light, at the ring's own elevation.
const CARD_RING_SLOTS: [usize; 3] = [4, 8, 12];

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (-2.0f32).mul_add(t, 3.0)
}

/// `1.0` where direction `d` sees past the observer, falling to `0.0` inside the
/// head-shadow cone around `observer` (see
/// [`sample_studio_environment_observed`](super::sample_studio_environment_observed)).
fn observer_visibility(d: Vec3, observer: Vec3, shadow: [f32; 2]) -> f32 {
    1.0 - smoothstep(shadow[0], shadow[1], d.dot(observer))
}

/// `0.0` below the girdle plane, `1.0` above, blended over `-0.05..0.05` in `d.y` so
/// the horizon never aliases.
pub fn horizon_blend(d: Vec3) -> f32 {
    smoothstep(-0.05, 0.05, d.y)
}

/// One direction's lighting with every wavelength-independent factor already evaluated.
///
/// Only the illuminant's spectral power differs between the channels that look at the
/// same direction, so the geometry (normalisation, dot products, `powi`s, smoothsteps) is
/// built once per direction and [`Self::radiance`] finishes each channel with the same
/// multiplies and fused multiply-adds, in the same order, as the WGSL twin.
#[derive(Clone, Copy)]
enum DirectionLighting {
    /// The analytic studio rig: the backdrop term plus the key, fill and ring intensities
    /// that passed their thresholds, each already scaled by exposure.
    Rig {
        /// Backdrop intensity (multiplied by the spectral power, not fused).
        bg_val: f32,
        /// Key softbox intensity, `None` when `d` is not in the key's forward hemisphere.
        softbox: Option<f32>,
        /// Fill softbox intensity, `None` when `d` is not in the fill's forward hemisphere.
        fill: Option<f32>,
        /// Intensities of the ring emitters whose `dot > 0.96`, in ring order.
        ring: [f32; RING_LIGHT_COUNT],
        /// How many leading entries of `ring` are live.
        ring_len: usize,
        /// The tray, `Some((horizon, ground))` only with `tray > 0.0`: `horizon` is the
        /// horizon blend and `ground` is `((1 - horizon) * tray) * exposure`, which the
        /// radiance finishes as `fma(horizon, rig, ground * spec_power)`.
        ground: Option<(f32, f32)>,
    },
    /// A lit model: a geometric factor scaled by `spec_power * exposure`.
    Scaled(f32),
    /// The ASET contrast view: three zone amplitudes (they sum to the horizon blend)
    /// lit by one narrow spectral band each. For this variant the `spec_power` argument
    /// of [`Self::radiance`] is the wavelength in nm, not an illuminant power (see
    /// [`aset_spec_input`]).
    /// `tray_ground` is `(1 - horizon) * tray`, `0.0` for As Lit.
    Banded {
        red: f32,
        green: f32,
        blue: f32,
        tray_ground: f32,
    },
}

/// Centre wavelengths (nm) of the three ASET zone bands.
const ASET_RED_NM: f32 = 610.0;
const ASET_GREEN_NM: f32 = 540.0;
const ASET_BLUE_NM: f32 = 460.0;
/// Gaussian sigma of an ASET band: 20 nm FWHM, `20 / (2 * sqrt(2 ln 2))`.
const ASET_SIGMA_NM: f32 = 8.493_218;
/// Per-zone radiance gains. A 20 nm line carries far less energy than the broad D65 curve,
/// and the eye is less sensitive at 460 nm than at 540 nm, so the gains bring the bands to
/// comparable perceived brightness (estimated from V(lambda) at the band centres, then tuned
/// by eye).
const ASET_RED_GAIN: f32 = 8.0;
const ASET_GREEN_GAIN: f32 = 5.0;
const ASET_BLUE_GAIN: f32 = 16.0;
/// Elevation zone edges as `sin(elevation)` (= `d.y`): 45 and 75 degrees, each blended over
/// +-0.02 so a zone boundary never aliases.
const ASET_EDGE_45_LO: f32 = 0.687_106_8;
const ASET_EDGE_45_HI: f32 = 0.727_106_8;
const ASET_EDGE_75_LO: f32 = 0.945_925_8;
const ASET_EDGE_75_HI: f32 = 0.985_925_8;

/// The value the ASET model reads as its `spec_power`: the wavelength itself, so the zone
/// bands can be evaluated where the model runs. Every other preset gets its illuminant's
/// relative power.
const fn aset_spec_input(lambda_nm: f32) -> f32 {
    lambda_nm
}

/// Unit-peak Gaussian band at `centre_nm`.
fn aset_band(lambda_nm: f32, centre_nm: f32) -> f32 {
    let z = (lambda_nm - centre_nm) / ASET_SIGMA_NM;
    (-0.5 * z * z).exp()
}

impl DirectionLighting {
    /// The radiance of this direction under an illuminant of relative power `spec_power`.
    fn radiance(self, spec_power: f32, exposure: f32) -> f32 {
        match self {
            Self::Rig {
                bg_val,
                softbox,
                fill,
                ring,
                ring_len,
                ground,
            } => {
                let mut radiance = bg_val * spec_power;
                if let Some(softbox) = softbox {
                    radiance = softbox.mul_add(spec_power, radiance);
                }
                if let Some(fill) = fill {
                    radiance = fill.mul_add(spec_power, radiance);
                }
                for &intensity in &ring[..ring_len] {
                    radiance = intensity.mul_add(spec_power, radiance);
                }
                ground.map_or(radiance, |(horizon, ground)| {
                    horizon.mul_add(radiance, ground * spec_power)
                })
            }
            Self::Scaled(factor) => factor * (spec_power * exposure),
            Self::Banded {
                red,
                green,
                blue,
                tray_ground,
            } => {
                let lambda_nm = spec_power;
                let r = (red * aset_band(lambda_nm, ASET_RED_NM)) * ASET_RED_GAIN;
                let g = (green * aset_band(lambda_nm, ASET_GREEN_NM)) * ASET_GREEN_GAIN;
                let b = (blue * aset_band(lambda_nm, ASET_BLUE_NM)) * ASET_BLUE_GAIN;
                let zones = ((r + g) + b) * exposure;
                // A neutral D65 tray (`E / pi := 1`); the branch keeps As Lit's bits.
                if tray_ground > 0.0 {
                    (tray_ground * d65_relative_spectral_power(lambda_nm)).mul_add(exposure, zones)
                } else {
                    zones
                }
            }
        }
    }
}

/// The ground term of the lit models. With a tray (`tray > 0.0`) the tray replaces the
/// model's own ground and gets the model's observer treatment: `((1 - horizon) * vis) * tray`;
/// As Lit keeps `own_ground * (1 - horizon)` exactly (a branch, never a multiply by zero).
fn lit_ground(horizon: f32, vis: f32, tray: f32, own_ground: f32) -> f32 {
    if tray > 0.0 {
        ((1.0 - horizon) * vis) * tray
    } else {
        own_ground * (1.0 - horizon)
    }
}

/// One direction's lighting before the tray enters: every value of a model that does not
/// depend on the tray.
///
/// The tray reaches each model only in its ending, so [`Self::finish`] completes the same
/// direction for any number of tray values (a landing on the paper reads one per channel)
/// while the rest is evaluated once.
#[derive(Clone, Copy)]
enum LightingBase {
    /// The analytic studio rig, as [`DirectionLighting::Rig`] without its ground.
    Rig {
        /// Backdrop intensity.
        bg_val: f32,
        /// Key softbox intensity.
        softbox: Option<f32>,
        /// Fill softbox intensity.
        fill: Option<f32>,
        /// Intensities of the ring emitters that passed their threshold, in ring order.
        ring: [f32; RING_LIGHT_COUNT],
        /// How many leading entries of `ring` are live.
        ring_len: usize,
        /// The horizon blend, evaluated only when a tray was asked for.
        horizon: Option<f32>,
    },
    /// The iso hemisphere: horizon blend and observer visibility.
    Iso {
        /// Horizon blend.
        horizon: f32,
        /// Observer visibility.
        vis: f32,
    },
    /// A lit model with its own ground (light tent, daylight dome).
    Lit {
        /// The sky or walls, already scaled by `horizon * vis`.
        above: f32,
        /// Horizon blend.
        horizon: f32,
        /// Observer visibility.
        vis: f32,
        /// The model's ground when there is no tray.
        own_ground: f32,
    },
    /// The daylight dome plus the sun disc, added after the ground.
    LitSun {
        /// The sky, already scaled by `horizon * vis`.
        above: f32,
        /// Horizon blend.
        horizon: f32,
        /// Observer visibility.
        vis: f32,
        /// The model's ground when there is no tray.
        own_ground: f32,
        /// The sun disc's radiance factor.
        sun: f32,
    },
    /// The ASET zones: the three zone amplitudes and the share below the horizon.
    Aset {
        /// Red zone amplitude.
        red: f32,
        /// Green zone amplitude.
        green: f32,
        /// Blue zone amplitude.
        blue: f32,
        /// `1 - horizon_blend`.
        below: f32,
    },
}

impl LightingBase {
    /// Completes the direction's lighting under `tray` (`0.0` is As Lit).
    fn finish(&self, tray: f32, exposure: f32) -> DirectionLighting {
        match *self {
            Self::Rig {
                bg_val,
                softbox,
                fill,
                ring,
                ring_len,
                horizon,
            } => {
                // The tray replaces everything below the horizon:
                // `fma(h, rig, ((g * tray) * exposure) * S)`.
                // The rig ignores the observer, so the tray does too.
                let ground = horizon
                    .filter(|_| tray > 0.0)
                    .map(|horizon| (horizon, ((1.0 - horizon) * tray) * exposure));
                DirectionLighting::Rig {
                    bg_val,
                    softbox,
                    fill,
                    ring,
                    ring_len,
                    ground,
                }
            }
            Self::Iso { horizon, vis } => {
                if tray > 0.0 {
                    // fma((1 - horizon) * vis, tray, horizon * vis)
                    DirectionLighting::Scaled(((1.0 - horizon) * vis).mul_add(tray, horizon * vis))
                } else {
                    DirectionLighting::Scaled(horizon * vis)
                }
            }
            Self::Lit {
                above,
                horizon,
                vis,
                own_ground,
            } => {
                let ground = lit_ground(horizon, vis, tray, own_ground);
                DirectionLighting::Scaled(above + ground)
            }
            Self::LitSun {
                above,
                horizon,
                vis,
                own_ground,
                sun,
            } => {
                let ground = lit_ground(horizon, vis, tray, own_ground);
                DirectionLighting::Scaled((above + ground) + sun)
            }
            Self::Aset {
                red,
                green,
                blue,
                below,
            } => DirectionLighting::Banded {
                red,
                green,
                blue,
                tray_ground: if tray > 0.0 { below * tray } else { 0.0 },
            },
        }
    }
}

fn iso_hemisphere_lighting(d: Vec3, observer: Vec3, shadow: [f32; 2]) -> LightingBase {
    let horizon = horizon_blend(d);
    let vis = observer_visibility(d, observer, shadow);
    LightingBase::Iso { horizon, vis }
}

fn light_tent_lighting(
    d: Vec3,
    spot_mult: f32,
    tent: super::TentParams,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
) -> LightingBase {
    let horizon = horizon_blend(d);
    // Tent walls: 0.14 at the girdle plane rising to 0.22 at the zenith -- middle grey
    // after the ACES curve, so a facet that sees nothing but the tent is grey, not
    // white. The black cards cut that to a tenth.
    //
    // The parameters are exact identities at `TentParams::DEFAULT` (`x * 1.0` is `x` in
    // f32), so the light tent keeps its bits; other tent presets change only the four floats.
    let mut walls = 0.08f32.mul_add(d.y.max(0.0), 0.14) * tent.walls;
    // `flat` blends the gradient towards its value at 30 degrees elevation; the branch keeps
    // `flat == 0` bit-identical.
    if tent.flat > 0.0 {
        walls = (0.18 * tent.walls).mul_add(tent.flat, walls * (1.0 - tent.flat));
    }
    let mut card = 0.0f32;
    for slot in CARD_RING_SLOTS {
        card = card.max(smoothstep(
            CARD_OUTER_COS,
            CARD_INNER_COS,
            d.dot(rig.ring_dirs[slot]),
        ));
    }
    walls *= (card * tent.cards).mul_add(-0.9, 1.0);
    let key =
        smoothstep(TENT_KEY_OUTER_COS, TENT_KEY_INNER_COS, d.dot(rig.key_dir)) * (1.4 * spot_mult);
    let spark = smoothstep(SPARK_OUTER_COS, SPARK_INNER_COS, d.dot(rig.fill_dir))
        * (5.0 * spot_mult)
        * tent.spark;
    let vis = observer_visibility(d, observer, shadow);
    let above = ((walls + key) + spark) * (horizon * vis);
    LightingBase::Lit {
        above,
        horizon,
        vis,
        own_ground: tent.ground,
    }
}

fn daylight_dome_lighting(
    d: Vec3,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
) -> LightingBase {
    let horizon = horizon_blend(d);
    let sun_dot = d.dot(rig.key_dir);
    // A clear sky is brightest at the horizon and around the sun, darkest at the zenith.
    let sky = 0.08f32.mul_add(1.0 - d.y.max(0.0), 0.10);
    // `sun_dot^8`, written as three squarings so the GPU twin multiplies identically.
    let glow = sun_dot.max(0.0);
    let glow2 = glow * glow;
    let glow4 = glow2 * glow2;
    let aureole = (glow4 * glow4) * 0.30;
    // Sky only: the sun disc belongs to `DaylightSun`, not to the dome.
    let vis = observer_visibility(d, observer, shadow);
    let above = (sky + aureole) * (horizon * vis);
    LightingBase::Lit {
        above,
        horizon,
        vis,
        own_ground: 0.04,
    }
}

fn studio_rig_lighting(
    d: Vec3,
    spot_mult: f32,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    ambient_fill: bool,
    ground_wanted: bool,
) -> LightingBase {
    // 1. Ambient backdrop (neutral dark charcoal); absent for the UV lamps (dark room).
    let bg_val = if ambient_fill {
        0.012f32.mul_add(d.y.mul_add(0.5, 0.5), 0.015).max(0.005) * exposure
    } else {
        0.0
    };

    // 2. Main Key Softbox Light
    let key_dot = d.dot(rig.key_dir).max(0.0);
    let softbox = (key_dot > 0.0).then(|| key_dot.powi(28) * 12.0 * spot_mult * exposure);

    // 3. Fill Softbox Light (side reflector offset by 140 deg)
    let fill_dot = d.dot(rig.fill_dir).max(0.0);
    let fill = (fill_dot > 0.0).then(|| fill_dot.powi(18) * 4.5 * exposure);

    // 4. Ring lights: up to 16 pinpoint sources that rotate with the rig.
    let mut sparks = [0.0f32; RING_LIGHT_COUNT];
    let mut ring_len = 0;
    for ring_dir in rig.ring_dirs {
        let ring_dot = d.dot(ring_dir).max(0.0);
        if ring_dot > 0.96 {
            let spark = (ring_dot - 0.96) / 0.04;
            sparks[ring_len] = spark.powi(6) * 22.0 * spot_mult * exposure;
            ring_len += 1;
        }
    }

    // Only a tray puts the horizon blend into the result.
    let horizon = ground_wanted.then(|| horizon_blend(d));

    LightingBase::Rig {
        bg_val,
        softbox,
        fill,
        ring: sparks,
        ring_len,
        horizon,
    }
}

/// Evaluates `lighting_preset`'s tray-independent lighting of `dir` once.
///
/// `ground_wanted` is whether any tray value will be applied (`tray > 0.0`); the studio rig
/// then also evaluates the horizon blend its ground needs.
fn direction_lighting_base(
    dir: Vec3,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
    ground_wanted: bool,
) -> LightingBase {
    let d = dir.normalize();
    let LightingRigParams {
        spot_mult, tent, ..
    } = lighting_preset.params();
    match lighting_preset.model() {
        LightingModel::Studio => studio_rig_lighting(
            d,
            spot_mult,
            exposure,
            rig,
            lighting_preset.has_ambient_fill(),
            ground_wanted,
        ),
        LightingModel::IsoHemisphere => iso_hemisphere_lighting(d, observer, shadow),
        LightingModel::LightTent => light_tent_lighting(d, spot_mult, tent, rig, observer, shadow),
        LightingModel::DaylightDome => daylight_dome_lighting(d, rig, observer, shadow),
        LightingModel::Aset => aset_radiance(d, rig, observer, shadow),
        LightingModel::DaylightSun => daylight_sun_radiance(d, rig, observer, shadow),
    }
}

/// Evaluates `lighting_preset`'s wavelength-independent lighting of `dir` once.
///
/// `tray` is the lit backdrop's radiance at exposure 1. `0.0` means As Lit: the preset's own
/// ground (see `tray.rs`).
fn direction_lighting(
    dir: Vec3,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
    tray: f32,
) -> DirectionLighting {
    direction_lighting_base(
        dir,
        lighting_preset,
        exposure,
        rig,
        observer,
        shadow,
        tray > 0.0,
    )
    .finish(tray, exposure)
}

/// The wavelength-independent geometry of `lighting_preset` along `dir` at exposure 1 with no
/// observer and no tray, `radiance(1.0, 1.0)`: the `G(d)` the tray's irradiance integrates.
pub(super) fn unit_radiance(
    dir: Vec3,
    lighting_preset: LightingPreset,
    rig: &crate::optics::studio_rig::StudioRig,
) -> f32 {
    direction_lighting(
        dir,
        lighting_preset,
        1.0,
        rig,
        Vec3::ZERO,
        DEFAULT_HEAD_SHADOW_COSINES,
        0.0,
    )
    .radiance(1.0, 1.0)
}

/// ASET-style contrast view (model id 4), after the Angular Spectrum Evaluation Tool.
///
/// Zones by elevation above the horizon: green 0-45 degrees, red 45-75 and blue 75-90. Blue
/// is a fixed elevation cap, not a cone around the view ray, so the zones do not move with
/// the camera. Black below the horizon. Each zone emits one narrow band, so the facets show
/// which zone they return light from. The head shadow is not applied (`observer` and `shadow`
/// are unused).
fn aset_radiance(
    d: Vec3,
    _rig: &crate::optics::studio_rig::StudioRig,
    _observer: Vec3,
    _shadow: [f32; 2],
) -> LightingBase {
    let [red, green, blue, below] = aset_zone_amplitudes(d);
    LightingBase::Aset {
        red,
        green,
        blue,
        below,
    }
}

/// The ASET rig's zone amplitudes along unit direction `d`: `[red, green, blue, below]`.
///
/// Red, green and blue are blended across 43.4-46.6° and 71.1-80.4° of elevation and sum to the
/// horizon blend; `below` is `1 - horizon_blend(d)`. The blended edges are this program's own
/// smoothing of the published sharp 45° and 75° limits. The Contrast view lights with exactly these
/// (`aset_radiance`), and the metrics' zone shares count with them.
#[must_use]
pub fn aset_zone_amplitudes(d: Vec3) -> [f32; 4] {
    let horizon = horizon_blend(d);
    let s45 = smoothstep(ASET_EDGE_45_LO, ASET_EDGE_45_HI, d.y);
    let s75 = smoothstep(ASET_EDGE_75_LO, ASET_EDGE_75_HI, d.y);
    [
        (s45 * (1.0 - s75)) * horizon,
        (1.0 - s45) * horizon,
        s75 * horizon,
        1.0 - horizon,
    ]
}

/// Daylight sky plus a direct sun (model id 5).
///
/// It adds to `DaylightDome`'s sky, aureole, ground and head shadow the hard-edged 0.27 degree
/// sun disc of
/// [`SUN_RADIANCE`](super::sun::SUN_RADIANCE) (derivation in `sun.rs`). The sun is not scaled
/// by the head shadow and carries its own horizon fade ([`sun_radiance_factor`]). Its disc is
/// sampled by next-event estimation ([`sample_environment_for_nee`]).
fn daylight_sun_radiance(
    d: Vec3,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
) -> LightingBase {
    let horizon = horizon_blend(d);
    let sun_dot = d.dot(rig.key_dir);
    let sky = 0.08f32.mul_add(1.0 - d.y.max(0.0), 0.10);
    let glow = sun_dot.max(0.0);
    let glow2 = glow * glow;
    let glow4 = glow2 * glow2;
    let aureole = (glow4 * glow4) * 0.30;
    let vis = observer_visibility(d, observer, shadow);
    let above = (sky + aureole) * (horizon * vis);
    let sun = if sun_dot >= SUN_DISC_COS {
        sun_radiance_factor(rig.key_dir)
    } else {
        0.0
    };
    LightingBase::LitSun {
        above,
        horizon,
        vis,
        own_ground: 0.04,
        sun,
    }
}

/// Radiance along `dir` for a pre-built [`StudioRig`](crate::optics::studio_rig::StudioRig).
///
/// Same arithmetic as [`super::sample_studio_environment_observed`], which builds its own
/// rig. Dispatches on the preset's [`LightingModel`]. For many directions under one light
/// pose, build the rig once and pass it to every call.
#[must_use]
pub fn sample_studio_environment_with_rig(
    dir: Vec3,
    lambda_nm: f32,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
) -> f32 {
    sample_studio_environment_with_rig_shadow(
        dir,
        lambda_nm,
        lighting_preset,
        exposure,
        rig,
        observer,
        DEFAULT_HEAD_SHADOW_COSINES,
    )
}

/// [`sample_studio_environment_with_rig`] with an explicit head-shadow cone.
///
/// `shadow` is the `[outer, inner]` pair from
/// [`head_shadow_cosines`](super::head_shadow_cosines) (the default pair reproduces the
/// unparameterised call bit for bit).
#[must_use]
pub fn sample_studio_environment_with_rig_shadow(
    dir: Vec3,
    lambda_nm: f32,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
) -> f32 {
    sample_studio_environment_with_rig_shadow_tray(
        dir,
        lambda_nm,
        lighting_preset,
        exposure,
        rig,
        observer,
        shadow,
        0.0,
    )
}

/// [`sample_studio_environment_with_rig_shadow`] over a lit backdrop tray.
///
/// `tray` is [`EnvironmentSource::Studio`]'s `backdrop`: the tray's radiance at exposure 1
/// (`rho * E_rig / pi`, see `tray.rs`), seen below the horizon in place of the preset's own
/// ground. `0.0` is As Lit and is bit-identical to the unsuffixed entry point.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "the unsuffixed entry point plus the tray, kept flat to mirror its WGSL twin"
)]
pub fn sample_studio_environment_with_rig_shadow_tray(
    dir: Vec3,
    lambda_nm: f32,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
    tray: f32,
) -> f32 {
    direction_lighting(dir, lighting_preset, exposure, rig, observer, shadow, tray)
        .radiance(studio_spec_power(lighting_preset, lambda_nm), exposure)
}

/// The `spec_power` input [`sample_studio_environment_with_rig_shadow`] feeds the radiance
/// at wavelength `lambda_nm`: the wavelength itself for the ASET view, the preset's
/// spectral power otherwise.
///
/// A pure function of `(lighting_preset, lambda_nm)`, so a caller probing many directions at
/// one wavelength computes it once and passes it to
/// [`sample_studio_environment_with_rig_spec_power`].
#[must_use]
pub fn studio_spec_power(lighting_preset: LightingPreset, lambda_nm: f32) -> f32 {
    if lighting_preset == LightingPreset::Aset {
        aset_spec_input(lambda_nm)
    } else {
        lighting_preset.spectral_power(lambda_nm)
    }
}

/// [`sample_studio_environment_with_rig`] with the wavelength's `spec_power` already evaluated.
///
/// `spec_power` is [`studio_spec_power`]'s value. The result is bit-identical to the wrapper
/// when `spec_power == studio_spec_power(lighting_preset, lambda_nm)`, since the radiance only
/// ever reads the wavelength through that one value.
#[must_use]
pub fn sample_studio_environment_with_rig_spec_power(
    dir: Vec3,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    spec_power: f32,
) -> f32 {
    sample_studio_environment_with_rig_spec_power_tray(
        dir,
        lighting_preset,
        exposure,
        rig,
        observer,
        spec_power,
        0.0,
    )
}

/// [`sample_studio_environment_with_rig_spec_power`] with an explicit head-shadow cone.
///
/// `shadow` is the `[outer, inner]` pair from
/// [`head_shadow_cosines`](super::head_shadow_cosines);
/// the default pair gives the same bits as the unsuffixed spec-power entry.
#[must_use]
pub fn sample_studio_environment_with_rig_spec_power_shadow(
    dir: Vec3,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    spec_power: f32,
    shadow: [f32; 2],
) -> f32 {
    sample_studio_environment_with_rig_spec_power_shadow_tray(
        dir,
        lighting_preset,
        exposure,
        rig,
        observer,
        spec_power,
        shadow,
        0.0,
    )
}

/// [`sample_studio_environment_with_rig_spec_power_shadow`] over a lit backdrop tray.
///
/// `tray` is [`EnvironmentSource::Studio`]'s `backdrop` (radiance at exposure 1, see
/// `tray.rs`); `0.0` is As Lit and bit-identical to the unsuffixed entry point.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "the unsuffixed entry point plus the tray, kept flat to mirror its WGSL twin"
)]
pub fn sample_studio_environment_with_rig_spec_power_shadow_tray(
    dir: Vec3,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    spec_power: f32,
    shadow: [f32; 2],
    tray: f32,
) -> f32 {
    direction_lighting(dir, lighting_preset, exposure, rig, observer, shadow, tray)
        .radiance(spec_power, exposure)
}

/// [`sample_studio_environment_with_rig_spec_power`] over a lit backdrop tray (default head
/// shadow).
///
/// `tray = 0.0` is bit-identical to the unsuffixed entry point. See
/// [`sample_studio_environment_with_rig_shadow_tray`].
#[must_use]
pub fn sample_studio_environment_with_rig_spec_power_tray(
    dir: Vec3,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    spec_power: f32,
    tray: f32,
) -> f32 {
    direction_lighting(
        dir,
        lighting_preset,
        exposure,
        rig,
        observer,
        DEFAULT_HEAD_SHADOW_COSINES,
        tray,
    )
    .radiance(spec_power, exposure)
}

/// Samples the studio rig at every wavelength in `lambdas` along the same `dir`.
///
/// The direction's geometry and the preset's Planck constants are evaluated once, then each
/// channel applies its own spectral power. Element `k` matches the scalar
/// [`sample_studio_environment_with_rig_shadow_tray`] up to Planck rounding, so comparisons
/// with separately evaluated channels need a small tolerance.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "the single-wavelength entry's parameters plus the lambda array and the tray"
)]
fn sample_studio_environment_channels<const N: usize>(
    dir: Vec3,
    lambdas: &[f32; N],
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
    tray: f32,
) -> [f32; N] {
    let lighting = direction_lighting(dir, lighting_preset, exposure, rig, observer, shadow, tray);
    let spectrum = lighting_preset.illuminant_spectrum();
    let aset = lighting_preset == LightingPreset::Aset;
    std::array::from_fn(|k| {
        let spec_power = if aset {
            aset_spec_input(lambdas[k])
        } else {
            spectrum.power(lambdas[k])
        };
        lighting.radiance(spec_power, exposure)
    })
}

/// Samples the studio rig at every wavelength in `lambdas` along the same `dir`, channel `k`
/// over its own tray `trays[k]`.
///
/// The direction's tray-independent lighting is evaluated once; each channel then finishes it
/// with its tray and its [`studio_spec_power`]. Element `k` equals
/// [`sample_studio_environment_with_rig_shadow_tray`] at `lambdas[k]` and `trays[k]` bit for bit.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "the single-wavelength entry's parameters plus the lambda and tray arrays"
)]
pub(super) fn sample_studio_environment_channels_with_trays<const N: usize>(
    dir: Vec3,
    lambdas: &[f32; N],
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
    trays: &[f32; N],
) -> [f32; N] {
    let ground_wanted = trays.iter().any(|&tray| tray > 0.0);
    let base = direction_lighting_base(
        dir,
        lighting_preset,
        exposure,
        rig,
        observer,
        shadow,
        ground_wanted,
    );
    std::array::from_fn(|k| {
        base.finish(trays[k], exposure)
            .radiance(studio_spec_power(lighting_preset, lambdas[k]), exposure)
    })
}

/// Samples the escaped ray's environment at every wavelength in `lambdas`.
///
/// All channels share the exit direction `dir`. Element
/// `k` matches `sample_environment_channel` at `lambdas[k]`, up to the Planck rounding
/// noted on [`sample_studio_environment_channels`].
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio_rig` is `None`, as
/// [`sample_environment_channel`] does.
#[inline]
pub fn sample_environment_channels<const N: usize>(
    environment: EnvironmentSource<'_>,
    dir: Vec3,
    lambdas: &[f32; N],
    studio_rig: Option<&crate::optics::studio_rig::StudioRig>,
    observer: Vec3,
) -> [f32; N] {
    match environment {
        EnvironmentSource::Studio {
            preset,
            exposure,
            head_shadow_deg,
            backdrop,
            ..
        } => {
            let rig = studio_rig
                .expect("sample_environment_channels: Studio environment needs a pre-built rig");
            sample_studio_environment_channels(
                dir,
                lambdas,
                preset,
                exposure,
                rig,
                observer,
                head_shadow_cosines_cached(head_shadow_deg),
                backdrop,
            )
        }
        EnvironmentSource::HdrMap {
            map,
            exposure,
            rotation,
        } => {
            // The direction -> (u, v) -> bilinear RGB part (and its exposure) is
            // channel-invariant: evaluate it once and convert per channel. Exactly
            // `sample_environment_channel`'s two steps, so each element stays bit-identical to
            // it (and to `map.radiance_at(dir, lambdas[k])` at exposure 1, unrotated).
            let rgb = super::hdr_rgb_at_exposure(map.radiance_rgb_rotated(dir, rotation), exposure);
            std::array::from_fn(|k| {
                crate::renderer::env_map::rgb_to_spectral_radiance(rgb, lambdas[k])
            })
        }
    }
}

/// Spectral radiance seen by a ray from `origin`. Each channel reads the light on the paper
/// where the ray lands.
///
/// Without a tray shadow map (none attached, an HDR source, no tray, or `backdrop == 0`), and
/// for a ray that does not land inside the map (including every upward ray), the result is
/// [`sample_environment_channels`] bit for bit. Inside the map the tray radiance is
/// `backdrop * factor`, floored at `f32::MIN_POSITIVE`: a tray of exactly `0.0` would select
/// As Lit's own ground, so a fully shadowed spot must stay positive. That branch evaluates the
/// direction once and each channel's spectral power on its own, so it may differ from the hoisted
/// function by Planck rounding.
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio_rig` is `None`, as
/// [`sample_environment_channel`] does.
#[must_use]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the tests' one-shot reference; production uses `sample_environment_channels_at_with_bases`"
    )
)]
pub fn sample_environment_channels_at<const N: usize>(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambdas: &[f32; N],
    studio_rig: Option<&crate::optics::studio_rig::StudioRig>,
    observer: Vec3,
) -> [f32; N] {
    if let Some(lit) = studio_tray_channels(environment, origin, dir, lambdas, studio_rig, observer)
    {
        return lit;
    }
    sample_environment_channels(environment, dir, lambdas, studio_rig, observer)
}

/// [`sample_environment_channels`] with the spectral bases of `lambdas` already built.
///
/// `bases[k]` must be `SpectralBasis::at(lambdas[k])`. An HDR map then converts each channel with
/// `bases[k].radiance(rgb)` instead of rebuilding the basis on every call; that equals
/// `rgb_to_spectral_radiance(rgb, lambdas[k])` bit for bit, so the result is bit-identical to
/// [`sample_environment_channels`]. A Studio source ignores `bases`.
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio_rig` is `None`, as
/// [`sample_environment_channels`] does.
#[inline]
pub fn sample_environment_channels_with_bases<const N: usize>(
    environment: EnvironmentSource<'_>,
    dir: Vec3,
    lambdas: &[f32; N],
    bases: &[crate::renderer::env_map::SpectralBasis; N],
    studio_rig: Option<&crate::optics::studio_rig::StudioRig>,
    observer: Vec3,
) -> [f32; N] {
    debug_assert!(
        // A NaN wavelength (a NaN hero draw) has NaN bases, which never compare equal.
        (0..N).all(|k| lambdas[k].is_nan()
            || bases[k] == crate::renderer::env_map::SpectralBasis::at(lambdas[k])),
        "spectral bases are stale for these lambdas"
    );
    match environment {
        EnvironmentSource::HdrMap {
            map,
            exposure,
            rotation,
        } => {
            let rgb = super::hdr_rgb_at_exposure(map.radiance_rgb_rotated(dir, rotation), exposure);
            std::array::from_fn(|k| bases[k].radiance(rgb))
        }
        EnvironmentSource::Studio { .. } => {
            sample_environment_channels(environment, dir, lambdas, studio_rig, observer)
        }
    }
}

/// [`sample_environment_channels_at`] with the spectral bases of `lambdas` already built.
///
/// `bases[k]` must be `SpectralBasis::at(lambdas[k])`; the result is bit-identical to
/// [`sample_environment_channels_at`].
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio_rig` is `None`, as
/// [`sample_environment_channels_at`] does.
#[must_use]
pub fn sample_environment_channels_at_with_bases<const N: usize>(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambdas: &[f32; N],
    bases: &[crate::renderer::env_map::SpectralBasis; N],
    studio_rig: Option<&crate::optics::studio_rig::StudioRig>,
    observer: Vec3,
) -> [f32; N] {
    debug_assert!(
        // A NaN wavelength (a NaN hero draw) has NaN bases, which never compare equal.
        (0..N).all(|k| lambdas[k].is_nan()
            || bases[k] == crate::renderer::env_map::SpectralBasis::at(lambdas[k])),
        "spectral bases are stale for these lambdas"
    );
    if let Some(lit) = studio_tray_channels(environment, origin, dir, lambdas, studio_rig, observer)
    {
        return lit;
    }
    sample_environment_channels_with_bases(environment, dir, lambdas, bases, studio_rig, observer)
}

/// The Studio lookup of a ray that lands inside the tray shadow map, or `None` otherwise.
fn studio_tray_channels<const N: usize>(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambdas: &[f32; N],
    studio_rig: Option<&crate::optics::studio_rig::StudioRig>,
    observer: Vec3,
) -> Option<[f32; N]> {
    if let EnvironmentSource::Studio {
        preset,
        exposure,
        head_shadow_deg,
        backdrop,
        ..
    } = environment
        && let Some(factors) = environment
            .tray_shadow()
            .and_then(|map| map.factors_for(origin, dir, lambdas))
    {
        let rig = studio_rig
            .expect("sample_environment_channels_at: Studio environment needs a pre-built rig");
        let trays: [f32; N] =
            std::array::from_fn(|k| (backdrop * factors[k]).max(f32::MIN_POSITIVE));
        return Some(sample_studio_environment_channels_with_trays(
            dir,
            lambdas,
            preset,
            exposure,
            rig,
            observer,
            head_shadow_cosines_cached(head_shadow_deg),
            &trays,
        ));
    }
    None
}

/// Radiance of one wavelength escaping from `origin`, including its landing on the paper.
///
/// Equals [`sample_environment_channel`] bit for bit without a map, and for a ray that lands
/// outside it. Inside the map the tray radiance is floored at `f32::MIN_POSITIVE`, as in
/// [`sample_environment_channels_at`].
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio_rig` is `None`, as
/// [`sample_environment_channel`] does.
#[must_use]
pub fn sample_environment_channel_at(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambda_nm: f32,
    studio_rig: Option<&crate::optics::studio_rig::StudioRig>,
    observer: Vec3,
) -> f32 {
    let environment = if let EnvironmentSource::Studio { backdrop, .. } = environment
        && let Some(map) = environment.tray_shadow()
        && let Some(uv) = map.plane_uv(origin, dir)
    {
        environment.with_backdrop((backdrop * map.factor_at(uv, lambda_nm)).max(f32::MIN_POSITIVE))
    } else {
        environment
    };
    sample_environment_channel(environment, dir, lambda_nm, studio_rig, observer)
}
