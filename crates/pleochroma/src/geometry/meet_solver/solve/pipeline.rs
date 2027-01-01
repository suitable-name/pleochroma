//! The three-phase pipeline itself: [`SolveContext::run_pipeline`], its
//! [`Origin`] bookkeeping, the phase-2 per-block least-squares
//! [`block_estimate`], and the [`PipelineResult`] it produces.

use std::collections::BTreeMap;

use super::{
    super::{
        ConstructiveCause, ConstructiveConstraints, EPS_INCIDENT, LEVEL_TOL,
        MAX_CONSTRUCTIVE_SWEEPS, MeetConstraint, MeetTierInput, NamedFallback, SolveControl,
        SolveError, SolvePhase, SolveProgress, candidates::group_levels_in,
        phase1_cache::Phase1Cache,
    },
    context::{PICK_CAUSE_RANGE, SolveContext},
};

/// Minimum positive mast in the solver's power-of-two normalized frame.
pub(super) const MIN_NORMALIZED_MAST: f64 = 1e-9;

/// Maximum relative precision lost when converting into or out of the normalized frame.
pub(super) const SCALE_ROUND_TRIP_REL_TOL: f64 = 1e-12;

/// A block or sweep count for [`SolveProgress`], saturating on conversion.
fn progress_count(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The sweep bound of phase 1 for `tier_count` tiers: [`MAX_CONSTRUCTIVE_SWEEPS`], or
/// `2 * tier_count + 2` when that is larger. Each release of the named rule can cost
/// two sweeps (one without progress, one that lets a single tier settle), so the bound
/// leaves room for every tier to need its own release.
pub(super) fn constructive_sweep_cap(tier_count: usize) -> usize {
    MAX_CONSTRUCTIVE_SWEEPS.max(tier_count.saturating_mul(2).saturating_add(2))
}

// NOTE: no annihilation guard ("a pick must not erase another facet's corners"). It
// presumes the surrounding facets are already correct, so from a wrong intermediate
// configuration it would entrench the wrong values.

/// How a tier's current value was last established, for strategy/detail reporting.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    /// Untouched (still at the scale prior).
    Unset,
    /// Given directly as a [`MeetConstraint::ScaleReference`].
    Anchor,
    /// Constructive pass, named-reference incidence.
    ConstructiveNamed,
    /// Constructive pass, rank-1 prior.
    ConstructiveRank1,
    /// The point of a picked corner (`MeetTierInput::pick`).
    ConstructivePicked,
    /// Per-block estimate (phase 2), not yet snapped to a vertex.
    Estimated,
    /// Estimate subsequently snapped to a vertex level by the refinement sweeps.
    Refined,
}

/// Per-block least-squares fit of `mast ~ a*cos(theta) + b*sin(theta)` over the
/// already-settled tiers of one block, evaluated for a target tier. `theta` is
/// recovered per tier from its first instance normal. Falls back to a pure
/// `b*sin(theta)` fit when the two-coefficient fit is underdetermined.
pub(super) fn block_estimate(
    members: &[(f64, f64, f64)], // (cos_theta, sin_theta, mast) of settled same-block tiers
    cos_t: f64,
    sin_t: f64,
) -> Option<f64> {
    // 2x2 normal equations for [a, b].
    if members.len() >= 2 {
        let (mut cc, mut cs, mut ss, mut cm, mut sm) = (0.0_f64, 0.0, 0.0, 0.0, 0.0);
        for &(c, s, m) in members {
            cc = c.mul_add(c, cc);
            cs = c.mul_add(s, cs);
            ss = s.mul_add(s, ss);
            cm = c.mul_add(m, cm);
            sm = s.mul_add(m, sm);
        }
        // Determinant of [[cc, cs], [cs, ss]] -- `cs * cs` is deliberate.
        let det = cs.mul_add(-cs, cc * ss);
        if det.abs() > 1e-9 {
            let a = sm.mul_add(-cs, cm * ss) / det;
            let b = cm.mul_add(-cs, sm * cc) / det;
            let est = a.mul_add(cos_t, b * sin_t);
            if est.is_finite() && est > 1e-6 {
                return Some(est);
            }
        }
    }
    // b-only fit through the origin of the cos axis.
    let usable: Vec<&(f64, f64, f64)> = members.iter().filter(|(_, s, _)| *s > 0.1).collect();
    if !usable.is_empty() {
        let b = usable.iter().map(|(_, s, m)| m / s).sum::<f64>() / usable.len() as f64;
        let est = b * sin_t;
        if est.is_finite() && est > 1e-6 {
            return Some(est);
        }
    }
    None
}

/// Everything one full pipeline run (phases 1-3) produces, before it is mapped to
/// per-tier [`super::super::SolvedTier`]s.
pub(in crate::geometry::meet_solver) struct PipelineResult {
    pub(in crate::geometry::meet_solver) mast: Vec<f64>,
    pub(super) origin: Vec<Origin>,
    /// Per tier: `(level index, level count)` of the final pick. Phase 3 overwrites it on
    /// every sweep with an index into its own list (the candidates of the full arrangement,
    /// filtered by instance support), so it is not an index the phase-1 override can use.
    pub(in crate::geometry::meet_solver) last_pick: Vec<Option<(usize, usize)>>,
    /// Per tier: `(level index, level count)` of the phase-1 pick, `None` for a tier phase 1
    /// did not settle from its levels (anchors, picked corners, estimated tiers). It indexes
    /// the list the phase-1 override indexes, so the repair search builds its moves from it.
    pub(in crate::geometry::meet_solver) phase1_pick: Vec<Option<(usize, usize)>>,
    pub(super) named_cause: Vec<Option<NamedFallback>>,
    pub(super) constructive: Vec<ConstructiveConstraints>,
    pub(super) anchors: Vec<Option<f64>>,
    pub(super) invalid_anchor_scale: bool,
    /// Per tier with a pick the run could not use: why (starts from the context's
    /// resolution causes, and adds the corners whose mast is out of range).
    pub(super) pick_cause: Vec<Option<&'static str>>,
    pub(super) refine_sweeps: usize,
    pub(super) converged: bool,
}

/// The working state of one pipeline run, shared by its phases: the result being built,
/// phase 1's settled flags and incremental candidate cache, and the buffers the tier loops
/// of phases 1 and 3 refill on every visit instead of allocating them anew (on a deep
/// design each was a block of about half a megabyte per tier and sweep; the values and
/// their order are those of a fresh vector, so no result changes).
struct Run {
    res: PipelineResult,
    settled: Vec<bool>,
    /// Set by a constructive pass that settles no tier. The first named or picked tier that
    /// had to wait for its references and then settles from geometry alone clears it again,
    /// so one release lets exactly one waiting tier settle. A pass without progress while
    /// it is set ends phase 1.
    named_release: bool,
    vals: Vec<f64>,
    positive: Vec<f64>,
    refs_settled: Vec<usize>,
    /// Indices into the phase-1 cache's `candidates` of the feasible candidates (`violated` is
    /// `None`).
    /// A vector of references cannot persist, because `add_tier` borrows the cache mutably.
    feasible_idx: Vec<usize>,
}

impl SolveContext<'_> {
    /// The mast that puts tier `i` through the point of its picked planes at the current
    /// `mast` values: `max_j normals[i][j] . v`, where `v` is the point the three picked
    /// planes meet in. The maximum over the tier's instances is the only mast at which the
    /// corner survives the tier's own facets: with a smaller one, one of its facets would
    /// cut the corner off before another reaches it.
    ///
    /// `None` when the tier has no usable pick, or the value is not finite, not above
    /// the normalized positive-mast floor or above the domination limit.
    fn picked_mast(&self, i: usize, mast: &[f64]) -> Option<f64> {
        let [(ta, ja), (tb, jb), (tc, jc)] = self.picks[i]?;
        let (na, nb, nc) = (
            self.normals[ta][ja],
            self.normals[tb][jb],
            self.normals[tc][jc],
        );
        let bc = nb.cross(nc);
        let det = na.dot(bc);
        // Cramer's rule for `n_k . v = mast[t_k]`.
        let v = (bc * mast[ta] + nc.cross(na) * mast[tb] + na.cross(nb) * mast[tc]) / det;
        let value = self.normals[i]
            .iter()
            .map(|n| n.dot(v))
            .fold(f64::NEG_INFINITY, f64::max);
        (value.is_finite() && value > MIN_NORMALIZED_MAST && value <= self.domination_limit)
            .then_some(value)
    }

    // Phase 1 walks tiers in strict file order (Gauss-Seidel). `.asc` order is normally
    // the cutting order, and each tier's meet points lie on the arrangement of the tiers
    // before it. A free-running order was rejected: it gave a worse per-design success rate.
    //
    // `overrides` (tier index -> vertex-level index) forces phase-1 picks, bypassing the
    // named rule and the rank-1 prior. Phase 3 then refines an overridden tier by nearest
    // level only. Empty overrides give the plain solve.
    // The knob the repair search of
    // [`solve_meet_points_verified`](super::super::solve_meet_points_verified) turns.
    // `anchor_values` (anchor tier index -> mast) replaces a `ScaleReference` value without
    // changing the tier list. Empty maps give the plain solve.
    //
    // `control` is checked once per constructive sweep, once per unsettled tier, inside
    // phase 1's `add_tier` (per new plane), once per refinement sweep, once per tier of a
    // refinement sweep, and inside phase 3's candidate enumeration. An unused control
    // never cancels, so the result is the infallible one.
    pub(in crate::geometry::meet_solver) fn run_pipeline(
        &self,
        overrides: &BTreeMap<usize, usize>,
        anchor_values: &BTreeMap<usize, f64>,
        control: &SolveControl<'_>,
    ) -> Result<PipelineResult, SolveError> {
        let mut run = self.start_run(anchor_values);
        self.constructive_phase(&mut run, overrides, control)?;
        run.feasible_idx = Vec::new();
        run.vals = Vec::new();
        run.positive = Vec::new();
        run.refs_settled = Vec::new();
        #[cfg(test)]
        {
            use super::super::work_probe::{ArenaBytes, constructive_arena, constructive_scratch};
            constructive_scratch(ArenaBytes::default());
            constructive_arena(ArenaBytes::default());
        }
        self.estimate_phase(&mut run, control)?;
        self.refine_phase(&mut run, overrides, control)?;
        Ok(run.res)
    }

    /// The state a run starts from: anchor masts normalised, every other tier at the scale
    /// prior, nothing settled but the anchors.
    fn start_run(&self, anchor_values: &BTreeMap<usize, f64>) -> Run {
        let tiers: &[MeetTierInput] = self.tiers;
        let n = tiers.len();
        // Every anchor mast (a real `ScaleReference` value or a
        // repair-search `anchor_values` override, both in the design's real
        // absolute units) is normalised into the same order-1 neighbourhood
        // `EPS_FEAS`/`EPS_INCIDENT`/`LEVEL_TOL`/`BLANK_HALF_EXTENT` assume,
        // before any candidate-vertex geometry runs; `to_solved` undoes this
        // by multiplying back by `scale_norm` once the pipeline is done (see
        // `SolveContext::scale_norm`'s doc comment). `scale_norm == 1.0`
        // whenever the design's own scale already rounds to `2^0`, and
        // dividing/multiplying by exactly `1.0` is a bit-exact no-op.
        let scale_norm = self.scale_norm;
        let scale_prior = self.scale_prior / scale_norm;
        let anchors: Vec<Option<f64>> = tiers
            .iter()
            .enumerate()
            .map(|(i, t)| match &t.constraint {
                MeetConstraint::ScaleReference(v) => {
                    Some(anchor_values.get(&i).copied().unwrap_or_else(|| v.abs()))
                }
                _ => None,
            })
            .collect();
        let mast: Vec<f64> = anchors
            .iter()
            .map(|anchor| anchor.map_or(scale_prior, |value| value / scale_norm))
            .collect();
        let invalid_anchor_scale = anchors.iter().zip(&mast).any(|(&anchor, &normalized)| {
            anchor.filter(|&value| value != 0.0).is_some_and(|value| {
                let round_trip_ratio = normalized * scale_norm / value;
                !round_trip_ratio.is_finite()
                    || (round_trip_ratio - 1.0).abs() > SCALE_ROUND_TRIP_REL_TOL
            })
        });
        let origin: Vec<Origin> = self
            .is_anchor
            .iter()
            .map(|&a| if a { Origin::Anchor } else { Origin::Unset })
            .collect();
        Run {
            res: PipelineResult {
                mast,
                origin,
                last_pick: vec![None; n],
                phase1_pick: vec![None; n],
                // Why a tier with resolved named refs nevertheless settled on the rank-1
                // prior in phase 1, for the report's detail string.
                named_cause: vec![None; n],
                constructive: self
                    .is_anchor
                    .iter()
                    .map(|&anchor| ConstructiveConstraints {
                        cause: if anchor {
                            ConstructiveCause::Anchor
                        } else {
                            ConstructiveCause::Unsettled
                        },
                        ..ConstructiveConstraints::default()
                    })
                    .collect(),
                anchors,
                invalid_anchor_scale,
                // Why a tier's pick was not used, for the report.
                pick_cause: self.pick_cause.clone(),
                refine_sweeps: 0,
                converged: false,
            },
            settled: self.is_anchor.clone(),
            named_release: false,
            vals: Vec::new(),
            positive: Vec::new(),
            refs_settled: Vec::new(),
            feasible_idx: Vec::new(),
        }
    }

    /// Phase 1: the constructive pass. Sweeps the tiers in file order until all are settled
    /// or a second sweep makes no progress.
    fn constructive_phase(
        &self,
        run: &mut Run,
        overrides: &BTreeMap<usize, usize>,
        control: &SolveControl<'_>,
    ) -> Result<(), SolveError> {
        let n = self.tiers.len();
        // Incremental candidate-vertex cache for phase 1 only (see `Phase1Cache`'s doc
        // comment), owned by this phase and handed to every tier visit; seeded with whatever
        // tiers start out settled (anchors), and only when a tier is left to settle.
        let mut cache = Phase1Cache::new();
        if run.settled.iter().any(|&settled| !settled) {
            for j in 0..n {
                if run.settled[j] {
                    cache.add_tier(j, &self.normals[j], run.res.mast[j], control)?;
                }
            }
        }
        let mut last_constructive_sweep = 1u32;
        let sweep_cap = constructive_sweep_cap(n);
        for pass_idx in 0..sweep_cap {
            if control.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            last_constructive_sweep = progress_count(pass_idx + 1);
            control.report(SolveProgress {
                phase: SolvePhase::Constructive,
                sweep: last_constructive_sweep,
                max_sweeps: progress_count(sweep_cap),
                blocks_done: progress_count(run.settled.iter().filter(|&&s| s).count()),
                blocks_total: progress_count(n),
            });
            let mut progress = false;
            for i in 0..n {
                if run.settled[i] {
                    continue;
                }
                // Also checked per unsettled tier: one pass's filtering over all of them
                // can be long enough to matter for cancel latency.
                if control.is_cancelled() {
                    return Err(SolveError::Cancelled);
                }
                progress |= self.constructive_tier(i, run, &mut cache, overrides, control)?;
            }
            if !progress {
                if run.named_release {
                    break;
                }
                run.named_release = true;
            } else if run.settled.iter().all(|&s| s) {
                break;
            }
        }
        for (i, &settled) in run.settled.iter().enumerate() {
            if !settled {
                run.res.constructive[i].available_named.extend(
                    self.resolved_named[i]
                        .iter()
                        .copied()
                        .filter(|&tier| run.settled[tier]),
                );
            }
        }
        // Final constructive-phase report: the loop above can `break` as soon
        // as every tier settles, mid-pass, without another iteration's
        // pre-pass report ever reflecting that -- so report the actual final
        // settled count once more here (a no-op duplicate of the last
        // in-loop report when the loop instead ran out its full sweep cap
        // without settling everything).
        control.report(SolveProgress {
            phase: SolvePhase::Constructive,
            sweep: last_constructive_sweep,
            max_sweeps: progress_count(sweep_cap),
            blocks_done: progress_count(run.settled.iter().filter(|&&s| s).count()),
            blocks_total: progress_count(n),
        });
        Ok(())
    }

    /// One unsettled tier of a constructive sweep. `Ok(true)` when the tier settled.
    fn constructive_tier(
        &self,
        i: usize,
        run: &mut Run,
        cache: &mut Phase1Cache,
        overrides: &BTreeMap<usize, usize>,
        control: &SolveControl<'_>,
    ) -> Result<bool, SolveError> {
        let refs = &self.resolved_named[i];
        run.refs_settled.clear();
        run.refs_settled
            .extend(refs.iter().copied().filter(|&t| run.settled[t]));
        // A named tier waits for its references to settle (they usually
        // do, on a later pass); after a pass with no progress,
        // `named_release` lets one waiting tier settle from geometry alone, and that tier
        // clears the flag.
        // A picked tier also waits for the three tiers of its corner.
        let pick_settled = self.picks[i].map(|p| p.iter().all(|&(t, _)| run.settled[t]));
        let waited = (!refs.is_empty() && run.refs_settled.len() < refs.len())
            || pick_settled == Some(false);
        if waited && !run.named_release {
            return Ok(false);
        }
        let settled_now =
            self.constructive_settle(i, pick_settled, run, cache, overrides, control)?;
        if settled_now {
            if waited {
                run.named_release = false;
            }
            self.record_constructive(i, run, waited, overrides.contains_key(&i));
        }
        Ok(settled_now)
    }

    fn record_constructive(&self, i: usize, run: &mut Run, released: bool, overridden: bool) {
        let cause = match run.res.origin[i] {
            Origin::ConstructiveNamed => ConstructiveCause::NamedLevel,
            Origin::ConstructivePicked => ConstructiveCause::PickedCorner,
            _ if overridden => ConstructiveCause::RepairOverride,
            _ => ConstructiveCause::RankOne,
        };
        let available_named = run.refs_settled.clone();
        let enforced_named = if cause == ConstructiveCause::NamedLevel {
            available_named.clone()
        } else {
            Vec::new()
        };
        let picked_planes = self.picks[i].filter(|_| cause == ConstructiveCause::PickedCorner);
        run.res.constructive[i] = ConstructiveConstraints {
            cause,
            released,
            available_named,
            enforced_named,
            picked_planes,
        };
    }

    /// The settling step of [`Self::constructive_tier`]: the picked corner when its tiers
    /// are settled, else the level rule. `Ok(true)` when the tier settled.
    fn constructive_settle(
        &self,
        i: usize,
        pick_settled: Option<bool>,
        run: &mut Run,
        cache: &mut Phase1Cache,
        overrides: &BTreeMap<usize, usize>,
        control: &SolveControl<'_>,
    ) -> Result<bool, SolveError> {
        // Picked corner: the tier's mast follows from the point its picked planes
        // meet in, whatever the shallowest-level rule would choose. It takes no
        // vertex-level pick, so the repair search leaves it alone.
        if pick_settled == Some(true) {
            if let Some(value) = self.picked_mast(i, &run.res.mast) {
                run.res.mast[i] = value;
                run.res.origin[i] = Origin::ConstructivePicked;
                run.res.last_pick[i] = None;
                run.settled[i] = true;
                cache.add_tier(i, &self.normals[i], run.res.mast[i], control)?;
                return Ok(true);
            }
            run.res.pick_cause[i] = Some(PICK_CAUSE_RANGE);
        }
        self.constructive_level_pick(i, run, cache, overrides, control)
    }

    /// Phase 1's level rule for tier `i`: the named rule, the override or the rank-1 prior
    /// picks a level of the feasible candidates of the tiers settled so far.
    fn constructive_level_pick(
        &self,
        i: usize,
        run: &mut Run,
        cache: &mut Phase1Cache,
        overrides: &BTreeMap<usize, usize>,
        control: &SolveControl<'_>,
    ) -> Result<bool, SolveError> {
        let normals = &self.normals;
        let refs = &self.resolved_named[i];
        let Run {
            res,
            settled,
            vals,
            positive,
            refs_settled,
            feasible_idx,
            ..
        } = run;
        // `cache` mirrors a fresh enumeration of blanks + every settled tier's planes,
        // kept incrementally (see its doc comment).
        let n0 = normals[i][0];
        feasible_idx.clear();
        feasible_idx.extend(
            cache
                .candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| c.violated.is_none())
                .map(|(k, _)| k),
        );
        vals.clear();
        vals.extend(feasible_idx.iter().map(|&k| n0.dot(cache.candidates[k].v)));
        positive.clear();
        positive.extend(vals.iter().copied().filter(|v| *v > MIN_NORMALIZED_MAST));
        let levels = group_levels_in(positive);
        #[cfg(test)]
        {
            use super::super::work_probe::{ArenaBytes, constructive_scratch};
            constructive_scratch(
                ArenaBytes::vec(feasible_idx)
                    + ArenaBytes::vec(vals)
                    + ArenaBytes::vec(positive)
                    + ArenaBytes::vec(refs_settled),
            );
        }
        if levels.is_empty() {
            return Ok(false);
        }

        // Named rule: shallowest level with a candidate incident to every settled
        // reference. All-or-nothing on purpose: a partial match is weak evidence that
        // the constraint does not hold there, and a best-partial variant performs worse.
        // Stores the *index* into `levels`, so `last_pick` needs no value re-search.
        let mut choice: Option<(usize, Origin)> = None;
        if let Some(&forced) = overrides.get(&i) {
            // Repair-search override: force this tier's pick to the given
            // level, bypassing both the named rule and the rank-1 prior.
            choice = Some((forced.min(levels.len() - 1), Origin::ConstructiveRank1));
        } else if !refs_settled.is_empty() {
            let found = levels.iter().position(|&head| {
                feasible_idx.iter().zip(vals.iter()).any(|(&k, &val)| {
                    let c = &cache.candidates[k];
                    (val - head).abs() <= LEVEL_TOL
                        && refs_settled.iter().all(|&t| {
                            normals[t]
                                .iter()
                                .any(|&nr| (nr.dot(c.v) - res.mast[t]).abs() < EPS_INCIDENT)
                        })
                })
            });
            if let Some(idx) = found {
                choice = Some((idx, Origin::ConstructiveNamed));
            }
            // No rescue when no level is incident to all refs: weakening the
            // acceptance test admits self-consistent wrong corners.
        }
        let (li, orig) =
            choice.unwrap_or_else(|| (usize::from(levels.len() >= 2), Origin::ConstructiveRank1));
        let value = levels[li];
        if !(value.is_finite() && value > 1e-9 && value <= self.domination_limit) {
            return Ok(false);
        }
        if !refs.is_empty()
            && !overrides.contains_key(&i)
            && (orig == Origin::ConstructiveRank1 || refs_settled.len() < refs.len())
        {
            res.named_cause[i] = Some(if refs_settled.len() < refs.len() {
                NamedFallback::RefsNotSettled
            } else {
                NamedFallback::NoIncidentLevel
            });
        }
        res.mast[i] = value;
        res.origin[i] = orig;
        res.last_pick[i] = Some((li, levels.len()));
        res.phase1_pick[i] = Some((li, levels.len()));
        settled[i] = true;
        cache.add_tier(i, &normals[i], res.mast[i], control)?;
        Ok(true)
    }

    /// Phase 2: per-block estimates for everything still unsettled.
    fn estimate_phase(&self, run: &mut Run, control: &SolveControl<'_>) -> Result<(), SolveError> {
        let n = self.tiers.len();
        let normals = &self.normals;
        if control.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        control.report(SolveProgress {
            phase: SolvePhase::LeastSquares,
            sweep: 1,
            max_sweeps: 1,
            blocks_done: 0,
            blocks_total: progress_count(n),
        });
        for i in 0..n {
            if run.settled[i] {
                continue;
            }
            let members: Vec<(f64, f64, f64)> = (0..n)
                .filter(|&j| run.settled[j] && self.blocks[j] == self.blocks[i])
                .map(|j| {
                    let y = normals[j][0].y.abs();
                    (y, y.mul_add(-y, 1.0).max(0.0).sqrt(), run.res.mast[j])
                })
                .collect();
            let y = normals[i][0].y.abs();
            if let Some(estimate) = block_estimate(&members, y, y.mul_add(-y, 1.0).max(0.0).sqrt())
            {
                run.res.mast[i] = estimate;
                run.res.origin[i] = Origin::Estimated;
            }
        }
        Ok(())
    }
}

mod refinement;

#[cfg(test)]
mod estimate_tests;
#[cfg(test)]
mod level_pick_tests;
#[cfg(test)]
mod picked_tests;
#[cfg(test)]
mod reuse_tests;
#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod work_tests;
