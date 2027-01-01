//! The staged search: subsets of free items, coarse grid, refinement, final re-score.

use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

use super::{
    A_TEMP_K, ACCEPT_DE, Alternative, GRID_POINTS, KAPPA, LM_ITERS, MAX_DEEP_SUBSET, MAX_SUBSET,
    MAX_TREATMENTS, PhysicsSolveError, RESCORE_ITERS, SolveProgress, SolveRequest, SolveResult,
    TreatmentPolicy, UnresolvedReason,
    candidate::{Candidate, Found, Scored, Shortlist, near_alternatives},
    combos::{Combinations, binomial, candidate_bound, finalise_reserve, subsets},
    lm::lm_log,
    model::{Ctx, Model, Resid, dot},
};
use crate::{
    color::body_color::{BodyColor, Illuminant, body_colors, delta_e_2000},
    optics::chromophore::{
        catalogue::{ChromophoreCatalogue, HostData},
        recipe::{ColorRecipe, ResolveWarning, ResolvedBands},
        resolve::resolve,
    },
};

/// Delta E 2000 below which the fixed recipe of stage 0 counts as the exact target (a colorless
/// target met by the empty recipe), so the search stops before stage 1.
const STAGE_ZERO_EXACT_DE: f64 = 1e-3;

/// Shared unit spectra per (treatment key, chromophore index).
type UnitCache = BTreeMap<(String, usize), Arc<Vec<f64>>>;

/// The cost candidates are ranked by: the squared metric plus `KAPPA` per counted item.
pub(super) fn ranking_cost(metric: f64, counted: usize) -> f64 {
    let metric_sq = metric * metric;
    let penalty = KAPPA * counted as f64;
    metric_sq + penalty
}

pub(super) struct Search<'a> {
    pub(super) cat: &'a ChromophoreCatalogue,
    pub(super) host: &'a HostData,
    pub(super) req: &'a SolveRequest<'a>,
    pub(super) ctx: &'a Ctx<'a>,
    pub(super) modes: usize,
    /// Unit spectra of single chromophores per (treatment key, chromophore index).
    pub(super) unit_cache: RefCell<UnitCache>,
    pub(super) locked: BTreeMap<String, f64>,
    /// The evaluations the context had counted when this search was made. Its budget (the
    /// request's `max_evals`) counts from there, so every round of a growth-chemistry solve
    /// has one.
    pub(super) started: usize,
}

impl<'a> Search<'a> {
    pub(super) fn new(
        cat: &'a ChromophoreCatalogue,
        host: &'a HostData,
        req: &'a SolveRequest<'a>,
        ctx: &'a Ctx<'a>,
    ) -> Self {
        let modes = match host.optical.as_str() {
            "biaxial" => 3,
            "uniaxial" => 2,
            _ => 1,
        };
        let mut locked = BTreeMap::new();
        for (id, amount) in req.locked {
            *locked.entry(id.clone()).or_insert(0.0) += amount;
        }
        Self {
            cat,
            host,
            req,
            ctx,
            modes,
            unit_cache: RefCell::new(BTreeMap::new()),
            locked,
            started: ctx.evals(),
        }
    }

    /// Whether the search may add `id`: on a host with a Fermi model, a recipe without growth
    /// chemistry keeps to the elements of the fixed split and the compensators (the Fermi-only
    /// elements are dark there), and one with growth chemistry leaves the co-dopants out: they
    /// have no color and act through the Fermi level, which the search with a co-dopant covers
    /// ([`Self::run_with_co_dopant`]).
    fn searched(&self, id: &str) -> bool {
        let Some(fermi) = &self.host.fermi else {
            return true;
        };
        let Some(e) = fermi.element(id) else {
            return true;
        };
        if self.req.fermi.is_some() {
            return !e.co_dopant;
        }
        self.host.colors_without_growth_chemistry(id)
    }

    pub(super) fn run(&self) -> Result<SolveResult, PhysicsSolveError> {
        let found = self.run_counted()?;
        let mut result = found.result;
        result.alternatives = self.alternatives(&result, found.scored);
        Ok(result)
    }

    /// The candidate as the recipe it stands for with this request, scored by the color that
    /// recipe renders ([`Self::exact_residual`]). `None` when the recipe does not resolve.
    pub(super) fn scored(&self, cand: &Candidate) -> Option<Scored> {
        self.score(cand).ok()
    }

    fn score(&self, cand: &Candidate) -> Result<Scored, PhysicsSolveError> {
        let recipe = self.make_recipe(&cand.ids, &cand.amounts, &cand.treatments);
        let exact = self.exact_residual(recipe)?;
        exact.score(cand.counted)
    }

    /// The other recipes of a solve whose answer is `best`, chosen from the scored candidates of
    /// its searches ([`near_alternatives`]).
    pub(super) fn alternatives(&self, best: &SolveResult, scored: Vec<Scored>) -> Vec<Alternative> {
        let second = best.delta_e_a.unwrap_or(0.0);
        let first_sq = best.delta_e * best.delta_e;
        let second_sq = self.ctx.w_a * second * second;
        let metric = (first_sq + second_sq).sqrt();
        near_alternatives(&best.recipe, metric, scored)
    }

    /// The search: its answer, the number of items the cost of the answer counts (its free items
    /// that are not end members) and its best candidates ([`Found`]).
    pub(super) fn run_counted(&self) -> Result<Found, PhysicsSolveError> {
        if self.locked.values().any(|amount| !amount.is_finite()) {
            return Err(PhysicsSolveError::NonFiniteInput);
        }
        let free = self.free_ids();
        let progress = self.req.progress;
        if let Some(progress) = progress {
            progress.begin_search(false);
        }

        let mut listed = Shortlist::default();
        let mut failure = None;
        let mut capped = false;
        let budget = self.req.max_evals;
        // The last stage: the most items the request lets one candidate combine.
        let deepest = self.req.max_items.clamp(1, MAX_DEEP_SUBSET);
        let reserve = finalise_reserve(deepest);
        'stages: for size in 0..=deepest.min(free.len()) {
            if let Some(progress) = progress {
                progress.begin_stage(size, binomial(free.len(), size));
            }
            // The usual stages list their subsets as they always did; a stage of more
            // items can have too many to hold at once.
            let all: Box<dyn Iterator<Item = Vec<usize>>> = if size <= MAX_SUBSET {
                Box::new(subsets(free.len(), size).into_iter())
            } else {
                Box::new(Combinations::new(free.len(), size))
            };
            for subset in all {
                let ids: Vec<&String> = subset.iter().map(|&i| &free[i]).collect();
                for combo in self.treatment_combos(&ids) {
                    // The caller ended the search: the best so far is the answer.
                    if self.stop_requested() && (size != 0 || !combo.is_empty()) {
                        capped = true;
                        break 'stages;
                    }
                    // Never start a candidate that could overrun the cap (the worst case of
                    // one candidate plus the final re-scoring is bounded). The budget is
                    // this search's own: it counts from where the search began.
                    let spent = self.ctx.evals() - self.started;
                    let candidate_bound = if size == 0 {
                        1
                    } else {
                        candidate_bound(size) + 1
                    };
                    let reserve = if size == 0 { 0 } else { reserve };
                    if spent
                        .saturating_add(candidate_bound)
                        .saturating_add(reserve)
                        > budget
                    {
                        capped = true;
                        break 'stages;
                    }
                    let proposed = if ids.is_empty() {
                        self.fixed_candidate(&combo)
                    } else {
                        self.optimise(&ids, &combo)
                    };
                    let cand = match proposed {
                        Ok(cand) => cand,
                        Err(PhysicsSolveError::InfeasibleLocks) => continue,
                        Err(err) => return Err(err),
                    };
                    self.offer_exact(&mut listed, cand, &mut failure)?;
                }
                if let Some(progress) = progress {
                    if let Some((_, exact)) = listed.best() {
                        progress.found(exact.metric);
                    }
                    progress.combination_done(self.ctx.evals());
                }
            }
            // Stages of one or more items end once the best is reachable. Stage 0 (the fixed
            // recipe and its treatments) ends the search only when it already hits the
            // target to within `STAGE_ZERO_EXACT_DE`, so a colorless target costs one
            // evaluation while a merely reachable fixed recipe still lets stage 1 offer
            // cheaper or alternative recipes. With no free item the loop ends after stage 0
            // anyway (two evaluations with a treatment, one for NaturalOnly).
            if listed.best().is_some_and(|(_, exact)| {
                exact.alternative.reachable
                    && (size > 0 || exact.alternative.delta_e <= STAGE_ZERO_EXACT_DE)
            }) {
                break;
            }
        }
        self.finish_verified(listed, capped, failure)
    }

    pub(super) fn offer_exact(
        &self,
        listed: &mut Shortlist,
        candidate: Candidate,
        failure: &mut Option<UnresolvedReason>,
    ) -> Result<(), PhysicsSolveError> {
        match self.score(&candidate) {
            Ok(exact) => listed.offer(candidate, exact),
            Err(PhysicsSolveError::Cancelled) => return Err(PhysicsSolveError::Cancelled),
            Err(PhysicsSolveError::NonFiniteResult) => {
                *failure = Some(UnresolvedReason::NonFiniteColor);
            }
            Err(PhysicsSolveError::NoVerifiedRecipe { reason, .. }) => *failure = Some(reason),
            Err(_) => *failure = Some(UnresolvedReason::ResolutionFailed),
        }
        Ok(())
    }

    pub(super) fn finish_verified(
        &self,
        mut verified: Shortlist,
        mut capped: bool,
        failure: Option<UnresolvedReason>,
    ) -> Result<Found, PhysicsSolveError> {
        capped |= failure == Some(UnresolvedReason::BudgetExhausted);
        if verified.kept.is_empty() {
            if let Some(reason) =
                failure.or_else(|| capped.then_some(UnresolvedReason::BudgetExhausted))
            {
                return Err(PhysicsSolveError::NoVerifiedRecipe { capped, reason });
            }
            return Err(PhysicsSolveError::InfeasibleLocks);
        }
        let (candidate, initial) = verified.kept.remove(0);
        let (refined, refine_capped) = self.refine_exact(&candidate, initial)?;
        capped |= refine_capped || self.stop_requested();
        let score = refined.alternative;
        let result = SolveResult {
            recipe: score.recipe,
            achieved: score.achieved,
            delta_e: score.delta_e,
            delta_e_a: score.delta_e_a,
            reachable: score.reachable,
            capped,
            evals: self.ctx.evals(),
            alternatives: Vec::new(),
        };
        let counted = candidate.counted;
        let (mut listed, scored): (Vec<_>, Vec<_>) = verified.kept.into_iter().unzip();
        listed.insert(0, candidate);
        Ok(Found {
            result,
            counted,
            listed,
            scored,
        })
    }

    #[cfg(test)]
    pub(super) fn finish_search(
        &self,
        _best: &Candidate,
        capped: bool,
        candidates: Vec<Candidate>,
    ) -> Result<Found, PhysicsSolveError> {
        let mut verified = Shortlist::default();
        let mut failure = None;
        for candidate in candidates {
            self.offer_exact(&mut verified, candidate, &mut failure)?;
        }
        self.finish_verified(verified, capped, failure)
    }

    pub(super) fn fixed_candidate(
        &self,
        treatments: &[String],
    ) -> Result<Candidate, PhysicsSolveError> {
        let mut model = self.build_model(&[], treatments);
        if !model.capped(&[]) {
            return Err(PhysicsSolveError::InfeasibleLocks);
        }
        Ok(self.candidate(&model, &[0.0; 6], &[], treatments.to_vec()))
    }

    /// The ids the search may add, in the catalogue's order: selectable, not locked, with room
    /// in the host, and searched ([`Self::searched`]).
    pub(super) fn free_ids(&self) -> Vec<String> {
        self.cat
            .selectable_elements(&self.host.id)
            .into_iter()
            .filter(|id| !self.locked.contains_key(id) && self.host.element_conc_max(id) > 0.0)
            .filter(|id| self.searched(id))
            .collect()
    }

    /// Whether the caller asked the solve to end with what it has ([`SolveProgress::stop`]).
    pub(super) fn stop_requested(&self) -> bool {
        self.req.progress.is_some_and(SolveProgress::stop_requested)
    }

    /// The locks alone (size 0).
    #[cfg(test)]
    pub(super) fn baseline(&self) -> Result<Candidate, PhysicsSolveError> {
        let mut model = self.build_model(&[], &[]);
        if !model.feasible_locks {
            return Err(PhysicsSolveError::InfeasibleLocks);
        }
        let r = model.eval(self.ctx, &[])?;
        Ok(self.candidate(&model, &r, &[], Vec::new()))
    }

    pub(super) fn candidate(
        &self,
        model: &Model<'_>,
        r: &Resid,
        _c: &[f64],
        treatments: Vec<String>,
    ) -> Candidate {
        let metric = self.ctx.metrics(r).2;
        let metric = if metric.is_finite() {
            metric
        } else {
            f64::INFINITY
        };
        let c = &model.c_capped;
        let counted = model
            .items
            .iter()
            .zip(c)
            .filter(|(i, v)| !i.end_member && **v > 0.0)
            .count();
        Candidate {
            ids: model.items.iter().map(|i| i.id.clone()).collect(),
            amounts: c.clone(),
            treatments,
            metric,
            cost: ranking_cost(metric, counted),
            counted,
            tiebreak: 1e-6
                * model
                    .items
                    .iter()
                    .zip(c)
                    .map(|(i, &x)| (x / i.c_max).max(1e-300).ln())
                    .sum::<f64>(),
        }
    }

    /// Valid treatment combinations for a subset: the empty one, plus (when allowed) every
    /// combination of up to [`MAX_TREATMENTS`] allowed treatments whose required elements are
    /// present (free subset or non-zero locks).
    pub(super) fn treatment_combos(&self, ids: &[&String]) -> Vec<Vec<String>> {
        let mut combos = vec![Vec::new()];
        let TreatmentPolicy::Allow(allowed) = self.req.treatments else {
            return combos;
        };
        let mut present: Vec<&str> = ids.iter().map(|s| s.as_str()).collect();
        present.extend(
            self.locked
                .iter()
                .filter(|(_, v)| **v > 0.0)
                .map(|(k, _)| k.as_str()),
        );
        let growth = self.req.fermi.is_some() && self.host.fermi.is_some();
        let valid: Vec<String> = self
            .host
            .treatments
            .iter()
            .filter(|t| allowed.contains(&t.id) && t.allowed(growth, |id| present.contains(&id)))
            .map(|t| t.id.clone())
            .collect();
        for size in 1..=MAX_TREATMENTS.min(valid.len()) {
            for sub in subsets(valid.len(), size) {
                combos.push(sub.into_iter().map(|i| valid[i].clone()).collect());
            }
        }
        combos
    }

    /// Coarse log grid, then LM, for one (subset, treatments).
    pub(super) fn optimise(
        &self,
        ids: &[&String],
        combo: &[String],
    ) -> Result<Candidate, PhysicsSolveError> {
        let mut model = self.build_model(ids, combo);
        if !model.feasible_locks {
            return Err(PhysicsSolveError::InfeasibleLocks);
        }
        let n = model.items.len();
        if n == 0 {
            let r = model.eval(self.ctx, &[])?;
            return Ok(self.candidate(&model, &r, &[], combo.to_vec()));
        }
        let lo: Vec<f64> = model.items.iter().map(|i| i.c_min.ln()).collect();
        let hi: Vec<f64> = model.items.iter().map(|i| i.c_max.ln()).collect();
        let (best_u, mut amounts) = self.grid(&mut model, &lo, &hi)?;

        // The best point's residual comes back from the search, so the point is not evaluated
        // again (one evaluation less per candidate, same result); `capped` only
        // restores the model's capped amounts for it.
        let (u, _, r) = lm_log(best_u, &lo, &hi, LM_ITERS, &|_| {}, &mut |u| {
            fill_amounts(&mut amounts, u);
            model.eval(self.ctx, &amounts)
        })?;
        fill_amounts(&mut amounts, &u);
        model.capped(&amounts);
        Ok(self.candidate(&model, &r, &amounts, combo.to_vec()))
    }

    fn grid(
        &self,
        model: &mut Model<'_>,
        lo: &[f64],
        hi: &[f64],
    ) -> Result<(Vec<f64>, Vec<f64>), PhysicsSolveError> {
        let n = lo.len();
        let points = GRID_POINTS[n - 1];
        #[cfg(all(test, not(target_arch = "wasm32")))]
        super::cost_tests::enter_grid();
        let mut u = lo.to_vec();
        let mut best = u.clone();
        let mut amounts = vec![0.0; n];
        let mut idx = vec![0; n];
        #[cfg(all(test, not(target_arch = "wasm32")))]
        if super::cost_tests::redundant_grid_buffer() {
            std::hint::black_box(amounts.clone());
        }
        let mut best_cost = f64::INFINITY;
        'grid: loop {
            for j in 0..n {
                u[j] = lo[j] + (hi[j] - lo[j]) * idx[j] as f64 / (points - 1) as f64;
            }
            #[cfg(all(test, not(target_arch = "wasm32")))]
            let reference_amounts: Vec<f64>;
            #[cfg(all(test, not(target_arch = "wasm32")))]
            let trial = if super::cost_tests::reference() {
                reference_amounts = u.iter().map(|value| value.exp()).collect();
                reference_amounts.as_slice()
            } else {
                fill_amounts(&mut amounts, &u);
                amounts.as_slice()
            };
            #[cfg(not(all(test, not(target_arch = "wasm32"))))]
            let trial = {
                fill_amounts(&mut amounts, &u);
                amounts.as_slice()
            };
            // The forward model's own allocations are not the grid's.
            #[cfg(all(test, not(target_arch = "wasm32")))]
            super::cost_tests::grid_phase(false);
            let cost = dot(&model.eval(self.ctx, trial)?);
            #[cfg(all(test, not(target_arch = "wasm32")))]
            super::cost_tests::grid_phase(true);
            if cost < best_cost {
                best_cost = cost;
                best.copy_from_slice(&u);
            }
            for j in (0..n).rev() {
                idx[j] += 1;
                if idx[j] < points {
                    continue 'grid;
                }
                idx[j] = 0;
            }
            #[cfg(all(test, not(target_arch = "wasm32")))]
            super::cost_tests::grid_phase(false);
            return Ok((best, amounts));
        }
    }

    /// Build the exact recipe from projected free amounts and the original locked inventory.
    fn make_recipe(&self, ids: &[String], c: &[f64], treatments: &[String]) -> ColorRecipe {
        let mut recipe = ColorRecipe::new(&self.host.id, self.cat.data_version);
        recipe.reference_path_mm = self.req.ref_path_mm;
        recipe.treatments = treatments.to_vec();
        recipe.fermi = self.req.fermi;
        for (id, v) in &self.locked {
            recipe.set_amount(id, *v);
        }
        for (id, &v) in ids.iter().zip(c) {
            if v > 0.0 {
                recipe.set_amount(id, v);
            }
        }
        recipe
    }

    /// Score exactly one public forward result, including both unweighted color differences.
    fn exact_residual(&self, mut recipe: ColorRecipe) -> Result<Exact, PhysicsSolveError> {
        if self.ctx.evals() - self.started >= self.req.max_evals {
            return Err(PhysicsSolveError::NoVerifiedRecipe {
                capped: true,
                reason: UnresolvedReason::BudgetExhausted,
            });
        }
        self.ctx.tick()?;
        let (tensor, warnings) =
            resolve(&recipe, self.cat).map_err(|_| PhysicsSolveError::RecipeDidNotResolve)?;
        if warnings.iter().any(|warning| {
            matches!(
                warning,
                ResolveWarning::AmountClamped { .. }
                    | ResolveWarning::UnknownEntry { .. }
                    | ResolveWarning::TreatmentSkipped { .. }
                    | ResolveWarning::PairUnavailable { .. }
            )
        }) {
            return Err(PhysicsSolveError::RecipeDidNotResolve);
        }
        let path = f64::from(recipe.reference_path_mm);
        let achieved = body_colors(&tensor, path, Illuminant::D65).unpolarised;
        let second = self
            .ctx
            .target_a
            .map(|_| body_colors(&tensor, path, Illuminant::Planckian(A_TEMP_K)).unpolarised);
        let lab_a = second.as_ref().map(|color| color.lab);
        let residual = self.ctx.residual(achieved.lab, lab_a);
        let delta_e = delta_e_2000(self.ctx.target_d65, achieved.lab);
        let delta_e_a = self
            .ctx
            .target_a
            .zip(lab_a)
            .map(|(target, lab)| delta_e_2000(target, lab));
        if !achieved
            .xyz
            .into_iter()
            .chain(achieved.lab)
            .chain(residual)
            .all(f64::is_finite)
            || second
                .is_some_and(|color| !color.xyz.into_iter().chain(color.lab).all(f64::is_finite))
            || !delta_e.is_finite()
            || delta_e_a.is_some_and(|error| !error.is_finite())
        {
            return Err(PhysicsSolveError::NonFiniteResult);
        }
        recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
        Ok(Exact {
            recipe,
            residual,
            achieved,
            delta_e,
            delta_e_a,
        })
    }

    /// Rescore a frozen round under the growth model that follows the actual inputs.
    pub(super) fn rescore(
        &self,
        res: &mut SolveResult,
        counted: usize,
    ) -> Result<f64, PhysicsSolveError> {
        let score = self.exact_residual(res.recipe.clone())?.score(counted)?;
        let alternative = score.alternative;
        res.recipe = alternative.recipe;
        res.delta_e = alternative.delta_e;
        res.delta_e_a = alternative.delta_e_a;
        res.reachable = alternative.reachable;
        res.achieved = alternative.achieved;
        Ok(score.cost)
    }

    fn refine_exact(
        &self,
        selected: &Candidate,
        initial: Scored,
    ) -> Result<(Scored, bool), PhysicsSolveError> {
        if self.stop_requested()
            || selected.ids.is_empty()
            || (initial.metric - selected.metric).abs() <= 0.5
        {
            return Ok((initial, false));
        }
        let ids = selected.ids.iter().collect::<Vec<_>>();
        let mut model = self.build_model(&ids, &selected.treatments);
        let lo: Vec<f64> = model.items.iter().map(|i| i.c_min.ln()).collect();
        let hi: Vec<f64> = model.items.iter().map(|i| i.c_max.ln()).collect();
        let start = selected
            .amounts
            .iter()
            .zip(&lo)
            .zip(&hi)
            .map(|((&x, &l), &h)| x.ln().clamp(l, h))
            .collect();
        let mut amounts = selected.amounts.clone();
        let candidate = |model: &mut Model<'_>, raw: &[f64]| {
            if !model.capped(raw) {
                return Err(PhysicsSolveError::InfeasibleLocks);
            }
            Ok(self.make_recipe(&selected.ids, &model.c_capped, &selected.treatments))
        };
        let outcome = lm_log(start, &lo, &hi, RESCORE_ITERS, &|_| {}, &mut |u| {
            fill_amounts(&mut amounts, u);
            self.exact_residual(candidate(&mut model, &amounts)?)
                .map(|eval| eval.residual)
        });
        let refined = outcome.and_then(|(u, _, _)| {
            fill_amounts(&mut amounts, &u);
            candidate(&mut model, &amounts)
                .and_then(|recipe| self.exact_residual(recipe))
                .and_then(|x| x.score(selected.counted))
        });
        settle_refinement(initial, refined)
    }
}

/// The answer of a refinement step: the refined recipe where it costs less than the verified
/// `initial` one.
///
/// A refinement that failed without a verdict on the search (its recipe was non-finite, did not
/// resolve, or broke the locks) leaves the verified initial recipe standing; a cut-short one
/// leaves it standing and reports the cap; a cancellation, and any error that cannot come from
/// a refinement, propagates.
pub(super) fn settle_refinement(
    initial: Scored,
    refined: Result<Scored, PhysicsSolveError>,
) -> Result<(Scored, bool), PhysicsSolveError> {
    match refined {
        Ok(refined) if refined.cost < initial.cost => Ok((refined, false)),
        Ok(_)
        | Err(
            PhysicsSolveError::NonFiniteResult
            | PhysicsSolveError::RecipeDidNotResolve
            | PhysicsSolveError::InfeasibleLocks,
        ) => Ok((initial, false)),
        Err(PhysicsSolveError::NoVerifiedRecipe { capped, .. }) => Ok((initial, capped)),
        Err(error) => Err(error),
    }
}

pub(super) fn fill_amounts(amounts: &mut [f64], log_amounts: &[f64]) {
    for (out, x) in amounts.iter_mut().zip(log_amounts) {
        *out = x.exp();
    }
}

struct Exact {
    recipe: ColorRecipe,
    residual: Resid,
    achieved: BodyColor,
    delta_e: f64,
    delta_e_a: Option<f64>,
}

impl Exact {
    fn score(self, counted: usize) -> Result<Scored, PhysicsSolveError> {
        let metric = dot(&self.residual).sqrt();
        let cost = ranking_cost(metric, counted);
        if !cost.is_finite() {
            return Err(PhysicsSolveError::NonFiniteResult);
        }
        Ok(Scored {
            alternative: Alternative {
                recipe: self.recipe,
                achieved: self.achieved,
                delta_e: self.delta_e,
                delta_e_a: self.delta_e_a,
                reachable: metric <= ACCEPT_DE,
            },
            metric,
            cost,
        })
    }
}
