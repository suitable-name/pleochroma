//! The sky of the view card under a studio rig or an HDR map: the light of a direction as a
//! luminance factor against white paper.
//!
//! The light is the picture's own. A studio preset is read with the renderer's production
//! lookup at the probe wavelength, without the tray and at exposure 1; a map through its
//! acceptance copy (`EnvironmentMap::acceptance_luminance`), turned once. White paper is
//! lying flat where the tray is, in the same light without the head: for a studio preset the
//! renderer's metering value times the preset's spectral power, for a map the value kept with
//! the copy. Where white paper gets no light there is no sky.
//!
//! The figures add no head of their own here: where the picture of a preset has a head shadow,
//! the lookup has it, and the light with the head removed is the same lookup at the head angle
//! 0. Lights belong to one head angle, so every angle a figure reads has its own, built once
//! with the sky and shared by its clones.

use std::sync::Arc;

use glam::Vec3;

use super::{LeafLight, frame::separation_deg};
use crate::{
    cast::f64_to_f32,
    optics::raytracer::{
        EnvironmentSource, LightingModel, LightingPreset,
        environment::{
            StudioLights, rig_irradiance_over_pi, sample_environment_channel_with_basis,
            sun::{SUN_SOLID_ANGLE, sun_radiance_factor},
        },
        studio_spec_power,
    },
    renderer::env_map::{AcceptanceLuminance, EnvRotation, SpectralBasis, acceptance_weight},
};

/// The wavelength the studio rigs are probed at, the photopic luminosity peak.
const PROBE_WAVELENGTH_NM: f32 = 550.0;

/// The light of a studio rig or an HDR map against white paper.
#[derive(Clone, Debug)]
pub struct RigSky {
    source: Source,
    /// The luminance of white paper, above 0.
    paper: f32,
    /// Test skies only: the back is not closed.
    #[cfg(test)]
    open_back: bool,
}

#[derive(Clone, Debug)]
enum Source {
    Studio(StudioSource),
    Map {
        copy: Arc<AcceptanceLuminance>,
        rotation: EnvRotation,
    },
}

#[derive(Clone, Debug)]
struct StudioSource {
    preset: LightingPreset,
    light_yaw: f32,
    light_pitch: f32,
    /// The head angle in degrees, as the environment keeps it.
    head_deg: f32,
    basis: SpectralBasis,
    /// The lights of `head_deg`.
    lights: Arc<StudioLights>,
    /// The lights of the head angle 0, only where the picture has a head.
    open: Option<Arc<StudioLights>>,
}

/// Whether the picture of `preset` has a head shadow: its lighting function calls
/// `observer_visibility`. The key of the metrics cache asks it too.
pub(in crate::color::metrics) const fn picture_has_head(preset: LightingPreset) -> bool {
    matches!(
        preset.model(),
        LightingModel::IsoHemisphere
            | LightingModel::LightTent
            | LightingModel::DaylightDome
            | LightingModel::DaylightSun
    )
}

/// The scene of `preset` that the lookup reads: exposure 1, no tray.
const fn bare_scene(
    preset: LightingPreset,
    light_yaw: f32,
    light_pitch: f32,
    head_deg: f32,
) -> EnvironmentSource<'static> {
    preset
        .studio(1.0, light_yaw, light_pitch)
        .with_head_shadow(head_deg)
}

impl StudioSource {
    /// The source at the head angle `deg`, its lights built for that angle; `open` stays.
    fn at_head(&self, deg: f32) -> Self {
        let head_deg =
            bare_scene(self.preset, self.light_yaw, self.light_pitch, deg).head_shadow_deg();
        Self {
            head_deg,
            lights: Arc::new(StudioLights::new(
                self.light_yaw,
                self.light_pitch,
                head_deg,
            )),
            ..self.clone()
        }
    }

    /// The luminance along `dir` for a viewer at `eye`, under `lights` of the head angle
    /// `head_deg`.
    ///
    /// The sun preset's sky is read as the daylight dome's, which is the same arithmetic but
    /// for the disc, and the disc is added through the acceptance cone. The head does not dim
    /// the sun.
    fn luminance(&self, head_deg: f32, lights: &StudioLights, dir: Vec3, eye: Vec3) -> f32 {
        let has_disc = self.preset.model() == LightingModel::DaylightSun;
        let read = if has_disc {
            LightingPreset::DaylightDome
        } else {
            self.preset
        };
        let sky = sample_environment_channel_with_basis(
            bare_scene(read, self.light_yaw, self.light_pitch, head_deg),
            dir,
            PROBE_WAVELENGTH_NM,
            &self.basis,
            Some(lights),
            eye,
        );
        if !has_disc {
            return sky;
        }
        let key = lights.rig().key_dir;
        let radiance =
            studio_spec_power(self.preset, PROBE_WAVELENGTH_NM) * sun_radiance_factor(key);
        let power = f64::from(radiance) * f64::from(SUN_SOLID_ANGLE);
        let weight = acceptance_weight(separation_deg(dir, key).to_radians());
        sky + f64_to_f32(power * weight)
    }
}

impl RigSky {
    /// The sky of `environment` at exposure 1, with its light pose and head angle and without
    /// the tray. `None` when the environment gives white paper no light at the probe
    /// wavelength.
    #[must_use]
    pub fn new(environment: &EnvironmentSource<'_>) -> Option<Self> {
        match *environment {
            EnvironmentSource::Studio {
                preset,
                light_yaw,
                light_pitch,
                head_shadow_deg,
                ..
            } => {
                let spec_power = studio_spec_power(preset, PROBE_WAVELENGTH_NM);
                let paper = spec_power * rig_irradiance_over_pi(preset, light_yaw, light_pitch);
                if !(paper.is_finite() && paper > 0.0) {
                    return None;
                }
                let head_deg =
                    bare_scene(preset, light_yaw, light_pitch, head_shadow_deg).head_shadow_deg();
                let lights = |deg| Arc::new(StudioLights::new(light_yaw, light_pitch, deg));
                Some(Self::of(
                    Source::Studio(StudioSource {
                        preset,
                        light_yaw,
                        light_pitch,
                        head_deg,
                        basis: SpectralBasis::at(PROBE_WAVELENGTH_NM),
                        lights: lights(head_deg),
                        open: picture_has_head(preset).then(|| lights(0.0)),
                    }),
                    paper,
                ))
            }
            EnvironmentSource::HdrMap { map, rotation, .. } => {
                // A map that is dark above the horizon gives paper no light; the copy alone
                // would let light from just below spill over it.
                if !map.has_upper_light() {
                    return None;
                }
                let copy = Arc::clone(map.acceptance_luminance());
                let paper = copy.paper();
                (paper.is_finite() && paper > 0.0)
                    .then(|| Self::of(Source::Map { copy, rotation }, paper))
            }
        }
    }

    const fn of(source: Source, paper: f32) -> Self {
        Self {
            source,
            paper,
            #[cfg(test)]
            open_back: false,
        }
    }

    /// The same sky without the closed back, for the comparison with the picture. No figure
    /// uses it.
    #[cfg(test)]
    #[must_use]
    pub const fn open_back(mut self) -> Self {
        self.open_back = true;
        self
    }

    /// The same sky with the head angle `deg` (`with_head_shadow`) and lights built for it. The
    /// white paper and the lights of the head angle 0 do not depend on the head and are kept.
    /// A map has no head and is returned as it is.
    #[must_use]
    pub fn with_head(&self, deg: f32) -> Self {
        let mut sky = self.clone();
        if let Source::Studio(studio) = &self.source {
            sky.source = Source::Studio(studio.at_head(deg));
        }
        sky
    }

    /// Whether the picture of the environment has a head shadow. Where it has none, the light
    /// with the head removed is the light itself, and the pose has no head ladder.
    #[must_use]
    pub const fn has_head(&self) -> bool {
        match &self.source {
            Source::Studio(studio) => studio.open.is_some(),
            Source::Map { .. } => false,
        }
    }

    /// The luminance along the unit direction `dir` for a viewer at the unit direction `eye`.
    #[must_use]
    pub fn luminance(&self, dir: Vec3, eye: Vec3) -> f32 {
        match &self.source {
            Source::Studio(studio) => studio.luminance(studio.head_deg, &studio.lights, dir, eye),
            Source::Map { copy, rotation } => copy.toward(rotation.to_map(dir)),
        }
    }

    /// [`Self::luminance`] against white paper: the light the eye gets.
    #[must_use]
    pub fn factor(&self, dir: Vec3, eye: Vec3) -> f32 {
        self.luminance(dir, eye) / self.paper
    }

    /// [`Self::factor`] with the head removed.
    #[must_use]
    pub fn factor_open(&self, dir: Vec3, eye: Vec3) -> f32 {
        if let Source::Studio(studio) = &self.source
            && let Some(open) = &studio.open
        {
            return studio.luminance(0.0, open, dir, eye) / self.paper;
        }
        self.factor(dir, eye)
    }

    /// The two numbers of a leaf; both 0 through a facet of the back.
    pub(super) fn light_toward(&self, dir: Vec3, down_facing: bool, eye: Vec3) -> LeafLight {
        #[cfg(test)]
        let closed = down_facing && !self.open_back;
        #[cfg(not(test))]
        let closed = down_facing;
        if closed {
            return LeafLight::default();
        }
        let seen = self.factor(dir, eye);
        let open = if self.has_head() {
            self.factor_open(dir, eye)
        } else {
            seen
        };
        LeafLight { open, seen }
    }
}

/// Two skies are equal when they read the same light: the same preset, light pose and head
/// angle, or the same copy of a map at the same turn.
impl PartialEq for RigSky {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(test)]
        if self.open_back != other.open_back {
            return false;
        }
        let same_source = match (&self.source, &other.source) {
            (Source::Studio(a), Source::Studio(b)) => {
                let bits = |studio: &StudioSource| {
                    [studio.light_yaw, studio.light_pitch, studio.head_deg].map(f32::to_bits)
                };
                a.preset == b.preset && bits(a) == bits(b)
            }
            (
                Source::Map { copy, rotation },
                Source::Map {
                    copy: other_copy,
                    rotation: other_rotation,
                },
            ) => Arc::ptr_eq(copy, other_copy) && rotation == other_rotation,
            _ => false,
        };
        same_source && self.paper.to_bits() == other.paper.to_bits()
    }
}

impl Eq for RigSky {}

#[cfg(test)]
mod tests;
