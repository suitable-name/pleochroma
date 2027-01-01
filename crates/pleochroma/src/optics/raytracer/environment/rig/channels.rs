//! The studio rig's entry points: the single-wavelength wrappers and the multi-wavelength and
//! origin-aware lookups built on the direction lighting of `rig.rs`.

use super::{
    DEFAULT_HEAD_SHADOW_COSINES, EnvironmentSource, LightingPreset, StudioLights, Vec3, Viewer,
    aset_spec_input, direction_lighting, direction_lighting_base,
    sample_environment_channel_with_basis,
};

/// The head-shadow cone, the lit backdrop tray and the sky axis of one studio lookup, as the
/// `_shadow_tray` entry points take them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowTray {
    /// The `[outer, inner]` pair from [`head_shadow_cosines`](super::super::head_shadow_cosines).
    pub shadow: [f32; 2],
    /// [`EnvironmentSource::Studio`]'s `backdrop`; `0.0` is As Lit.
    pub tray: f32,
    /// [`EnvironmentSource::Studio`]'s `sky_axis`, the unit direction the zenith of the two
    /// viewer lightings points to; `Vec3::Y` is over the table.
    pub sky_axis: Vec3,
}

/// Radiance along `dir` for a pre-built [`StudioRig`](crate::optics::studio_rig::StudioRig).
///
/// Same arithmetic as [`super::super::sample_studio_environment_observed`], which builds its own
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
/// [`head_shadow_cosines`](super::super::head_shadow_cosines) (the default pair reproduces the
/// unparameterised call bit for bit). The sky axis of the viewer lightings is over the table.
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
        ShadowTray {
            shadow,
            tray: 0.0,
            sky_axis: Vec3::Y,
        },
    )
}

/// [`sample_studio_environment_with_rig_shadow`] over a lit backdrop tray.
///
/// `tray` is [`EnvironmentSource::Studio`]'s `backdrop`: the tray's radiance at exposure 1
/// (`rho * E_rig / pi`, see `tray.rs`), seen below the horizon in place of the preset's own
/// ground. `0.0` is As Lit and is bit-identical to the unsuffixed entry point.
#[must_use]
pub fn sample_studio_environment_with_rig_shadow_tray(
    dir: Vec3,
    lambda_nm: f32,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    shadow_tray: ShadowTray,
) -> f32 {
    let viewer = Viewer {
        observer,
        shadow: shadow_tray.shadow,
        sky_axis: shadow_tray.sky_axis,
    };
    direction_lighting(
        dir,
        lighting_preset,
        exposure,
        rig,
        viewer,
        shadow_tray.tray,
    )
    .radiance(studio_spec_power(lighting_preset, lambda_nm), exposure)
}

/// [`sample_studio_environment_with_rig_spec_power_shadow`] over a lit backdrop tray.
///
/// `tray` is [`EnvironmentSource::Studio`]'s `backdrop` (radiance at exposure 1, see
/// `tray.rs`); `0.0` is As Lit and bit-identical to the unsuffixed entry point.
#[must_use]
pub fn sample_studio_environment_with_rig_spec_power_shadow_tray(
    dir: Vec3,
    lighting_preset: LightingPreset,
    exposure: f32,
    rig: &crate::optics::studio_rig::StudioRig,
    observer: Vec3,
    spec_power: f32,
    shadow_tray: ShadowTray,
) -> f32 {
    let viewer = Viewer {
        observer,
        shadow: shadow_tray.shadow,
        sky_axis: shadow_tray.sky_axis,
    };
    direction_lighting(
        dir,
        lighting_preset,
        exposure,
        rig,
        viewer,
        shadow_tray.tray,
    )
    .radiance(spec_power, exposure)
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
/// [`head_shadow_cosines`](super::super::head_shadow_cosines);
/// the default pair gives the same bits as the unsuffixed spec-power entry. The sky axis of
/// the viewer lightings is over the table.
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
        ShadowTray {
            shadow,
            tray: 0.0,
            sky_axis: Vec3::Y,
        },
    )
}

/// [`sample_studio_environment_with_rig_spec_power`] over a lit backdrop tray (default head
/// shadow, the sky axis over the table).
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
    let viewer = Viewer {
        observer,
        shadow: DEFAULT_HEAD_SHADOW_COSINES,
        sky_axis: Vec3::Y,
    };
    direction_lighting(dir, lighting_preset, exposure, rig, viewer, tray)
        .radiance(spec_power, exposure)
}

/// Samples the studio rig at every wavelength in `lambdas` along the same `dir`.
///
/// The direction's geometry and the preset's Planck constants are evaluated once, then each
/// channel applies its own spectral power. Element `k` matches the scalar
/// [`sample_studio_environment_with_rig_shadow_tray`] up to Planck rounding, so comparisons
/// with separately evaluated channels need a small tolerance.
#[must_use]
fn sample_studio_environment_channels<const N: usize>(
    probe: &StudioProbe<'_>,
    lambdas: &[f32; N],
    tray: f32,
) -> [f32; N] {
    let StudioProbe {
        dir,
        lighting_preset,
        exposure,
        rig,
        observer,
        shadow,
        sky_axis,
    } = *probe;
    let viewer = Viewer {
        observer,
        shadow,
        sky_axis,
    };
    let lighting = direction_lighting(dir, lighting_preset, exposure, rig, viewer, tray);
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

/// The direction, lighting and observer of one studio-rig lookup: the parameters every
/// channel of a multi-wavelength lookup shares.
#[derive(Clone, Copy)]
pub struct StudioProbe<'a> {
    /// Unit direction looked along.
    pub dir: Vec3,
    /// The lighting preset.
    pub lighting_preset: LightingPreset,
    /// Exposure multiplier.
    pub exposure: f32,
    /// The pre-built studio rig.
    pub rig: &'a crate::optics::studio_rig::StudioRig,
    /// Observer (head) direction for the head shadow.
    pub observer: Vec3,
    /// The `[outer, inner]` head-shadow cosines.
    pub shadow: [f32; 2],
    /// The zenith of the two viewer lightings, unit length; `Vec3::Y` is over the table.
    pub sky_axis: Vec3,
}

/// Samples the studio rig at every wavelength in `lambdas` along the same `dir`, channel `k`
/// over its own tray `trays[k]`.
///
/// The direction's tray-independent lighting is evaluated once; each channel then finishes it
/// with its tray and its [`studio_spec_power`]. Element `k` equals
/// [`sample_studio_environment_with_rig_shadow_tray`] at `lambdas[k]` and `trays[k]` bit for bit.
#[must_use]
pub fn sample_studio_environment_channels_with_trays<const N: usize>(
    probe: &StudioProbe<'_>,
    lambdas: &[f32; N],
    trays: &[f32; N],
) -> [f32; N] {
    let StudioProbe {
        dir,
        lighting_preset,
        exposure,
        rig,
        observer,
        shadow,
        sky_axis,
    } = *probe;
    let ground_wanted = trays.iter().any(|&tray| tray > 0.0);
    let viewer = Viewer {
        observer,
        shadow,
        sky_axis,
    };
    let base = direction_lighting_base(dir, lighting_preset, exposure, rig, viewer, ground_wanted);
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
/// Panics when `environment` is `Studio` and `studio` is `None`, as
/// [`sample_environment_channel`] does.
#[inline]
pub fn sample_environment_channels<const N: usize>(
    environment: EnvironmentSource<'_>,
    dir: Vec3,
    lambdas: &[f32; N],
    studio: Option<&StudioLights>,
    observer: Vec3,
) -> [f32; N] {
    match environment {
        EnvironmentSource::Studio {
            preset,
            exposure,
            backdrop,
            sky_axis,
            ..
        } => {
            let lights = studio
                .expect("sample_environment_channels: Studio environment needs its studio lights");
            debug_assert!(
                lights.is_for(&environment),
                "the studio lights are for another pose or head-shadow size"
            );
            let probe = StudioProbe {
                dir,
                lighting_preset: preset,
                exposure,
                rig: lights.rig(),
                observer,
                shadow: lights.head_shadow(),
                sky_axis,
            };
            sample_studio_environment_channels(&probe, lambdas, backdrop)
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
            let rgb = super::super::hdr_rgb_at_exposure(
                map.radiance_rgb_rotated(dir, rotation),
                exposure,
            );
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
/// Test-only: the tests' one-shot reference; production uses
/// `sample_environment_channels_at_with_bases`.
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio` is `None`, as
/// [`sample_environment_channel`] does.
#[must_use]
#[cfg(test)]
pub fn sample_environment_channels_at<const N: usize>(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambdas: &[f32; N],
    studio: Option<&StudioLights>,
    observer: Vec3,
) -> [f32; N] {
    if let Some(lit) = studio_tray_channels(environment, origin, dir, lambdas, studio, observer) {
        return lit;
    }
    sample_environment_channels(environment, dir, lambdas, studio, observer)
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
/// Panics when `environment` is `Studio` and `studio` is `None`, as
/// [`sample_environment_channels`] does.
#[inline]
pub fn sample_environment_channels_with_bases<const N: usize>(
    environment: EnvironmentSource<'_>,
    dir: Vec3,
    lambdas: &[f32; N],
    bases: &[crate::renderer::env_map::SpectralBasis; N],
    studio: Option<&StudioLights>,
    observer: Vec3,
) -> [f32; N] {
    debug_assert!(
        (0..N).all(|k| bases[k].is_for(lambdas[k])),
        "spectral bases are stale for these lambdas"
    );
    match environment {
        EnvironmentSource::HdrMap {
            map,
            exposure,
            rotation,
        } => {
            let rgb = super::super::hdr_rgb_at_exposure(
                map.radiance_rgb_rotated(dir, rotation),
                exposure,
            );
            std::array::from_fn(|k| bases[k].radiance(rgb))
        }
        EnvironmentSource::Studio { .. } => {
            sample_environment_channels(environment, dir, lambdas, studio, observer)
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
/// Panics when `environment` is `Studio` and `studio` is `None`, as
/// [`sample_environment_channels_at`] does.
#[must_use]
pub fn sample_environment_channels_at_with_bases<const N: usize>(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambdas: &[f32; N],
    bases: &[crate::renderer::env_map::SpectralBasis; N],
    studio: Option<&StudioLights>,
    observer: Vec3,
) -> [f32; N] {
    debug_assert!(
        (0..N).all(|k| bases[k].is_for(lambdas[k])),
        "spectral bases are stale for these lambdas"
    );
    if let Some(lit) = studio_tray_channels(environment, origin, dir, lambdas, studio, observer) {
        return lit;
    }
    sample_environment_channels_with_bases(environment, dir, lambdas, bases, studio, observer)
}

/// The Studio lookup of a ray that lands inside the tray shadow map, or `None` otherwise.
fn studio_tray_channels<const N: usize>(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambdas: &[f32; N],
    studio: Option<&StudioLights>,
    observer: Vec3,
) -> Option<[f32; N]> {
    if let EnvironmentSource::Studio {
        preset,
        exposure,
        backdrop,
        sky_axis,
        ..
    } = environment
        && let Some(factors) = environment
            .tray_shadow()
            .and_then(|map| map.factors_for(origin, dir, lambdas))
    {
        let lights = studio
            .expect("sample_environment_channels_at: Studio environment needs its studio lights");
        debug_assert!(
            lights.is_for(&environment),
            "the studio lights are for another pose or head-shadow size"
        );
        let trays: [f32; N] =
            std::array::from_fn(|k| (backdrop * factors[k]).max(f32::MIN_POSITIVE));
        let probe = StudioProbe {
            dir,
            lighting_preset: preset,
            exposure,
            rig: lights.rig(),
            observer,
            shadow: lights.head_shadow(),
            sky_axis,
        };
        return Some(sample_studio_environment_channels_with_trays(
            &probe, lambdas, &trays,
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
/// Panics when `environment` is `Studio` and `studio` is `None`, as
/// [`sample_environment_channel`] does.
#[must_use]
#[cfg(test)]
pub fn sample_environment_channel_at(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambda_nm: f32,
    studio: Option<&StudioLights>,
    observer: Vec3,
) -> f32 {
    sample_environment_channel_at_with_basis(
        environment,
        origin,
        dir,
        lambda_nm,
        &crate::renderer::env_map::SpectralBasis::at(lambda_nm),
        studio,
        observer,
    )
}

/// [`sample_environment_channel_at`] with the spectral basis of `lambda_nm` already built
/// (`SpectralBasis::at(lambda_nm)`); bit-identical to it.
///
/// # Panics
///
/// Panics when `environment` is `Studio` and `studio` is `None`, as
/// [`sample_environment_channel`] does.
#[must_use]
pub fn sample_environment_channel_at_with_basis(
    environment: EnvironmentSource<'_>,
    origin: Vec3,
    dir: Vec3,
    lambda_nm: f32,
    basis: &crate::renderer::env_map::SpectralBasis,
    studio: Option<&StudioLights>,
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
    sample_environment_channel_with_basis(environment, dir, lambda_nm, basis, studio, observer)
}
