//! The backdrop as a lit tray: a matte grey surface of albedo `rho` below the girdle plane,
//! extending to the horizon, lit by the lighting rig.
//!
//! Its radiance is `rho * E_rig / pi`, where `E_rig` is the rig's irradiance on an upward
//! plane. The value is computed here once per (preset, light pose), on the host, and carried
//! as one `f32` (`EnvironmentSource::Studio::backdrop`) at exposure 1; the lighting arms in
//! `rig.rs` apply the exposure and the illuminant's spectral power, and show it below the
//! horizon to every escape (the camera ray and every exit alike). `0.0` means As Lit, the
//! preset's own ground.

use super::{
    LightingModel, LightingPreset,
    rig::unit_radiance,
    sun::{SUN_SOLID_ANGLE, sun_radiance_factor},
};
use crate::optics::studio_rig::StudioRig;
use glam::{DVec3, Vec3};
use std::{
    f64::consts::PI,
    sync::{Mutex, PoisonError},
};

/// Bumped when the tray's physics changes; named by the preview fingerprint.
pub const TRAY_MODEL_VERSION: u32 = 1;
/// White paper.
pub const TRAY_ALBEDO_WHITE: f32 = 0.90;
/// The photographic 18 % grey card.
pub const TRAY_ALBEDO_GREY: f32 = 0.18;
/// Black velvet.
pub const TRAY_ALBEDO_BLACK: f32 = 0.02;

/// Directions of the irradiance quadrature: a Fibonacci spiral over the upper hemisphere.
/// 32768 points put at least 60 samples in the smallest smooth lobe (the tent spark,
/// 0.012 sr), so the tray does not wobble while the light is dragged.
pub(super) const IRRADIANCE_SAMPLES: u32 = 32_768;

/// One computed `(preset, yaw bits, pitch bits, value)`.
type CacheEntry = (LightingPreset, u32, u32, f32);

/// How many recent values the cache keeps: a render that alternates between a few presets or
/// poses (a comparison, a preview beside a final) recomputes nothing.
const CACHE_ENTRIES: usize = 4;

/// The most recent values, filled round-robin.
struct Cache {
    entries: [Option<CacheEntry>; CACHE_ENTRIES],
    next: usize,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    entries: [None; CACHE_ENTRIES],
    next: 0,
});

/// Direction `index` of the upper-hemisphere spiral, `y = (index + 0.5) / N`, `phi = index *
/// golden angle` (equal-area: every direction carries `2 pi / N` sr).
pub(super) fn hemisphere_direction(index: u32) -> (Vec3, f64) {
    let y = (f64::from(index) + 0.5) / f64::from(IRRADIANCE_SAMPLES);
    let radius = y.mul_add(-y, 1.0).max(0.0).sqrt();
    let phi = f64::from(index) * (PI * (3.0 - 5.0_f64.sqrt()));
    let (sin_phi, cos_phi) = phi.sin_cos();
    (
        DVec3::new(radius * cos_phi, y, radius * sin_phi).as_vec3(),
        y,
    )
}

/// `E_geom / pi` without the cache; see [`rig_irradiance_over_pi`].
#[expect(
    clippy::cast_possible_truncation,
    reason = "the f64 accumulation is rounded to the f32 the scene carries, once"
)]
fn irradiance_over_pi_uncached(preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
    // ASET is scored as the ISO dome with a neutral D65 tray: `E / pi := 1`.
    if preset.model() == LightingModel::Aset {
        return 1.0;
    }
    let rig = StudioRig::new(light_yaw, light_pitch);
    // The sun disc (7e-5 sr) cannot be sampled: the quadrature runs over the sky alone (the
    // sun preset's non-disc arithmetic is the dome's, bit for bit) and the disc is added
    // analytically below.
    let geometry = if preset.model() == LightingModel::DaylightSun {
        LightingPreset::DaylightDome
    } else {
        preset
    };
    let mut sum = 0.0_f64;
    for index in 0..IRRADIANCE_SAMPLES {
        let (dir, cos_theta) = hemisphere_direction(index);
        sum = f64::from(unit_radiance(dir, geometry, &rig)).mul_add(cos_theta, sum);
    }
    // E / pi = (2 pi / N) * sum / pi
    let mut over_pi = (2.0 / f64::from(IRRADIANCE_SAMPLES)) * sum;
    if preset.model() == LightingModel::DaylightSun {
        let key = rig.key_dir;
        over_pi += f64::from(sun_radiance_factor(key))
            * f64::from(SUN_SOLID_ANGLE)
            * f64::from(key.y.max(0.0))
            / PI;
    }
    over_pi as f32
}

/// `E_geom / pi` of `preset` at the light pose (yaw and pitch in radians).
///
/// The rig's irradiance on an upward plane at exposure 1, observer off, divided by pi.
///
/// Cached (the last few values, keyed by the preset and the pose's bits); a pure function of its
/// inputs, so two threads that miss together store the same value.
#[must_use]
pub fn rig_irradiance_over_pi(preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
    let (yaw_bits, pitch_bits) = (light_yaw.to_bits(), light_pitch.to_bits());
    let hit = {
        let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        cache
            .entries
            .iter()
            .flatten()
            .find(|entry| entry.0 == preset && entry.1 == yaw_bits && entry.2 == pitch_bits)
            .map(|entry| entry.3)
    };
    if let Some(value) = hit {
        return value;
    }
    let value = irradiance_over_pi_uncached(preset, light_yaw, light_pitch);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    // Another thread may have stored this very key while the lock was free: keep one entry.
    if cache
        .entries
        .iter()
        .flatten()
        .any(|entry| entry.0 == preset && entry.1 == yaw_bits && entry.2 == pitch_bits)
    {
        return value;
    }
    let slot = cache.next;
    cache.entries[slot] = Some((preset, yaw_bits, pitch_bits, value));
    cache.next = (slot + 1) % CACHE_ENTRIES;
    value
}

/// `albedo * rig_irradiance_over_pi(..)`: the value `EnvironmentSource::Studio::backdrop`
/// carries. An albedo of `0.0` (or less) is As Lit and returns `0.0` without any integration.
#[must_use]
pub fn tray_radiance(albedo: f32, preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
    if albedo > 0.0 {
        albedo * rig_irradiance_over_pi(preset, light_yaw, light_pitch)
    } else {
        0.0
    }
}

/// The radiance [`metered_exposure`] exposes white paper to.
///
/// It is what the grading dome gives it (irradiance over pi of 1), just under the shoulder of
/// the ACES curve: a white tray reads as an off-white sheet (about 0.89 in sRGB) and the stone
/// keeps its tonal range.
pub const METERED_PAPER_RADIANCE: f32 = TRAY_ALBEDO_WHITE;

/// The exposure an incident-light meter sets for `preset` at the light pose.
///
/// The yaw and pitch are in radians. `exposure` is the compensation on top of the reading
/// (`1.0` = as metered): the result shows white paper (albedo [`TRAY_ALBEDO_WHITE`]) lit by the
/// rig at [`METERED_PAPER_RADIANCE`].
///
/// The rigs differ in total light by more than five stops: the daylight sky lights a tray at
/// about a fifth of the grading dome, a studio key with its ring sparks at four to eight times
/// it, so one fixed exposure cannot serve them all. The meter reads the light, not the picture,
/// so black velvet stays black and a grey card grey. No score reads it: the metrics classify
/// light relative to the rig's own ambient, whatever the exposure.
///
/// The UV lamps keep `exposure` unchanged: their light is meant to be invisible, so there is no
/// visible irradiance to meter.
#[must_use]
pub fn metered_exposure(
    exposure: f32,
    preset: LightingPreset,
    light_yaw: f32,
    light_pitch: f32,
) -> f32 {
    exposure * metered_exposure_factor(preset, light_yaw, light_pitch)
}

/// The factor [`metered_exposure`] multiplies the compensation by: `1.0` for the UV lamps and
/// for a rig whose reading cannot be used.
///
/// A frozen scene holds the metered exposure, so dividing it by this factor gives the
/// compensation the live exposure control showed (the exact inverse of [`metered_exposure`] for
/// the same rig and light pose). A loaded HDR map is unmetered and has no factor: its exposure is
/// the control's value as it is.
#[must_use]
pub fn metered_exposure_factor(preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
    if matches!(
        preset,
        LightingPreset::UvLamp365 | LightingPreset::UvLamp395
    ) {
        return 1.0;
    }
    let paper = TRAY_ALBEDO_WHITE * rig_irradiance_over_pi(preset, light_yaw, light_pitch);
    if paper.is_finite() && paper > 1e-4 {
        METERED_PAPER_RADIANCE / paper
    } else {
        1.0
    }
}
