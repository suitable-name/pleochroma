//! The two halves of the oriented scatter step ([`super::oriented::try_scatter_step_oriented`])
//! that do not touch the path state: which estimator draws the scatter event, and the
//! scattering-point next-event estimate integrated to XYZ.

use super::{
    super::{
        NUM_CHANNELS,
        camera::Ray,
        color::{integrate_channels_to_xyz, integrate_channels_to_xyz_families},
        zoned::{ZoneAlphas, ZonedCache},
    },
    NeeContext,
    delta_tracking::maybe_scatter_oriented_bragg,
    hg::ScatterStep,
    hg_nee::{NeeScatterPoint, ShadowAlphas, ShadowDeposit, nee_contribution_oriented_bounded},
    oriented::{
        OrientedFrame, OrientedMedium, OrientedScatter, OrientedSegment, maybe_scatter_oriented,
    },
    oriented_zoned::{maybe_scatter_oriented_zoned, maybe_scatter_oriented_zoned_bragg},
};
use crate::optics::{inclusions::InclusionSet, polarization::StokesVector};
use glam::Vec3;

/// The scatter event of one oriented segment, drawn by the estimator the host calls for.
///
/// A zoned host keeps its zones' absorption per segment (`zoned`); with a Bragg structure the
/// structure reflects on top of it (`maybe_scatter_oriented_zoned_bragg`). `alphas` is the
/// homogeneous host's absorption, used when there are no zones. `segment` is the ray, the
/// distance to the facet and the RNG stream identity `(rng_seed, bounce)`.
pub(super) fn oriented_event(
    set: &InclusionSet,
    medium: &OrientedMedium<'_>,
    zoned: Option<(&ZonedCache, &ZoneAlphas)>,
    alphas: &[f32; NUM_CHANNELS],
    segment: (Ray, f32, (u32, u32)),
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<OrientedScatter> {
    let (ray, hit_t, (rng_seed, bounce)) = segment;
    let segment = OrientedSegment {
        medium,
        ray,
        hit_t,
        rng_seed,
        bounce,
    };
    match zoned {
        Some((zoned, zone_alphas)) => match set.structure() {
            Some(structure) => maybe_scatter_oriented_zoned_bragg(
                segment,
                structure,
                zoned,
                zone_alphas,
                stokes,
                path_pdf,
            )
            .map(|found| found.scatter),
            None => maybe_scatter_oriented_zoned(segment, zoned, zone_alphas, stokes, path_pdf),
        },
        None => match set.structure() {
            Some(structure) => {
                maybe_scatter_oriented_bragg(segment, structure, alphas, stokes, path_pdf)
                    .map(|found| found.scatter)
            }
            None => maybe_scatter_oriented(segment, alphas, stokes, path_pdf),
        },
    }
}

/// The direct-light sample from an oriented scattering point, with the weight as it stands BEFORE
/// the phase ratio (see the module doc of `oriented`), integrated to XYZ with this event's own
/// `path_pdf`/`compat`.
///
/// Silk is anisotropic in its own right, and an anisotropic crystal's absorption also depends on
/// the direction: the shadow ray re-evaluates both at the shadow direction.
pub(super) fn oriented_scatter_nee_xyz(
    step: &ScatterStep<'_>,
    nee: &NeeContext<'_>,
    medium: &OrientedMedium<'_>,
    alphas: &[f32; NUM_CHANNELS],
    (frame, scatter_point, old_dir): (&OrientedFrame, Vec3, Vec3),
    stokes: &[StokesVector; NUM_CHANNELS],
    path_pdf: &[f32; NUM_CHANNELS],
) -> Vec3 {
    let ScatterStep {
        ctx: mat_ctx,
        cache,
        is_extraordinary,
        rng_seed,
        bounce,
        camera_lambdas,
        enable_exit_splitting,
        compat,
        facet_finishes,
        ..
    } = *step;
    let mut nee_deposit = [0.0f32; NUM_CHANNELS];
    let mut nee_path_pdf = *path_pdf;
    let shadow_alphas = if mat_ctx.is_anisotropic {
        ShadowAlphas::AssignedMode {
            ctx: mat_ctx,
            cache,
            is_extraordinary,
        }
    } else {
        ShadowAlphas::Fixed(alphas)
    };
    nee_contribution_oriented_bounded(
        &NeeScatterPoint {
            nee: *nee,
            n_inside_hero: cache.n_o_ch[mat_ctx.hero_idx],
            scatter_point,
            scatter_dir_in: old_dir,
            rng_seed,
            bounce,
            shadow_alphas,
            facet_finishes,
        },
        medium,
        frame,
        stokes,
        ShadowDeposit {
            radiance: &mut nee_deposit,
            path_pdf: Some(&mut nee_path_pdf),
        },
        step.shadow_policy(),
    );
    if enable_exit_splitting {
        integrate_channels_to_xyz_families(
            &nee_deposit,
            camera_lambdas,
            &nee_path_pdf,
            mat_ctx.hero_idx,
            compat,
        )
    } else {
        integrate_channels_to_xyz(
            &nee_deposit,
            camera_lambdas,
            &nee_path_pdf,
            mat_ctx.hero_idx,
        )
    }
}
