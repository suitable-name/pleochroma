//! Iterative refinement over the current plane arrangement.

use std::collections::BTreeMap;

use super::{
    EPS_INCIDENT, LEVEL_TOL, MIN_NORMALIZED_MAST, Origin, PICK_CAUSE_RANGE, Run, SolveContext,
    SolveControl, SolveError, SolvePhase, SolveProgress, progress_count,
};
use crate::geometry::meet_solver::{
    MAX_REFINE_SWEEPS,
    candidates::{
        CandidateVertex, SolvePlane, blank_planes, enumerate_candidate_vertices_cancellable,
        filter_levels_by_instance_support, group_levels_in,
    },
};

impl SolveContext<'_> {
    pub(super) fn refine_phase(
        &self,
        run: &mut Run,
        overrides: &BTreeMap<usize, usize>,
        control: &SolveControl<'_>,
    ) -> Result<(), SolveError> {
        let n = self.tiers.len();
        for sweep_idx in 0..MAX_REFINE_SWEEPS {
            if control.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            control.report(SolveProgress {
                phase: SolvePhase::Refine,
                sweep: progress_count(sweep_idx + 1),
                max_sweeps: progress_count(MAX_REFINE_SWEEPS),
                blocks_done: 0,
                blocks_total: progress_count(n),
            });
            run.res.refine_sweeps += 1;
            let converged = self.refine_sweep(run, overrides, control)?;
            control.report(SolveProgress {
                phase: SolvePhase::Refine,
                sweep: progress_count(sweep_idx + 1),
                max_sweeps: progress_count(MAX_REFINE_SWEEPS),
                blocks_done: progress_count(n),
                blocks_total: progress_count(n),
            });
            if converged {
                run.res.converged = true;
                break;
            }
        }
        Ok(())
    }

    /// One refinement sweep: re-enumerates the arrangement at the current masts, moves
    /// every tier to a level, and replaces the masts. `Ok(true)` when no mast moved.
    pub(super) fn refine_sweep(
        &self,
        run: &mut Run,
        overrides: &BTreeMap<usize, usize>,
        control: &SolveControl<'_>,
    ) -> Result<bool, SolveError> {
        if self.is_anchor.iter().all(|&anchor| anchor) {
            return Ok(true);
        }
        self.refine_arrangement(run, overrides, control)
    }

    pub(super) fn refine_arrangement(
        &self,
        run: &mut Run,
        overrides: &BTreeMap<usize, usize>,
        control: &SolveControl<'_>,
    ) -> Result<bool, SolveError> {
        // Re-enumerated from scratch each sweep; caching does not pay (see `candidates`).
        let planes = self.sweep_planes(&run.res.mast);
        // The dominant cost. The enumeration polls `control` per outer and middle
        // plane, so a cancel lands before the whole `O(P^3)` scan finishes.
        let Some(cands) = enumerate_candidate_vertices_cancellable(&planes, 6, Some(control))
        else {
            return Err(SolveError::Cancelled);
        };
        let mut new_mast = run.res.mast.clone();
        let mut usable = Self::usable_buffer(&cands);
        self.refine_all_tiers(&cands, run, &mut new_mast, &mut usable, overrides, control)?;
        #[cfg(test)]
        {
            use crate::geometry::meet_solver::work_probe::{ArenaBytes, rebuild_arena};
            rebuild_arena(
                ArenaBytes::vec(&planes)
                    + ArenaBytes::vec(&cands)
                    + ArenaBytes::vec(&usable)
                    + ArenaBytes::vec(&new_mast)
                    + ArenaBytes::vec(&run.vals)
                    + ArenaBytes::vec(&run.positive),
            );
        }

        // NaN-propagating fold: a plain `f64::max` would drop a NaN mast and could
        // declare false convergence. A NaN here makes the `< 1e-12` test below false.
        let max_rel_change = run
            .res
            .mast
            .iter()
            .zip(&new_mast)
            .map(|(&old, &new)| (new - old).abs() / old.abs().max(MIN_NORMALIZED_MAST))
            .fold(0.0_f64, |acc, x| {
                if acc.is_nan() || x.is_nan() {
                    f64::NAN
                } else {
                    acc.max(x)
                }
            });
        run.res.mast = new_mast;
        Ok(max_rel_change < 1e-12)
    }

    /// The planes of the full arrangement at `mast`: the six blank planes, then every tier
    /// instance at its mast.
    pub(in crate::geometry::meet_solver::solve) fn sweep_planes(
        &self,
        mast: &[f64],
    ) -> Vec<SolvePlane> {
        let mut planes = blank_planes();
        for (i, ns) in self.normals.iter().enumerate() {
            for &nv in ns {
                planes.push(SolvePlane {
                    n: nv,
                    m: mast[i],
                    owner: i,
                });
            }
        }
        planes
    }

    /// The buffer of the candidates usable for one tier, sized once per sweep for every
    /// candidate: on large designs nearly every one is usable for a tier (~10^5 entries). It
    /// borrows `cands`, so it lives one sweep.
    pub(super) fn usable_buffer(cands: &[CandidateVertex]) -> Vec<&CandidateVertex> {
        Vec::with_capacity(cands.len())
    }

    /// The tier loop of a refinement sweep: every non-anchor tier moves to its level, written
    /// to `new_mast`. `usable`, `run.vals` and `run.positive` are refilled for each tier, not
    /// allocated again.
    pub(super) fn refine_all_tiers<'c>(
        &self,
        cands: &'c [CandidateVertex],
        run: &mut Run,
        new_mast: &mut [f64],
        usable: &mut Vec<&'c CandidateVertex>,
        overrides: &BTreeMap<usize, usize>,
        control: &SolveControl<'_>,
    ) -> Result<(), SolveError> {
        for i in 0..self.tiers.len() {
            // One tier's selection is `O(candidates)`; polling per tier keeps the
            // longest uninterrupted unit of phase 3 to that.
            if control.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            if self.is_anchor[i] {
                continue;
            }
            self.refine_tier(i, cands, run, new_mast, usable, overrides);
        }
        Ok(())
    }

    /// Phase 3 for one non-anchor tier: its picked corner, or the level of the full
    /// arrangement's candidates (filtered by instance support) it settles on, written to
    /// `new_mast[i]`.
    pub(super) fn refine_tier<'c>(
        &self,
        i: usize,
        cands: &'c [CandidateVertex],
        run: &mut Run,
        new_mast: &mut [f64],
        usable: &mut Vec<&'c CandidateVertex>,
        overrides: &BTreeMap<usize, usize>,
    ) {
        let normals = &self.normals;
        let Run {
            res,
            vals,
            positive,
            ..
        } = run;
        // A picked corner is recomputed from the current masts, so the tier follows
        // its facets between sweeps. A corner without a usable mast leaves the tier
        // to the rules below.
        if self.picks[i].is_some() {
            if let Some(value) = self.picked_mast(i, &res.mast) {
                new_mast[i] = value;
                res.origin[i] = Origin::ConstructivePicked;
                res.last_pick[i] = None;
                res.pick_cause[i] = None;
                return;
            }
            res.pick_cause[i] = Some(PICK_CAUSE_RANGE);
            if res.origin[i] == Origin::ConstructivePicked {
                res.origin[i] = Origin::Refined;
            }
        }
        usable.clear();
        usable.extend(
            cands.iter().filter(|c| {
                !c.owners.contains(&i) && (c.violated.is_none() || c.violated == Some(i))
            }),
        );
        if usable.is_empty() {
            return;
        }
        let n0 = normals[i][0];
        vals.clear();
        vals.extend(usable.iter().map(|c| n0.dot(c.v)));
        positive.clear();
        positive.extend(vals.iter().copied().filter(|v| *v > MIN_NORMALIZED_MAST));
        let levels = group_levels_in(positive);
        let levels = filter_levels_by_instance_support(levels, &normals[i], usable);
        if levels.is_empty() {
            return;
        }

        // Prefer the shallowest level incident to every resolved named reference, as in
        // phase 1. Otherwise take the level nearest the current value.
        let refs = &self.resolved_named[i];
        let mast = &res.mast;
        // Index into `levels`, not the value -- see phase 1's named rule
        // comment for why.
        let nearest_of = || -> Option<usize> {
            levels
                .iter()
                .enumerate()
                .min_by(|&(_, a), &(_, b)| {
                    (a - mast[i])
                        .abs()
                        .partial_cmp(&(b - mast[i]).abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(idx, _)| idx)
        };
        // All-or-nothing, as in phase 1. An overridden tier refines by nearest level
        // only, so the sweeps polish the forced pick instead of moving it back.
        let named_pool: Vec<usize> = if refs.is_empty() || overrides.contains_key(&i) {
            Vec::new()
        } else {
            levels
                .iter()
                .enumerate()
                .filter(|&(_, &head)| {
                    usable.iter().zip(vals.iter()).any(|(c, &val)| {
                        (val - head).abs() <= LEVEL_TOL
                            && refs.iter().all(|&t| {
                                normals[t]
                                    .iter()
                                    .any(|&nr| (nr.dot(c.v) - mast[t]).abs() < EPS_INCIDENT)
                            })
                    })
                })
                .map(|(idx, _)| idx)
                .collect()
        };
        let pick = named_pool.first().copied().or_else(nearest_of);
        if let Some(li) = pick {
            let v = levels[li];
            if v.is_finite() && v > MIN_NORMALIZED_MAST && v <= self.domination_limit {
                new_mast[i] = v;
                res.last_pick[i] = Some((li, levels.len()));
                if matches!(res.origin[i], Origin::Estimated | Origin::Unset) {
                    res.origin[i] = Origin::Refined;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
