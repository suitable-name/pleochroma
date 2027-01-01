//! Next-event-estimation sampling and pdf lookups for the analytic sun and an `HdrMap`.

use super::{
    EnvironmentSource, LightingModel, LightingPreset, StudioLights,
    rig::daylight_sun_effective_mis,
    sun::{SUN_SOLID_ANGLE, sun_cone_direction, sun_nee_pdf, sun_radiance_factor},
};
use crate::renderer::env_map::SpectralBasis;
use glam::Vec3;

/// One next-event-estimation draw toward the environment: the sampled
/// direction, its solid-angle-measure pdf under [`EnvironmentMap::sample`]'s own
/// importance distribution, and the RGB radiance in that direction at the map's exposure
/// ([`super::hdr_rgb_at_exposure`], the scale the miss lookups apply too), from which a
/// caller lifts each channel's own spectral radiance via
/// [`crate::renderer::env_map::rgb_to_spectral_radiance`] -- the same lift
/// [`EnvironmentMap::radiance_at`] itself uses.
///
/// [`EnvironmentMap::sample`]: crate::renderer::env_map::EnvironmentMap::sample
/// [`EnvironmentMap::radiance_at`]: crate::renderer::env_map::EnvironmentMap::radiance_at
///
/// For the analytic sun ([`LightingModel::DaylightSun`]) `rgb` is unused and `sun` carries
/// the wavelength-independent radiance factor instead, because the sun's radiance is the
/// preset's own spectral power times a scalar, not an RGB texel: use [`Self::radiance`],
/// which picks the right source.
pub(in super::super) struct EnvNeeSample {
    pub(in super::super) dir: Vec3,
    pub(in super::super) pdf: f32,
    pub(in super::super) rgb: [f32; 3],
    /// `Some` for an analytic-sun draw, `None` for an HDR-map draw.
    pub(in super::super) sun: Option<SunNeeRadiance>,
}

/// The radiance of an analytic-sun NEE draw: `geometry * (spectral_power(lambda) *
/// exposure)`, the very expression [`DirectionLighting::Scaled`] evaluates for a direction
/// inside the disc, so the light-sampled and the BSDF-sampled technique see the same
/// radiance.
#[derive(Clone, Copy)]
pub(in super::super) struct SunNeeRadiance {
    geometry: f32,
    exposure: f32,
    preset: LightingPreset,
}

impl EnvNeeSample {
    /// This draw's spectral radiance at `lambda_nm`: the HDR texel lifted to a spectrum with
    /// `basis` (the spectral basis of `lambda_nm`, carried by the path), or the sun's
    /// `geometry * (spectral_power * exposure)`.
    #[must_use]
    pub(in super::super) fn radiance(&self, lambda_nm: f32, basis: &SpectralBasis) -> f32 {
        debug_assert!(
            basis.is_for(lambda_nm),
            "the spectral basis is stale for this lambda"
        );
        self.sun.map_or_else(
            || basis.radiance(self.rgb),
            |sun| sun.geometry * (sun.preset.spectral_power(lambda_nm) * sun.exposure),
        )
    }
}

/// Whether `environment` offers a light-sampling (NEE) technique at all: an HDR map
/// (importance-sampled texels) or the analytic sun of [`LightingPreset::DaylightSun`]
/// (uniform cone sampling). Every other analytic rig is smooth enough for BSDF sampling
/// alone.
#[must_use]
pub(in super::super) fn environment_supports_nee(environment: EnvironmentSource<'_>) -> bool {
    match environment {
        EnvironmentSource::Studio { preset, .. } => preset.model() == LightingModel::DaylightSun,
        EnvironmentSource::HdrMap { .. } => true,
    }
}

/// Draws one NEE direction from `environment`'s own importance distribution, from two
/// independent uniform `[0, 1)` randoms.
///
/// - [`EnvironmentSource::HdrMap`]: the map's importance distribution (the texel's RGB at
///   the map's exposure; the pdf is the distribution's alone); `None` for a degenerate
///   draw (`pdf <= 0.0`, e.g. a direction whose row/column solid angle collapsed to
///   nothing at a pole). WGSL twin: `dist2d_sample` plus `hdr_rgb_at_exposure` at the two
///   NEE call sites of `transport_bounce/06_nee_sampling.wgsl`.
/// - [`EnvironmentSource::Studio`] with [`LightingPreset::DaylightSun`]: a direction
///   uniform over the sun disc ([`sun_cone_direction`]), `pdf = 1 / SUN_SOLID_ANGLE`, around
///   `sun_key_dir`, the key direction the caller carries (from the trace's `StudioLights`);
///   `None` computes it for this call, with the same bits. `None` (no draw) while the sun is
///   switched off by the horizon fade (`sun_radiance_factor == 0`).
/// - every other analytic rig: `None` (no light-sampling technique, see
///   `scattering::NeeContext`'s doc comment).
///
/// Either way a `None` means the caller should simply skip this NEE contribution for the
/// current event, not fabricate one.
#[must_use]
pub(in super::super) fn sample_environment_for_nee(
    environment: EnvironmentSource<'_>,
    sun_key_dir: Option<Vec3>,
    u0: f32,
    u1: f32,
) -> Option<EnvNeeSample> {
    match environment {
        EnvironmentSource::Studio {
            preset,
            exposure,
            light_yaw,
            light_pitch,
            ..
        } if preset.model() == LightingModel::DaylightSun => {
            let key_dir = sun_key_dir.unwrap_or_else(|| key_dir_only(light_yaw, light_pitch));
            // A switched-off sun (key at or below the horizon) has no light-sampling
            // technique: no draw, and `environment_nee_pdf` is `0.0` there too.
            if sun_radiance_factor(key_dir) <= 0.0 {
                return None;
            }
            Some(EnvNeeSample {
                dir: sun_cone_direction(key_dir, u0, u1),
                pdf: 1.0 / SUN_SOLID_ANGLE,
                rgb: [0.0; 3],
                sun: Some(SunNeeRadiance {
                    geometry: sun_radiance_factor(key_dir),
                    exposure,
                    preset,
                }),
            })
        }
        EnvironmentSource::Studio { .. } => None,
        EnvironmentSource::HdrMap {
            map,
            exposure,
            rotation,
        } => {
            // The direction comes back in the world (`rotation.to_world` of the map-frame
            // draw); the RGB and the pdf are the unrotated draw's.
            let (dir, rgb, pdf) = map.sample_rotated(u0, u1, rotation);
            (pdf > 0.0).then_some(EnvNeeSample {
                dir,
                pdf,
                rgb: super::hdr_rgb_at_exposure(rgb, exposure),
                sun: None,
            })
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many times this thread computed a key direction (tests count them to prove an NEE
    /// entry point given the carried direction computes none).
    pub(super) static KEY_DIR_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The key light's direction for a light pose, with exactly the arithmetic of
/// `StudioRig::new`'s `key_dir` (bit-identical, pinned by a test) without building the
/// whole rig. The NEE entry points use it only when the caller carries no direction
/// (`sun_key_dir` is `None`).
fn key_dir_only(light_yaw: f32, light_pitch: f32) -> Vec3 {
    #[cfg(test)]
    KEY_DIR_BUILDS.with(|count| count.set(count.get() + 1));
    let cos_pitch = light_pitch.cos();
    let sin_pitch = light_pitch.sin();
    let cos_yaw = light_yaw.cos();
    let sin_yaw = light_yaw.sin();
    Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw).normalize()
}

/// Test hook: [`key_dir_only`] for the bit-identity test against `StudioRig`.
#[cfg(test)]
pub(super) fn key_dir_only_for_test(light_yaw: f32, light_pitch: f32) -> Vec3 {
    key_dir_only(light_yaw, light_pitch)
}

/// The solid-angle-measure pdf [`sample_environment_for_nee`] would assign to `dir`,
/// computed independently of any particular sample -- the OTHER half of a balance-heuristic
/// MIS weight: evaluating the light-sampling technique's own density at a direction the
/// COMPETING (BSDF/phase) technique produced. `0.0` for every [`EnvironmentSource::Studio`]
/// preset except [`LightingPreset::DaylightSun`] (matching [`sample_environment_for_nee`]'s
/// `None`: no light-sampling technique exists to compete against there); for the sun it is
/// `1 / SUN_SOLID_ANGLE` inside the disc and `0.0` outside it or while the sun is switched off
/// ([`sun_nee_pdf`]).
#[must_use]
pub(in super::super) fn environment_nee_pdf(
    environment: EnvironmentSource<'_>,
    sun_key_dir: Option<Vec3>,
    dir: Vec3,
) -> f32 {
    match environment {
        EnvironmentSource::Studio {
            preset,
            light_yaw,
            light_pitch,
            ..
        } if preset.model() == LightingModel::DaylightSun => sun_nee_pdf(
            sun_key_dir.unwrap_or_else(|| key_dir_only(light_yaw, light_pitch)),
            dir,
        ),
        EnvironmentSource::Studio { .. } => 0.0,
        EnvironmentSource::HdrMap { map, rotation, .. } => map.pdf_rotated(dir, rotation),
    }
}

/// The weight a path-sampled escape along `dir` gives its radiance when the light-sampling
/// technique carries the balance weight `light_weight` (`balance_heuristic(phase_pdf,
/// environment_nee_pdf(..))` of the event that sampled the path).
///
/// An HDR map is sampled over the whole map, so the whole radiance takes `light_weight`. The
/// analytic sun is sampled over its disc only, so only the sun's share of the radiance takes it
/// (`rig::daylight_sun_effective_mis`) and the sky, aureole and ground keep the weight `1.0`
/// (nothing else samples them). `studio` is the trace's rig and head-shadow pair, `observer` the
/// unit direction towards the eye, as for the escape lookup itself. `1.0` stays `1.0`.
///
/// # Panics
///
/// Panics when `environment` is the analytic sun, `light_weight` is not `1.0` and `studio` is
/// `None`, as the escape lookup does.
#[must_use]
pub(in super::super) fn effective_light_mis(
    environment: EnvironmentSource<'_>,
    studio: Option<&StudioLights>,
    observer: Vec3,
    dir: Vec3,
    light_weight: f32,
) -> f32 {
    if light_weight.to_bits() == 1.0f32.to_bits() {
        return light_weight;
    }
    match environment {
        EnvironmentSource::Studio { preset, .. }
            if preset.model() == LightingModel::DaylightSun =>
        {
            let lights =
                studio.expect("effective_light_mis: the analytic sun needs its studio lights");
            daylight_sun_effective_mis(
                dir,
                lights.rig(),
                observer,
                lights.head_shadow(),
                light_weight,
            )
        }
        EnvironmentSource::Studio { .. } | EnvironmentSource::HdrMap { .. } => light_weight,
    }
}
