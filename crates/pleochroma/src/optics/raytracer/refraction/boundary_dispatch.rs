//! Shared physical channels and proposal densities for the crystal bounce estimators.

use super::{
    DirectionMatch, ExactExtra, R_UNPOL_SELECT_MIN,
    boundary::{
        BoundaryChannel, BoundaryChannels, BoundaryCrystal, BoundaryFailure, BoundaryIncident,
        solve_crystal_boundary_checked,
    },
    context::{
        BounceContext, BounceRay, BounceState, ExitCollect, ExitEvent, PathModeState, RngDraw,
        narrow_compat,
    },
    direction_matches,
    dispatch::FresnelBounceResult,
    exit_leaves_via_floor,
    exit_split::{
        EntryLeaf, ExitLeaves, deposit_entry_leaf, deposit_exit_leaves, try_split_exit_channel,
    },
    hero_mode::SolvedHeroMode,
};
use crate::optics::{
    polarization::StokesVector,
    raytracer::{
        FieldSolveFailures, NUM_CHANNELS,
        sampling::{FRESNEL_BRANCH_STREAM, unit_draw},
    },
};

/// Mixes a power-based proposal with a uniform draw over available directions. No floor
/// is assigned to an evanescent channel.
pub(super) fn probabilities(
    response: &BoundaryChannels,
    collect: bool,
    uniform_fraction: f32,
) -> [f32; 3] {
    let channels = response.channels;
    let available = [
        !collect && channels[0].is_some(),
        channels[1].is_some(),
        channels[2].is_some(),
    ];
    let count = available.iter().filter(|&&open| open).count() as f32;
    if count == 0.0 {
        return [0.0; 3];
    }
    let raw = std::array::from_fn::<_, 3, _>(|i| {
        if available[i] {
            channels[i].map_or(0.0, BoundaryChannel::unpolarized_power)
        } else {
            0.0
        }
    });
    let total: f32 = raw.iter().sum();
    let mix = if total > 0.0 { uniform_fraction } else { 1.0 };
    // A channel of exactly zero power is not mixed in while another has power: it is a
    // deterministic zero, not a rare draw (twin `crystal_proposals`).
    let open = std::array::from_fn::<_, 3, _>(|i| available[i] && (total <= 0.0 || raw[i] > 0.0));
    let open_count = open.iter().filter(|&&is_open| is_open).count() as f32;
    std::array::from_fn(|i| {
        if open[i] {
            ((1.0 - mix) * raw[i] / total.max(f32::MIN_POSITIVE)) + mix / open_count
        } else {
            0.0
        }
    })
}

pub(super) fn choose(proposal: [f32; 3], draw: f32) -> Option<usize> {
    let mut cumulative = 0.0;
    let mut last_open = None;
    for (i, p) in proposal.into_iter().enumerate() {
        if p > 0.0 {
            last_open = Some(i);
            cumulative += p;
            if draw < cumulative {
                return Some(i);
            }
        }
    }
    last_open
}

#[cfg(any(test, feature = "field-solve-injection"))]
thread_local! {
    /// Test seam: the channel whose boundary solve fails in the field solve at every crystal
    /// bounce of a real trace on this thread (see [`InjectedFieldSolveFailure`]).
    static INJECTED_FAILURE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// While alive, one channel's boundary solve fails in the field solve on this thread.
///
/// The solve of channel `channel` fails at every crystal bounce traced on this thread (in test
/// builds also at every bounce the path cache expands on it); the previous setting is restored
/// on drop (M9 test seam: test builds and the `field-solve-injection` feature that only
/// dev-dependencies turn on).
#[cfg(any(test, feature = "field-solve-injection"))]
#[derive(Debug)]
pub struct InjectedFieldSolveFailure(Option<usize>);

#[cfg(any(test, feature = "field-solve-injection"))]
impl InjectedFieldSolveFailure {
    /// Makes `channel` fail on this thread until the returned guard drops.
    #[must_use]
    pub fn channel(channel: usize) -> Self {
        Self(INJECTED_FAILURE.with(|c| c.replace(Some(channel))))
    }

    /// The channel made to fail on this thread, if any: what a test harness reads to hand it
    /// to a thread it starts (see [`Self::inherit`]).
    #[must_use]
    pub fn current() -> Option<usize> {
        INJECTED_FAILURE.with(std::cell::Cell::get)
    }

    /// Whether `channel` is the one made to fail on this thread: for a caller that solves the
    /// channels itself (the path cache's bounce).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn fails(channel: usize) -> bool {
        Self::current() == Some(channel)
    }

    /// Takes over the setting of the thread that started this one, until the guard drops.
    #[must_use]
    pub fn inherit(channel: Option<usize>) -> Self {
        Self(INJECTED_FAILURE.with(|c| c.replace(channel)))
    }
}

#[cfg(any(test, feature = "field-solve-injection"))]
impl Drop for InjectedFieldSolveFailure {
    fn drop(&mut self) {
        INJECTED_FAILURE.with(|c| c.set(self.0));
    }
}

/// What one channel's boundary solve gave: typed, so `evaluate` cannot flatten a failure into an
/// empty response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SolveOutcome {
    /// The solve produced channels (some of them may be evanescent).
    Solved,
    /// The incident wave was not finite: the channel's light is dropped, and counted apart
    /// from the failed field solves. A finite wave without incident flux is `Solved`: it is
    /// reflected into itself.
    NonFiniteIncident,
    /// The field solve failed numerically: the channel's energy is lost, not measured as black.
    FieldSolveFailed,
}

/// The responses of every channel with how each solve ended.
pub(super) struct Evaluation {
    pub(super) responses: [BoundaryChannels; NUM_CHANNELS],
    pub(super) outcomes: [SolveOutcome; NUM_CHANNELS],
}

impl Evaluation {
    /// The channels whose light was lost, by how their solve ended.
    pub(super) fn field_solve_failures(&self) -> FieldSolveFailures {
        let mut failed = FieldSolveFailures::NONE;
        for (channel, &outcome) in self.outcomes.iter().enumerate() {
            match outcome {
                SolveOutcome::Solved => {}
                SolveOutcome::NonFiniteIncident => failed.record_non_finite_incident(channel),
                SolveOutcome::FieldSolveFailed => failed.record(channel),
            }
        }
        failed
    }
}

/// The boundary response of every channel, each with how its solve ended. The solver is passed in
/// (the production entry passes `solve_crystal_boundary_checked`) so a test can inject a failing
/// solve.
fn evaluate_with(
    bctx: &BounceContext<'_, '_>,
    ray: BounceRay,
    mode: PathModeState,
    carry: Option<SolvedHeroMode>,
    solve: impl Fn(BoundaryIncident, BoundaryCrystal) -> Result<BoundaryChannels, BoundaryFailure>,
) -> Evaluation {
    let ctx = bctx.ctx;
    let crystal_at = |k: usize| {
        bctx.cache.biaxial_ch[k].map_or_else(
            || BoundaryCrystal::uniaxial(bctx.cache.n_o_ch[k], bctx.cache.n_e_ch[k], ctx.c_axis),
            BoundaryCrystal::biaxial,
        )
    };
    let hero_crystal = crystal_at(ctx.hero_idx);
    let solved: [(BoundaryChannels, SolveOutcome); NUM_CHANNELS] = std::array::from_fn(|k| {
        let crystal = crystal_at(k);
        let same_crystal = crystal.indices.to_array().map(f32::to_bits)
            == hero_crystal.indices.to_array().map(f32::to_bits);
        let carried_e = if same_crystal {
            carry.and_then(|m| {
                m.state_for(ray.k_hat, mode.is_extraordinary)
                    .map(|s| s.e_hat)
            })
        } else {
            None
        };
        let solved = solve(
            BoundaryIncident {
                direction: ray.k_hat,
                normal: ray.normal,
                s_axis: mode.current_plane_normal,
                inside: mode.inside_gem,
                second_mode: mode.is_extraordinary,
                carried_e,
            },
            crystal,
        );
        match solved {
            Ok(channels) => (channels, SolveOutcome::Solved),
            Err(failure) => {
                let none = BoundaryChannels {
                    channels: [None; 3],
                };
                if matches!(failure, BoundaryFailure::FieldSolve) {
                    tracing::warn!(
                        hero = k == ctx.hero_idx,
                        wavelength_nm = ctx.lambdas[k],
                        wave_normal = ?ray.k_hat,
                        facet_normal = ?ray.normal,
                        "crystal boundary field solve failed"
                    );
                    (none, SolveOutcome::FieldSolveFailed)
                } else {
                    (none, SolveOutcome::NonFiniteIncident)
                }
            }
        }
    });
    Evaluation {
        responses: solved.map(|(r, _)| r),
        outcomes: solved.map(|(_, o)| o),
    }
}

fn collect_air(
    bctx: &BounceContext<'_, '_>,
    mode: PathModeState,
    state: &BounceState<'_>,
    exit_event: &ExitEvent<'_, '_>,
    collect: &mut ExitCollect<'_>,
    responses: &[BoundaryChannels; NUM_CHANNELS],
) {
    let hero = bctx.ctx.hero_idx;
    let stokes = std::array::from_fn(|k| {
        responses[k].channels[0].map_or(StokesVector::unpolarized(0.0), |channel| {
            channel.stokes(state.stokes[k])
        })
    });
    if mode.inside_gem {
        deposit_exit_leaves(
            exit_event,
            collect,
            &ExitLeaves {
                lambdas: &bctx.ctx.lambdas,
                dirs: &responses.map(|response| response.channels[0].map(|channel| channel.s)),
                intensities: &stokes.map(|s| s.intensity()),
                path_pdf: state.path_pdf,
                hero,
                // Every prefix-compatible technique can collect these exit directions,
                // including techniques whose own wavelength is totally reflected.
                producers: u8::MAX,
            },
        );
    } else if let Some(air) = responses[hero].channels[0] {
        deposit_entry_leaf(
            exit_event,
            collect,
            &EntryLeaf {
                dir: air.s,
                lambdas: &bctx.ctx.lambdas,
                stokes: &stokes,
                path_pdf: state.path_pdf,
                hero,
            },
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Topology {
    Coherent,
    First,
    Second,
}

const fn topology(channel: BoundaryChannel) -> Topology {
    match channel.field {
        None => Topology::Coherent,
        Some((_, false, _)) => Topology::First,
        Some((_, true, _)) => Topology::Second,
    }
}

fn narrow_topology(compat: &mut [u8; NUM_CHANNELS], tags: [Option<Topology>; NUM_CHANNELS]) {
    for a in 0..NUM_CHANNELS {
        let Some(tag) = tags[a] else { continue };
        for (b, other) in tags.iter().enumerate().skip(a + 1) {
            if other.is_some_and(|other| other != tag) {
                compat[a] &= !(1 << b);
                compat[b] &= !(1 << a);
            }
        }
    }
}

struct Selected<'a, 'm, 'b> {
    bctx: &'a BounceContext<'m, 'b>,
    channels: [Option<BoundaryChannel>; NUM_CHANNELS],
    probabilities: [f32; NUM_CHANNELS],
    chosen: usize,
    air_exit: bool,
}

impl Selected<'_, '_, '_> {
    fn match_channel(
        &self,
        k: usize,
        target: BoundaryChannel,
        direction_match: DirectionMatch,
    ) -> bool {
        let hero = self.bctx.ctx.hero_idx;
        let material = self.bctx.ctx.material;
        let cache = self.bctx.cache;
        let Some(channel) = self.channels[k] else {
            return false;
        };
        let indices = |i| [cache.n_o_ch[i], cache.n_e_ch[i], 1.0];
        let exact = ExactExtra {
            material,
            lambdas: (self.bctx.ctx.lambdas[k], self.bctx.ctx.lambdas[hero]),
            uniaxial_e: false,
            biaxial: self.bctx.geo.is_biaxial,
        };
        topology(channel) == topology(target)
            && direction_matches(
                direction_match,
                channel.k,
                target.k,
                k == hero,
                indices(k),
                indices(hero),
                exact,
            )
            && direction_matches(
                direction_match,
                channel.s,
                target.s,
                k == hero,
                indices(k),
                indices(hero),
                exact,
            )
    }

    fn apply(
        self,
        target: BoundaryChannel,
        state: &mut BounceState<'_>,
        event: &mut ExitEvent<'_, '_>,
    ) {
        let hero = self.bctx.ctx.hero_idx;
        let p_hero = self.probabilities[hero];
        let matches =
            std::array::from_fn(|k| self.match_channel(k, target, event.exit.direction_match));
        for (k, matched) in matches.into_iter().enumerate() {
            state.path_pdf[k] *= self.probabilities[k];
            let incoming = state.stokes[k];
            state.stokes[k] = StokesVector::unpolarized(0.0);
            let Some(channel) = self.channels[k] else {
                continue;
            };
            let output = channel.stokes(incoming).scale(p_hero.recip());
            if matched {
                state.stokes[k] = output;
            } else if !event.exit.enabled {
                state.path_pdf[k] = 0.0;
            } else if self.air_exit {
                if exit_leaves_via_floor(
                    event.exit.environment.tray_mirror(),
                    event.hit_point,
                    target.s,
                    channel.s,
                ) {
                    state.path_pdf[k] = 0.0;
                } else {
                    try_split_exit_channel(
                        event.exit,
                        event.hit_point,
                        k,
                        self.bctx.ctx.lambdas[k],
                        channel.s,
                        output.intensity(),
                    );
                }
            }
        }
        if event.exit.enabled && self.chosen != 0 {
            let rule = event.exit.direction_match;
            narrow_topology(
                &mut event.exit.compat,
                self.channels.map(|c| c.map(topology)),
            );
            narrow_compat(
                &mut event.exit.compat,
                &self.channels.map(|c| c.map(|c| c.k)),
                hero,
                matches,
                rule,
            );
            narrow_compat(
                &mut event.exit.compat,
                &self.channels.map(|c| c.map(|c| c.s)),
                hero,
                matches,
                rule,
            );
        }
    }
}

pub(super) fn apply_crystal_bounce(
    bctx: &BounceContext<'_, '_>,
    ray: BounceRay,
    mode: PathModeState,
    rng: RngDraw,
    state: &mut BounceState<'_>,
    event: &mut ExitEvent<'_, '_>,
    collect: Option<&mut ExitCollect<'_>>,
) -> FresnelBounceResult {
    #[cfg(any(test, feature = "field-solve-injection"))]
    if let Some(channel) = INJECTED_FAILURE.with(std::cell::Cell::get) {
        let calls = std::cell::Cell::new(0usize);
        let failing = |incident, crystal| {
            let call = calls.get();
            calls.set(call + 1);
            if call % NUM_CHANNELS == channel {
                Err(BoundaryFailure::FieldSolve)
            } else {
                solve_crystal_boundary_checked(incident, crystal)
            }
        };
        return apply_crystal_bounce_with(bctx, (ray, mode, rng), state, event, collect, failing);
    }
    apply_crystal_bounce_with(
        bctx,
        (ray, mode, rng),
        state,
        event,
        collect,
        solve_crystal_boundary_checked,
    )
}

/// [`apply_crystal_bounce`] with the boundary solver passed in (the production entry passes the
/// real one); a failed field solve of any channel is added to the path's `field_solve_failures`.
fn apply_crystal_bounce_with(
    bctx: &BounceContext<'_, '_>,
    (ray, mode, rng): (BounceRay, PathModeState, RngDraw),
    state: &mut BounceState<'_>,
    event: &mut ExitEvent<'_, '_>,
    collect: Option<&mut ExitCollect<'_>>,
    solve: impl Fn(BoundaryIncident, BoundaryCrystal) -> Result<BoundaryChannels, BoundaryFailure>,
) -> FresnelBounceResult {
    let collecting = collect.is_some();
    let evaluation = evaluate_with(bctx, ray, mode, *state.hero_mode, solve);
    // Carried with the path: the recorder reads it from the path's exit context.
    event
        .exit
        .field_solve_failures
        .merge(evaluation.field_solve_failures());
    let responses = evaluation.responses;
    if let Some(collect) = collect {
        collect_air(bctx, mode, state, event, collect, &responses);
    }
    let proposal = responses.map(|r| probabilities(&r, collecting, R_UNPOL_SELECT_MIN));
    let hero = bctx.ctx.hero_idx;
    let draw = unit_draw(rng.rng_seed, rng.bounce, FRESNEL_BRANCH_STREAM);
    let Some(chosen) = choose(proposal[hero], draw) else {
        // Collection deposited all available flux and has no crystal continuation.
        state.stokes.fill(StokesVector::unpolarized(0.0));
        *state.hero_mode = None;
        return (
            ray.k_hat,
            ray.k_hat,
            mode.inside_gem,
            Some(mode.is_extraordinary),
            None,
        );
    };
    let channels = responses.map(|r| r.channels[chosen]);
    let target = channels[hero].expect("positive proposal always has a propagating channel");
    let inside = chosen != 0;
    Selected {
        bctx,
        channels,
        probabilities: proposal.map(|p| p[chosen]),
        chosen,
        air_exit: mode.inside_gem && !inside,
    }
    .apply(target, state, event);
    *state.hero_mode = if bctx.geo.is_biaxial && inside {
        SolvedHeroMode::from_boundary(target.k, target)
    } else {
        None
    };
    let next_mode = inside.then_some(target.field.is_some_and(|(_, second, _)| second));
    (target.k, target.s, inside, next_mode, None)
}

#[cfg(test)]
mod failure_tests;

#[cfg(test)]
#[test]
fn crystal_nonhero_compatibility_requires_the_same_topology_and_normalizes() {
    use super::exit_split::leaf_mis_weight;
    use glam::Vec3;

    // Channel 0 is the chosen hero. Channels 1 and 2 have matching K and S,
    // but their two techniques disagree on whether their output retains two polarizations.
    let mut tags = [None; NUM_CHANNELS];
    tags[0] = Some(Topology::First);
    tags[1] = Some(Topology::Coherent);
    tags[2] = Some(Topology::First);
    let mut compat = [0b111; NUM_CHANNELS];
    let dirs = tags.map(|tag| tag.map(|_| Vec3::Z));
    narrow_compat(
        &mut compat,
        &dirs,
        0,
        [true; NUM_CHANNELS],
        DirectionMatch::default(),
    );
    assert_eq!(
        compat[1] & (1 << 2),
        1 << 2,
        "direction-only support includes the invalid peer"
    );
    narrow_topology(&mut compat, tags);
    assert_eq!(&compat[..3], &[0b101, 0b010, 0b101]);
    let mut pdf = [0.0; NUM_CHANNELS];
    pdf[..3].copy_from_slice(&[0.3, 0.6, 0.2]);
    for &family in &compat[..3] {
        let total: f32 = (0..3)
            .map(|hero| leaf_mis_weight(family, &pdf, hero, 0b111))
            .sum();
        assert!((total / NUM_CHANNELS as f32 - 1.0).abs() <= 2e-7);
    }
    assert_eq!(leaf_mis_weight(compat[1], &pdf, 2, 0b111).to_bits(), 0);
}
