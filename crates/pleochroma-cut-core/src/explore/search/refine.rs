//! Stage 6: keep, probe, refine and the robustness test.

use super::super::{
    base::read_stone,
    gate::GATE_MIN_GIRDLE_FRACTION,
    plan::FINAL_SCORE_UNITS,
    score::{
        CandidateFacts, Perturbed, ROBUSTNESS_STEP_DEG, ScreenFigures, candidate_facts,
        gain_survives, perturbed_design, screen_design, screening_inputs, solve_closed,
    },
    types::{ExploreStage, GatedStone, WeaknessKind},
    utility::target_gain,
};
use super::{
    Collected, Finalist, Job, Picking, REFINE_ANGLE_SPAN_DEG, REFINE_NEIGHBOUR_SPAN_DEG, Ranked,
    Screened, Search, candidate_seed, continuations, kept_jobs, node_solves, probed_ranking,
    refine_bounds, refine_tier_set, run_indexed, splitmix64,
    tiers::{pattern_term_for, robustness_tiers},
};
use crate::{
    design::{AlignedMasts, tier_hinges_in},
    optimize::{
        ObjectivePreset, OptimizeConfig, OptimizeOptions, SearchHooks, SearchStage,
        angle_is_variable, materialize_candidate, optimize_design_with,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// The seeds that go on: the sorted job numbers, and the ones that may be refined.
pub(super) struct Kept {
    jobs: Vec<usize>,
    refined: BTreeSet<usize>,
}

/// A finished probe refinement: the refined stone, its measurements and the utility they give.
struct Probe {
    stone: GatedStone,
    facts: CandidateFacts,
    screen: ScreenFigures,
    utility: f32,
}

/// What a job finishes from and for how long: its probe, whether it was in the probe pool and the
/// evaluations it still gets (0 for none).
struct Finish<'a> {
    probe: Option<&'a Probe>,
    pooled: bool,
    evaluations: usize,
}

/// The state a finishing refinement starts from: the seed's or the probe's, whichever scored better.
struct Held<'a> {
    stone: &'a GatedStone,
    facts: &'a CandidateFacts,
    screen: &'a ScreenFigures,
    utility: f32,
    /// Whether this state is a refinement result (the probe) and not the seed.
    refined: bool,
}

/// A refined stone with its facts and screening figures.
type Measured = (GatedStone, CandidateFacts, ScreenFigures);

/// What became of a kept seed after refinement and the robustness test.
enum Refined {
    /// It goes on to the final score.
    Finalist(Box<Finalist>),
    /// Its gain does not survive a cutting error of 0.3 degrees: "too sensitive".
    Fragile(usize),
    /// It was not finished (the run was cancelled).
    Dropped,
}

/// What a refinement of one seed is given.
struct RefineInput<'a> {
    job: &'a Job,
    /// The job's number in the run.
    number: usize,
    /// The state the refinement starts from: the seed's stone or a probe's.
    stone: &'a GatedStone,
    target: WeaknessKind,
}

/// The screened seeds `wanted` accepts, with their screening utility, in job order.
fn ranked_seeds(
    state: &Collected,
    screened: &[Option<Screened>],
    wanted: impl Fn(usize) -> bool,
) -> Vec<Ranked> {
    screened
        .iter()
        .enumerate()
        .filter_map(|(job, entry)| {
            let seed = entry.as_ref()?;
            wanted(job).then(|| Ranked {
                job,
                family: state.jobs[job].family.index(),
                utility: seed.utility,
            })
        })
        .collect()
}

/// The finalists in job order and the jobs that were too sensitive, from the outcomes of the lanes.
fn collect_outcomes(outcomes: Vec<Option<Refined>>) -> (Vec<Finalist>, Vec<usize>) {
    let mut finalists = Vec::new();
    let mut fragile = Vec::new();
    for outcome in outcomes.into_iter().flatten() {
        match outcome {
            Refined::Finalist(finalist) => finalists.push(*finalist),
            Refined::Fragile(job) => fragile.push(job),
            Refined::Dropped => {}
        }
    }
    (finalists, fragile)
}

impl Search<'_> {
    // -----------------------------------------------------------------------------------------
    // Stage 6: keep, refine, robustness
    // -----------------------------------------------------------------------------------------

    /// The kept seeds of a run without probes: the best of each family by screening utility, never
    /// fewer than one per family that has a screened seed, cut to what the final scoring budget pays
    /// for. Those first in line are the ones refinement is paid for.
    pub(super) fn keep_set(&self, state: &Collected, screened: &[Option<Screened>]) -> Kept {
        let budget = &self.run.config.budget;
        let ranked = ranked_seeds(state, screened, |_| true);
        let mut order = kept_jobs(&ranked, budget.keep_per_family, self.finalist_cap());
        let refine_cap = usize::try_from(budget.refinement_solves)
            .unwrap_or(usize::MAX)
            .checked_div(budget.refine_evaluations)
            .unwrap_or(0);
        let refined: BTreeSet<usize> = order.iter().copied().take(refine_cap).collect();
        order.sort_unstable();
        Kept {
            jobs: order,
            refined,
        }
    }

    /// The most finalists the final scoring budget pays for.
    pub(in crate::explore) fn finalist_cap(&self) -> usize {
        usize::try_from(self.run.config.budget.final_scoring_units / FINAL_SCORE_UNITS)
            .unwrap_or(usize::MAX)
    }

    /// How stage 6 picks: per family for the run's base, over every family for a later design.
    fn picking(&self) -> Picking {
        let budget = &self.run.config.budget;
        if self.root.is_some() {
            Picking::PerNode {
                probes: budget.later_probe_per_design,
                keep: budget.later_keep_per_design,
                solves: node_solves(budget),
            }
        } else {
            Picking::PerFamily {
                probes: budget.probe_per_family,
                keep: budget.keep_per_family,
                cap: self.finalist_cap(),
                solves: budget.refinement_solves,
            }
        }
    }

    /// The options of a refinement of `input`: the tiers of the budget's scope (see
    /// [`refine_tier_set`]), anchored tiers varying about their hinges, the girdle kept, the angles
    /// within a span of the start's: [`REFINE_ANGLE_SPAN_DEG`] for the seed's `refine_tiers`,
    /// [`REFINE_NEIGHBOUR_SPAN_DEG`] for the tiers the scope adds.
    fn refine_options(&self, input: &RefineInput<'_>) -> Option<OptimizeOptions> {
        let design = &input.stone.design;
        let reading = read_stone(design, &input.stone.solved)?;
        let masts = AlignedMasts::new(design, &input.stone.solved)?;
        let hinges = tier_hinges_in(design, &masts, &reading.planes, &reading.mesh);
        let tiers = refine_tier_set(
            self.run.config.budget.refine_scope,
            &self.base,
            &input.job.seed,
        );
        let mut options = OptimizeOptions {
            only_tiers: Some(tiers.clone()),
            vary_anchored: true,
            min_girdle_fraction: Some(GATE_MIN_GIRDLE_FRACTION),
            keep_candidates: 1,
            pattern_term: pattern_term_for(input.target),
            ..OptimizeOptions::default()
        };
        for &tier in &tiers {
            if let Some(hinge) = hinges.get(&tier) {
                options.anchor_hinges.insert(tier, hinge.point);
            }
            let angle = design.tiers.get(tier)?.angle_deg;
            if angle_is_variable(angle) {
                let span = if input.job.seed.refine_tiers.contains(&tier) {
                    REFINE_ANGLE_SPAN_DEG
                } else {
                    REFINE_NEIGHBOUR_SPAN_DEG
                };
                options.angle_bounds.insert(
                    tier,
                    refine_bounds(angle, self.base.material.critical_angle_deg, span),
                );
            }
        }
        Some(options)
    }

    /// The optimizer seed of the first refinement of `job` (the probe, or the only refinement of a
    /// job without one).
    fn first_seed(&self, job: &Job) -> u64 {
        candidate_seed(self.run.config.seed, job.family.index(), job.ordinal)
    }

    /// The optimizer's request for a refinement of `evaluations` evaluations with the optimizer
    /// seed `seed`.
    fn refine_config(&self, evaluations: usize, seed: u64) -> OptimizeConfig {
        let config = self.run.config;
        OptimizeConfig {
            weights: ObjectivePreset::Balanced.weights(),
            seed,
            max_evaluations: evaluations,
            polish_start_step_deg: None,
            lighting: config.lighting,
            starts: 1,
            max_lanes: 1,
            ..OptimizeConfig::default()
        }
    }

    /// Refines the start `input.stone` with a short optimizer run of `evaluations` evaluations and
    /// the optimizer seed `optimizer_seed`, gates the result again and measures it.
    ///
    /// `None` when there is nothing to refine, the optimizer found nothing better, the result does
    /// not pass the gate (the start stands), or the run was cancelled.
    fn try_refine(
        &self,
        input: &RefineInput<'_>,
        evaluations: usize,
        optimizer_seed: u64,
    ) -> Option<Measured> {
        if evaluations == 0 || input.job.seed.refine_tiers.is_empty() || self.cancelled() {
            return None;
        }
        let options = self.refine_options(input)?;
        let stop = AtomicBool::new(false);
        let watch = |_: usize, _: SearchStage| {
            if self.cancelled() {
                stop.store(true, Ordering::Relaxed);
            }
        };
        let hooks = SearchHooks {
            cancel: Some(&stop),
            on_progress: Some(&watch),
            on_start: None,
        };
        let result = optimize_design_with(
            &input.stone.design,
            self.material,
            &self.refine_config(evaluations, optimizer_seed),
            &options,
            &hooks,
        )
        .ok()?;
        let (design, _, _) =
            materialize_candidate(&input.stone.design, result.best_candidate()?).ok()?;
        let stone = self.gate(&design, input.job.family).ok()?;
        let facts = candidate_facts(&stone, self.run.specific_gravity)?;
        let screen = screen_design(
            &stone.design,
            &stone.solved,
            self.material,
            self.kind,
            self.threads,
            self.run.hooks.cancel,
        )?;
        Some((stone, facts, screen))
    }

    /// Whether the target gain of a finished candidate survives a cutting error (guard 4).
    ///
    /// `Some(true)` when the gain keeps half its size at plus and minus 0.3 degrees on `tiers` (see
    /// [`robustness_tiers`]), or there is nothing to test; `Some(false)` when it does not, or a
    /// moved design does not solve, close or settle; `None` when the run was cancelled.
    fn robustness(
        &self,
        input: &RefineInput<'_>,
        stone: &GatedStone,
        facts: &CandidateFacts,
        screen: &ScreenFigures,
        tiers: &BTreeSet<usize>,
    ) -> Option<bool> {
        let template = &self.sense.inputs;
        let held = screening_inputs(template, &stone.gated.meets, facts, screen, self.range);
        let gain = target_gain(input.target, &self.base_screen, &held);
        if gain <= 0.0 {
            return Some(true);
        }
        let mut moved_gains: Vec<f32> = Vec::with_capacity(2);
        for step in [ROBUSTNESS_STEP_DEG, -ROBUSTNESS_STEP_DEG] {
            let moved = match perturbed_design(&stone.design, tiers, step) {
                Perturbed::NoVariableTier => return Some(true),
                Perturbed::Unsettled => return Some(false),
                Perturbed::Design(moved) => moved,
            };
            let Some(solved) = solve_closed(&moved) else {
                return Some(false);
            };
            let shaken = screen_design(
                &moved,
                &solved,
                self.material,
                self.kind,
                self.threads,
                self.run.hooks.cancel,
            )?;
            let inputs = screening_inputs(template, &stone.gated.meets, facts, &shaken, self.range);
            moved_gains.push(target_gain(input.target, &self.base_screen, &inputs));
        }
        Some(gain_survives(gain, &moved_gains))
    }

    /// Tests the robustness of the final state of a kept seed and turns it into its outcome.
    ///
    /// `refined` says the state is a refinement result and not the seed itself.
    fn settle(
        &self,
        input: &RefineInput<'_>,
        seed_stone: &GatedStone,
        state: Measured,
        refined: bool,
    ) -> Refined {
        let (stone, facts, screen) = state;
        let scope = self.run.config.budget.refine_scope;
        let tiers = robustness_tiers(scope, input.job, seed_stone, &stone, refined);
        let job = input.number;
        match self.robustness(input, &stone, &facts, &screen, &tiers) {
            Some(true) => Refined::Finalist(Box::new(Finalist {
                job,
                stone,
                facts,
                screen,
            })),
            Some(false) => Refined::Fragile(job),
            None => Refined::Dropped,
        }
    }

    /// Refines one kept seed when it may be, then tests its robustness (a run without probes).
    fn refine_one(
        &self,
        state: &Collected,
        screened: &[Option<Screened>],
        job: usize,
        refine: bool,
    ) -> Refined {
        let (Some(seed_stone), Some(first)) = (state.stone(job), screened[job].as_ref()) else {
            return Refined::Dropped;
        };
        let entry = &state.jobs[job];
        let input = RefineInput {
            job: entry,
            stone: seed_stone,
            target: state.plan.family(entry.family).target,
            number: job,
        };
        let refined = if refine {
            self.try_refine(
                &input,
                self.run.config.budget.refine_evaluations,
                self.first_seed(entry),
            )
        } else {
            None
        };
        let ran = refined.is_some();
        let measured = refined.unwrap_or_else(|| {
            (
                seed_stone.clone(),
                first.facts.clone(),
                first.screen.clone(),
            )
        });
        self.settle(&input, seed_stone, measured, ran)
    }

    /// Refines the kept seeds over the lanes. The finalists are in job order; the second list holds
    /// the jobs that were too sensitive to cutting error.
    pub(super) fn refine_stage(
        &self,
        state: &Collected,
        screened: &[Option<Screened>],
        kept: &Kept,
    ) -> (Vec<Finalist>, Vec<usize>) {
        let total = kept.jobs.len();
        let done = AtomicUsize::new(0);
        let outcomes = run_indexed(total, self.lanes, self.run.hooks.cancel, &|at| {
            let job = kept.jobs[at];
            let outcome = self.refine_one(state, screened, job, kept.refined.contains(&job));
            let count = done.fetch_add(1, Ordering::Relaxed) + 1;
            self.progress(
                ExploreStage::Refining,
                Some(state.jobs[job].family),
                count,
                total,
            );
            outcome
        });
        collect_outcomes(outcomes)
    }

    /// The probe refinement of one pool job: `probe_evaluations` evaluations from the seed with the
    /// optimizer seed of the job, measured and scored like a seed.
    ///
    /// `None` when the job has no stone, the refinement gave nothing or was refused by the gate, or
    /// the run was cancelled.
    fn probe_job(&self, state: &Collected, job: usize) -> Option<Probe> {
        let seed_stone = state.stone(job)?;
        let entry = &state.jobs[job];
        let target = state.plan.family(entry.family).target;
        let input = RefineInput {
            job: entry,
            stone: seed_stone,
            target,
            number: job,
        };
        let evaluations = self.run.config.budget.probe_evaluations;
        let (stone, facts, screen) =
            self.try_refine(&input, evaluations, self.first_seed(entry))?;
        let utility = self.screen_utility(target, &stone, &facts, &screen);
        Some(Probe {
            stone,
            facts,
            screen,
            utility,
        })
    }

    /// Probes the jobs of `pool` over the lanes. The result holds the probes that finished, by job.
    /// Progress counts from 0 of `total`.
    fn run_probes(
        &self,
        state: &Collected,
        pool: &[usize],
        total: usize,
        done: &AtomicUsize,
    ) -> BTreeMap<usize, Probe> {
        let results = run_indexed(pool.len(), self.lanes, self.run.hooks.cancel, &|at| {
            let job = pool[at];
            let probe = self.probe_job(state, job);
            let count = done.fetch_add(1, Ordering::Relaxed) + 1;
            self.progress(
                ExploreStage::Refining,
                Some(state.jobs[job].family),
                count,
                total,
            );
            probe
        });
        pool.iter()
            .zip(results)
            .filter_map(|(&job, result)| result.flatten().map(|probe| (job, probe)))
            .collect()
    }

    /// Finishes one kept seed from its better state, then tests its robustness.
    ///
    /// The start is the probe when it scored above the seed, else the seed. The continuation runs
    /// `finish.evaluations` evaluations (none: no continuation) with the optimizer seed
    /// `splitmix64(candidate_seed)` when the job was probed, `candidate_seed` when this is its only
    /// refinement. Its result replaces the start only when it scores above it.
    fn finish_one(
        &self,
        state: &Collected,
        screened: &[Option<Screened>],
        job: usize,
        finish: &Finish<'_>,
    ) -> Refined {
        let (Some(seed_stone), Some(first)) = (state.stone(job), screened[job].as_ref()) else {
            return Refined::Dropped;
        };
        let entry = &state.jobs[job];
        let target = state.plan.family(entry.family).target;
        let unprobed = Held {
            stone: seed_stone,
            facts: &first.facts,
            screen: &first.screen,
            utility: first.utility,
            refined: false,
        };
        let held = finish
            .probe
            .filter(|probe| probe.utility > first.utility)
            .map_or(unprobed, |probe| Held {
                stone: &probe.stone,
                facts: &probe.facts,
                screen: &probe.screen,
                utility: probe.utility,
                refined: true,
            });
        let input = RefineInput {
            job: entry,
            stone: held.stone,
            target,
            number: job,
        };
        let optimizer_seed = if finish.pooled {
            splitmix64(self.first_seed(entry))
        } else {
            self.first_seed(entry)
        };
        let better = self
            .try_refine(&input, finish.evaluations, optimizer_seed)
            .filter(|(stone, facts, screen)| {
                self.screen_utility(target, stone, facts, screen) > held.utility
            });
        let ran = better.is_some() || held.refined;
        let measured =
            better.unwrap_or_else(|| (held.stone.clone(), held.facts.clone(), held.screen.clone()));
        self.settle(&input, seed_stone, measured, ran)
    }

    /// Stage 6 with probes: probe the best seeds, keep the best by the better of seed and probe
    /// score, and finish the kept seeds from their better state. The run's base picks per family, a
    /// later design over every family ([`Picking`]).
    ///
    /// The finalists are in job order; the second list holds the jobs that were too sensitive to
    /// cutting error. Progress counts the probes and the kept seeds together.
    pub(super) fn refine_probed(
        &self,
        state: &Collected,
        screened: &[Option<Screened>],
    ) -> (Vec<Finalist>, Vec<usize>) {
        let budget = &self.run.config.budget;
        let picking = self.picking();
        let seeds = ranked_seeds(state, screened, |_| true);
        let refinable = ranked_seeds(state, screened, |job| {
            !state.jobs[job].seed.refine_tiers.is_empty()
        });
        let pool = picking.pool(&refinable, budget.probe_evaluations);
        let total = pool.len() + picking.kept(&seeds).len();
        let done = AtomicUsize::new(0);
        let probes = self.run_probes(state, &pool, total, &done);
        if self.cancelled() {
            return (Vec::new(), Vec::new());
        }
        let utilities: BTreeMap<usize, f32> = probes
            .iter()
            .map(|(&job, probe)| (job, probe.utility))
            .collect();
        let order = picking.kept(&probed_ranking(&seeds, &utilities));
        let pooled: BTreeSet<usize> = pool.iter().copied().collect();
        let spent =
            u32::try_from(pool.len().saturating_mul(budget.probe_evaluations)).unwrap_or(u32::MAX);
        let evaluations = continuations(
            &order,
            &pooled,
            picking.solves().saturating_sub(spent),
            budget.refine_evaluations,
            budget.probe_evaluations,
        );
        let mut jobs = order;
        jobs.sort_unstable();
        let outcomes = run_indexed(jobs.len(), self.lanes, self.run.hooks.cancel, &|at| {
            let job = jobs[at];
            let finish = Finish {
                probe: probes.get(&job),
                pooled: pooled.contains(&job),
                evaluations: evaluations.get(&job).copied().unwrap_or(0),
            };
            let outcome = self.finish_one(state, screened, job, &finish);
            let count = done.fetch_add(1, Ordering::Relaxed) + 1;
            self.progress(
                ExploreStage::Refining,
                Some(state.jobs[job].family),
                count,
                total,
            );
            outcome
        });
        collect_outcomes(outcomes)
    }
}
