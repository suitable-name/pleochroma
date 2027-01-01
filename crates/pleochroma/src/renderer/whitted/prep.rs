//! Immutable per-scene preparation for the deterministic ray tracer.

use glam::{Mat3, Vec3};

use crate::{
    color::space::ColorSpace,
    optics::{
        fluorescence::Fluorescence,
        raytracer::{EnvironmentSource, LightingPreset, environment::environment_white_balance},
    },
    renderer::{engine::RayOptions, frame_scene::FrameScene},
};

use super::{
    WhittedDecline, env::WhittedEnv, frost, tint::BinnedAbsorption, zoned_tint::ZonedTint,
};

/// The deepest chain [`WhittedPrep::new`] prepares.
///
/// A larger `max_bounces` is clamped to it. A
/// clear stone can trap a branch in total internal reflection with its weight intact, so only
/// this depth ends the chain, on the CPU and in the shader that reads `max_depth`.
pub const MAX_DEPTH: u32 = 128;

/// The wavelengths, in nanometers, at which Fire mode reads the refractive index of the red,
/// green and blue chain.
///
/// They sit near the centers of the red, green and blue sensitivity of the display primaries, so
/// each chain traces the index its channel mostly sees.
pub const FIRE_PROBE_WAVELENGTHS_NM: [f32; 3] = [615.0, 545.0, 465.0];

/// The smallest index difference between the red and the blue chain for which Fire mode traces
/// three chains.
///
/// Below it the dispersion is too small to show as color, and one chain at the D-line index gives
/// the same image for a third of the work. It is far below the index spread of any gem, even the
/// least dispersive, so only a material with no dispersion at all falls under it.
pub const FIRE_MIN_INDEX_SPREAD: f32 = 1.0e-5;

/// A refractive-index chain and the RGB channels its radiance contributes to.
#[derive(Clone, Copy, Debug)]
pub struct Chain {
    /// Scalar refractive index.
    pub n: f32,
    /// RGB channel selector; white for the single-index chain.
    pub mask: Vec3,
}

/// All expensive tint, light and frost preparation, cached once per scene.
pub struct WhittedPrep<'a> {
    /// The fixed one- or three-index chains.
    pub chains: [Chain; 3],
    /// Number of active entries in `chains`.
    pub chain_count: u8,
    /// The material's spectral absorption, binned (see [`BinnedAbsorption`]).
    pub absorption: BinnedAbsorption,
    /// The zone-resolved absorption of a zoned material; when set it replaces `absorption` in
    /// the chain, and the GPU kernel, which has no zone tables, declines the scene.
    pub zoned: Option<ZonedTint>,
    /// Deterministic environment sampler.
    pub env: WhittedEnv<'a>,
    /// Scale of polished primary reflection only.
    pub glare: f32,
    /// Cosine-mean outside radiance per plane; empty for all polished facets.
    pub frost: Vec<Vec3>,
    /// Inverse of the renderer's linear-sRGB conversion matrix.
    pub rgb_to_xyz: Mat3,
    /// Bradford LMS scale toward D65 for Planckian Studio presets, otherwise absent.
    pub white_balance: Option<Vec3>,
    /// Maximum chain depth.
    pub max_depth: u32,
    /// Sanitized fixed AA tap count.
    pub taps: u8,
    /// The zenith of the sky the preparation was built for; see [`Self::is_for`].
    pub(super) sky_axis: Vec3,
}

impl<'a> WhittedPrep<'a> {
    /// Resolves a scene once. UV illumination and fluorescence require Path-Traced.
    ///
    /// # Errors
    /// Returns the reason the requested scene cannot use this renderer.
    pub fn new(
        scene: &FrameScene<'a>,
        fluorescence: &Fluorescence,
        ray: RayOptions,
    ) -> Result<Self, WhittedDecline> {
        if !fluorescence.is_empty() {
            return Err(WhittedDecline::Fluorescence);
        }
        if scene
            .environment
            .lighting_preset()
            .is_some_and(LightingPreset::is_uv_lamp)
        {
            return Err(WhittedDecline::UvLamp);
        }
        let material = scene.material;
        let indices =
            FIRE_PROBE_WAVELENGTHS_NM.map(|wavelength| material.dispersion.evaluate(wavelength));
        let three = ray.fire && (indices[0] - indices[2]).abs() >= FIRE_MIN_INDEX_SPREAD;
        let chains = if three {
            std::array::from_fn(|index| Chain {
                n: indices[index],
                mask: [Vec3::X, Vec3::Y, Vec3::Z][index],
            })
        } else {
            [Chain {
                n: material.dispersion.n_d(),
                mask: Vec3::ONE,
            }; 3]
        };
        let absorption = super::tint::binned_absorption_for(material, scene.environment);
        let zoned = ZonedTint::new(material, scene.environment);
        let env = WhittedEnv::new(scene.environment);
        let surface = crate::optics::raytracer::surface::PreparedSurface::new(
            scene.facet_finishes,
            crate::optics::raytracer::surface::SurfaceScene::IDEAL,
            scene.planes.len(),
        );
        let frost = frost::prepare(scene, &surface, &env);
        let white_balance = match scene.environment {
            EnvironmentSource::Studio { preset, .. } if preset.uses_white_balance() => {
                Some(environment_white_balance(scene.environment))
            }
            _ => None,
        };
        Ok(Self {
            chains,
            chain_count: if three { 3 } else { 1 },
            absorption,
            zoned,
            env,
            glare: scene.environment.surface_glare(),
            frost,
            rgb_to_xyz: rgb_to_xyz(),
            white_balance,
            max_depth: scene.max_bounces.min(MAX_DEPTH),
            taps: ray.sanitized().aa_taps,
            sky_axis: scene.environment.sky_axis(),
        })
    }

    /// The zenith of the sky this preparation was built for
    /// (`EnvironmentSource::sky_axis` of the scene's description).
    #[must_use]
    pub const fn sky_axis(&self) -> Vec3 {
        self.sky_axis
    }

    /// Whether this preparation was built for the sky axis of `environment`, bit for bit.
    ///
    /// The sampler keeps the axis of the description it was built from, so a preparation
    /// kept across a camera turn under a viewer lighting draws the old sky. A cache that
    /// keeps a preparation asks this before each use and builds it again on `false`.
    #[must_use]
    pub fn is_for(&self, environment: &EnvironmentSource<'_>) -> bool {
        self.sky_axis.to_array().map(f32::to_bits)
            == environment.sky_axis().to_array().map(f32::to_bits)
    }

    /// Makes preparation cacheable beside owned scene data without self-references.
    /// HDR pixels are copied at most once, when this method detaches the sampler.
    #[must_use]
    pub fn into_owned(self) -> WhittedPrep<'static> {
        self.into_owned_with_hdr(None)
    }

    /// Detaches preparation while sharing the scene's existing HDR allocation.
    /// A mismatched map is ignored so an unrelated scene can never replace the light.
    #[must_use]
    pub fn into_owned_with_hdr(
        self,
        shared: Option<std::sync::Arc<crate::renderer::env_map::EnvironmentMap>>,
    ) -> WhittedPrep<'static> {
        WhittedPrep {
            chains: self.chains,
            chain_count: self.chain_count,
            absorption: self.absorption,
            zoned: self.zoned,
            env: self.env.into_owned_with_hdr(shared),
            glare: self.glare,
            frost: self.frost,
            rgb_to_xyz: self.rgb_to_xyz,
            white_balance: self.white_balance,
            max_depth: self.max_depth,
            taps: self.taps,
            sky_axis: self.sky_axis,
        }
    }

    #[cfg(test)]
    pub(super) fn for_tests(n: f32, alpha: Vec3, env_rgb: Vec3, max_depth: u32, taps: u8) -> Self {
        Self {
            chains: [Chain { n, mask: Vec3::ONE }; 3],
            chain_count: 1,
            absorption: BinnedAbsorption::rgb_for_tests(alpha),
            zoned: None,
            env: WhittedEnv::for_tests(env_rgb),
            glare: 1.0,
            frost: Vec::new(),
            rgb_to_xyz: rgb_to_xyz(),
            white_balance: None,
            max_depth,
            taps: RayOptions {
                aa_taps: taps,
                fire: false,
            }
            .sanitized()
            .aa_taps,
            sky_axis: Vec3::Y,
        }
    }
}

pub(super) fn rgb_to_xyz() -> Mat3 {
    let rows = ColorSpace::Srgb.xyz_to_rgb_matrix();
    Mat3::from_cols_array_2d(&rows).transpose().inverse()
}
