//! Oriented inclusions in a zoned host.
//!
//! [`super::oriented::maybe_scatter_oriented`] for a material whose absorption varies by zone
//! (`GemMaterial::zoning`). Along one straight segment the direction `w` is constant, so the
//! inclusions' coefficient `sigma_s,k(w)` is constant per channel while the host's absorption
//! `alpha_z,k` changes from zone to zone: the optical depth is piecewise linear and the hero
//! channel's is inverted for the free-flight sample, exactly as
//! [`super::hg::maybe_scatter_or_extinguish_zoned`] does for the plain haze, with the per-channel
//! scattering coefficient in place of the scalar.
//!
//! Scattering-point next-event estimation is off for a zoned medium (the shadow ray's
//! transmittance would need the zone lengths of its own path); the caller disables it, which
//! keeps the phase-sampled continuation at full weight and the estimator unbiased.
//!
//! A zoned host that also holds a Bragg domain structure (play-of-color, schiller) takes
//! [`maybe_scatter_oriented_zoned_bragg`]: the zones change only the host's absorption, the
//! structure's reflection coefficient does not depend on them, so the composition of
//! [`super::delta_tracking`] holds with the zoned optical depth in place of the homogeneous one.

use super::{
    super::{
        NUM_CHANNELS,
        sampling::{DISTANCE_SAMPLE_STREAM, PHASE_DIR_U_STREAM, PHASE_DIR_V_STREAM},
        zoned::{FlightSample, SegmentExtinction, ZoneAlphas, ZonedCache, survival_weights},
    },
    delta_tracking::{
        BRAGG_MOSAIC_U_STREAM, BRAGG_MOSAIC_V_STREAM, BraggEvent, BraggScatter, TrackSegment,
        bragg_reflect_weights, draw, track_bragg,
    },
    oriented::{
        ORIENTED_COMPONENT_STREAM, OrientedFrame, OrientedScatter, OrientedSegment, stream_draw,
    },
};
use crate::optics::{
    inclusions::bragg::{BraggStructure, bragg_reflect},
    polarization::StokesVector,
};
use glam::Vec3;

/// The per-bounce extinction/scatter estimator for oriented inclusions in a zoned host.
///
/// `ray` is the segment's ray (model units) and `hit_t` its length; `zone_alphas` are the
/// per-zone per-channel absorption coefficients of `ZonedCache::zone_alphas_solved`. The decisions,
/// weights and return value are those of [`super::oriented::maybe_scatter_oriented`]: `Some` if
/// an event fired strictly before `hit_t`, `None` if the path survived to the facet (`stokes`
/// and `path_pdf` then carry the survival weight).
///
/// With one zone covering the segment this uses the uniform-medium free-flight law.
pub(in super::super) fn maybe_scatter_oriented_zoned(
    segment: OrientedSegment<'_>,
    zoned: &ZonedCache,
    zone_alphas: &ZoneAlphas,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<OrientedScatter> {
    let flight = zoned_flight(segment, zoned, zone_alphas);
    decide_zoned(segment, flight, stokes, path_pdf)
}

/// The geometric profile and distance draw are shared by the plain and Bragg routes.
struct ZonedFlight<'a> {
    sigma_s: [f64; NUM_CHANNELS],
    extinction: SegmentExtinction<'a>,
    sample: Option<FlightSample>,
    frame: OrientedFrame,
}

fn zoned_flight<'a>(
    segment: OrientedSegment<'_>,
    zoned: &'a ZonedCache,
    zone_alphas: &ZoneAlphas,
) -> ZonedFlight<'a> {
    let medium = segment.medium;
    let path_scale = medium.path_scale;
    let frame = medium.frame(segment.ray.dir);
    let sigma_s = frame
        .sigma_s_channels()
        .map(|s| f64::from(s) / f64::from(path_scale));
    let extinction = zoned.extinction(
        segment.ray,
        segment.hit_t,
        path_scale,
        zone_alphas,
        &sigma_s,
    );
    let dist_rand = stream_draw(segment.rng_seed, segment.bounce, DISTANCE_SAMPLE_STREAM);
    let target = -(1.0 - dist_rand).ln();
    let sample = extinction.invert(medium.hero_idx, target);
    ZonedFlight {
        sigma_s,
        extinction,
        sample,
        frame,
    }
}

/// The decision and weights of [`maybe_scatter_oriented_zoned`] for a computed [`ZonedFlight`].
fn decide_zoned(
    segment: OrientedSegment<'_>,
    flight: ZonedFlight<'_>,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<OrientedScatter> {
    let OrientedSegment {
        medium,
        rng_seed,
        bounce,
        ..
    } = segment;
    let hero = medium.hero_idx;
    let ZonedFlight {
        sigma_s,
        extinction,
        sample,
        frame,
    } = flight;
    if let Some(sample) = sample {
        for k in 0..NUM_CHANNELS {
            let weight = sample.event_weight(hero, k, sigma_s[k]);
            stokes[k] = StokesVector::unpolarized(stokes[k].intensity() * weight);
            path_pdf[k] *= sample.event_pdf(k);
        }
        let u_c = stream_draw(rng_seed, bounce, ORIENTED_COMPONENT_STREAM);
        let u1 = stream_draw(rng_seed, bounce, PHASE_DIR_U_STREAM);
        let u2 = stream_draw(rng_seed, bounce, PHASE_DIR_V_STREAM);
        Some(medium.sample_scatter(frame, sample.t_model, [u_c, u1, u2]))
    } else {
        let depths = extinction.full_depths();
        for k in 0..NUM_CHANNELS {
            let (weight, survival) = survival_weights(depths, hero, k);
            stokes[k] = stokes[k].scale(weight);
            path_pdf[k] *= survival;
        }
        None
    }
}

/// [`maybe_scatter_oriented_zoned`] for a zoned host that also holds a Bragg domain structure.
///
/// The zones change only the host's absorption `alpha_z,k`; the structure's reflection
/// coefficient and the inclusions' `sigma_s,k(w)` do not depend on them, so the processes
/// superpose exactly as in [`super::delta_tracking::maybe_scatter_oriented_bragg`] with the
/// zoned optical depth in place of the homogeneous one: the hero's zoned free flight `t_h`
/// (the same draw as [`maybe_scatter_oriented_zoned`]) bounds the tracking, and
/// whichever event comes first wins.
///
/// * A reflection at `t_model < min(t_h, hit_t)` weighs channel `k` by
///   `exp(-(depth_k(t_model) - depth_hero(t_model)))` times its tracking ratio
///   ([`bragg_reflect_weights`]), depolarizes, and carries no phase ratio (`bragg` is set: no
///   scattering-point NEE, no phase MIS partner).
/// * With nothing found, the zoned event is decided as [`maybe_scatter_oriented_zoned`] decides
///   it, from the same flight `t_h`, and the product of the null-collision ratios multiplies the
///   result.
pub(in super::super) fn maybe_scatter_oriented_zoned_bragg(
    segment: OrientedSegment<'_>,
    structure: &BraggStructure,
    zoned: &ZonedCache,
    zone_alphas: &ZoneAlphas,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<BraggScatter> {
    let OrientedSegment {
        medium,
        ray,
        hit_t,
        rng_seed,
        bounce,
    } = segment;
    let hero = medium.hero_idx;
    let flight = zoned_flight(segment, zoned, zone_alphas);

    let track = track_bragg(
        structure,
        &TrackSegment {
            origin: ray.origin,
            dir: ray.dir,
            t_max_model: flight
                .sample
                .map_or(hit_t, |flight| flight.t_model)
                .min(hit_t),
            lambdas: medium.lambdas,
            hero_idx: hero,
            rng_seed,
            bounce,
        },
    );

    match track.event {
        BraggEvent::Reflect { t_model, domain } => {
            // The zoned medium's survival to the reflection, relative to the hero's, times the
            // tracking ratio.
            let depth = flight.extinction.depths_at(t_model);
            let weights = bragg_reflect_weights(&depth, hero, &track.null_weight);
            let frame = flight.frame;
            for k in 0..NUM_CHANNELS {
                let w = weights[k];
                stokes[k] = StokesVector::unpolarized(stokes[k].intensity() * w);
                path_pdf[k] *= w;
            }
            let u1 = draw(rng_seed, bounce, BRAGG_MOSAIC_U_STREAM, 0);
            let u2 = draw(rng_seed, bounce, BRAGG_MOSAIC_V_STREAM, 0);
            let mut new_dir = bragg_reflect(ray.dir, domain.normal, structure.mosaic, u1, u2);
            if new_dir == Vec3::ZERO {
                new_dir = ray.dir;
            }
            Some(BraggScatter {
                scatter: OrientedScatter {
                    t_free_model: t_model,
                    new_dir,
                    phase_ratio: [1.0; NUM_CHANNELS],
                    hero_phase: 0.0,
                    frame,
                },
                #[cfg(any(test, feature = "gpu-self-test"))]
                bragg: true,
            })
        }
        BraggEvent::Pass => {
            let event = decide_zoned(segment, flight, stokes, path_pdf);
            for k in 0..NUM_CHANNELS {
                stokes[k] = stokes[k].scale(track.null_weight[k]);
                path_pdf[k] *= track.null_weight[k];
            }
            event.map(|scatter| BraggScatter {
                scatter,
                #[cfg(any(test, feature = "gpu-self-test"))]
                bragg: false,
            })
        }
    }
}
