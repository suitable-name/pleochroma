//! The facet-event hooks of the surface finish: what a facet is, and the polished halo.
//!
//! [`begin_facet_surface`] runs before the facet's interface dispatch. It resolves the facet to
//! one of three things:
//!
//! - a ground facet (a frosted girdle, a Ground surface, or a point inside the abraded-edge
//!   band): the finish becomes `Frosted` and the event carries the GGX lobe for
//!   [`apply_ground_bounce`](super::apply_ground_bounce);
//! - a polish with roughness: with the probability of the total integrated scatter the
//!   macroscopic normal is replaced by a micro-normal drawn from the anisotropic GGX
//!   visible-normal distribution, and the unchanged polished dispatch then runs at that normal, so
//!   the Lekner uniaxial entry, the biaxial modes, total internal reflection, exit splitting and
//!   the Mueller frame rotation all stay exact;
//! - anything else: untouched.
//!
//! [`finish_facet_surface`] runs after the dispatch. For a polish with roughness it corrects the
//! throughput of the branch taken (halo or specular, reflected or transmitted) per channel, and
//! kills a halo direction that ends on the wrong side of the macroscopic surface.

use glam::Vec3;

use super::{
    SURFACE_HALO_STREAM, SURFACE_SWEEP_STREAM, SURFACE_VNDF_U_STREAM, SURFACE_VNDF_V_STREAM,
    SurfaceScene,
    edge::edge_distance,
    facet_surface::FacetSurface,
    ggx::{GgxLobe, MIN_COSINE},
    ground::{GroundFrame, GroundParams},
    sweep::{scratch_angle_deg, scratch_direction_in},
    tis::{tis_reflection, tis_transmission},
    unit_draw,
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::PreparedTools},
    optics::{
        polarization::StokesVector,
        raytracer::{
            NUM_CHANNELS,
            camera::FacetFinish,
            intersect::normal_faces_ray,
            refraction::{R_UNPOL_PDF_MAX, R_UNPOL_PDF_MIN},
        },
    },
};

/// Everything [`begin_facet_surface`] reads about one facet event.
#[derive(Clone, Copy)]
pub(crate) struct SurfaceQuery<'a> {
    pub(crate) scene: &'a SurfaceScene<'a>,
    pub(crate) planes: &'a [GpuFacetPlane],
    pub(crate) tools: &'a PreparedTools,
    /// The finish `facet_finishes` names for the facet.
    pub(crate) finish: FacetFinish,
    pub(crate) facet_idx: usize,
    pub(crate) hit_point: Vec3,
    /// The facet's outward shading normal.
    pub(crate) normal_out: Vec3,
    /// The wave normal `k` of the incident ray (its propagation direction).
    pub(crate) k: Vec3,
    /// The direction the ray travels in (the energy direction).
    pub(crate) travel: Vec3,
    pub(crate) inside_gem: bool,
    pub(crate) lambdas: &'a [f32; NUM_CHANNELS],
    /// The ordinary index of every channel (`RayWavelengthCache::n_o_ch`), which is
    /// `material.dispersion.evaluate(lambdas[c])`: read here instead of evaluating the
    /// dispersion again for each channel on every facet event.
    pub(crate) n_ordinary: &'a [f32; NUM_CHANNELS],
    pub(crate) hero_idx: usize,
    /// The exit-split radiance staged so far, to scale the event's own share afterwards.
    pub(crate) split_radiance: &'a [f32; NUM_CHANNELS],
    pub(crate) rng_seed: u32,
    pub(crate) bounce: u32,
}

/// The state of a polish with roughness between [`begin_facet_surface`] and
/// [`finish_facet_surface`].
#[derive(Clone, Copy)]
struct RoughnessEvent {
    /// Whether this event took the halo branch (a micro-normal was drawn).
    halo: bool,
    /// The frame at the macro normal on the incident side (`x` across the scratches); only
    /// meaningful when `halo`.
    frame: GroundFrame,
    lobe: GgxLobe,
    /// The reflection and transmission scatter fraction of every channel at the macro angle.
    tis_r: [f32; NUM_CHANNELS],
    tis_t: [f32; NUM_CHANNELS],
    /// The hero's halo probability (`halo_probability`), the one the draw used.
    p_hero: f32,
    /// The exit-split radiance before the dispatch.
    split_before: [f32; NUM_CHANNELS],
}

/// What [`begin_facet_surface`] decided for a facet event.
#[derive(Clone, Copy)]
pub(crate) struct FacetSurfaceEvent {
    /// The finish the dispatch must use (`Frosted` for every ground outcome).
    pub(crate) finish: FacetFinish,
    /// The lobe of the ground arm; unused unless `finish` is `Frosted`.
    pub(crate) ground: GroundParams,
    /// The normal the event runs at: the macro normal, or a micro-normal of the halo branch.
    pub(crate) normal_out: Vec3,
    roughness: Option<RoughnessEvent>,
}

/// The outcome of the dispatch, as [`finish_facet_surface`] needs it.
#[derive(Clone, Copy)]
pub(crate) struct SurfaceOutcome {
    pub(crate) inside_before: bool,
    pub(crate) inside_after: bool,
    /// The wave normal after the event.
    pub(crate) new_k: Vec3,
}

/// The direction across the scratches (in the facet plane, perpendicular to them) of a sample
/// on a facet with outward normal `normal_out`.
fn across_scratches(
    surface: FacetSurface,
    scene: &SurfaceScene<'_>,
    normal_out: Vec3,
    rng_seed: u32,
    bounce: u32,
) -> Vec3 {
    let angle = scratch_angle_deg(
        &surface,
        &scene.machine,
        unit_draw(rng_seed, bounce, SURFACE_SWEEP_STREAM),
    );
    normal_out.cross(scratch_direction_in(normal_out, angle, scene.scratch))
}

/// The ground outcome for a facet whose surface is `surface`.
fn ground_event(
    q: &SurfaceQuery<'_>,
    surface: Option<&FacetSurface>,
    edge_alpha: Option<f32>,
) -> FacetSurfaceEvent {
    let ground = match (surface, edge_alpha) {
        (Some(surface), _) => GroundParams {
            lobe: surface.ground_lobe(),
            across: (surface.anisotropy() > 1.0)
                .then(|| across_scratches(*surface, q.scene, q.normal_out, q.rng_seed, q.bounce)),
        },
        (None, Some(alpha)) => GroundParams {
            lobe: GgxLobe::isotropic(alpha),
            across: None,
        },
        (None, None) => GroundParams::DEFAULT,
    };
    FacetSurfaceEvent {
        finish: FacetFinish::Frosted,
        ground,
        normal_out: q.normal_out,
        roughness: None,
    }
}

/// The probability a channel's own technique draws the halo branch with: the larger of its
/// reflection and transmission scatter fractions, clamped. The halo weight `TIS / P` of either
/// outcome is then at most 1 for the hero channel; a companion carries `TIS_c / P_hero`, at most
/// about `(780/380)^2` (the scatter fraction goes as the inverse square of the wavelength).
const fn halo_probability(tis_r: f32, tis_t: f32) -> f32 {
    tis_r.max(tis_t).clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX)
}

/// The halo draw of a polish with roughness: the per-channel scatter fractions, the draw, and
/// (on the halo branch) the micro-normal.
fn roughness_event(q: &SurfaceQuery<'_>, surface: FacetSurface) -> FacetSurfaceEvent {
    let (k, n_out) = (q.k, q.normal_out);
    let to_eye = -k;
    let n_side = if to_eye.dot(n_out) > 0.0 {
        n_out
    } else {
        -n_out
    };
    let cos_i = to_eye.dot(n_side).clamp(0.0, 1.0);
    let rq = surface.rq_nm();
    let mut tis_r = [0.0f32; NUM_CHANNELS];
    let mut tis_t = [0.0f32; NUM_CHANNELS];
    for c in 0..NUM_CHANNELS {
        let lambda = q.lambdas[c];
        let n_c = q.n_ordinary[c];
        let (n1, n2) = if q.inside_gem { (n_c, 1.0) } else { (1.0, n_c) };
        tis_r[c] = tis_reflection(rq, n1, cos_i, lambda);
        tis_t[c] = tis_transmission(rq, n1, n2, cos_i, lambda);
    }
    let p_hero = halo_probability(tis_r[q.hero_idx], tis_t[q.hero_idx]);
    let halo = unit_draw(q.rng_seed, q.bounce, SURFACE_HALO_STREAM) < p_hero;
    let lobe = surface.halo_lobe();
    let (frame, normal_out) = if halo {
        // A round lobe has no scratch direction to draw (the WGSL twin skips it the same way).
        let across = (surface.anisotropy() > 1.0)
            .then(|| across_scratches(surface, q.scene, n_out, q.rng_seed, q.bounce));
        let frame = GroundFrame::new(n_side, across);
        let mut wi = frame.to_local(to_eye);
        wi.z = wi.z.max(MIN_COSINE);
        let m = lobe.sample_visible(
            wi.normalize(),
            unit_draw(q.rng_seed, q.bounce, SURFACE_VNDF_U_STREAM),
            unit_draw(q.rng_seed, q.bounce, SURFACE_VNDF_V_STREAM),
        );
        // The micro-normal faces the incident side; the dispatch wants it outward like `n_out`.
        let m_world = frame.to_world(m);
        let micro = if n_side.dot(n_out) > 0.0 {
            m_world
        } else {
            -m_world
        };
        // As at a rounded edge: a normal the ray does not face is not used.
        let normal_out = if normal_faces_ray(micro, n_out, q.travel) {
            micro
        } else {
            n_out
        };
        (frame, normal_out)
    } else {
        (GroundFrame::new(n_side, None), n_out)
    };
    FacetSurfaceEvent {
        finish: q.finish,
        ground: GroundParams::DEFAULT,
        normal_out,
        roughness: Some(RoughnessEvent {
            halo,
            frame,
            lobe,
            tis_r,
            tis_t,
            p_hero,
            split_before: *q.split_radiance,
        }),
    }
}

/// Resolves the surface of the facet a ray just hit; see the module documentation. With an ideal
/// scene it returns the inputs unchanged and touches nothing.
#[must_use]
pub(crate) fn begin_facet_surface(q: &SurfaceQuery<'_>) -> FacetSurfaceEvent {
    let scene = q.scene;
    let passthrough = FacetSurfaceEvent {
        finish: q.finish,
        ground: GroundParams::DEFAULT,
        normal_out: q.normal_out,
        roughness: None,
    };
    if scene.is_ideal() {
        return passthrough;
    }
    let surface = scene
        .facet_surfaces
        .get(q.facet_idx)
        .copied()
        .unwrap_or(FacetSurface::IDEAL);
    // The frosted flag of the finish list and the ground kinds of the word both name the ground
    // arm; the word supplies the lobe when it has one.
    if q.finish == FacetFinish::Frosted || surface.is_ground() {
        return if surface.is_ground() {
            ground_event(q, Some(&surface), None)
        } else {
            ground_event(q, None, None)
        };
    }
    // One pass over the planes serves the band (the distance is under the width, as
    // `in_edge_band` tests it) and the boost.
    let distance = (scene.edge.active() && q.tools.is_empty())
        .then(|| edge_distance(q.planes, q.hit_point, q.facet_idx));
    if scene.edge.ground_active() && distance.is_some_and(|d| d < scene.edge.width) {
        return ground_event(q, None, Some(scene.edge.alpha));
    }
    // The TIS boost: the polish next to the band is duller than the facet's own.
    let surface = match distance {
        Some(distance) if scene.edge.boost_active() => {
            surface.with_rq_at_least(scene.edge.wear_rq_nm(distance))
        }
        _ => surface,
    };
    if surface.has_roughness() {
        return roughness_event(q, surface);
    }
    passthrough
}

/// Corrects the throughput of a polish with roughness after its dispatch; a no-op for every
/// other event.
///
/// The branch (halo or specular) was drawn with the hero's halo probability `P` (the larger of
/// its two scatter fractions), whatever the
/// interface then did, so each channel `c` is weighted by the true fraction for what happened
/// (`TIS_r` for a reflection, `TIS_t` for a transmission) over the probability used:
/// `TIS_c / P` for a halo, `(1 − TIS_c) / (1 − P)` for the specular branch. `path_pdf` takes the
/// probability that channel's own technique would have drawn the branch with. A halo direction
/// that ends on the wrong side of the macroscopic surface is killed; the rest carry the Smith
/// masking `G1` of the outgoing direction. A transmission's share of the exit-split radiance
/// (staged during the dispatch) is scaled the same way.
pub(crate) fn finish_facet_surface(
    event: &FacetSurfaceEvent,
    outcome: SurfaceOutcome,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
    split_radiance: &mut [f32; NUM_CHANNELS],
) {
    let Some(rough) = &event.roughness else {
        return;
    };
    let reflected = outcome.inside_before == outcome.inside_after;
    // The outgoing masking of a halo direction; 1 for the specular branch.
    let masking = if rough.halo {
        let along = rough.frame.n.dot(outcome.new_k);
        let right_side = if reflected { along > 0.0 } else { along < 0.0 };
        if right_side {
            rough.lobe.g1(rough.frame.to_local(outcome.new_k))
        } else {
            0.0
        }
    } else {
        1.0
    };
    let tis = if reflected {
        &rough.tis_r
    } else {
        &rough.tis_t
    };
    for c in 0..NUM_CHANNELS {
        let (scale, technique) = if rough.halo {
            (
                tis[c] / rough.p_hero * masking,
                halo_probability(rough.tis_r[c], rough.tis_t[c]),
            )
        } else {
            (
                (1.0 - tis[c]) / (1.0 - rough.p_hero),
                (1.0 - halo_probability(rough.tis_r[c], rough.tis_t[c]))
                    .clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX),
            )
        };
        stokes[c] = stokes[c].scale(scale);
        path_pdf[c] *= technique;
        if !reflected {
            split_radiance[c] =
                (split_radiance[c] - rough.split_before[c]).mul_add(scale, rough.split_before[c]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optics::{
        materials::GemMaterial,
        raytracer::{
            hash_u32,
            surface::{EdgeAbrasion, FacetingMachine, PolishPreset, ScratchBasis},
        },
    };

    const PROBE_LAMBDAS: [f32; NUM_CHANNELS] =
        [450.0, 480.0, 510.0, 540.0, 570.0, 600.0, 630.0, 660.0];

    fn probe_scene(words: &[FacetSurface], scratch: ScratchBasis) -> SurfaceScene<'_> {
        SurfaceScene {
            facet_surfaces: words,
            machine: FacetingMachine::DEFAULT,
            scratch,
            edge: EdgeAbrasion::NONE,
        }
    }

    fn probe_query<'a>(
        scene: &'a SurfaceScene<'a>,
        n_ordinary: &'a [f32; NUM_CHANNELS],
        inside_gem: bool,
        seed: u32,
    ) -> SurfaceQuery<'a> {
        SurfaceQuery {
            scene,
            planes: &[],
            tools: PreparedTools::none(),
            finish: FacetFinish::Polished,
            facet_idx: 0,
            hit_point: Vec3::ZERO,
            normal_out: Vec3::Y,
            k: Vec3::new(0.3, -1.0, 0.1).normalize(),
            travel: Vec3::new(0.3, -1.0, 0.1).normalize(),
            inside_gem,
            lambdas: &PROBE_LAMBDAS,
            n_ordinary,
            hero_idx: 0,
            split_radiance: &[0.0; NUM_CHANNELS],
            rng_seed: seed,
            bounce: 0,
        }
    }

    /// The halo draw reads the channels' ordinary indices from the query (the bounce
    /// loop's wavelength cache) and does not evaluate the dispersion again. The query carries
    /// indices that differ from the material's own dispersion, and the halo fraction follows the
    /// query's, which a second evaluation of `material.dispersion` could not do.
    #[test]
    fn the_halo_draw_reads_the_ordinary_indices_of_the_query() {
        let material = GemMaterial::new_custom("surface", 1.8, 0.02, 0.0, [0.0; 3]);
        let words = [FacetSurface::from_preset(PolishPreset::Prepolish, 0.0)];
        let scene = probe_scene(&words, ScratchBasis::MODEL);
        let fake = [1.1f32; NUM_CHANNELS];
        let cos_i = (-Vec3::new(0.3, -1.0, 0.1).normalize()).dot(Vec3::Y);
        let rq = words[0].rq_nm();
        let p_of = |n: f32| {
            halo_probability(
                tis_reflection(rq, n, cos_i, PROBE_LAMBDAS[0]),
                tis_transmission(rq, n, 1.0, cos_i, PROBE_LAMBDAS[0]),
            )
        };
        let p_fake = f64::from(p_of(fake[0]));
        let p_material = f64::from(p_of(material.dispersion.evaluate(PROBE_LAMBDAS[0])));
        assert!(
            (p_fake - p_material).abs() > 0.1,
            "the two indices must give clearly different halo probabilities"
        );
        let seeds = 20_000u32;
        let halo = (0..seeds)
            .filter(|&seed| {
                let q = probe_query(&scene, &fake, true, hash_u32(seed));
                begin_facet_surface(&q).normal_out != Vec3::Y
            })
            .count();
        let fraction = halo as f64 / f64::from(seeds);
        let sigma = (p_fake * (1.0 - p_fake) / f64::from(seeds)).sqrt();
        assert!(
            (fraction - p_fake).abs() < 5.0 * sigma,
            "halo fraction {fraction}, the query's indices give {p_fake}"
        );
    }

    /// The micro-normals of the halo branch of the first `count` halo events of a scene.
    fn halo_normals(scene: &SurfaceScene<'_>, count: usize) -> Vec<Vec3> {
        let material = GemMaterial::new_custom("surface", 1.8, 0.02, 0.0, [0.0; 3]);
        let n_ordinary = PROBE_LAMBDAS.map(|lambda| material.dispersion.evaluate(lambda));
        let normals: Vec<Vec3> = (0..4000u32)
            .map(|seed| {
                let q = probe_query(scene, &n_ordinary, false, hash_u32(seed));
                begin_facet_surface(&q).normal_out
            })
            .filter(|normal| *normal != Vec3::Y)
            .take(count)
            .collect();
        assert_eq!(normals.len(), count, "too few halo events among 4000 seeds");
        normals
    }

    /// A halo micro-normal the ray does not face is not used. The ray travels
    /// almost along the facet (as a walked-off energy direction can), so about half of the drawn
    /// micro-normals face away. Fails when one of those is returned.
    #[test]
    fn a_halo_micro_normal_that_faces_away_from_the_ray_is_not_used() {
        let material = GemMaterial::new_custom("surface", 1.8, 0.02, 0.0, [0.0; 3]);
        let n_ordinary = PROBE_LAMBDAS.map(|lambda| material.dispersion.evaluate(lambda));
        let words = [FacetSurface::from_preset(PolishPreset::Prepolish, 0.0)];
        let scene = probe_scene(&words, ScratchBasis::MODEL);
        let travel = Vec3::new(1.0, -1e-4, 0.0).normalize();
        let mut bent = 0;
        for seed in 0..4000u32 {
            let mut q = probe_query(&scene, &n_ordinary, false, hash_u32(seed));
            q.travel = travel;
            let normal = begin_facet_surface(&q).normal_out;
            if normal != Vec3::Y {
                bent += 1;
                assert!(normal_faces_ray(normal, Vec3::Y, travel), "{normal:?}");
            }
        }
        assert!(bent > 0, "no halo micro-normal that faces the ray");
    }

    fn turned_basis() -> ScratchBasis {
        let r = glam::Mat3::from_rotation_z(0.9) * glam::Mat3::from_rotation_x(0.5);
        ScratchBasis::new(r * Vec3::Y, r * Vec3::X)
    }

    /// A round halo lobe has no scratch direction, so the micro-normal of a halo event
    /// does not depend on the scene's scratch basis (nothing of the sweep is drawn for it); an
    /// anisotropic lobe still follows the basis.
    #[test]
    fn a_round_halo_lobe_draws_no_scratch_direction() {
        let round = [FacetSurface::from_preset(PolishPreset::Prepolish, 0.0)];
        let designed = halo_normals(&probe_scene(&round, ScratchBasis::MODEL), 8);
        let posed = halo_normals(&probe_scene(&round, turned_basis()), 8);
        assert_eq!(
            designed, posed,
            "a round lobe must ignore the scratch basis"
        );

        let aniso = [FacetSurface::from_preset(PolishPreset::Prepolish, 1.0)];
        assert!(aniso[0].anisotropy() > 1.0);
        let designed = halo_normals(&probe_scene(&aniso, ScratchBasis::MODEL), 8);
        let posed = halo_normals(&probe_scene(&aniso, turned_basis()), 8);
        assert_ne!(designed, posed, "an anisotropic lobe follows the scratches");
    }

    /// The halo weight `TIS / P` of a channel is at most 1 for the hero and, for any companion,
    /// at most `(780 / 380)^2` (a little more than 4.2): the scatter fraction goes as the inverse
    /// square of the wavelength and `1 - exp(-x)` is concave, so a shorter wavelength gains at most
    /// the squared wavelength ratio. Swept over polish roughness, incidence, both sides of the
    /// interface and every hero and companion wavelength pair of the visible band, at one fixed
    /// index (a dispersive index moves a transmission by a few percent more).
    #[test]
    fn the_halo_weight_of_any_channel_stays_within_the_wavelength_ratio_bound() {
        let n = 1.76f32;
        let wavelengths: Vec<f32> = (0..=20).map(|i| 20.0f32.mul_add(i as f32, 380.0)).collect();
        let mut worst = 0.0f32;
        for rq in [1.0f32, 2.5, 6.0, 25.0, 102.3] {
            for cos_i in [0.1f32, 0.5, 0.9, 1.0] {
                for inside in [false, true] {
                    let (n1, n2) = if inside { (n, 1.0) } else { (1.0, n) };
                    let tis_at = |lambda: f32| {
                        (
                            tis_reflection(rq, n1, cos_i, lambda),
                            tis_transmission(rq, n1, n2, cos_i, lambda),
                        )
                    };
                    for &hero in &wavelengths {
                        let (hero_r, hero_t) = tis_at(hero);
                        let p_hero = halo_probability(hero_r, hero_t);
                        let own = hero_r.max(hero_t) / p_hero;
                        assert!(
                            own <= 1.0 + 1e-3,
                            "hero weight {own} (rq {rq}, cos {cos_i})"
                        );
                        for &companion in &wavelengths {
                            let (r, t) = tis_at(companion);
                            worst = worst.max(r / p_hero).max(t / p_hero);
                        }
                    }
                }
            }
        }
        assert!(
            worst <= 4.3,
            "the largest halo weight is {worst}, the bound 4.3"
        );
        // The sweep reaches the bound's neighbourhood, so the test would see a loosened one.
        assert!(worst > 3.0, "the sweep never gets near the bound: {worst}");
    }
}
