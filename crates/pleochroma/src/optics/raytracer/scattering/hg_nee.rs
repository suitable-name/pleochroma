//! Next-event estimation at a Henyey-Greenstein scattering point.
//!
//! [`nee_contribution_hg_scatter`] draws one light sample, traces the shadow ray to the
//! stone's exit, and deposits the balance-heuristic-weighted direct light. [`ShadowAlphas`]
//! evaluates the shadow ray's per-channel extinction at the shadow direction, which is what
//! the phase-sampled continuation in that direction pays. The free-path estimator, the phase
//! function and the bounce-loop wrapper are in `hg.rs`.

use super::{
    super::{
        NUM_CHANNELS,
        absorption::channel_absorption_alphas_solved,
        camera::{FacetFinish, Ray},
        environment::{EnvironmentSource, hdr_rgb_at_exposure, sample_environment_for_nee},
        intersect_stone::intersect_stone_soa_side,
        refraction::{
            DirectionMatch, R_UNPOL_PDF_MAX, R_UNPOL_PDF_MIN, RayMaterialContext,
            RayWavelengthCache,
        },
        sampling::{NEE_ENV_DIR_U_STREAM, NEE_ENV_DIR_V_STREAM, unit_draw},
        surface::FacetSurface,
        transport::shading_normal_for_hit,
    },
    HG_NEE_MAX_CROSSINGS, NeeContext, balance_heuristic,
    hg::{ScatterStep, henyey_greenstein_phase},
    oriented::{OrientedFrame, OrientedMedium},
};
use crate::optics::{polarization::StokesVector, raytracer::camera::HitRecord};
use glam::Vec3;

/// Use the same restart as the transport path after a transmission.
const SHADOW_PROBE_OFFSET: f32 = 1e-4;

#[derive(Clone, Copy)]
pub(super) struct ShadowPathPolicy<'a> {
    pub(super) crossings: usize,
    facet_surfaces: &'a [FacetSurface],
    planes: &'a [crate::geometry::plane::GpuFacetPlane],
    rounding_radius: f32,
    pub(super) spectrum: Option<ShadowSpectrum<'a>>,
}

#[derive(Clone, Copy)]
pub(super) struct ShadowSpectrum<'a> {
    pub(super) indices: &'a [f32; NUM_CHANNELS],
    pub(super) hero: usize,
    pub(super) split: bool,
    pub(super) direction_match: DirectionMatch,
}

impl ScatterStep<'_> {
    pub(super) const fn with_shadow_policy<'a>(&self, mut nee: NeeContext<'a>) -> NeeContext<'a> {
        nee.enabled &= !self.ctx.is_anisotropic;
        nee
    }

    pub(super) const fn shadow_policy(&self) -> ShadowPathPolicy<'_> {
        ShadowPathPolicy {
            // One of the remaining steps must be available to sample the environment.
            crossings: self.remaining_bounces.saturating_sub(1) as usize,
            facet_surfaces: self.facet_surfaces,
            planes: self.planes,
            rounding_radius: self.material.edge_rounding_radius,
            spectrum: Some(ShadowSpectrum {
                indices: &self.cache.n_o_ch,
                hero: self.ctx.hero_idx,
                split: self.enable_exit_splitting,
                direction_match: self.direction_match,
            }),
        }
    }

    pub(super) fn phase_path_is_shared(&self, nee: &NeeContext<'_>, ray: Ray) -> bool {
        nee.enabled
            && matches!(nee.environment, EnvironmentSource::HdrMap { .. })
            && shadow_paths(
                nee,
                ray,
                self.cache.n_o_ch[self.ctx.hero_idx],
                self.facet_finishes,
                self.shadow_policy(),
            )
            .is_some()
    }
}

pub(super) struct ShadowDeposit<'a> {
    pub(super) radiance: &'a mut [f32; NUM_CHANNELS],
    pub(super) path_pdf: Option<&'a mut [f32; NUM_CHANNELS]>,
}

#[cfg(any(test, feature = "gpu-self-test"))]
impl ShadowPathPolicy<'_> {
    const DEFAULT: Self = Self {
        crossings: HG_NEE_MAX_CROSSINGS,
        facet_surfaces: &[],
        planes: &[],
        rounding_radius: 0.0,
        spectrum: None,
    };
}

/// The per-channel extinction the shadow ray of [`nee_contribution_hg_scatter`] pays,
/// evaluated at the SHADOW direction.
///
/// A phase-sampled continuation leaving the scattering point in direction `w` pays, on its
/// next segment, `channel_absorption_alphas_solved` evaluated at `w`. The shadow ray in
/// direction `w` estimates that same path, so it must pay the same coefficients. For an
/// anisotropic material the assigned mode's absorption depends on the wave normal: the
/// extraordinary mode of a uniaxial
/// crystal reads `alpha_o cos^2(theta) + alpha_e sin^2(theta)` against the optic axis, so
/// a ray arriving along the axis (the camera ray through the table of a `c_axis = +Y`
/// stone) carries the ordinary coefficient while its shadow rays across the axis should
/// carry the extraordinary one. Using the incoming direction's coefficients instead biases
/// the deposit, and the phase-sampled escape cannot cancel that bias.
///
/// [`Self::Fixed`] reuses one array for every direction. That is exact for an isotropic
/// material (`!RayMaterialContext::is_anisotropic`: `channel_absorption_alphas_solved`
/// then takes its direction-independent unpolarised average, and every built-in and
/// `GemMaterial::new_custom` isotropic material carries an isotropic tensor), so such
/// scenes stay bit-identical to the pre-fix estimator, and it is what the GPU Tier 2
/// harness (`renderer::gpu::transport_check::nee`) feeds its fixed per-case alphas
/// through, matching the standalone WGSL kernel's explicit `alphas` input.
#[derive(Clone, Copy)]
pub(crate) enum ShadowAlphas<'a> {
    /// Direction-independent: the same per-channel array for every shadow direction.
    Fixed(&'a [f32; NUM_CHANNELS]),
    /// Re-evaluated at the shadow direction for the path's assigned eigenmode
    /// (`is_extraordinary` as the bounce loop carries it).
    AssignedMode {
        ctx: &'a RayMaterialContext<'a>,
        cache: &'a RayWavelengthCache,
        is_extraordinary: bool,
    },
}

impl ShadowAlphas<'_> {
    /// The per-channel extinction coefficients a shadow ray travelling along `dir` pays.
    pub(super) fn at(self, dir: Vec3) -> [f32; NUM_CHANNELS] {
        match self {
            Self::Fixed(alphas) => *alphas,
            Self::AssignedMode {
                ctx,
                cache,
                is_extraordinary,
            } => {
                // The shadow direction is a wave normal no path has solved, so there is no
                // carried mode to read.
                channel_absorption_alphas_solved(ctx, cache, dir, is_extraordinary, None)
            }
        }
    }
}

/// Direct light at a scattering event. The proposal is sampled in initial interior solid
/// angle. Following the deterministic transmission chain moves the radiance lookup, but
/// leaves both proposal densities in that same initial measure, with no change of variables.
///
/// The direct shadow evaluates the throughput of the all-transmit/no-scatter path. The
/// continuation realizes that throughput in expectation: its branch/survival probabilities
/// cancel the corresponding inverse probabilities in its weights. On paths that the shadow
/// can follow, the two complementary balance weights sum to one at the initial direction.
#[cfg(any(test, feature = "gpu-self-test"))]
pub(crate) fn nee_contribution_hg_scatter(
    point: &NeeScatterPoint<'_>,
    lambdas: &[f32; NUM_CHANNELS],
    g: f32,
    stokes: &[StokesVector; NUM_CHANNELS],
    radiance: &mut [f32; NUM_CHANNELS],
    sigma_s: f32,
    absorption_path_scale: f32,
) {
    nee_contribution_hg_bounded(
        point,
        lambdas,
        g,
        stokes,
        ShadowDeposit {
            radiance,
            path_pdf: None,
        },
        (sigma_s, absorption_path_scale),
        ShadowPathPolicy::DEFAULT,
    );
}

pub(super) fn nee_contribution_hg_bounded(
    point: &NeeScatterPoint<'_>,
    lambdas: &[f32; NUM_CHANNELS],
    g: f32,
    stokes: &[StokesVector; NUM_CHANNELS],
    deposit: ShadowDeposit<'_>,
    (sigma_s, path_scale): (f32, f32),
    policy: ShadowPathPolicy<'_>,
) {
    nee_contribution_scatter(
        point,
        lambdas,
        NeeMedium::Hg { g, sigma_s },
        path_scale,
        stokes,
        deposit,
        policy,
    );
}

/// The scattering event every next-event estimator of this file starts from: the per-trace
/// [`NeeContext`], the hero's interior index, the scattering point and the direction the ray
/// arrived along, this bounce's RNG stream identity, the shadow ray's extinction
/// ([`ShadowAlphas`]) and the per-facet surface finish. One struct for
/// [`nee_contribution_hg_scatter`], [`nee_contribution_oriented_scatter`] and their shared body.
#[derive(Clone, Copy)]
pub(crate) struct NeeScatterPoint<'a> {
    pub(crate) nee: NeeContext<'a>,
    pub(crate) n_inside_hero: f32,
    pub(crate) scatter_point: Vec3,
    pub(crate) scatter_dir_in: Vec3,
    pub(crate) rng_seed: u32,
    pub(crate) bounce: u32,
    pub(crate) shadow_alphas: ShadowAlphas<'a>,
    pub(crate) facet_finishes: &'a [FacetFinish],
}

/// [`nee_contribution_hg_scatter`] for a medium with oriented inclusions: the same shadow
/// probe and exit Fresnel, with the mixture phase function of the families (each channel's own
/// wavelength weights for the deposit, the hero's for the MIS weight) and the per-channel
/// scattering coefficient of the SHADOW direction in the medium transmittance.
///
/// `stokes` must be the weight as it stands before the continuation's phase ratio is applied
/// (see `scattering::oriented`).
#[cfg(test)]
pub(crate) fn nee_contribution_oriented_scatter(
    point: &NeeScatterPoint<'_>,
    medium: &OrientedMedium<'_>,
    frame: &OrientedFrame,
    stokes: &[StokesVector; NUM_CHANNELS],
    radiance: &mut [f32; NUM_CHANNELS],
) {
    nee_contribution_oriented_bounded(
        point,
        medium,
        frame,
        stokes,
        ShadowDeposit {
            radiance,
            path_pdf: None,
        },
        ShadowPathPolicy::DEFAULT,
    );
}

pub(super) fn nee_contribution_oriented_bounded(
    point: &NeeScatterPoint<'_>,
    medium: &OrientedMedium<'_>,
    frame: &OrientedFrame,
    stokes: &[StokesVector; NUM_CHANNELS],
    deposit: ShadowDeposit<'_>,
    policy: ShadowPathPolicy<'_>,
) {
    nee_contribution_scatter(
        point,
        medium.lambdas,
        NeeMedium::Oriented(medium, frame),
        medium.path_scale,
        stokes,
        deposit,
        policy,
    );
}

/// What the scattering-point estimator needs to know about the medium's phase function and
/// scattering coefficient.
#[derive(Clone, Copy)]
enum NeeMedium<'a> {
    /// The homogeneous Henyey-Greenstein haze: asymmetry `g`, coefficient per model unit.
    Hg { g: f32, sigma_s: f32 },
    /// A medium with oriented inclusions and the [`OrientedFrame`] of the incoming direction
    /// the scatter event already built.
    Oriented(&'a OrientedMedium<'a>, &'a OrientedFrame),
}

/// The shared body of [`nee_contribution_hg_scatter`] and
/// [`nee_contribution_oriented_scatter`]; see the first one's doc comment.
fn nee_contribution_scatter(
    point: &NeeScatterPoint<'_>,
    lambdas: &[f32; NUM_CHANNELS],
    medium: NeeMedium<'_>,
    absorption_path_scale: f32,
    stokes: &[StokesVector; NUM_CHANNELS],
    deposit: ShadowDeposit<'_>,
    policy: ShadowPathPolicy<'_>,
) {
    let NeeScatterPoint {
        nee,
        n_inside_hero,
        scatter_point,
        scatter_dir_in,
        rng_seed,
        bounce,
        shadow_alphas,
        facet_finishes,
    } = *point;
    debug_assert!(
        lambdas
            .iter()
            .zip(&nee.spectral_bases)
            .all(|(&lambda, basis)| basis.is_for(lambda)),
        "the carried spectral bases belong to other wavelengths"
    );
    // HDR maps only. The analytic sun's light sample is an EXTERIOR direction, but this
    // estimator treats the sample as an INTERIOR direction and refracts it through the exit
    // facet before the radiance lookup; for a disc 0.27 degrees wide that lookup would almost
    // never land on the sun (a biased deposit). A proper sun estimator would have to invert
    // the exit refraction, so a scattering medium under `DaylightSun` gets no NEE here and its
    // phase-sampled continuation keeps full weight.
    if !nee.enabled || !matches!(nee.environment, EnvironmentSource::HdrMap { .. }) {
        return;
    }
    let u0 = unit_draw(rng_seed, bounce, NEE_ENV_DIR_U_STREAM);
    let u1 = unit_draw(rng_seed, bounce, NEE_ENV_DIR_V_STREAM);
    let Some(sample) = sample_environment_for_nee(nee.environment, nee.sun_key_dir, u0, u1) else {
        return;
    };

    let Some(exits) = shadow_paths(
        &nee,
        Ray {
            origin: scatter_point,
            dir: sample.dir,
        },
        n_inside_hero,
        facet_finishes,
        policy,
    ) else {
        return;
    };

    // The phase-function density at this light-sampled direction (the balance heuristic's
    // other technique). Each channel's deposit uses its own phase value; the MIS weight uses
    // the hero's, since its mixture is what a phase-sampled continuation draws with.
    let (phase_hero, phase_ch) = match &medium {
        NeeMedium::Hg { g, .. } => {
            let phase_val = henyey_greenstein_phase(sample.dir.dot(scatter_dir_in), *g);
            (phase_val, [phase_val; NUM_CHANNELS])
        }
        NeeMedium::Oriented(oriented, frame) => oriented.channel_phases_in(frame, sample.dir),
    };
    let mis_weight = balance_heuristic(sample.pdf, phase_hero);
    if mis_weight <= 0.0 {
        return;
    }

    deposit_scatter(
        &nee,
        &exits,
        sample.dir,
        phase_ch,
        mis_weight / sample.pdf,
        (medium, absorption_path_scale, shadow_alphas, stokes),
        deposit,
    );
}

fn deposit_scatter(
    nee: &NeeContext<'_>,
    exits: &[ShadowExit; NUM_CHANNELS],
    direction: Vec3,
    phases: [f32; NUM_CHANNELS],
    mis_pdf: f32,
    (medium, path_scale, shadow_alphas, stokes): (
        NeeMedium<'_>,
        f32,
        ShadowAlphas<'_>,
        &[StokesVector; NUM_CHANNELS],
    ),
    mut deposit: ShadowDeposit<'_>,
) {
    let EnvironmentSource::HdrMap {
        map,
        exposure,
        rotation,
    } = nee.environment
    else {
        return;
    };
    let alphas = shadow_alphas.at(direction);
    let sigma_s = match medium {
        NeeMedium::Hg { sigma_s, .. } => [sigma_s; NUM_CHANNELS],
        NeeMedium::Oriented(oriented, _) => oriented.sigma_s_channels(direction),
    };
    let optical_depth = std::array::from_fn(|k| {
        -(alphas[k] + sigma_s[k] / path_scale) * (exits[k].t_material * path_scale)
    });
    let survived = crate::simd::exp_f32x8(optical_depth);
    let lookup = |dir| hdr_rgb_at_exposure(map.radiance_rgb_rotated(dir, rotation), exposure);
    let first_rgb = lookup(exits[0].dir);
    for (k, exit) in exits.iter().enumerate() {
        let env_rgb = if exit.dir == exits[0].dir {
            first_rgb
        } else {
            lookup(exit.dir)
        };
        let env_k = nee.spectral_bases[k].radiance(env_rgb);
        let common = exit.t_unpol * phases[k] * mis_pdf;
        // The WGSL twin rounds the product and the accumulation separately (no `fma`).
        let contribution = stokes[k].intensity() * survived[k] * common * env_k;
        deposit.radiance[k] += contribution;
        if let Some(pdf) = deposit.path_pdf.as_deref_mut() {
            pdf[k] *= survived[k] * exit.transmission_pdf;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ShadowExit {
    dir: Vec3,
    t_material: f32,
    t_unpol: f32,
    transmission_pdf: f32,
    crossings: usize,
    normal_incidence: bool,
}

fn transmit(normal: Vec3, dir: Vec3, eta: f32) -> Option<(Vec3, f32, f32)> {
    let cos_i = (-dir.dot(normal)).clamp(0.0, 1.0);
    let sin2_t = eta * eta * cos_i.mul_add(-cos_i, 1.0);
    if sin2_t >= 1.0 {
        return None;
    }
    let cos_t = (1.0 - sin2_t).sqrt();
    let r_s = eta.mul_add(cos_i, -cos_t) / eta.mul_add(cos_i, cos_t);
    let r_p = eta.mul_add(-cos_t, cos_i) / eta.mul_add(cos_t, cos_i);
    let dir = (eta * dir + eta.mul_add(cos_i, -cos_t) * normal).normalize_or_zero();
    // The WGSL twin rounds the squares and the differences separately.
    let perp_sq = r_s * r_s;
    let par_sq = r_p * r_p;
    Some((dir, 1.0 - perp_sq, 1.0 - par_sq))
}

fn polished_crossing(
    nee: &NeeContext<'_>,
    hit: HitRecord,
    point: Vec3,
    travel: Vec3,
    facet_finishes: &[FacetFinish],
    policy: ShadowPathPolicy<'_>,
) -> bool {
    !facet_finishes
        .get(hit.facet_idx)
        .is_some_and(|finish| *finish == FacetFinish::Frosted)
        && policy
            .facet_surfaces
            .get(hit.facet_idx)
            .is_none_or(|surface| surface.is_ideal())
        && nee
            .edge_band
            .is_none_or(|band| !band.contains(point, hit.facet_idx))
        && shading_normal_for_hit(
            (policy.planes, nee.tools),
            point,
            hit.facet_idx,
            hit.normal,
            policy.rounding_radius,
            travel,
        ) == hit.normal
}

/// Follow actual Snell transmissions. A single ideal scalar interface is supported at
/// any transmitting angle. Multiple crossings additionally require parallel interface
/// normals: the two polarization axes then stay fixed (up to sign), and the refracted
/// interior direction returns to the original direction after re-entry. This keeps both
/// the polarized interface product and direction-dependent extinction exact on this domain.
/// A nonparallel chain, rough event, TIR, or exhausted path has zero direct density.
pub(super) fn shadow_exit(
    nee: &NeeContext<'_>,
    mut ray: Ray,
    n_inside: f32,
    facet_finishes: &[FacetFinish],
    policy: ShadowPathPolicy<'_>,
) -> Option<ShadowExit> {
    let intersect =
        |ray| intersect_stone_soa_side(ray, nee.plane_soa, nee.plane_soa.len(), nee.tools);
    let (mut hit, mut entering) = intersect(ray)?;
    let first_normal = hit.normal;
    let mut inside = true;
    let mut t_material = 0.0;
    let mut t_s = 1.0;
    let mut t_p = 1.0;
    let mut transmission_pdf = 1.0;
    let mut normal_incidence = true;
    for crossing in 1..=policy.crossings.min(HG_NEE_MAX_CROSSINGS) {
        if entering == Some(inside) || hit.normal.cross(first_normal).length_squared() > 1e-12 {
            return None;
        }
        let point = ray.origin + hit.t * ray.dir;
        if !polished_crossing(nee, hit, point, ray.dir, facet_finishes, policy) {
            return None;
        }
        let (normal, eta) = if inside {
            t_material += hit.t;
            if crossing > 1 {
                t_material += SHADOW_PROBE_OFFSET;
            }
            (-hit.normal, n_inside)
        } else {
            (hit.normal, n_inside.recip())
        };
        normal_incidence &= normal.cross(ray.dir).length_squared() <= 1e-12;
        let (dir, ts, tp) = transmit(normal, ray.dir, eta)?;
        transmission_pdf *= f32::midpoint(ts, tp).clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX);
        t_s *= ts;
        t_p *= tp;
        inside = !inside;
        ray = Ray {
            origin: point + SHADOW_PROBE_OFFSET * dir,
            dir,
        };
        let exit = ShadowExit {
            dir,
            t_material,
            t_unpol: f32::midpoint(t_s, t_p),
            transmission_pdf,
            crossings: crossing,
            normal_incidence,
        };
        if nee.tools.is_empty() {
            return Some(exit);
        }
        let Some(next) = intersect(ray) else {
            return (!inside).then_some(exit);
        };
        (hit, entering) = next;
    }
    None
}

/// A split channel competes only when both the hero and that channel have an
/// unoccluded one-interface escape. A multi-interface dispersive chain shares
/// geometry only at normal incidence. Both cases use each channel's own Fresnel
/// and free-flight survival for the terminal spectral MIS family.
pub(super) fn shadow_paths(
    nee: &NeeContext<'_>,
    ray: Ray,
    n_inside: f32,
    facet_finishes: &[FacetFinish],
    policy: ShadowPathPolicy<'_>,
) -> Option<[ShadowExit; NUM_CHANNELS]> {
    let hero_exit = shadow_exit(nee, ray, n_inside, facet_finishes, policy)?;
    let mut exits = [hero_exit; NUM_CHANNELS];
    let Some(spectrum) = policy.spectrum else {
        return Some(exits);
    };
    for (k, exit) in exits.iter_mut().enumerate() {
        let index = spectrum.indices[k];
        if k == spectrum.hero || index.to_bits() == n_inside.to_bits() {
            continue;
        }
        if hero_exit.crossings > 1 && !hero_exit.normal_incidence {
            return None;
        }
        let mut channel = shadow_exit(nee, ray, index, facet_finishes, policy)?;
        if channel.crossings != hero_exit.crossings {
            return None;
        }
        let matches = match spectrum.direction_match {
            DirectionMatch::Tolerance(distance_sq) => {
                (channel.dir - hero_exit.dir).length_squared() <= distance_sq
            }
            DirectionMatch::Exact => false,
        };
        if matches {
            channel.dir = hero_exit.dir;
        } else if !spectrum.split || hero_exit.crossings != 1 {
            return None;
        }
        *exit = channel;
    }
    Some(exits)
}

#[cfg(test)]
mod walk_tests {
    use super::*;
    use crate::{
        geometry::{
            plane::GpuFacetPlane,
            tool::{PreparedTools, ToolPrimitive},
        },
        optics::raytracer::{build_plane_soa, environment::LightingPreset},
    };

    /// The six facet planes of the unit cube with half-extent 0.5.
    fn unit_cube_planes() -> Vec<GpuFacetPlane> {
        [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .map(|n| GpuFacetPlane::new(n, -0.5))
        .collect()
    }

    #[test]
    fn through_groove_probe_matches_analytic_segments_and_interfaces() {
        // Unit cube, half-extent 0.5, with a Z-axis through-groove of radius 0.1.
        let planes = unit_cube_planes();
        let soa = build_plane_soa(&planes);
        let tools = PreparedTools::new(&[ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.1, 2.0)]);
        let env = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
        let nee = NeeContext {
            environment: env,
            plane_soa: &soa,
            tools: &tools,
            enabled: true,
            edge_band: None,
            sun_key_dir: None,
            spectral_bases: [crate::renderer::env_map::SpectralBasis::at(550.0); NUM_CHANNELS],
        };
        let n = 1.76_f32;
        let ray = Ray {
            origin: Vec3::new(-0.4, 0.0, 0.0),
            dir: Vec3::X,
        };
        let exit = shadow_exit(&nee, ray, n, &[], ShadowPathPolicy::DEFAULT)
            .expect("normal path crosses the groove and exits");
        assert!((exit.t_material - 0.7).abs() < 5e-6);
        let t = 4.0 * n / (1.0 + n).powi(2);
        assert!((exit.t_unpol - t.powi(3)).abs() < 2e-6);
        assert!((exit.dir - Vec3::X).length() < 1e-6);
        let too_late = ShadowPathPolicy {
            crossings: 2,
            ..ShadowPathPolicy::DEFAULT
        };
        assert!(shadow_exit(&nee, ray, n, &[], too_late).is_none());
        let piercing = Ray {
            origin: Vec3::new(-0.4, 0.05, 0.0),
            ..ray
        };
        assert!(shadow_exit(&nee, piercing, n, &[], ShadowPathPolicy::DEFAULT).is_none());

        // The tilted ray crosses the cylinder on its axial plane, so all three
        // interfaces are parallel even though Snell's law bends the cavity segment.
        let tilted = Ray {
            dir: Vec3::new(0.98, 0.0, 0.2).normalize(),
            ..ray
        };
        let e = shadow_exit(&nee, tilted, n, &[], ShadowPathPolicy::DEFAULT)
            .expect("an oblique parallel path has a valid proposal");
        assert!((-n).mul_add(tilted.dir.z, e.dir.z).abs() < 2e-6);
        assert!((e.t_material - 0.7 / tilted.dir.x).abs() < 5e-6);
        let interior = f64::from(tilted.dir.x);
        let index = f64::from(n);
        let transverse = index * f64::from(tilted.dir.z);
        let exterior = (-transverse).mul_add(transverse, 1.0).sqrt();
        let ts = 4.0 * index * interior * exterior / index.mul_add(interior, exterior).powi(2);
        let tp = 4.0 * index * interior * exterior / index.mul_add(exterior, interior).powi(2);
        let expected = ts.powi(3).midpoint(tp.powi(3));
        assert!((f64::from(e.t_unpol) - expected).abs() < 2e-6);

        let tir = Ray {
            origin: Vec3::new(-0.15, 0.0, 0.0),
            dir: Vec3::new(0.35, 0.0, 0.936).normalize(),
        };
        assert!(shadow_exit(&nee, tir, n, &[], ShadowPathPolicy::DEFAULT).is_none());
        let frost = [FacetFinish::Frosted; 6];
        assert!(shadow_exit(&nee, ray, n, &frost, ShadowPathPolicy::DEFAULT).is_none());

        let mut indices = [n; NUM_CHANNELS];
        indices[1] = 1.53;
        let dispersive = ShadowPathPolicy {
            spectrum: Some(ShadowSpectrum {
                indices: &indices,
                hero: 0,
                split: true,
                direction_match: DirectionMatch::default(),
            }),
            ..ShadowPathPolicy::DEFAULT
        };
        let matching = shadow_paths(&nee, ray, n, &[], dispersive).expect("a shared normal path");
        let other_t = 4.0 * 1.53_f32 / (1.0 + 1.53_f32).powi(2);
        assert!((matching[1].t_unpol - other_t.powi(3)).abs() < 2e-6);
        assert_eq!(matching[0].dir, matching[1].dir);
        assert!(shadow_paths(&nee, tilted, n, &[], dispersive).is_none());

        let clear = NeeContext {
            tools: PreparedTools::none(),
            ..nee
        };
        let single = shadow_paths(&clear, tilted, n, &[], dispersive).expect("unoccluded split");
        assert_eq!(single[0].crossings, 1);
        assert_eq!(single[1].crossings, 1);
        assert!((-indices[1]).mul_add(tilted.dir.z, single[1].dir.z).abs() < 2e-6);
        assert!((single[0].dir - single[1].dir).length() > 0.02);
        let no_split = ShadowPathPolicy {
            spectrum: dispersive
                .spectrum
                .map(|p| ShadowSpectrum { split: false, ..p }),
            ..dispersive
        };
        assert!(shadow_paths(&clear, tilted, n, &[], no_split).is_none());

        // Two grooves require five transmissions. The known positive through path
        // belongs entirely to continuation when it exceeds this direct budget.
        let two = PreparedTools::new(&[
            ToolPrimitive::cylinder(Vec3::new(-0.22, 0.0, 0.0), Vec3::Z, 0.07, 2.0),
            ToolPrimitive::cylinder(Vec3::new(0.22, 0.0, 0.0), Vec3::Z, 0.07, 2.0),
        ]);
        let two_nee = NeeContext { tools: &two, ..nee };
        assert!(shadow_paths(&two_nee, ray, n, &[], ShadowPathPolicy::DEFAULT).is_none());
    }

    #[test]
    fn matched_shadow_and_continuation_weights_reconstruct_the_cavity_path_kernel() {
        use crate::{
            optics::raytracer::environment::environment_nee_pdf, renderer::env_map::EnvironmentMap,
        };

        let planes = unit_cube_planes();
        let soa = build_plane_soa(&planes);
        let tools = PreparedTools::new(&[ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 0.1, 2.0)]);
        let map = EnvironmentMap::uniform(4, 2, [0.0, 0.0, 1.0]);
        let basis = crate::renderer::env_map::SpectralBasis::at(550.0);
        let nee = NeeContext {
            environment: EnvironmentSource::hdr(&map),
            plane_soa: &soa,
            tools: &tools,
            enabled: true,
            edge_band: None,
            sun_key_dir: None,
            spectral_bases: [basis; NUM_CHANNELS],
        };
        let ray = Ray {
            origin: Vec3::new(-0.4, 0.0, 0.0),
            dir: Vec3::X,
        };
        let n = 1.76_f32;
        let alpha = 0.32;
        let sigma = 0.4;
        let exits = shadow_paths(&nee, ray, n, &[], ShadowPathPolicy::DEFAULT).unwrap();
        let p = 1.0 / (4.0 * std::f32::consts::PI);
        let q = environment_nee_pdf(nee.environment, None, ray.dir);
        let mut radiance = [0.0; NUM_CHANNELS];
        let illumination = basis.radiance([0.0, 0.0, 1.0]);
        deposit_scatter(
            &nee,
            &exits,
            ray.dir,
            [p; NUM_CHANNELS],
            balance_heuristic(q, p) / q,
            (
                NeeMedium::Hg {
                    g: 0.0,
                    sigma_s: sigma,
                },
                1.0,
                ShadowAlphas::Fixed(&[alpha; NUM_CHANNELS]),
                &[StokesVector::unpolarized(1.0); NUM_CHANNELS],
            ),
            ShadowDeposit {
                radiance: &mut radiance,
                path_pdf: None,
            },
        );
        let trans = 4.0 * n / (1.0 + n).powi(2);
        let physical = (-0.7 * (alpha + sigma)).exp() * trans.powi(3) * illumination * p;
        let direct = radiance[0] * q;
        let continuation = physical * balance_heuristic(p, q);
        assert!(direct > 0.0 && continuation > 0.0);
        assert!(((direct + continuation) / physical - 1.0).abs() < 5e-6);
    }
}
