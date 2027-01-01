//! The search: stages 1 to 8, behind [`explore_design_run`] and
//! [`explore_further_run`].
//!
//! ```text
//! sense(base) -> plan -> seeds -> gate -> screen -> refine -> final score -> select
//! ```
//!
//! This file holds the run of one step, where every path is one structural move, and the expansion
//! of one design (stages 2 to 5; `refine` has stage 6) that the multi-step run repeats for every design it carries on. A
//! budget with `steps` above 1 hands the run to [`super::deep`] after stage 1.
//!
//! 1. **Sense** the base ([`sense_design`]; for "Explore Further" the stored figures of the path, see
//!    [`explore_further_run`]), then its screening score, which every screening is compared with.
//! 2. **Plan** ([`ExplorePlan`]): which families, how many seeds each.
//! 3. **Seeds**: each tried family emits its seeds in its fixed order; extra proposers add theirs.
//! 4. **Gate** every seed ([`check_stone`]); failures are counted per family and kind. A later
//!    design of a multi-step run also holds its children to the run's base (`root_guard`).
//! 5. **Screen** the survivors ([`screen_design`], 14 units each) and keep the best of each family.
//!    In a multi-step run a child whose stone the run has seen before is not screened: it counts as
//!    the same as earlier.
//! 6. **Refine**, probe first. When the budget has `probe_per_family` above 0, the best seeds of each
//!    family by screening utility get a short probe refinement; the kept seeds are the best of each
//!    family by the better of seed and probe score, and each continues from its better state for the
//!    rest of its evaluations. With no probes the kept seeds are the best of each family by screening
//!    utility and are refined once. A later design of a multi-step run probes and keeps the best of
//!    its children over every family (`Picking`). A refinement varies the tiers of the budget's
//!    `refine_scope` (the seed's `refine_tiers`, plus the variable tiers of the blocks the move
//!    touched, or every variable tier), gates the result again, and tests its robustness to a 0.3
//!    degree cutting error (guard 4) on `refine_tiers` and every tier the refinement changed. A
//!    refinement the gate refuses falls back to its starting state.
//! 7. **Final score** of every finalist through the [`FinalScorer`] seam, with the one-place rule.
//! 8. **Select** ([`select_paths`]), then assemble the result and the tried summary.
//!
//! # Threads and determinism
//!
//! Stages 3 to 7 run their items over `std::thread::scope` lanes ([`run_indexed`]); results are
//! collected by index and merged in index order, so the result does not depend on the lane count.
//! Every cut that depends on a count (the gate checks, the screenings, the refinements, the
//! finalists) is made by index before the work is dealt out, never by which lane was quick. Seeds of
//! the optimizer are `splitmix64` of the run seed, the family index and the seed index
//! ([`candidate_seed`]). Nothing reads the clock. `wasm32` has no threads: one lane, in order.
//!
//! # Cancel and progress
//!
//! `hooks.cancel` is polled between seeds, between items of every stage, inside the measurements
//! and, through the optimizer's progress callback, between refinement evaluations. A cancelled run
//! keeps every finalist that finished its final score, selects among them and says `stopped_early`.
//! `hooks.on_progress` gets counted work per stage with the stage's own total.
//!
//! # Caches
//!
//! Two seeds that solve to the same stone ([`super::types::Gated::planes_hash`]) are screened once
//! and scored once. The run cache across runs is the app's: [`run_cache_key`] is its key.
//!
//! # Start values
//!
//! Every constant is a start value until the owner's calibration sessions.
//!
//! [`select_paths`]: super::select::select_paths

mod key;
#[cfg(test)]
mod lane_tests;
mod lanes;
mod rank;
mod refine;
mod report;
mod scoring;
mod start;
mod tiers;

#[cfg(test)]
pub(super) use key::run_cache_key_in_model;
pub use key::{run_cache_key, run_cache_key_on};
pub(super) use lanes::dedupe_by_hash;
use lanes::run_indexed;
pub(super) use rank::{
    Picking, continuations, facet_sign, kept_jobs, node_solves, probed_ranking, refine_bounds,
    seen_jobs,
};
#[cfg(test)]
pub(super) use rank::{deal_by_family, node_kept_jobs, node_probe_pool, probe_pool};
pub(super) use report::{settle_tried, tried_counts};
#[cfg(test)]
pub(super) use tiers::changed_tiers;
pub(super) use tiers::{refine_tier_set, touched_blocks};

use super::{
    EXPLORE_MODEL_VERSION,
    base::BaseAnalysis,
    deep,
    gate::{check_stone, root_guard},
    moves::{Move, MoveProposer, Seed, SeedLimits, builtin_moves},
    plan::{ExplorePlan, FamilyPlan, SCREEN_UNITS},
    realized,
    score::{
        CandidateFacts, FinalScorer, LocalScorer, ScreenFigures, ScreenKind, candidate_facts,
        screen_design, screening_inputs,
    },
    types::{
        ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreResult, ExploreStage,
        GateFailure, GatedStone, MoveFamily, MoveParams, Path, PathId, ScoredOn, SenseInputs,
        SenseResult, WeaknessKind,
    },
    utility::path_utility,
};
use crate::{design::Design, optimize::PatternGoal};
use pleochroma::optics::materials::GemMaterial;
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicUsize, Ordering},
};

/// The weight of the pattern term of a refinement, in objective points per unit of severity.
///
/// Start value until the calibration (the weight of the "Lively" tile of Optimize).
pub const REFINE_PATTERN_WEIGHT_START: f32 = 10.0;

/// How far a refinement may move an angle from the seed's, in degrees.
///
/// Start value until the calibration.
pub const REFINE_ANGLE_SPAN_DEG: f64 = 3.0;

/// How far a refinement may move the angle of a tier that only the wider scope adds, in degrees.
///
/// Tiers the move made or changed keep [`REFINE_ANGLE_SPAN_DEG`]. Start value until the calibration.
pub const REFINE_NEIGHBOUR_SPAN_DEG: f64 = 1.5;

/// The narrowest rating range a run takes, in degrees: the small-tilt readings reach 20 degrees.
pub const MIN_RATING_RANGE_DEG: u16 = 20;

/// What a run is handed (contract 3.6): the request, the options, the extra seed sources, the hooks,
/// the specific gravity and the place of the final scoring.
#[derive(Clone, Copy)]
pub struct ExploreRun<'a> {
    /// The request of the run.
    pub config: &'a ExploreConfig,
    /// What the run may do to the design.
    pub options: &'a ExploreOptions,
    /// Extra seed sources; their seeds pass the same gate, scoring, guards and selection.
    pub extra: &'a [&'a dyn MoveProposer],
    /// Cancel, progress and the base hook.
    pub hooks: &'a ExploreHooks<'a>,
    /// Where the full measurement of a finalist happens.
    pub scorer: &'a dyn FinalScorer,
    /// The specific gravity of the material the run weighs its stones in (every path keeps the
    /// base design's material), for the carat estimate of the base and of every path. `None`
    /// gives no weight. It changes no optical figure, score or ranking.
    pub specific_gravity: Option<f64>,
}

/// Explores continuations of `design` with the final scoring on this computer.
///
/// `material` is the material as the run rates it (sized as Optimize sizes it);
/// `specific_gravity` is [`ExploreRun::specific_gravity`]. The design is never changed. A design that does not solve or close
/// returns a result with no paths and every family "not applicable"; a cancelled run returns what
/// finished.
#[must_use]
pub fn explore_design_with(
    design: &Design,
    material: &GemMaterial,
    specific_gravity: Option<f64>,
    config: &ExploreConfig,
    options: &ExploreOptions,
    extra: &[&dyn MoveProposer],
    hooks: &ExploreHooks<'_>,
) -> ExploreResult {
    explore_design_run(
        design,
        material,
        &ExploreRun {
            config,
            options,
            extra,
            hooks,
            scorer: &LocalScorer,
            specific_gravity,
        },
    )
}

/// [`explore_design_with`] with the final scoring behind `run.scorer`.
///
/// The one-place rule. A scorer that returns an invalid measurement or
/// [`super::score::ScoreFailure::Unavailable`] makes the search call
/// [`FinalScorer::gave_up`] once, throw away every figure that scorer gave, and score the whole final
/// stage with [`LocalScorer`], the progress count starting again at 0 of the same total. The
/// result's `scored_on` is then [`ScoredOn::ThisComputer`]. A stone that no scorer can measure
/// ([`super::score::ScoreFailure::InvalidStone`]) drops out alone; the scorer stays.
#[must_use]
pub fn explore_design_run(
    design: &Design,
    material: &GemMaterial,
    run: &ExploreRun<'_>,
) -> ExploreResult {
    explore_from(design, material, run, None)
}

/// Explores further from the path `from` of `earlier`, with the final scoring
/// behind `run.scorer`. `None` when `earlier` used another Design Paths model or does not hold
/// the path `from`.
///
/// The new base is the design of the path. Its weaknesses are the detectors' answer on the figures
/// the path stored, so stage 1 traces nothing but the base's screening score, the reference stone's
/// fire (per material), the region lightness (for an absorbing material) and, when the new run rates
/// over a wider range than the stored one, the tilt window. Every path of the result has
/// `parent: Some(from)` and a chain that starts with the parent's chain.
#[must_use]
pub fn explore_further_run(
    earlier: &ExploreResult,
    from: PathId,
    material: &GemMaterial,
    run: &ExploreRun<'_>,
) -> Option<ExploreResult> {
    if earlier.model_version != EXPLORE_MODEL_VERSION {
        return None;
    }
    let path = earlier.paths.iter().find(|path| path.id == from)?;
    Some(explore_from(&path.design, material, run, Some(path)))
}

// ---------------------------------------------------------------------------------------------
// Keys and seeds
// ---------------------------------------------------------------------------------------------

/// One step of the splitmix64 generator.
#[must_use]
pub(super) const fn splitmix64(state: u64) -> u64 {
    let mut value = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

/// The optimizer seed of one candidate: splitmix64 of the run seed, the family index and the seed
/// index.
#[must_use]
pub fn candidate_seed(run_seed: u64, family_index: usize, seed_index: usize) -> u64 {
    let family = u64::try_from(family_index).unwrap_or(u64::MAX);
    let seed = u64::try_from(seed_index).unwrap_or(u64::MAX);
    splitmix64(splitmix64(splitmix64(run_seed) ^ family) ^ seed)
}

/// The pattern goal the term of a refinement pulls on for a path that addresses `kind`; `None` for a
/// weakness without a goal, which refines without a term.
#[must_use]
pub const fn pattern_goal_for(kind: WeaknessKind) -> Option<PatternGoal> {
    match kind {
        WeaknessKind::ViewerReflection => Some(PatternGoal::CenterObserver),
        WeaknessKind::OneNoteCenter => Some(PatternGoal::CenterEvenness),
        WeaknessKind::Static => Some(PatternGoal::CenterStatic),
        WeaknessKind::WeakSparkle => Some(PatternGoal::FaceSparkle),
        WeaknessKind::SmallTiltWindow => Some(PatternGoal::SmallTiltWindow),
        WeaknessKind::DarkPocket => Some(PatternGoal::DarkPocket),
        WeaknessKind::CoarseCenter
        | WeaknessKind::LowContrast
        | WeaknessKind::WeakFire
        | WeaknessKind::YieldOrDepth
        | WeaknessKind::Cuttability
        | WeaknessKind::DarkCenter => None,
    }
}

/// The chain of a path: the parent's chain, then the last move.
#[must_use]
pub(super) fn extend_chain(prefix: &[MoveParams], last: &MoveParams) -> Vec<MoveParams> {
    let mut chain = prefix.to_vec();
    chain.push(last.clone());
    chain
}

// ---------------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------------

/// One seed with the family and the place it came from.
pub(super) struct Job {
    /// The family that made the seed.
    pub(super) family: MoveFamily,
    /// The position in the family's list; the seed index of the optimizer seed.
    ordinal: usize,
    /// The seed.
    pub(super) seed: Seed,
}

/// What the gate said of a seed.
type GateOutcome = Result<GatedStone, GateFailure>;

/// What the stages collect on the way, to build the result from.
pub(super) struct Collected {
    plan: ExplorePlan,
    pub(super) jobs: Vec<Job>,
    gates: Vec<Option<GateOutcome>>,
    fragile: Vec<usize>,
    /// The jobs whose gated stone the run had seen before: not screened, "same as earlier".
    same: BTreeSet<usize>,
    scored_on: ScoredOn,
}

impl Collected {
    /// The gated stone of job `job`, when it passed the gate.
    fn stone(&self, job: usize) -> Option<&GatedStone> {
        match self.gates.get(job) {
            Some(Some(Ok(stone))) => Some(stone),
            _ => None,
        }
    }
}

/// A screened seed: its facts, its screening figures and the utility they give.
struct Screened {
    facts: CandidateFacts,
    screen: ScreenFigures,
    utility: f32,
}

/// A screened seed as the stage-6 rankings see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Ranked {
    /// The job number.
    pub(super) job: usize,
    /// The index of the job's family ([`MoveFamily::index`]).
    pub(super) family: usize,
    /// The utility the ranking goes by.
    pub(super) utility: f32,
}

/// A candidate that goes to the final score.
pub(super) struct Finalist {
    /// The job number.
    pub(super) job: usize,
    /// The final state: the seed's stone or a refinement of it.
    pub(super) stone: GatedStone,
    /// Its facts.
    pub(super) facts: CandidateFacts,
    /// Its screening figures.
    pub(super) screen: ScreenFigures,
}

/// What stages 2 to 6 of one design give: the collected state, the finalists in job order, and
/// whether the cancel hook stopped the expansion.
pub(super) struct Expansion {
    /// The plan, the seeds, the gate outcomes and the counts of the tried summary.
    pub(super) state: Collected,
    /// The kept, robust children.
    pub(super) finalists: Vec<Finalist>,
    /// Whether the run was cancelled during the expansion.
    pub(super) cancelled: bool,
}

/// What a later design of a multi-step run knows of the run's base.
#[derive(Clone, Copy)]
struct Root<'a> {
    /// The analysis of the run's base, for the root guard.
    base: &'a BaseAnalysis,
    /// Whether a step of the chain so far is a girdle move.
    girdle_in_chain: bool,
}

/// The base of a run, or a later design of a multi-step run, with everything its stages share.
pub(super) struct Search<'a> {
    /// The material as the run rates it.
    pub(super) material: &'a GemMaterial,
    /// The request, the options, the hooks and the scorer.
    pub(super) run: &'a ExploreRun<'a>,
    /// The rating range.
    pub(super) range: u16,
    lanes: usize,
    threads: Option<usize>,
    /// The analysis of the design this search expands.
    pub(super) base: BaseAnalysis,
    /// Its sensing.
    pub(super) sense: SenseResult,
    /// What its screenings trace.
    pub(super) kind: ScreenKind,
    base_screen: SenseInputs,
    /// The chain of the path an "Explore Further" run starts from.
    pub(super) prefix: Vec<MoveParams>,
    /// That path.
    pub(super) parent: Option<PathId>,
    /// The run's base, for a later design of a multi-step run; `None` for the run's base itself.
    root: Option<Root<'a>>,
    /// The step this search expands for, from 1.
    pub(super) step: usize,
    /// The steps of the run.
    pub(super) steps: usize,
}

/// The run of `design`, from a path of an earlier run or not.
fn explore_from(
    design: &Design,
    material: &GemMaterial,
    run: &ExploreRun<'_>,
    from: Option<&Path>,
) -> ExploreResult {
    match Search::begin(design, material, run, from) {
        Ok(search) if search.steps > 1 => deep::run(&search),
        Ok(search) => search.execute(),
        Err(early) => start::early_result(design, run, early),
    }
}

impl Search<'_> {
    /// Whether the run was cancelled.
    pub(super) fn cancelled(&self) -> bool {
        (self.run.hooks.cancel)()
    }

    /// Reports counted progress of this search's step.
    fn progress(&self, stage: ExploreStage, family: Option<MoveFamily>, done: usize, total: usize) {
        self.progress_at(self.step, stage, family, done, total);
    }

    /// Reports counted progress of step `step`.
    pub(super) fn progress_at(
        &self,
        step: usize,
        stage: ExploreStage,
        family: Option<MoveFamily>,
        done: usize,
        total: usize,
    ) {
        (self.run.hooks.on_progress)(ExploreProgress {
            stage,
            family,
            done,
            total,
            step,
            steps: self.steps,
        });
    }

    /// The fired weaknesses of the base other than `target`: the severities that are guarded.
    fn others_of(&self, target: WeaknessKind) -> Vec<WeaknessKind> {
        self.sense
            .weaknesses
            .iter()
            .map(|weakness| weakness.kind)
            .filter(|&kind| kind != target)
            .collect()
    }

    /// Stages 2 to 8 of a run of one step.
    fn execute(&self) -> ExploreResult {
        let Expansion {
            mut state,
            finalists,
            cancelled,
        } = self.expand(&mut BTreeSet::new());
        if cancelled {
            return self.finish(state, Vec::new(), true, Vec::new());
        }
        let mut batches = Vec::new();
        let (scores, place) = self.score_stage(&finalists, &mut batches);
        state.scored_on = place;
        let paths = self.choose(&state, &finalists, &scores);
        let stopped = self.cancelled();
        self.finish(state, paths, stopped, batches)
    }

    /// Stages 2 to 6 of this search's design: plan, seeds, gate, screen, probe, keep, refine and
    /// the robustness test.
    ///
    /// `visited` holds the stones the run has seen: a child whose gated stone is in it is not
    /// screened ("same as earlier"); every screened stone and every finalist's stone is added. A
    /// run of one step passes an empty set.
    pub(super) fn expand(&self, visited: &mut BTreeSet<u64>) -> Expansion {
        let moves = builtin_moves();
        let plan = ExplorePlan::build_for(
            &self.sense.weaknesses,
            self.run.options,
            &self.run.config.budget,
            &|family| {
                moves
                    .iter()
                    .find(|candidate| candidate.family() == family)
                    .is_some_and(|candidate| candidate.applies(&self.base).is_some())
            },
        );
        let jobs = self.generate(&plan, &moves);
        let mut state = Collected {
            plan,
            jobs,
            gates: Vec::new(),
            fragile: Vec::new(),
            same: BTreeSet::new(),
            scored_on: self.run.scorer.place(),
        };
        state.gates = self.gate_jobs(&state.jobs);
        if self.cancelled() {
            return Expansion {
                state,
                finalists: Vec::new(),
                cancelled: true,
            };
        }
        let hashes: Vec<Option<u64>> = (0..state.jobs.len())
            .map(|job| state.stone(job).map(|stone| stone.gated.planes_hash))
            .collect();
        state.same = seen_jobs(&hashes, visited).into_iter().collect();
        let screened = self.screen_survivors(&state);
        visited.extend(
            screened
                .iter()
                .zip(&hashes)
                .filter_map(|(entry, &hash)| entry.as_ref().and(hash)),
        );
        if self.cancelled() {
            return Expansion {
                state,
                finalists: Vec::new(),
                cancelled: true,
            };
        }
        let (finalists, fragile) =
            if self.root.is_none() && self.run.config.budget.probe_per_family == 0 {
                // No probes (Quick): keep by screening utility and refine once, as a run always did.
                let kept = self.keep_set(&state, &screened);
                self.refine_stage(&state, &screened, &kept)
            } else {
                self.refine_probed(&state, &screened)
            };
        state.fragile = fragile;
        visited.extend(
            finalists
                .iter()
                .map(|finalist| finalist.stone.gated.planes_hash),
        );
        Expansion {
            state,
            finalists,
            cancelled: self.cancelled(),
        }
    }

    // -----------------------------------------------------------------------------------------
    // Stage 3: seeds
    // -----------------------------------------------------------------------------------------

    /// The seeds of one tried family, at most its share.
    fn family_seeds(&self, entry: &FamilyPlan, moves: &[Box<dyn Move>]) -> Vec<Seed> {
        let Some(family_move) = moves
            .iter()
            .find(|candidate| candidate.family() == entry.family)
        else {
            return Vec::new();
        };
        let limits = SeedLimits {
            max_seeds: entry.max_seeds,
            options: self.run.options.clone(),
        };
        let mut seeds = family_move.seeds(&self.base, &limits);
        seeds.truncate(entry.max_seeds);
        seeds
    }

    /// Adds the seeds of the extra proposers to the families that are tried, up to each family's
    /// share. A seed of a family that is not tried is dropped.
    fn add_extra(&self, plan: &ExplorePlan, by_family: &mut [Vec<Seed>]) {
        let limits = SeedLimits {
            max_seeds: self.run.config.budget.seeds_per_family,
            options: self.run.options.clone(),
        };
        for proposer in self.run.extra {
            if self.cancelled() {
                break;
            }
            for seed in proposer.propose(&self.base, &limits) {
                let entry = plan.family(seed.family());
                let list = &mut by_family[entry.family.index()];
                if entry.is_tried() && list.len() < entry.max_seeds {
                    list.push(seed);
                }
            }
        }
    }

    /// Every seed of the run, in the order of the families and then of each family's own list.
    fn generate(&self, plan: &ExplorePlan, moves: &[Box<dyn Move>]) -> Vec<Job> {
        let tried: Vec<&FamilyPlan> = plan.tried().collect();
        let lists = run_indexed(tried.len(), self.lanes, self.run.hooks.cancel, &|at| {
            self.family_seeds(tried[at], moves)
        });
        let mut by_family: Vec<Vec<Seed>> = vec![Vec::new(); MoveFamily::ALL.len()];
        for (entry, list) in tried.iter().zip(lists) {
            by_family[entry.family.index()] = list.unwrap_or_default();
        }
        self.add_extra(plan, &mut by_family);
        let total: usize = by_family.iter().map(Vec::len).sum();
        self.progress(ExploreStage::Trying, None, 0, total);
        by_family
            .into_iter()
            .enumerate()
            .flat_map(|(at, seeds)| {
                let family = MoveFamily::ALL[at];
                seeds
                    .into_iter()
                    .enumerate()
                    .map(move |(ordinal, seed)| Job {
                        family,
                        ordinal,
                        seed,
                    })
            })
            .collect()
    }

    // -----------------------------------------------------------------------------------------
    // Stage 4: the gate
    // -----------------------------------------------------------------------------------------

    /// The gate of a child `design` made by `family`: the gate against this search's design, then,
    /// for a later design of a multi-step run, the root guard against the run's base. A girdle move
    /// in the chain so far or in this child lets the outline change.
    fn gate(&self, design: &Design, family: MoveFamily) -> GateOutcome {
        let rules = self.run.options.gate_rules();
        let stone = check_stone(&self.base, design, family, rules)?;
        if let Some(root) = self.root {
            let girdle = root.girdle_in_chain || family.changes_outline();
            root_guard(root.base, &stone, rules, girdle)?;
        }
        Ok(stone)
    }

    /// Gates every seed. An entry is `None` for a seed the cancel hook kept from being gated.
    fn gate_jobs(&self, jobs: &[Job]) -> Vec<Option<GateOutcome>> {
        let done = AtomicUsize::new(0);
        let total = jobs.len();
        run_indexed(total, self.lanes, self.run.hooks.cancel, &|at| {
            let job = &jobs[at];
            let outcome = self.gate(&job.seed.design, job.family);
            let count = done.fetch_add(1, Ordering::Relaxed) + 1;
            self.progress(ExploreStage::Trying, Some(job.family), count, total);
            outcome
        })
    }

    // -----------------------------------------------------------------------------------------
    // Stage 5: screening
    // -----------------------------------------------------------------------------------------

    /// The utility of a screened seed against the base's screening score.
    fn rank(
        &self,
        state: &Collected,
        job: usize,
        facts: &CandidateFacts,
        screen: &ScreenFigures,
    ) -> Option<Screened> {
        let stone = state.stone(job)?;
        let target = state.plan.family(state.jobs[job].family).target;
        let utility = self.screen_utility(target, stone, facts, screen);
        Some(Screened {
            facts: facts.clone(),
            screen: screen.clone(),
            utility,
        })
    }

    /// The utility of a screened stone against the base's screening score, for the weakness
    /// `target`: the same measure for a seed and for a refinement of it.
    fn screen_utility(
        &self,
        target: WeaknessKind,
        stone: &GatedStone,
        facts: &CandidateFacts,
        screen: &ScreenFigures,
    ) -> f32 {
        let inputs = screening_inputs(
            &self.sense.inputs,
            &stone.gated.meets,
            facts,
            screen,
            self.range,
        );
        path_utility(&self.base_screen, &inputs, target, &self.others_of(target)).utility
    }

    /// Screens the survivors of the gate, as many as the screening budget pays for, in job order.
    /// The result is indexed by job; a seed that was not screened is `None`.
    fn screen_survivors(&self, state: &Collected) -> Vec<Option<Screened>> {
        let budget = &self.run.config.budget;
        let cap = usize::try_from(budget.screening_units / SCREEN_UNITS).unwrap_or(usize::MAX);
        let chosen: Vec<usize> = (0..state.jobs.len())
            .filter(|&job| state.stone(job).is_some() && !state.same.contains(&job))
            .take(cap)
            .collect();
        let hash_of = |job: usize| state.stone(job).map_or(0, |stone| stone.gated.planes_hash);
        let (unique, alias) = dedupe_by_hash(&chosen, hash_of);
        let total = state.jobs.len() + unique.len();
        let done = AtomicUsize::new(state.jobs.len());
        let cancel = self.run.hooks.cancel;
        let measured: Vec<Option<(CandidateFacts, ScreenFigures)>> =
            run_indexed(unique.len(), self.lanes, cancel, &|at| {
                let job = unique[at];
                let stone = state.stone(job)?;
                let facts = candidate_facts(stone, self.run.specific_gravity)?;
                let figures = screen_design(
                    &stone.design,
                    &stone.solved,
                    self.material,
                    self.kind,
                    self.threads,
                    cancel,
                )?;
                let count = done.fetch_add(1, Ordering::Relaxed) + 1;
                self.progress(
                    ExploreStage::Trying,
                    Some(state.jobs[job].family),
                    count,
                    total,
                );
                Some((facts, figures))
            })
            .into_iter()
            .map(Option::flatten)
            .collect();
        let mut screened: Vec<Option<Screened>> = (0..state.jobs.len()).map(|_| None).collect();
        for (&job, &place) in chosen.iter().zip(&alias) {
            if let Some(Some((facts, figures))) = measured.get(place) {
                screened[job] = self.rank(state, job, facts, figures);
            }
        }
        screened
    }
}
