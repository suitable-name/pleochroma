//! The search with a co-dopant: the Fermi level as one more unknown beside the amounts.

use super::{
    FERMI_SETTLED_EV, GRID_POINTS, LM_ITERS, MAX_DEEP_SUBSET, MAX_SUBSET, PhysicsSolveError,
    candidate::{Candidate, Found, Shortlist},
    combos::{Combinations, binomial, candidate_bound, finalise_reserve, subsets},
    lm::lm_log,
    model::{Model, dot},
    search::{Search, fill_amounts},
};
use crate::optics::chromophore::fermi::{self, FermiInput, FermiMode};

/// The Fermi level is searched in units of this many eV, so that a step of the refinement and
/// its finite difference have the size they have for a log amount.
const LEVEL_UNIT_EV: f64 = 0.1;
/// Evaluations [`Search::realise`] adds to a candidate of the search with a co-dopant.
pub(super) const REALISE_EVALS: usize = 2;

/// The growth chemistry `input` with its Fermi level held at `ef_ev`.
const fn fixed_at(input: FermiInput, ef_ev: f64) -> FermiInput {
    FermiInput {
        mode: FermiMode::Fixed { ef_ev },
        ..input
    }
}

/// The linear model of one subset at the Fermi level it was last asked for.
struct LevelModel<'s, 'a> {
    search: &'s Search<'a>,
    ids: &'s [&'s String],
    combo: &'s [String],
    input: FermiInput,
    /// The bits of the level, and the model built for it.
    held: Option<(u64, Model<'a>)>,
}

impl<'a> LevelModel<'_, 'a> {
    /// The model at the Fermi level `ef_ev`, built again only when the level changed.
    fn at(&mut self, ef_ev: f64) -> &mut Model<'a> {
        let key = ef_ev.to_bits();
        if self.held.as_ref().is_some_and(|(held, _)| *held != key) {
            self.held = None;
        }
        let (search, ids, combo, input) = (self.search, self.ids, self.combo, self.input);
        let (_, model) = self.held.get_or_insert_with(|| {
            let fermi = Some(fixed_at(input, ef_ev));
            (key, search.build_model_at(ids, combo, fermi))
        });
        model
    }
}

impl<'a> Search<'a> {
    /// Whether the search may add the co-dopant `id` or raise its amount: it is not a locked
    /// entry, and the host gives it room.
    fn addable_co_dopant(&self, id: &str) -> bool {
        !self.locked.contains_key(id) && self.host.element_conc_max(id) > 0.0
    }

    /// The Fermi levels a co-dopant can hold a recipe of this request at: from the lowest (an
    /// acceptor at its bound) to the highest (a donor at its bound), worked out for the locked
    /// entries alone.
    ///
    /// `None` on a host without a Fermi model, and where no co-dopant may be added or none moves
    /// the level.
    pub(super) fn co_dopant_range(&self, input: &FermiInput) -> Option<(f64, f64)> {
        let gap = self.host.fermi.as_ref()?.band_gap_ev;
        let addable = |id: &str| self.addable_co_dopant(id);
        let towards = |target: f64| {
            fermi::co_dopant_towards(self.host, &self.locked, input, &[], target, &addable)
                .map(|moved| moved.ef_ev)
        };
        let (lowest, highest) = (towards(0.0)?, towards(gap)?);
        (highest - lowest > FERMI_SETTLED_EV).then_some((lowest, highest))
    }

    /// The search with a co-dopant, for a recipe whose Fermi level follows its dopants.
    ///
    /// A co-dopant has no color of its own: it moves the Fermi level, and with it the charge
    /// states of the dopants. So a candidate here has the Fermi level as one more unknown beside
    /// its amounts, searched between `levels` ([`Self::co_dopant_range`]), and the co-dopant that
    /// holds the level there is worked out afterwards ([`Self::realise`]). The co-dopant is one
    /// of the candidate's items: the stage of `size` items tries the subsets of `size - 1`
    /// dopants. Budget, staging and the answer are those of [`Self::run_counted`].
    pub(super) fn run_with_co_dopant(
        &self,
        input: FermiInput,
        levels: (f64, f64),
    ) -> Result<Found, PhysicsSolveError> {
        let free = self.free_ids();
        let progress = self.req.progress;
        if let Some(progress) = progress {
            progress.begin_search(true);
        }
        let baseline = self.fixed_candidate(&[])?;
        let mut listed = Shortlist::default();
        let mut failure = None;
        self.offer_exact(&mut listed, baseline.clone(), &mut failure)?;
        if let Some(progress) = progress
            && let Some((_, exact)) = listed.best()
        {
            progress.found(exact.metric);
        }
        let mut capped = false;
        let budget = self.req.max_evals;
        let deepest = self.req.max_items.clamp(1, MAX_DEEP_SUBSET);
        let reserve = finalise_reserve(deepest) + REALISE_EVALS;
        if !listed
            .best()
            .is_some_and(|(_, exact)| exact.alternative.reachable)
        {
            'stages: for size in 1..=deepest.min(free.len() + 1) {
                let dopants = size - 1;
                if let Some(progress) = progress {
                    progress.begin_stage(size, binomial(free.len(), dopants));
                }
                let all: Box<dyn Iterator<Item = Vec<usize>>> = if dopants <= MAX_SUBSET {
                    Box::new(subsets(free.len(), dopants).into_iter())
                } else {
                    Box::new(Combinations::new(free.len(), dopants))
                };
                for subset in all {
                    let ids: Vec<&String> = subset.iter().map(|&i| &free[i]).collect();
                    for combo in self.treatment_combos(&ids) {
                        if self.stop_requested() {
                            capped = true;
                            break 'stages;
                        }
                        let spent = self.ctx.evals() - self.started;
                        if spent
                            .saturating_add(candidate_bound(size))
                            .saturating_add(REALISE_EVALS + 1 + reserve)
                            > budget
                        {
                            capped = true;
                            break 'stages;
                        }
                        let candidate =
                            self.optimise_with_level(&ids, &combo, input, levels, &baseline)?;
                        if let Some(candidate) = candidate {
                            self.offer_exact(&mut listed, candidate, &mut failure)?;
                        }
                    }
                    if let Some(progress) = progress {
                        if let Some((_, exact)) = listed.best() {
                            progress.found(exact.metric);
                        }
                        progress.combination_done(self.ctx.evals());
                    }
                }
                if listed
                    .best()
                    .is_some_and(|(_, exact)| exact.alternative.reachable)
                {
                    break;
                }
            }
        }
        self.finish_verified(listed, capped, failure)
    }

    /// Coarse grid, then LM, over the amounts of `ids` and the Fermi level between `levels`, for
    /// one (subset, treatments) of the search with a co-dopant.
    ///
    /// The optimum becomes a recipe through [`Self::realise`]. `None` when even the optimum,
    /// counted without a co-dopant, costs more than `best` (a recipe whose own dopants put it
    /// outside `levels` is the business of the rounds, not of this search).
    pub(super) fn optimise_with_level(
        &self,
        ids: &[&String],
        combo: &[String],
        input: FermiInput,
        levels: (f64, f64),
        _best: &Candidate,
    ) -> Result<Option<Candidate>, PhysicsSolveError> {
        let n = ids.len();
        let points = GRID_POINTS[n];
        let mut model = LevelModel {
            search: self,
            ids,
            combo,
            input,
            held: None,
        };
        // The bounds do not move with the Fermi level: its split leaves no species empty.
        let (lo, hi) = {
            let first = model.at(levels.0);
            if !first.feasible_locks {
                return Ok(None);
            }
            let lo: Vec<f64> = first.items.iter().map(|i| i.c_min.ln()).collect();
            let hi: Vec<f64> = first.items.iter().map(|i| i.c_max.ln()).collect();
            (lo, hi)
        };

        // Coarse grid over the Fermi level and the log amounts: the best cell is the LM start.
        let mut start = lo.clone();
        start.push(levels.0 / LEVEL_UNIT_EV);
        let mut start_cost = f64::INFINITY;
        let mut idx = vec![0; n];
        let mut u = lo.clone();
        let mut amounts = vec![0.0; n];
        for step in 0..points {
            let level = levels.0 + (levels.1 - levels.0) * step as f64 / (points - 1) as f64;
            let at_level = model.at(level);
            idx.fill(0);
            'grid: loop {
                for j in 0..n {
                    u[j] = lo[j] + (hi[j] - lo[j]) * idx[j] as f64 / (points - 1) as f64;
                }
                fill_amounts(&mut amounts, &u);
                let cost = dot(&at_level.eval(self.ctx, &amounts)?);
                if cost < start_cost {
                    start_cost = cost;
                    start[..n].copy_from_slice(&u);
                    start[n] = level / LEVEL_UNIT_EV;
                }
                for j in (0..n).rev() {
                    idx[j] += 1;
                    if idx[j] < points {
                        continue 'grid;
                    }
                    idx[j] = 0;
                }
                break;
            }
        }

        // The refinement takes the Fermi level as its last unknown.
        let mut lo_x = lo;
        lo_x.push(levels.0 / LEVEL_UNIT_EV);
        let mut hi_x = hi;
        hi_x.push(levels.1 / LEVEL_UNIT_EV);
        let ctx = self.ctx;
        let (x, _, _) = {
            let mut f = |x: &[f64]| {
                fill_amounts(&mut amounts, &x[..n]);
                model.at(x[n] * LEVEL_UNIT_EV).eval(ctx, &amounts)
            };
            lm_log(start, &lo_x, &hi_x, LM_ITERS, &|_| {}, &mut f)?
        };
        fill_amounts(&mut amounts, &x[..n]);
        let level = x[n] * LEVEL_UNIT_EV;
        let at_level = model.at(level);
        let r = at_level.eval(self.ctx, &amounts)?;
        let metric = self.ctx.metrics(&r).2;
        if !metric.is_finite() {
            return Ok(None);
        }
        amounts.copy_from_slice(&at_level.c_capped);
        self.realise(&mut model, &amounts, level).map(Some)
    }

    /// The recipes that can have the amounts `c` of the model's items near the Fermi level
    /// `level`, as candidates, and the better of the two.
    ///
    /// Without a co-dopant the recipe sits at the level its amounts give. With the co-dopant that
    /// moves the level towards `level` it sits there, or as near as the co-dopant's bound brings
    /// it. Each is scored at the level it really has, and the co-dopant is one more item.
    fn realise(
        &self,
        model: &mut LevelModel<'_, 'a>,
        c: &[f64],
        level: f64,
    ) -> Result<Candidate, PhysicsSolveError> {
        let (ids, combo, input) = (model.ids, model.combo, model.input);
        let mut amounts = self.locked.clone();
        for (id, &amount) in ids.iter().zip(c) {
            amounts.insert((*id).clone(), amount);
        }
        let addable = |id: &str| self.addable_co_dopant(id);
        let moved = fermi::co_dopant_towards(self.host, &amounts, &input, combo, level, &addable);
        let own = moved.as_ref().map_or(level, |m| m.natural_ef_ev);
        let plain = {
            let at_own = model.at(own);
            let r = at_own.eval(self.ctx, c)?;
            self.candidate(at_own, &r, c, combo.to_vec())
        };
        let Some((co, held)) = moved.and_then(|m| m.co_dopant.map(|co| (co, m.ef_ev))) else {
            return Ok(plain);
        };
        let mut with_ids = ids.to_vec();
        with_ids.push(&co.element);
        let mut with_amounts = c.to_vec();
        with_amounts.push(co.amount);
        let fermi = Some(fixed_at(input, held));
        let mut at_held = self.build_model_at(&with_ids, combo, fermi);
        let r = at_held.eval(self.ctx, &with_amounts)?;
        let with = self.candidate(&at_held, &r, &with_amounts, combo.to_vec());
        Ok(if with.beats(&plain) { with } else { plain })
    }
}
