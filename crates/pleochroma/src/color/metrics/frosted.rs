//! Frosted facets in the analytic metrics tracer.
//!
//! The metrics ledger is its own tracer, not the render tracer, so a facet finish has to be
//! taught to it separately. A [`FacetFinish::Frosted`] facet scatters
//! the way [`apply_ground_bounce`] scatters it in the render tracer (the GGX ground lobe,
//! `alpha` 0.45):
//!
//! - one broadband unpolarized Fresnel reflect probability `r_unpol` (the polished interface's
//!   sharp per-wavelength structure is averaged away), clamped to the polished dispatch's
//!   selection range and drawn against `FRESNEL_BRANCH_STREAM`;
//! - total internal reflection, where the polished facet would reflect specularly, takes the top
//!   of that range, so a tilted micro-normal can still let the ray out;
//! - the new direction is the exact mirror (or Snell) direction at a micro-normal drawn from the
//!   visible normals of the GGX lobe about the macroscopic normal of the side the ray comes from
//!   (`FROSTED_DIR_U_STREAM` / `FROSTED_DIR_V_STREAM`);
//! - a sample the micro-surface shadows, or that ends on the wrong side of the facet, becomes the
//!   mirror direction, which keeps the ray where it was; the render tracer gives such a sample
//!   weight `0` and the metrics tracer, where the branch itself carries the energy, ignores it;
//! - the branch itself carries the energy: the path weight stays `1`, so the Fresnel
//!   transmittance of the entry and the exit that a polished path multiplies in is `1` here.
//!
//! The render tracer draws those numbers from a per-path seed. The metrics tracer has no path
//! seed, so [`path_seed`] hashes the bits of the entry point and direction: a pure function of
//! the ray, the same for a path and its followings at other wavelengths, and independent of the
//! thread that traces it. A frosted stone's figures are therefore a Monte Carlo estimate over
//! the rays of the cells, but a reproducible one: same stone, same pose, same bits.
//!
//! [`apply_ground_bounce`]: crate::optics::raytracer::surface::apply_ground_bounce

use glam::Vec3;

use crate::optics::raytracer::{
    FRESNEL_BRANCH_STREAM, FROSTED_DIR_U_STREAM, FROSTED_DIR_V_STREAM, hash_u32,
    surface::{GroundCtx, GroundInterface, GroundParams},
    unit_from_u32,
};

/// What one frosted facet did to a ray.
#[derive(Clone, Copy, Debug)]
pub(super) struct FrostedEvent {
    /// The new propagation direction, a unit vector.
    pub(super) dir: Vec3,
    /// `true` when the ray went through the facet into the other medium; `false` when it
    /// reflected diffusely and stayed where it was.
    pub(super) crossed: bool,
}

/// The per-path seed of the frosted draws for a ray that enters the stone at `origin` heading
/// along `dir`: a hash of their bits.
pub(super) fn path_seed(origin: Vec3, dir: Vec3) -> u32 {
    [origin.x, origin.y, origin.z, dir.x, dir.y, dir.z]
        .into_iter()
        .fold(0x9E37_79B9_u32, |seed, component| {
            hash_u32(seed ^ component.to_bits())
        })
}

/// One uniform `[0, 1)` draw of the stream `salt` for `bounce` of the path `seed`: the same
/// `unit_from_u32` conversion as `apply_ground_bounce`, so the two cannot drift apart.
const fn draw(seed: u32, bounce: u32, salt: u32) -> f32 {
    unit_from_u32(hash_u32(seed ^ hash_u32(bounce ^ salt)))
}

/// A ray meets a frosted facet from the medium of index `n1`, the other side being `n2`.
///
/// `normal` is the facet's outward normal turned to face the medium the ray is in (the
/// outward normal itself for a ray in air about to enter, its negation for a ray inside the
/// stone), exactly as the render tracer hands it to `apply_ground_bounce`, and `incident` the
/// propagation direction of the ray (the lobe is anisotropic in the ray's own geometry, so the
/// direction matters, not just the angle); `cos_i` is the cosine of the angle of incidence and
/// `sin2_t` the squared sine of the refraction angle (greater than `1` for total internal
/// reflection). `bounce` numbers the interface events of the path so that every event draws from
/// its own streams.
///
/// The sample is `apply_ground_bounce`'s: both call [`GroundCtx::sample`] with the same draws;
/// the test `a_frosted_event_is_the_render_tracers_frosted_bounce` pins the two together.
pub(super) fn frosted_event(
    (n1, n2): (f32, f32),
    cos_i: f32,
    sin2_t: f32,
    (normal, incident): (Vec3, Vec3),
    seed: u32,
    bounce: u32,
) -> FrostedEvent {
    let branch = draw(seed, bounce, FRESNEL_BRANCH_STREAM);
    frosted_sample(
        (n1, n2),
        cos_i,
        sin2_t,
        (normal, incident),
        (seed, bounce),
        branch,
    )
}

/// [`frosted_event`] with `branch` as the uniform number that decides between reflection and
/// transmission.
fn frosted_sample(
    (n1, n2): (f32, f32),
    cos_i: f32,
    sin2_t: f32,
    (normal, incident): (Vec3, Vec3),
    (seed, bounce): (u32, u32),
    branch: f32,
) -> FrostedEvent {
    let u1 = draw(seed, bounce, FROSTED_DIR_U_STREAM);
    let u2 = draw(seed, bounce, FROSTED_DIR_V_STREAM);
    let ground = GroundCtx::new(
        normal,
        incident,
        GroundParams::DEFAULT,
        GroundInterface {
            n1,
            n2,
            cos_i,
            sin2_t,
        },
    );
    let sample = ground.sample(u1, u2, branch);
    FrostedEvent {
        dir: sample.dir,
        crossed: sample.crossed,
    }
}

/// [`frosted_event`] for a ray in air that meets the outside of a stone of index `index`.
///
/// `outward` is the facet's outward normal, `incident` the ray's direction and `cos_i` its
/// cosine of incidence, in `[0, 1]`.
pub(super) fn frosted_from_outside(
    index: f32,
    outward: Vec3,
    incident: Vec3,
    cos_i: f32,
    seed: u32,
    bounce: u32,
) -> FrostedEvent {
    let (indices, sin2_t, normal) = facing(false, index, outward, cos_i);
    frosted_event(indices, cos_i, sin2_t, (normal, incident), seed, bounce)
}

/// [`frosted_from_outside`] for a ray inside the stone: the normal the sampler sees is turned
/// to face the stone, and `crossed` means the ray leaves.
pub(super) fn frosted_from_inside(
    index: f32,
    outward: Vec3,
    incident: Vec3,
    cos_i: f32,
    seed: u32,
    bounce: u32,
) -> FrostedEvent {
    let (indices, sin2_t, normal) = facing(true, index, outward, cos_i);
    frosted_event(indices, cos_i, sin2_t, (normal, incident), seed, bounce)
}

/// What the sampler is handed for a ray that comes from inside the stone (`inside`) or from
/// air: the indices of the two sides, the squared sine of the refraction angle and the normal
/// turned to face the ray.
fn facing(inside: bool, index: f32, outward: Vec3, cos_i: f32) -> ((f32, f32), f32, Vec3) {
    let cos_sq = cos_i * cos_i;
    if inside {
        ((index, 1.0), (index * index) * (1.0 - cos_sq), -outward)
    } else {
        (
            (1.0, index),
            (1.0 / (index * index)) * (1.0 - cos_sq),
            outward,
        )
    }
}

/// The event of a frosted surface for light whose side is already known: it goes through
/// (`crosses`) or is reflected, as a path that was traced once says.
///
/// The micro-normal is the one `seed` and `bounce` draw. Where the branch draw at this index
/// goes the other way, the wanted branch is taken at that micro-normal. A transmission that
/// the micro-normal does not allow (total reflection) comes back with `crossed` false.
pub(super) fn frosted_going(
    inside: bool,
    index: f32,
    (outward, incident): (Vec3, Vec3),
    (seed, bounce): (u32, u32),
    crosses: bool,
) -> FrostedEvent {
    let along = if inside { incident } else { -incident };
    let cos_i = along.dot(outward).clamp(0.0, 1.0);
    let (indices, sin2_t, normal) = facing(inside, index, outward, cos_i);
    let drawn = frosted_event(indices, cos_i, sin2_t, (normal, incident), seed, bounce);
    if drawn.crossed == crosses {
        return drawn;
    }
    // The sampler reflects below the reflect probability, which lies inside (0, 1).
    let branch = if crosses { 1.0 } else { 0.0 };
    frosted_sample(
        indices,
        cos_i,
        sin2_t,
        (normal, incident),
        (seed, bounce),
        branch,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optics::{
        materials::GemMaterial,
        polarization::StokesVector,
        raytracer::{
            LightingPreset, build_plane_soa,
            refraction::{BounceRefractionGeometry, RayMaterialContext},
            scattering::NeeContext,
            surface::{GroundBounce, apply_ground_bounce},
        },
    };

    /// The bit patterns of a vector, so that "the same direction" means the same bits.
    fn bits(v: Vec3) -> [u32; 3] {
        v.to_array().map(f32::to_bits)
    }

    /// The propagation direction of a ray that meets a facet with the normal `normal` (facing
    /// the ray) at incidence cosine `cos_i`, arriving from the side of the `phi` azimuth.
    fn incident_direction(normal: Vec3, cos_i: f32, phi: f32) -> Vec3 {
        let t = normal.any_orthonormal_vector();
        let b = normal.cross(t);
        let sin_i = cos_i.mul_add(-cos_i, 1.0).max(0.0).sqrt();
        -(normal * cos_i + (t * phi.cos() + b * phi.sin()) * sin_i)
    }

    /// `apply_ground_bounce` with next-event estimation off: its new direction and whether the
    /// ray changed side.
    ///
    /// `anisotropic` swaps the isotropic custom material for sapphire (uniaxial, optic axis +Y):
    /// the frosted bounce must not depend on the material's optics.
    fn render_tracer(
        (n1, n2): (f32, f32),
        cos_i: f32,
        sin2_t: f32,
        (normal, incident): (Vec3, Vec3),
        inside_gem: bool,
        (seed, bounce): (u32, u32),
        anisotropic: bool,
    ) -> (Vec3, bool) {
        let material = if anisotropic {
            GemMaterial::sapphire()
        } else {
            GemMaterial::new_custom("frosted metrics", 1.8, 0.02, 0.0, [0.0; 3])
        };
        let geo = BounceRefractionGeometry {
            cos_i,
            n1,
            n2,
            sin2_t,
            ..Default::default()
        };
        let ctx = RayMaterialContext {
            material: &material,
            lambdas: [550.0; 8],
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: anisotropic,
            enable_internal_mode_coupling: true,
        };
        let mut stokes: [StokesVector; 8] = std::array::from_fn(|_| StokesVector::unpolarized(1.0));
        let mut path_pdf = [1.0f32; 8];
        let plane_soa = build_plane_soa(&[]);
        let nee = NeeContext {
            environment: LightingPreset::Daylight.studio(1.0, 0.0, 0.0),
            plane_soa: &plane_soa,
            tools: crate::geometry::tool::PreparedTools::none(),
            enabled: false,
            edge_band: None,
            sun_key_dir: None,
            spectral_bases: ctx.lambdas.map(crate::renderer::env_map::SpectralBasis::at),
        };
        let mut radiance = [0.0f32; 8];
        let (dir, new_inside_gem, _, _) = apply_ground_bounce(
            &GroundBounce {
                ctx: &ctx,
                geo: &geo,
                normal,
                k_in: incident,
                hit_point: Vec3::ZERO,
                params: GroundParams::DEFAULT,
                inside_gem,
                rng_seed: seed,
                bounce,
                nee,
                lambdas: &ctx.lambdas,
            },
            &mut stokes,
            &mut path_pdf,
            &mut radiance,
        );
        (dir, new_inside_gem != inside_gem)
    }

    /// The metrics' frosted event is the render tracer's frosted bounce: the same branch and
    /// the same direction bits, entering from air and leaving from inside the stone, including
    /// total internal reflection, over a spread of angles, indices, seeds and bounce numbers.
    #[test]
    fn a_frosted_event_is_the_render_tracers_frosted_bounce() {
        assert_frosted_event_parity(false);
    }

    /// The same parity for a uniaxial material (sapphire): the frosted bounce reads no optics of
    /// the material beyond the two indices of the interface.
    #[test]
    fn a_frosted_event_is_the_render_tracers_frosted_bounce_for_a_uniaxial_material() {
        assert_frosted_event_parity(true);
    }

    fn assert_frosted_event_parity(anisotropic: bool) {
        let outward = Vec3::new(0.3, 0.8, 0.2).normalize();
        let mut crossed = 0;
        let mut stayed = 0;
        for index in [1.45f32, 1.77, 2.42] {
            for cos_i in [0.15f32, 0.4, 0.7, 0.95] {
                for seed in [1u32, 7, 0xDEAD_BEEF, 123_456_789] {
                    for bounce in 0..4u32 {
                        let phi = 0.7 + bounce as f32;
                        // From air: the facet's own outward normal.
                        let sin2_in = (1.0 / (index * index)) * cos_i.mul_add(-cos_i, 1.0);
                        let from_air = (outward, incident_direction(outward, cos_i, phi));
                        let ours =
                            frosted_event((1.0, index), cos_i, sin2_in, from_air, seed, bounce);
                        let reference = render_tracer(
                            (1.0, index),
                            cos_i,
                            sin2_in,
                            from_air,
                            false,
                            (seed, bounce),
                            anisotropic,
                        );
                        assert_eq!(bits(ours.dir), bits(reference.0));
                        assert_eq!(ours.crossed, reference.1);

                        // From inside: the normal turned to face the stone.
                        let sin2_out = (index * index) * cos_i.mul_add(-cos_i, 1.0);
                        let from_inside = (-outward, incident_direction(-outward, cos_i, phi));
                        let ours =
                            frosted_event((index, 1.0), cos_i, sin2_out, from_inside, seed, bounce);
                        let reference = render_tracer(
                            (index, 1.0),
                            cos_i,
                            sin2_out,
                            from_inside,
                            true,
                            (seed, bounce),
                            anisotropic,
                        );
                        assert_eq!(bits(ours.dir), bits(reference.0));
                        assert_eq!(ours.crossed, reference.1);
                        if ours.crossed {
                            crossed += 1;
                        } else {
                            stayed += 1;
                        }
                    }
                }
            }
        }
        assert!(
            crossed > 0 && stayed > 0,
            "{crossed} crossed, {stayed} stayed"
        );
    }

    /// Fails when a path's side is not taken although the sampler allows it, when a wanted
    /// reflection crosses, or when a draw that already goes that way is changed.
    #[test]
    fn a_known_side_is_taken_at_the_drawn_micro_normal() {
        let outward = Vec3::Y;
        let (mut forced_through, mut kept) = (0, 0);
        for seed in 0_u32..200 {
            let incident = incident_direction(outward, 0.9, 0.3);
            let cos_i = (-incident).dot(outward).clamp(0.0, 1.0);
            let natural = frosted_from_outside(1.5, outward, incident, cos_i, seed, 2);
            for crosses in [false, true] {
                let event = frosted_going(false, 1.5, (outward, incident), (seed, 2), crosses);
                if natural.crossed == crosses {
                    assert_eq!(bits(event.dir), bits(natural.dir), "{seed} {crosses}");
                    kept += 1;
                }
                if !crosses {
                    assert!(!event.crossed && event.dir.y > 0.0, "{seed}: {}", event.dir);
                } else if event.crossed {
                    assert!(event.dir.y < 0.0, "{seed}: {}", event.dir);
                    forced_through += u32::from(!natural.crossed);
                }
            }
        }
        assert!(forced_through > 0 && kept > 0, "{forced_through} {kept}");
    }

    /// The seed is a pure function of the ray and changes with it.
    #[test]
    fn the_path_seed_is_deterministic_and_ray_dependent() {
        let (origin, dir) = (Vec3::new(0.1, 2.0, -0.3), Vec3::NEG_Y);
        assert_eq!(path_seed(origin, dir), path_seed(origin, dir));
        assert_ne!(
            path_seed(origin, dir),
            path_seed(origin + Vec3::X * 1e-3, dir)
        );
        assert_ne!(path_seed(origin, dir), path_seed(origin, Vec3::NEG_X));
    }
}
