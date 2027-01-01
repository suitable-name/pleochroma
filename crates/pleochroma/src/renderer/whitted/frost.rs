//! Deterministic importance-sampled quadrature of the frosted finish.
//!
//! A frosted facet shows the cosine-weighted mean of the environment over its hemisphere. The
//! estimator is a fixed set of 256 low-discrepancy points mapped through two techniques and
//! combined with the balance heuristic (`f / sum(n_t p_t)`), so it is unbiased and has no seed:
//!
//! - directions with the cosine density `cos / pi` about the facet normal (all 256 for a Studio
//!   rig, 128 for an HDR map);
//! - for an HDR map, 128 directions drawn from the map's luminance distribution
//!   ([`EnvironmentMap::sample_rotated`]), so a small bright source is always sampled, in the same
//!   map texel whatever the map's turn;
//!   An HDR map's radiance is read as the texel under the direction (not interpolated): that is
//!   what the sampling density is proportional to, so no sample carries a large weight from an
//!   interpolated fringe beside a bright texel. Both readings have the same integral up to the
//!   variation of the cosine inside one texel;
//! - for the `DaylightSun` rig, the sun disc as an explicit term (radiance times solid angle times
//!   the cosine); cosine samples that land in the disc read the sky beside it instead.
//!
//! The observer of the head-shadow cone is one direction per facet (`-camera.forward`), as the
//! frost buffer holds one value per plane.

use std::f32::consts::{PI, TAU};

use glam::{DVec3, Vec3};

use crate::{
    optics::raytracer::{
        FacetFinish,
        environment::{SUN_DISC_COS, sun::SUN_SOLID_ANGLE},
    },
    renderer::{
        env_map::{EnvRotation, EnvironmentMap},
        frame_scene::FrameScene,
    },
};

use super::env::WhittedEnv;

/// Directions per facet.
const SAMPLES: u16 = 256;
/// How far beside the sun's direction (radians) the sky is read for the disc's surroundings.
const SUN_PROBE_OFFSET: f32 = 0.02;

pub(super) fn prepare(
    scene: &FrameScene<'_>,
    surface: &crate::optics::raytracer::surface::PreparedSurface<'_, '_>,
    env: &WhittedEnv<'_>,
) -> Vec<Vec3> {
    if !surface.has_frosted() {
        return Vec::new();
    }
    scene
        .planes
        .iter()
        .enumerate()
        .map(|(facet, plane)| {
            if surface.finishes().get(facet) != Some(&FacetFinish::Frosted) {
                return Vec3::ZERO;
            }
            let normal = Vec3::from_array(plane.normal).normalize_or_zero();
            mean(env, normal, -scene.camera.forward)
        })
        .collect()
}

/// The cosine-weighted mean of `env` over the hemisphere of `normal`, seen from `observer`.
pub(super) fn mean(env: &WhittedEnv<'_>, normal: Vec3, observer: Vec3) -> Vec3 {
    if normal.length_squared() <= 0.0 {
        return Vec3::ZERO;
    }
    let quadrature = Quadrature::new(env, normal, observer);
    let mut integral = DVec3::ZERO;
    for k in 0..quadrature.cosine_count {
        integral += quadrature.cosine_term(k).as_dvec3();
    }
    for k in 0..quadrature.env_count {
        integral += quadrature.env_term(k).as_dvec3();
    }
    integral += quadrature.sun_term().as_dvec3();
    (integral / f64::from(PI)).as_vec3()
}

struct Quadrature<'a, 'e> {
    env: &'a WhittedEnv<'e>,
    normal: Vec3,
    tangent: Vec3,
    bitangent: Vec3,
    observer: Vec3,
    hdr: Option<(&'a EnvironmentMap, EnvRotation)>,
    sun: Option<Vec3>,
    cosine_count: u16,
    env_count: u16,
}

impl<'a, 'e> Quadrature<'a, 'e> {
    fn new(env: &'a WhittedEnv<'e>, normal: Vec3, observer: Vec3) -> Self {
        let helper = if normal.y.abs() < 0.9 {
            Vec3::Y
        } else {
            Vec3::X
        };
        let tangent = normal.cross(helper).normalize();
        let bitangent = normal.cross(tangent);
        let hdr = env.hdr_map();
        let env_count = if hdr.is_some() { SAMPLES / 2 } else { 0 };
        Self {
            env,
            normal,
            tangent,
            bitangent,
            observer,
            hdr,
            sun: env.sun_direction(),
            cosine_count: SAMPLES - env_count,
            env_count,
        }
    }

    /// `n_cos p_cos + n_env p_env` at `dir`: the density of the whole point set.
    fn density(&self, dir: Vec3) -> f32 {
        let cosine = self.normal.dot(dir).max(0.0) / PI;
        let cosine_part = f32::from(self.cosine_count) * cosine;
        match self.hdr {
            Some((map, rotation)) => {
                let env_part = f32::from(self.env_count) * map.pdf_rotated(dir, rotation);
                cosine_part + env_part
            }
            None => cosine_part,
        }
    }

    /// `radiance * cos / density`: one sample's share of the integral.
    fn term(&self, dir: Vec3, radiance: Vec3) -> Vec3 {
        let cosine = self.normal.dot(dir);
        let density = self.density(dir);
        if cosine > 0.0 && density > 0.0 && density.is_finite() {
            radiance * (cosine / density)
        } else {
            Vec3::ZERO
        }
    }

    fn cosine_term(&self, k: u16) -> Vec3 {
        let (u0, u1) = point(k, self.cosine_count);
        let radius = u0.sqrt();
        let (sin, cos) = (TAU * u1).sin_cos();
        let up = (1.0 - u0).max(0.0).sqrt();
        let dir =
            self.tangent * (radius * cos) + self.normal * up + self.bitangent * (radius * sin);
        self.term(dir, self.sky(dir))
    }

    fn env_term(&self, k: u16) -> Vec3 {
        let Some((map, rotation)) = self.hdr else {
            return Vec3::ZERO;
        };
        let (u0, u1) = point(k, self.env_count);
        let (dir, _, pdf) = map.sample_rotated(u0, u1, rotation);
        self.env_draw(dir, pdf)
    }

    /// The share of the direction `dir` drawn from the map, whose own density there is `pdf`.
    fn env_draw(&self, dir: Vec3, pdf: f32) -> Vec3 {
        // A draw the map's own density cannot produce (the pole of a lit north row has no solid
        // angle) belongs to no technique: dividing it by the cosine density alone would give it
        // the weight of a cosine draw.
        if !(pdf.is_finite() && pdf > 0.0) {
            return Vec3::ZERO;
        }
        self.term(dir, self.sky(dir))
    }

    /// The environment at `dir`, with the sun disc left to [`Self::sun_term`]. An HDR map reads
    /// the texel under `dir`, the radiance its sampling density is proportional to.
    fn sky(&self, dir: Vec3) -> Vec3 {
        if let Some(texel) = self.env.hdr_texel(dir) {
            return texel;
        }
        match self.sun {
            Some(key) if dir.dot(key) >= SUN_DISC_COS => {
                self.env.leaf(sun_probe(key), self.observer)
            }
            _ => self.env.leaf(dir, self.observer),
        }
    }

    /// The sun disc's share of the integral: its radiance above the sky beside it, its solid
    /// angle and the cosine at its center.
    fn sun_term(&self) -> Vec3 {
        let Some(key) = self.sun else {
            return Vec3::ZERO;
        };
        let disc = self.env.leaf(key, self.observer);
        let sky = self.env.leaf(sun_probe(key), self.observer);
        (disc - sky).max(Vec3::ZERO) * (SUN_SOLID_ANGLE * self.normal.dot(key).max(0.0))
    }
}

/// A direction just outside the sun disc, for reading the sky around it.
fn sun_probe(key: Vec3) -> Vec3 {
    let helper = if key.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let side = key.cross(helper).normalize();
    (key + side * SUN_PROBE_OFFSET).normalize()
}

/// Point `k` of `n` in the unit square: stratified in the first coordinate, van der Corput in the
/// second, each at the middle of its stratum. `n` is at most 256, so the 16-bit reversal is exact.
///
/// Both coordinates are strictly inside `(0, 1)`: a second coordinate of exactly `0` would
/// draw the singular pole of an equirectangular map for point `0` of every set.
fn point(k: u16, n: u16) -> (f32, f32) {
    (
        (f32::from(k) + 0.5) / f32::from(n),
        (f32::from(k.reverse_bits()) + 0.5) / 65_536.0,
    )
}

#[cfg(test)]
mod tests;
