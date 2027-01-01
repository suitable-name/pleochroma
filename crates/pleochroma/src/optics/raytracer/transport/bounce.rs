//! Per-bounce facet dispatch and Russian-roulette/mode-coupling machinery.
//!
//! Accumulating environment radiance for an escaped ray, dispatching one bounce's
//! TIR/partial-reflect/refract/frosted event, the survival-weighted Russian-roulette
//! termination draw, and the stochastic o<->e (uniaxial) / mode-A<->mode-B (biaxial)
//! re-coupling at an internal reflection.

use super::super::{
    NUM_CHANNELS,
    camera::{FacetFinish, Ray},
    environment::{
        effective_light_mis, environment_nee_pdf, sample_environment_channels_at_with_bases,
    },
    refraction::{
        BounceContext, BounceRay, BounceRefractionGeometry, BounceState, ExitEvent, ExitSplitCtx,
        PathModeState, RayMaterialContext, RayWavelengthCache, RngDraw, SolvedHeroMode, TirBounce,
        apply_collect_bounce, apply_partial_fresnel_bounce, apply_tir_bounce, context::ExitCollect,
        entry_eigenmode_selection,
    },
    sampling::{MODE_COUPLING_STREAM, RUSSIAN_ROULETTE_STREAM, unit_draw},
    scattering::{NeeContext, balance_heuristic},
    surface::{GroundBounce, GroundParams, apply_ground_bounce},
};
use crate::optics::polarization::StokesVector;
use glam::Vec3;

/// Adds the environment radiance seen by a ray that left the gemstone or missed it. The
/// `escaping` ray's origin (the camera origin at bounce 0) locates the illuminated paper for a
/// downward escape.
///
/// The studio lights (rig and head-shadow pair) are built once per frame, or once per trace, and
/// held in the `exit` context. All channels look along the same `ray_dir`, so the wavelength-independent
/// lighting is evaluated once and each channel applies only its own spectral power.
///
/// `exit.observer` is the unit direction from the stone towards the eye, for the lit lighting
/// models' head shadow (see `environment::sample_studio_environment_observed`).
///
/// `mis_weight` is the balance-heuristic weight of the light-sampling technique against the
/// phase- or BSDF-sampled continuation that follows an NEE-eligible scatter (see
/// `trace_spectral_ray_inner`'s call site); `1.0` leaves the bare environment value bit for bit
/// and is passed whenever NEE is off. [`effective_light_mis`] turns it into the weight of this
/// direction's radiance: the whole radiance for an HDR map, only the sun disc's share for
/// the analytic sun (sky, aureole and ground are not light-sampled and keep weight 1). `scale`
/// multiplies every channel uniformly (`1.0`, or `1 - F` for the matte share of a glossy tray).
pub(super) fn accumulate_miss_radiance(
    exit: &ExitSplitCtx<'_>,
    escaping: Ray,
    lambdas: &[f32; NUM_CHANNELS],
    stokes: &[StokesVector; NUM_CHANNELS],
    mis_weight: f32,
    scale: f32,
    radiance: &mut [f32; NUM_CHANNELS],
) {
    let Ray {
        origin: ray_origin,
        dir: ray_dir,
    } = escaping;
    let mis_weight = effective_light_mis(
        exit.environment,
        exit.studio.as_ref(),
        exit.observer,
        ray_dir,
        mis_weight,
    ) * scale;
    let env_spectral = sample_environment_channels_at_with_bases(
        exit.environment,
        ray_origin,
        ray_dir,
        lambdas,
        &exit.spectral_bases,
        exit.studio.as_ref(),
        exit.observer,
    );
    for k in 0..NUM_CHANNELS {
        // `StokesVector::intensity` clamps `I` to >= 0 before it reaches the
        // environment sample, matching `spectral_transport.wgsl`'s equivalent clamp at
        // its miss/environment-lookup site -- negative `I` is unphysical either side.
        radiance[k] = (stokes[k].intensity() * mis_weight).mul_add(env_spectral[k], radiance[k]);
    }
}

/// Density of the previous event's competing direction proposal. A ground event
/// competes only on an immediate miss. A scatter competes along the validated
/// all-transmission path until any new direction draw or a terminal escape.
#[derive(Clone, Copy)]
pub(super) enum LightMis {
    Ground { pdf: f32, dir: Vec3 },
    Scatter { pdf: f32, dir: Vec3 },
}

impl LightMis {
    pub(super) const fn density_and_direction(self) -> (f32, Vec3) {
        match self {
            Self::Ground { pdf, dir } | Self::Scatter { pdf, dir } => (pdf, dir),
        }
    }
}

/// Everything [`dispatch_bounce`] reads about one bounce and does not change: the values fixed
/// for the trace (`ctx`, `cache`, `nee`, `lambdas`) or the bounce (`geo`, the hit and its facet,
/// the RNG stream identity), and `incoming_light_mis`, the light-sample MIS carry threaded
/// through so either direction of polished transmission can return it unchanged.
#[derive(Clone, Copy)]
pub(super) struct BounceEvent<'a> {
    pub(super) ctx: &'a RayMaterialContext<'a>,
    pub(super) cache: &'a RayWavelengthCache,
    pub(super) geo: &'a BounceRefractionGeometry,
    pub(super) hit_point: Vec3,
    pub(super) normal: Vec3,
    pub(super) current_plane_normal: Vec3,
    /// The facet's finish.
    pub(super) finish: FacetFinish,
    /// The ground lobe of a frosted facet.
    pub(super) ground: GroundParams,
    pub(super) rng_seed: u32,
    pub(super) bounce: u32,
    /// The HDR-map NEE inputs, used only by the frosted branch.
    pub(super) nee: NeeContext<'a>,
    pub(super) lambdas: &'a [f32; NUM_CHANNELS],
    pub(super) incoming_light_mis: Option<LightMis>,
}

/// The per-ray state [`dispatch_bounce`] can mutate. `exit` is the per-trace `ExitSplitCtx` (used
/// only by the partial-Fresnel branch: the frosted and TIR branches never reach an exit event),
/// `collect` the exit-collection state, `radiance` the NEE output of the frosted branch.
pub(super) struct BounceRayState<'s, 'x, 'c> {
    pub(super) stokes: &'s mut [StokesVector; NUM_CHANNELS],
    pub(super) path_pdf: &'s mut [f32; NUM_CHANNELS],
    pub(super) exit: &'s mut ExitSplitCtx<'x>,
    pub(super) current_ray: &'s mut Ray,
    pub(super) current_k: &'s mut Vec3,
    pub(super) inside_gem: &'s mut bool,
    pub(super) is_extraordinary: &'s mut bool,
    /// The path's solved hero mode (see `BounceState::hero_mode`).
    pub(super) hero_mode: &'s mut Option<SolvedHeroMode>,
    pub(super) radiance: &'s mut [f32; NUM_CHANNELS],
    pub(super) collect: &'s mut ExitCollect<'c>,
}

/// Dispatches one bounce's event: TIR, partial reflect or refract, or for a
/// `FacetFinish::Frosted` facet the ground lobe of `apply_ground_bounce`. It then applies
/// internal mode re-coupling if the event was an internal reflection.
///
/// `was_internal_reflection` is `true` for a TIR bounce, which is only reachable from inside
/// the gem (`n1 > n2` for the hero channel), and `false` for any event that transmits, since
/// those always flip `inside_gem`.
///
/// `current_k` is the wave normal `k` (see the `refraction` module docs, wave normal versus
/// Poynting direction). It is read as the incoming `k` and updated in place to the outgoing
/// `k'`, alongside `current_ray.dir` (`S'`). A `Frosted` bounce sets `k' == S'`: a diffuse
/// bounce depolarizes like a Henyey-Greenstein scatter, so no wave-normal distinction remains.
///
/// Returns the `pending_light_mis` carry: `Some` for a `Frosted` NEE-eligible outcome (see the
/// "Sign convention for NEE eligibility" section of `apply_frosted_bounce`) or for a polished
/// transmission that follows a scattering shadow path.
///
/// `collect` is the exit-collection estimator's state (see [`ExitCollect`]). With
/// `collect.active == false` the dispatch is the branching one. With it, a polished event is
/// traced by `apply_collect_bounce` (the transmitted leaf is collected, the reflection is
/// followed undivided), and a forced total internal reflection keeps its branch factors out of
/// `path_pdf`. Collection is active only for a stone without tools, so a collected leaf never
/// re-enters the stone.
pub(super) fn dispatch_bounce(
    event: &BounceEvent<'_>,
    mut state: BounceRayState<'_, '_, '_>,
) -> Option<LightMis> {
    // `*state.inside_gem` read by the event is the PRE-event value, since it is only written
    // after the event. `dispatch_polished_bounce` reads the same value through
    // `mode_state.inside_gem`.
    let (new_k, new_s, new_inside_gem, is_extraordinary_update, exact_p_o, bounce_light_mis) =
        dispatch_bounce_event(event, &mut state);
    let BounceEvent {
        ctx,
        geo,
        hit_point,
        current_plane_normal,
        rng_seed,
        bounce,
        ..
    } = *event;
    let BounceRayState {
        stokes,
        current_ray,
        current_k,
        inside_gem,
        is_extraordinary,
        ..
    } = state;
    let was_internal_reflection =
        *inside_gem && is_extraordinary_update.is_none() && new_inside_gem == *inside_gem;
    current_ray.dir = new_s;
    current_ray.origin = hit_point + new_s * 1e-4;
    *current_k = new_k;
    *inside_gem = new_inside_gem;
    if let Some(updated) = is_extraordinary_update {
        *is_extraordinary = updated;
    }
    // Found crystal modes return an explicit update. The ground lobe can still draw its
    // approximate mode label using the post-event polarization.
    maybe_apply_internal_mode_coupling(
        ModeCoupling {
            ctx,
            is_biaxial: geo.is_biaxial,
            current_plane_normal,
            new_k: *current_k,
            stokes,
            exact_p_o,
        },
        was_internal_reflection,
        (rng_seed, bounce),
        is_extraordinary,
    );
    bounce_light_mis
}

/// The event of one bounce, before the ray state is updated: the frosted ground lobe, a forced
/// total internal reflection, or the polished partial-Fresnel arm. Returns the new wave normal
/// `k'`, the new propagation direction `S'`, the new `inside_gem`, the entry-mode update, the
/// exact `R_o/(R_o+R_e)` split of an internal reflection and the bounce's light-MIS carry.
fn dispatch_bounce_event(
    event: &BounceEvent<'_>,
    state: &mut BounceRayState<'_, '_, '_>,
) -> PolishedBounceResult {
    let BounceEvent {
        ctx,
        cache,
        geo,
        hit_point,
        normal,
        current_plane_normal,
        finish,
        ground,
        rng_seed,
        bounce,
        nee,
        lambdas,
        incoming_light_mis,
    } = *event;
    if finish == FacetFinish::Frosted {
        let (new_dir, new_inside_gem, is_extraordinary_update, frosted_light_mis) =
            apply_ground_bounce(
                &GroundBounce {
                    ctx,
                    geo,
                    normal,
                    k_in: *state.current_k,
                    hit_point,
                    params: ground,
                    inside_gem: *state.inside_gem,
                    rng_seed,
                    bounce,
                    nee,
                    lambdas,
                },
                &mut *state.stokes,
                &mut *state.path_pdf,
                &mut *state.radiance,
            );
        (
            new_dir,
            new_dir,
            new_inside_gem,
            is_extraordinary_update,
            None,
            // The frosted carry pairs with `new_dir`, already the exterior propagation
            // direction, so it equals `current_ray.dir` at a later escape. The incoming
            // carry is dropped: this bounce's own carry replaces it.
            frosted_light_mis.map(|pdf| LightMis::Ground { pdf, dir: new_dir }),
        )
    } else if geo.sin2_t > 1.0 && !ctx.is_anisotropic {
        let densities_before = *state.path_pdf;
        let (k_prime, exact_p_o) = apply_tir_bounce(
            TirBounce {
                ctx,
                geo,
                tables: cache.tables.as_deref(),
                is_extraordinary: *state.is_extraordinary,
                k_hat: *state.current_k,
                normal,
            },
            &mut *state.stokes,
            &mut *state.path_pdf,
        );
        if state.collect.active {
            // The collected chain is followed with probability one: no branch factor.
            *state.path_pdf = densities_before;
        }
        // TIR is an internal reflection, so the incoming carry has no competing NEE
        // sample and is dropped. The energy direction is the wave normal here: it is
        // derived from `k'` and the final mode below, once the re-coupling has run.
        (k_prime, k_prime, *state.inside_gem, None, exact_p_o, None)
    } else {
        let bctx = BounceContext { ctx, cache, geo };
        let ray = BounceRay {
            k_hat: *state.current_k,
            normal,
        };
        let mode_state = PathModeState {
            current_plane_normal,
            inside_gem: *state.inside_gem,
            is_extraordinary: *state.is_extraordinary,
        };
        let rng = RngDraw { rng_seed, bounce };
        let mut bounce_state = BounceState {
            stokes: &mut *state.stokes,
            path_pdf: &mut *state.path_pdf,
            hero_mode: &mut *state.hero_mode,
        };
        let mut exit_event = ExitEvent {
            exit: &mut *state.exit,
            hit_point,
        };
        dispatch_polished_bounce(
            &bctx,
            ray,
            mode_state,
            rng,
            &mut bounce_state,
            &mut exit_event,
            (nee, incoming_light_mis, &mut *state.collect),
        )
    }
}

/// The return type of [`dispatch_polished_bounce`]: the five-tuple of
/// `apply_partial_fresnel_bounce` plus the `bounce_light_mis` carry. Named so that
/// clippy's `type_complexity` lint stays quiet.
type PolishedBounceResult = (
    Vec3,
    Vec3,
    bool,
    Option<bool>,
    Option<f32>,
    Option<LightMis>,
);

/// The non-frosted, non-forced-TIR arm of [`dispatch_bounce`]: the partial Fresnel dispatch
/// (scalar or closed-form uniaxial), or [`apply_collect_bounce`] when collection is active.
/// The context structs `apply_partial_fresnel_bounce` takes are built here, with one tuple for
/// the values it does not need (`nee`, the incoming light-MIS carry and `collect`). That keeps
/// the argument count under clippy's limit.
///
/// With `collect.active` the event is traced by `apply_collect_bounce` and returns. NEE is off
/// whenever collection is active, so a collected event has no light-sample MIS weight and
/// returns no carry.
///
/// `mode_state.inside_gem` is the PRE-event value. The return is the five-tuple of
/// `apply_partial_fresnel_bounce` plus the carry for a shared transmission.
fn dispatch_polished_bounce(
    bctx: &BounceContext<'_, '_>,
    ray: BounceRay,
    mode_state: PathModeState,
    rng: RngDraw,
    state: &mut BounceState<'_>,
    exit_event: &mut ExitEvent<'_, '_>,
    nee_carry_collect: (NeeContext<'_>, Option<LightMis>, &mut ExitCollect<'_>),
) -> PolishedBounceResult {
    let (nee, incoming_light_mis, collect) = nee_carry_collect;
    if collect.active {
        let (k_prime, s_prime, new_inside_gem, is_extraordinary_update, exact_p_o) =
            apply_collect_bounce(bctx, ray, mode_state, rng, state, exit_event, collect);
        return (
            k_prime,
            s_prime,
            new_inside_gem,
            is_extraordinary_update,
            exact_p_o,
            None,
        );
    }
    let pre_bounce_inside_gem = mode_state.inside_gem;
    // A validated scalar shadow follows a common path or unoccluded split leaves.
    // The directional proposal stays in the original scatter frame for all of them.
    let phase_carry = incoming_light_mis
        .filter(|carry| matches!(carry, LightMis::Scatter { .. }) && !bctx.ctx.is_anisotropic);
    exit_event.exit.split_mis_weight = if pre_bounce_inside_gem {
        phase_carry.map_or(1.0, |carry| {
            let (pdf, dir) = carry.density_and_direction();
            balance_heuristic(
                pdf,
                environment_nee_pdf(nee.environment, nee.sun_key_dir, dir),
            )
        })
    } else {
        1.0
    };
    let (k_prime, s_prime, new_inside_gem, is_extraordinary_update, exact_p_o) =
        apply_partial_fresnel_bounce(bctx, ray, mode_state, rng, state, exit_event);
    // Reset immediately after dispatch -- `split_mis_weight` must never leak into
    // a later bounce's own (unrelated) split contributions.
    exit_event.exit.split_mis_weight = 1.0;
    // Transmission through either side of an interface follows the shadow history.
    // Reflection (including within a cavity) is a new path with no shadow competitor.
    let bounce_light_mis = if pre_bounce_inside_gem == new_inside_gem {
        None
    } else {
        phase_carry
    };
    (
        k_prime,
        s_prime,
        new_inside_gem,
        is_extraordinary_update,
        exact_p_o,
        bounce_light_mis,
    )
}

/// Russian roulette with weighted survival. A hard cutoff on dim paths biases the estimator
/// dark, worst on long internal bounce trains inside high-index stones. Instead the path
/// survives with probability `q` (the largest channel intensity, clamped), and on survival
/// every Stokes vector is divided by `q`, so `E[survive] * (1/q) = 1` and the estimator stays
/// unbiased. Returns `false` if the path terminates, `true` if it survives (Stokes vectors
/// rescaled in place).
///
/// `split_radiance` takes the same `1/q` rescale. A channel that split off at an earlier
/// bounce stages its contribution there, and that is committed to `radiance` only if the hero
/// path survives every later draw, so it must be rescaled with them.
///
/// `pub(in super::super)`: `scattering`'s `try_scatter_step` calls this for its own trailing
/// roulette draw, from outside `transport`.
pub(in super::super) fn apply_russian_roulette(
    bounce: u32,
    rng_seed: u32,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    split_radiance: &mut [f32; NUM_CHANNELS],
) -> bool {
    let draw = unit_draw(rng_seed, bounce, RUSSIAN_ROULETTE_STREAM);
    apply_russian_roulette_draw(draw, stokes, split_radiance)
}

pub(in super::super) fn apply_russian_roulette_draw(
    draw: f32,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    split_radiance: &mut [f32; NUM_CHANNELS],
) -> bool {
    let max_intensity = stokes.iter().fold(0.0f32, |a, s| a.max(s.intensity()));
    let q = max_intensity.clamp(0.05, 1.0);
    if draw > q {
        return false;
    }
    for s in &mut *stokes {
        *s = s.scale(1.0 / q);
    }
    for r in &mut *split_radiance {
        *r /= q;
    }
    true
}

/// The weight below which the exit-collection estimator plays Russian roulette.
///
/// Above it the largest channel intensity is a physical weight that the chain carries as it is.
const COLLECT_ROULETTE_FLOOR: f32 = 0.02;

/// Russian roulette for the exit-collection estimator.
///
/// [`apply_russian_roulette`] would fire on most collected paths: their largest intensity is a
/// physical weight, and a white-noise draw on it gives back the variance the collection removed.
/// Here nothing happens while the largest intensity is at least [`COLLECT_ROULETTE_FLOOR`].
/// Below it the path survives with probability `intensity / floor`, and every Stokes vector is
/// divided by that probability, which keeps the estimator unbiased. The draw uses the roulette
/// stream. Returns `false` if the path terminates.
///
/// `split_radiance` is rescaled as in [`apply_russian_roulette`]; the collected leaves are final
/// and are not rescaled.
pub(super) fn apply_collect_roulette(
    bounce: u32,
    rng_seed: u32,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    split_radiance: &mut [f32; NUM_CHANNELS],
) -> bool {
    let max_intensity = stokes.iter().fold(0.0f32, |a, s| a.max(s.intensity()));
    if max_intensity >= COLLECT_ROULETTE_FLOOR {
        return true;
    }
    let q = max_intensity / COLLECT_ROULETTE_FLOOR;
    let rr_rand = unit_draw(rng_seed, bounce, RUSSIAN_ROULETTE_STREAM);
    if q <= 0.0 || rr_rand > q {
        return false;
    }
    for s in &mut *stokes {
        *s = s.scale(1.0 / q);
    }
    for r in &mut *split_radiance {
        *r /= q;
    }
    true
}

/// The inputs of [`apply_internal_mode_coupling`] besides the RNG stream identity: the material
/// context, whether it is biaxial, the plane of incidence, the reflected wave normal, the Stokes
/// state it weighs by, and the closed-form `R_o/(R_o+R_e)` override of the same probability.
#[derive(Clone, Copy)]
pub(super) struct ModeCoupling<'a> {
    pub(super) ctx: &'a RayMaterialContext<'a>,
    pub(super) is_biaxial: bool,
    pub(super) current_plane_normal: Vec3,
    pub(super) new_k: Vec3,
    pub(super) stokes: &'a [StokesVector; NUM_CHANNELS],
    pub(super) exact_p_o: Option<f32>,
}

/// Draws the approximate mode label for a ground-facet reflection. Polished crystal
/// events sample the flux-normalized boundary channels and carry the selected mode
/// and its wave and energy directions directly.
///
/// The ground lobe keeps its existing polarization projection. The analytical
/// reference tests also supply an exact mode share to check the RNG threshold.
pub(super) fn apply_internal_mode_coupling(
    coupling: ModeCoupling<'_>,
    rng_seed: u32,
    bounce: u32,
) -> bool {
    let ModeCoupling {
        ctx,
        is_biaxial,
        current_plane_normal,
        new_k,
        stokes,
        exact_p_o,
    } = coupling;
    let p_o = exact_p_o.unwrap_or_else(|| {
        if is_biaxial {
            None
        } else {
            entry_eigenmode_selection(
                ctx.c_axis,
                current_plane_normal,
                new_k,
                stokes[ctx.hero_idx],
            )
        }
        .map_or(0.5, |(p, ..)| p)
    });
    // The draw lies in `[0, 1)`, so a share of 1.0 (the reflected extraordinary mode carries no
    // flux) is never picked.
    let split_rand = unit_draw(rng_seed, bounce, MODE_COUPLING_STREAM);
    split_rand >= p_o
}

/// Applies [`apply_internal_mode_coupling`] to `is_extraordinary` only when the bounce that
/// just ran was an internal reflection inside an anisotropic crystal; a no-op otherwise.
/// `was_internal_reflection` is `true` for a TIR bounce, and for a partial Fresnel bounce
/// that neither transmits nor changes `inside_gem`.
fn maybe_apply_internal_mode_coupling(
    coupling: ModeCoupling<'_>,
    was_internal_reflection: bool,
    (rng_seed, bounce): (u32, u32),
    is_extraordinary: &mut bool,
) {
    let ctx = coupling.ctx;
    if ctx.enable_internal_mode_coupling && ctx.is_anisotropic && was_internal_reflection {
        *is_extraordinary = apply_internal_mode_coupling(coupling, rng_seed, bounce);
    }
}

#[cfg(test)]
mod collect_roulette_tests {
    use super::*;

    /// A bright path is left alone, a black one is killed, and a dim one (`max = 0.01`, so
    /// `q = 0.5`) survives exactly when its roulette draw is at most `0.5`, rescaled by two.
    #[test]
    fn collect_roulette_follows_the_floor_and_the_draw() {
        let bright = [StokesVector::unpolarized(0.5); NUM_CHANNELS];
        let mut stokes = bright;
        let mut split = [0.25f32; NUM_CHANNELS];
        assert!(apply_collect_roulette(3, 7, &mut stokes, &mut split));
        assert_eq!(stokes.map(|s| s.i.to_bits()), bright.map(|s| s.i.to_bits()));
        assert_eq!(split, [0.25f32; NUM_CHANNELS]);

        let mut dark = [StokesVector::unpolarized(0.0); NUM_CHANNELS];
        assert!(!apply_collect_roulette(3, 7, &mut dark, &mut split));

        let (mut kept, mut killed) = (0u32, 0u32);
        for seed in 0..200u32 {
            let mut dim = [StokesVector::unpolarized(0.01); NUM_CHANNELS];
            let mut split = [1.0f32; NUM_CHANNELS];
            let survives = apply_collect_roulette(3, seed, &mut dim, &mut split);
            let draw = unit_draw(seed, 3, RUSSIAN_ROULETTE_STREAM);
            assert_eq!(survives, draw <= 0.5, "seed {seed}, draw {draw}");
            if survives {
                kept += 1;
                assert!((dim[0].i - 0.02).abs() < 1e-7, "rescaled by 1/q = 2");
                assert!((split[0] - 2.0).abs() < 1e-6);
            } else {
                killed += 1;
            }
        }
        assert!(kept > 0 && killed > 0, "both outcomes must occur");
    }
}
