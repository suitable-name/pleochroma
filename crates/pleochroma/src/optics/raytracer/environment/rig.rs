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
    LightingRigParams, StudioLights, d65_relative_spectral_power,
    sun::{SUN_DISC_COS, sun_radiance_factor},
};
use crate::optics::studio_rig::RING_LIGHT_COUNT;
use glam::Vec3;

#[cfg(test)]
thread_local! {
    /// How many times this thread evaluated a direction's tray-independent lighting (tests count
    /// them to prove a tray landing evaluates the direction once, not once per channel).
    pub(super) static DIRECTION_LIGHTING_BASES: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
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
/// `studio` holds the rig and the head-shadow pair of the environment's pose, built once per
/// frame (or once per trace) and borrowed here. `observer` is the unit
/// direction from the stone towards the eye (see
/// [`sample_studio_environment_observed`](super::sample_studio_environment_observed)). Both
/// are unused for `HdrMap`.
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio` is `None`. The trace holds the lights
/// for exactly the `Studio` environments (`transport/inner/bounce_body.rs`), so every caller
/// in the tracer has them.
#[inline]
#[cfg(test)]
pub fn sample_environment_channel(
    environment: EnvironmentSource<'_>,
    dir: Vec3,
    lambda_nm: f32,
    studio: Option<&StudioLights>,
    observer: Vec3,
) -> f32 {
    sample_environment_channel_with_basis(
        environment,
        dir,
        lambda_nm,
        &crate::renderer::env_map::SpectralBasis::at(lambda_nm),
        studio,
        observer,
    )
}

/// [`sample_environment_channel`] with the spectral basis of `lambda_nm` already built: a path
/// builds the bases of its eight wavelengths once and carries them to every lookup. `basis` must
/// be `SpectralBasis::at(lambda_nm)`; a Studio source ignores it.
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio` is `None`.
#[inline]
pub fn sample_environment_channel_with_basis(
    environment: EnvironmentSource<'_>,
    dir: Vec3,
    lambda_nm: f32,
    basis: &crate::renderer::env_map::SpectralBasis,
    studio: Option<&StudioLights>,
    observer: Vec3,
) -> f32 {
    debug_assert!(
        basis.is_for(lambda_nm),
        "the spectral basis is for another wavelength"
    );
    match environment {
        EnvironmentSource::Studio {
            preset,
            exposure,
            backdrop,
            sky_axis,
            ..
        } => {
            let lights = studio
                .expect("sample_environment_channel: Studio environment needs its studio lights");
            debug_assert!(
                lights.is_for(&environment),
                "the studio lights are for another pose or head-shadow size"
            );
            sample_studio_environment_with_rig_shadow_tray(
                dir,
                lambda_nm,
                preset,
                exposure,
                lights.rig(),
                observer,
                ShadowTray {
                    shadow: lights.head_shadow(),
                    tray: backdrop,
                    sky_axis,
                },
            )
        }
        EnvironmentSource::HdrMap {
            map,
            exposure,
            rotation,
        } => basis.radiance(super::hdr_rgb_at_exposure(
            map.radiance_rgb_rotated(dir, rotation),
            exposure,
        )),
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
pub const TENT_KEY_OUTER_COS: f32 = 0.766_044_4;
pub const TENT_KEY_INNER_COS: f32 = 0.939_692_6;
/// Light tent spark light (a bare bulb at the fill position): full within 2 degrees,
/// gone by 5.
pub const SPARK_OUTER_COS: f32 = 0.996_194_7;
pub const SPARK_INNER_COS: f32 = 0.999_390_8;
/// Light tent black cards: fully black within 16 degrees of a card centre, gone by 26.
pub const CARD_OUTER_COS: f32 = 0.898_794;
pub const CARD_INNER_COS: f32 = 0.961_261_7;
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
/// The optical figures shade their soft head with it, so figure and picture share the edge.
#[must_use]
pub fn observer_visibility(d: Vec3, observer: Vec3, shadow: [f32; 2]) -> f32 {
    1.0 - smoothstep(shadow[0], shadow[1], d.dot(observer))
}

/// `0.0` below the girdle plane, `1.0` above, blended over `-0.05..0.05` in `d.y` so
/// the horizon never aliases.
pub fn horizon_blend(d: Vec3) -> f32 {
    horizon_blend_cos(d.y)
}

/// [`horizon_blend`] of a direction whose cosine to the zenith is `c`.
#[must_use]
pub fn horizon_blend_cos(c: f32) -> f32 {
    smoothstep(-0.05, 0.05, c)
}

/// The height of `d` above the horizon of the sky about the unit direction `sky_axis`.
///
/// Over the table it is `d.y` itself: the dot product with `+Y` adds two zeros to `d.y` and
/// turns a `-0.0` into `+0.0`.
pub fn height_about(d: Vec3, sky_axis: Vec3) -> f32 {
    if sky_axis == Vec3::Y {
        d.y
    } else {
        d.dot(sky_axis)
    }
}

/// Who looks, and under which sky: the inputs of a lookup that only some lightings read.
#[derive(Clone, Copy)]
struct Viewer {
    /// Unit direction from the stone towards the eye, or zero (no head shadow).
    observer: Vec3,
    /// The `[outer, inner]` head-shadow cosines.
    shadow: [f32; 2],
    /// The zenith of the two viewer lightings.
    sky_axis: Vec3,
}

/// The sun disc's fade at its key direction: `0.0` at and below the horizon, `1.0` from 0.05
/// up in `key.y` (about 2.9 degrees of elevation). Unlike [`horizon_blend`], which is half
/// open at the horizon, it is zero there, so a key below the girdle plane shows no disc
/// through the tray and sends no photons from under the paper.
pub(super) fn sun_horizon_fade(key: Vec3) -> f32 {
    smoothstep(0.0, 0.05, key.y)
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

fn iso_hemisphere_lighting(d: Vec3, viewer: Viewer) -> LightingBase {
    let horizon = horizon_blend_cos(height_about(d, viewer.sky_axis));
    let vis = observer_visibility(d, viewer.observer, viewer.shadow);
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
    // 1. Ambient backdrop (neutral dark charcoal); absent for the line lamps (dark room).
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
    viewer: Viewer,
    ground_wanted: bool,
) -> LightingBase {
    #[cfg(test)]
    DIRECTION_LIGHTING_BASES.with(|count| count.set(count.get() + 1));
    // A zero or non-finite direction is no direction: it is looked up as the zero vector (the
    // WGSL twin is `studio_direction`).
    let d = dir.normalize_or_zero();
    let Viewer {
        observer,
        shadow,
        sky_axis,
    } = viewer;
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
        LightingModel::IsoHemisphere => iso_hemisphere_lighting(d, viewer),
        LightingModel::LightTent => light_tent_lighting(d, spot_mult, tent, rig, observer, shadow),
        LightingModel::DaylightDome => daylight_dome_lighting(d, rig, observer, shadow),
        LightingModel::Aset => aset_radiance(d, sky_axis),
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
    viewer: Viewer,
    tray: f32,
) -> DirectionLighting {
    direction_lighting_base(dir, lighting_preset, exposure, rig, viewer, tray > 0.0)
        .finish(tray, exposure)
}

/// The wavelength-independent geometry of `lighting_preset` along `dir` at exposure 1 with no
/// observer and no tray, `radiance(1.0, 1.0)`: the `G(d)` the tray's irradiance integrates.
/// The sky axis is over the table: a dome about its own axis lights a tray across that axis
/// the same way.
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
        Viewer {
            observer: Vec3::ZERO,
            shadow: DEFAULT_HEAD_SHADOW_COSINES,
            sky_axis: Vec3::Y,
        },
        0.0,
    )
    .radiance(1.0, 1.0)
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

/// The weight a path-sampled escape along `d` gives its radiance in the daylight-sun model,
/// when the light-sampling technique (the sun's NEE) has the balance weight `light_weight`.
///
/// Light sampling draws the sun disc only, so only the sun's share of the radiance competes:
/// `(rest + light_weight * sun) / (rest + sun)`, with `rest` the sky, aureole and ground and `sun`
/// the disc radiance along `d`. A direction outside the disc, or a sun the horizon fade switched
/// off, has no solar share and keeps the full weight `1.0`. The tray is not part of `rest`: the
/// disc lies above the horizon. WGSL twin: `daylight_sun_effective_mis`.
pub(super) fn daylight_sun_effective_mis(
    d: Vec3,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow: [f32; 2],
    light_weight: f32,
) -> f32 {
    let LightingBase::LitSun {
        above,
        horizon,
        vis,
        own_ground,
        sun,
    } = daylight_sun_radiance(d, rig, observer, shadow)
    else {
        return 1.0;
    };
    if sun <= 0.0 {
        return 1.0;
    }
    let rest = above + lit_ground(horizon, vis, 0.0, own_ground);
    light_weight.mul_add(sun, rest) / (rest + sun)
}

pub use channels::{
    ShadowTray, sample_environment_channel_at_with_basis,
    sample_environment_channels_at_with_bases, sample_environment_channels_with_bases,
    sample_studio_environment_with_rig, sample_studio_environment_with_rig_shadow,
    sample_studio_environment_with_rig_shadow_tray, sample_studio_environment_with_rig_spec_power,
    sample_studio_environment_with_rig_spec_power_shadow,
    sample_studio_environment_with_rig_spec_power_shadow_tray,
    sample_studio_environment_with_rig_spec_power_tray, studio_spec_power,
};
#[cfg(test)]
pub(super) use channels::{StudioProbe, sample_studio_environment_channels_with_trays};
#[cfg(test)]
pub use channels::{
    sample_environment_channel_at, sample_environment_channels, sample_environment_channels_at,
};

mod aset;
mod channels;
#[cfg(test)]
mod tests;

pub use aset::{
    ASET_BLUE_GAIN, ASET_BLUE_NM, ASET_GREEN_GAIN, ASET_GREEN_NM, ASET_RED_GAIN, ASET_RED_NM,
    aset_zone_amplitudes, aset_zone_amplitudes_about,
};
#[cfg(test)]
pub use aset::{ASET_EDGE_45_HI, ASET_EDGE_45_LO, ASET_EDGE_75_HI, ASET_EDGE_75_LO, ASET_SIGMA_NM};
use aset::{aset_band, aset_radiance, aset_spec_input};
