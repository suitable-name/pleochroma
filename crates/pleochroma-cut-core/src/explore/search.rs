//! The search: stages 1 to 8 of blueprint 4.1, behind [`explore_design_with`] and
//! [`explore_further_with`].
//!
//! ```text
//! sense(base) -> plan -> seeds -> gate -> screen -> refine -> final score -> select
//! ```
//!
//! This file holds the run of one step, where every path is one structural move, and the expansion
//! of one design (stages 2 to 6) that the multi-step run repeats for every design it carries on. A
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
//! # Threads and determinism (blueprint 4.7, 7.3)
//!
//! Stages 3 to 7 run their items over `std::thread::scope` lanes ([`run_indexed`]); results are
//! collected by index and merged in index order, so the result does not depend on the lane count.
//! Every cut that depends on a count (the gate checks, the screenings, the refinements, the
//! finalists) is made by index before the work is dealt out, never by which lane was quick. Seeds of
//! the optimizer are `splitmix64` of the run seed, the family index and the seed index
//! ([`candidate_seed`]). Nothing reads the clock. `wasm32` has no threads: one lane, in order.
//!
//! # Cancel and progress (blueprint 4.6)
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

use super::{
    EXPLORE_MODEL_VERSION,
    base::{BaseAnalysis, read_stone},
    deep,
    gate::{GATE_MIN_GIRDLE_FRACTION, check_stone, root_guard},
    moves::{Move, MoveProposer, Seed, SeedLimits, builtin_moves},
    plan::{ExplorePlan, FINAL_SCORE_UNITS, FamilyPlan, SCREEN_UNITS},
    score::{
        CandidateFacts, FinalScorer, LocalScorer, Perturbed, ROBUSTNESS_STEP_DEG, ScoreFailure,
        ScreenFigures, ScreenKind, candidate_facts, candidate_inputs, final_figures, gain_survives,
        perturbed_design, screen_design, screening_inputs, solve_closed,
    },
    select::{BLOCK_SLOTS, Contender, SelectionRules, descriptor, figure_deltas, select_paths},
    sense::{MeasuredFigures, SensedStone, detect, reference_fire_index, sense_design},
    types::{
        BaseSummary, ExploreBudget, ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress,
        ExploreResult, ExploreStage, FamilyTried, GateFailure, GatedStone, GirdleState, MAX_PATHS,
        MAX_STEPS, MoveFamily, MoveParams, NotTried, Path, PathFigures, PathId, PathStep,
        RefineScope, ScoredOn, SenseInputs, SenseResult, ShapeFigures, TILT_RATING_WIDE_DEG,
        TableUpFigures, TriedSummary, Weakness, WeaknessKind,
    },
    utility::{Utility, new_facets_too_small, path_utility, target_gain},
};
use crate::{
    design::{Design, tier_hinges_in},
    optics_hints::SAFE_MARGIN_DEG,
    optimize::{
        MAX_SAFE_CANDIDATE_ANGLE_DEG, ObjectivePreset, OptimizeConfig, OptimizeOptions,
        PatternGoal, PatternTerm, SearchHooks, SearchStage, angle_is_variable, authoring_identity,
        canonical_environment, materialize_candidate, optimize_design_with,
    },
};
use pleochroma::{
    color::metrics::{
        PATTERN_MODEL_VERSION, PatternFigures, PatternRequest, TiltMeans, TiltWindow,
        evaluate_region_lightness_finished, evaluate_tilt_window_finished_threaded,
        small_tilt_windowing, tilt_window_means,
    },
    geometry::meet_solver::{Block, classify_blocks},
    optics::materials::GemMaterial,
};
use std::{
    cmp::Ordering as Compared,
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// The weight of the pattern term of a refinement, in objective points per unit of severity.
///
/// Start value until the calibration (the weight of the "Lively" tile of Optimize).
pub const REFINE_PATTERN_WEIGHT_START: f32 = 10.0;

/// How far a refinement may move an angle from the seed's, in degrees (blueprint 4.2).
///
/// Start value until the calibration.
pub const REFINE_ANGLE_SPAN_DEG: f64 = 3.0;

/// How far a refinement may move the angle of a tier that only the wider scope adds, in degrees.
///
/// Tiers the move made or changed keep [`REFINE_ANGLE_SPAN_DEG`]. Start value until the calibration.
pub const REFINE_NEIGHBOUR_SPAN_DEG: f64 = 1.5;

/// The narrowest rating range a run takes, in degrees: the small-tilt readings reach 20 degrees.
pub const MIN_RATING_RANGE_DEG: u16 = 20;

/// What a run is handed (contract 3.6): the request, the options, the extra seed sources, the hooks
/// and the place of the final scoring.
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
}

/// Explores continuations of `design` with the final scoring on this computer (blueprint 7.2).
///
/// `material` is the material as the run rates it (sized as Optimize sizes it). The design is never
/// changed. A design that does not solve or close returns a result with no paths and every family
/// "not applicable"; a cancelled run returns what finished.
#[must_use]
pub fn explore_design_with(
    design: &Design,
    material: &GemMaterial,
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
        },
    )
}

/// Explores further from the path `from` of `earlier` with the final scoring on this computer
/// (blueprint 4.8). `None` when `from` is not a path of `earlier`.
#[must_use]
pub fn explore_further_with(
    earlier: &ExploreResult,
    from: PathId,
    material: &GemMaterial,
    config: &ExploreConfig,
    options: &ExploreOptions,
    extra: &[&dyn MoveProposer],
    hooks: &ExploreHooks<'_>,
) -> Option<ExploreResult> {
    explore_further_run(
        earlier,
        from,
        material,
        &ExploreRun {
            config,
            options,
            extra,
            hooks,
            scorer: &LocalScorer,
        },
    )
}

/// [`explore_design_with`] with the final scoring behind `run.scorer`.
///
/// The one-place rule (blueprint 7.4): the first [`ScoreFailure::Unavailable`] makes the search call
/// [`FinalScorer::gave_up`] once, throw away every figure that scorer gave, and score the whole final
/// stage with [`LocalScorer`], the progress count starting again at 0 of the same total. The
/// result's `scored_on` is then [`ScoredOn::ThisComputer`].
#[must_use]
pub fn explore_design_run(
    design: &Design,
    material: &GemMaterial,
    run: &ExploreRun<'_>,
) -> ExploreResult {
    explore_from(design, material, run, None)
}

/// [`explore_further_with`] with the final scoring behind `run.scorer`.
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
/// index (blueprint 4.7).
#[must_use]
pub fn candidate_seed(run_seed: u64, family_index: usize, seed_index: usize) -> u64 {
    let family = u64::try_from(family_index).unwrap_or(u64::MAX);
    let seed = u64::try_from(seed_index).unwrap_or(u64::MAX);
    splitmix64(splitmix64(splitmix64(run_seed) ^ family) ^ seed)
}

/// The key of the run cache (blueprint 4.8): the authoring identity of the design, the material, the
/// request, the options and the two model versions, for a final scoring on this computer.
///
/// The lane count is not part of the key: the result does not depend on it.
#[must_use]
pub fn run_cache_key(
    design: &Design,
    material: &GemMaterial,
    config: &ExploreConfig,
    options: &ExploreOptions,
) -> u64 {
    run_cache_key_on(design, material, config, options, &ScoredOn::ThisComputer)
}

/// [`run_cache_key`] for a final scoring at `place`: a result scored on a render server is another
/// result.
#[must_use]
pub fn run_cache_key_on(
    design: &Design,
    material: &GemMaterial,
    config: &ExploreConfig,
    options: &ExploreOptions,
    place: &ScoredOn,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    authoring_identity(design)
        .unwrap_or_default()
        .hash(&mut hasher);
    format!("{material:?}").hash(&mut hasher);
    let config = ExploreConfig {
        max_lanes: None,
        ..*config
    };
    format!("{config:?}").hash(&mut hasher);
    format!("{options:?}").hash(&mut hasher);
    EXPLORE_MODEL_VERSION.hash(&mut hasher);
    PATTERN_MODEL_VERSION.hash(&mut hasher);
    format!("{place:?}").hash(&mut hasher);
    hasher.finish()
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
// Lanes
// ---------------------------------------------------------------------------------------------

/// The lanes and the threads one lane may use, from the request's `max_lanes`.
///
/// Without a request: half the available parallelism, as the optimizer does. Each lane gets the
/// machine's threads divided by the lanes.
#[cfg(not(target_arch = "wasm32"))]
fn lane_plan(max_lanes: Option<usize>) -> (usize, Option<usize>) {
    let machine = std::thread::available_parallelism().map_or(1, usize::from);
    let lanes = max_lanes
        .filter(|&wanted| wanted > 0)
        .unwrap_or_else(|| (machine / 2).max(1));
    (lanes, Some((machine / lanes).max(1)))
}

/// The `wasm32` arm of [`lane_plan`]: no threads, one lane.
#[cfg(target_arch = "wasm32")]
const fn lane_plan(_max_lanes: Option<usize>) -> (usize, Option<usize>) {
    (1, Some(1))
}

/// Runs `work(at)` for every `at` in `0..count` over at most `lanes` lanes and returns the results
/// by index; an index not run (`stop` was true when it came up) is `None`.
///
/// Indices are handed out in order, so the work done before a stop is a prefix of the indices up to
/// the lanes in flight, and a result is the same for any lane count.
#[cfg(not(target_arch = "wasm32"))]
fn run_indexed<T: Send>(
    count: usize,
    lanes: usize,
    stop: &(dyn Fn() -> bool + Sync),
    work: &(dyn Fn(usize) -> T + Sync),
) -> Vec<Option<T>> {
    let next = AtomicUsize::new(0);
    let lane_work = || {
        let mut done: Vec<(usize, T)> = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            if at >= count || stop() {
                break;
            }
            done.push((at, work(at)));
        }
        done
    };
    let lanes = lanes.clamp(1, count.max(1));
    let collected: Vec<(usize, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (1..lanes).map(|_| scope.spawn(lane_work)).collect();
        let mut all = lane_work();
        for handle in handles {
            match handle.join() {
                Ok(part) => all.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        all
    });
    let mut results: Vec<Option<T>> = (0..count).map(|_| None).collect();
    for (at, value) in collected {
        if let Some(slot) = results.get_mut(at) {
            *slot = Some(value);
        }
    }
    results
}

/// The `wasm32` arm of [`run_indexed`]: the items run in order on this thread.
#[cfg(target_arch = "wasm32")]
fn run_indexed<T: Send>(
    count: usize,
    _lanes: usize,
    stop: &(dyn Fn() -> bool + Sync),
    work: &(dyn Fn(usize) -> T + Sync),
) -> Vec<Option<T>> {
    let mut results: Vec<Option<T>> = Vec::with_capacity(count);
    for at in 0..count {
        results.push(if stop() { None } else { Some(work(at)) });
    }
    results
}

/// The first of each distinct hash in `chosen`, and for every entry of `chosen` the place of its
/// hash's first in that list: two items that solve to one stone are measured once.
pub(super) fn dedupe_by_hash(
    chosen: &[usize],
    hash_of: impl Fn(usize) -> u64,
) -> (Vec<usize>, Vec<usize>) {
    let mut unique: Vec<usize> = Vec::new();
    let mut first: BTreeMap<u64, usize> = BTreeMap::new();
    let mut alias: Vec<usize> = Vec::with_capacity(chosen.len());
    for &item in chosen {
        let place = *first.entry(hash_of(item)).or_insert_with(|| {
            unique.push(item);
            unique.len() - 1
        });
        alias.push(place);
    }
    (unique, alias)
}

// ---------------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------------

/// Why a run ended before it had a base to work on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Early {
    /// The design does not solve or its solid does not close.
    Failed,
    /// The cancel hook stopped the run during stage 1.
    Cancelled,
}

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

/// The seeds that go on: the sorted job numbers, and the ones that may be refined.
struct Kept {
    jobs: Vec<usize>,
    refined: BTreeSet<usize>,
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

/// How stage 6 picks the probe pool and the kept set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Picking {
    /// Step 1: the best of each family, dealt rank by rank ([`probe_pool`], [`kept_jobs`]).
    PerFamily {
        /// Probes per family.
        probes: usize,
        /// Kept seeds per family (never fewer than one).
        keep: usize,
        /// The most finalists the final scoring pays for.
        cap: usize,
        /// The refinement solves of the stage.
        solves: u32,
    },
    /// A later design: the best over every family ([`node_probe_pool`], [`node_kept_jobs`]).
    PerNode {
        /// Probes of the design.
        probes: usize,
        /// Children kept.
        keep: usize,
        /// The refinement solves of the design ([`node_solves`]).
        solves: u32,
    },
}

impl Picking {
    /// The probe pool of `refinable` at `evaluations` solves per probe.
    #[must_use]
    pub(super) fn pool(self, refinable: &[Ranked], evaluations: usize) -> Vec<usize> {
        match self {
            Self::PerFamily { probes, solves, .. } => {
                probe_pool(refinable, probes, solves, evaluations)
            }
            Self::PerNode { probes, solves, .. } => {
                node_probe_pool(refinable, probes, solves, evaluations)
            }
        }
    }

    /// The kept jobs of `ranked`, best first.
    #[must_use]
    pub(super) fn kept(self, ranked: &[Ranked]) -> Vec<usize> {
        match self {
            Self::PerFamily { keep, cap, .. } => kept_jobs(ranked, keep, cap),
            Self::PerNode { keep, .. } => node_kept_jobs(ranked, keep),
        }
    }

    /// The refinement solves of the stage.
    #[must_use]
    pub(super) const fn solves(self) -> u32 {
        match self {
            Self::PerFamily { solves, .. } | Self::PerNode { solves, .. } => solves,
        }
    }
}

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

/// A finalist with its full figures, utility and selection entry.
struct Scored {
    finalist: usize,
    figures: PathFigures,
    utility: Utility,
    contender: Contender,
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

/// The rating range of a run: the request's, kept between [`MIN_RATING_RANGE_DEG`] and 90.
fn rating_range(config: &ExploreConfig) -> u16 {
    config
        .tilt_rating_range_deg
        .clamp(MIN_RATING_RANGE_DEG, TILT_RATING_WIDE_DEG)
}

/// What the screening has to trace for a base with these weaknesses.
fn screen_kind_for(weaknesses: &[Weakness]) -> ScreenKind {
    let fired = |kind: WeaknessKind| weaknesses.iter().any(|weakness| weakness.kind == kind);
    ScreenKind {
        full_table_up: fired(WeaknessKind::LowContrast) || fired(WeaknessKind::WeakFire),
        region_lightness: fired(WeaknessKind::DarkCenter),
    }
}

/// The facts of the base, read from its analysis, with `shape` as the sensing holds it.
fn base_facts(base: &BaseAnalysis, shape: ShapeFigures) -> CandidateFacts {
    CandidateFacts {
        warnings: base.warnings.clone(),
        girdle_level: base.girdle_level.clone(),
        yield_report: base.yield_report.clone(),
        shape,
    }
}

/// The sensing of a design with full figures `stored` (a path of an earlier run, or a design a
/// multi-step run carries on) as a new base: the detectors on those figures.
///
/// Traces only what the stored figures lack: the tilt window when the run rates over a wider range
/// than the stored one, the region lightness of an absorbing material, and the reference fire
/// index.
fn sense_stored(
    analysis: &BaseAnalysis,
    stored: &PathFigures,
    material: &GemMaterial,
    range: u16,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<SenseResult> {
    if cancel() {
        return None;
    }
    let sensed = SensedStone::of(&analysis.design, &analysis.solved, &analysis.planes);
    let mut figures = stored.clone();
    if range > figures.tilt_rating_range_deg {
        figures.tilt = evaluate_tilt_window_finished_threaded(
            sensed.finished(),
            material,
            canonical_environment(),
            None,
            range,
            &AtomicBool::new(false),
        )?;
    } else {
        figures.tilt.max_tilt_deg = range;
    }
    figures.tilt_means = tilt_window_means(&figures.tilt);
    figures.small_tilt_windowing_pct = small_tilt_windowing(&figures.tilt);
    figures.tilt_rating_range_deg = range;
    let region_lightness = if analysis.material.absorbs {
        Some(evaluate_region_lightness_finished(
            sensed.finished(),
            material,
            canonical_environment(),
            None,
            cancel,
        )?)
    } else {
        None
    };
    let inputs = SenseInputs {
        figures,
        warnings: analysis.warnings.clone(),
        cut_meets: analysis.cut_meets.clone(),
        girdle_level: analysis.girdle_level.clone(),
        yield_report: analysis.yield_report.clone(),
        material: analysis.material.clone(),
        reference_fire_index: reference_fire_index(material),
        region_lightness,
    };
    let weaknesses = detect(&inputs);
    Some(SenseResult { inputs, weaknesses })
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
        Err(early) => early_result(design, run, early),
    }
}

/// The result of a run that never had a base.
fn early_result(design: &Design, run: &ExploreRun<'_>, early: Early) -> ExploreResult {
    let range = rating_range(run.config);
    let tier_count = design.tiers.len();
    ExploreResult {
        base: BaseSummary {
            figures: empty_figures(range, tier_count),
            floating: Vec::new(),
            girdle: GirdleState::None,
            tier_count,
            facet_count: 0,
        },
        weaknesses: Vec::new(),
        paths: Vec::new(),
        tried: TriedSummary {
            families: MoveFamily::ALL
                .iter()
                .map(|&family| FamilyTried::skipped(family, NotTried::NotApplicable))
                .collect(),
        },
        stopped_early: early == Early::Cancelled,
        model_version: EXPLORE_MODEL_VERSION,
        tilt_rating_range_deg: range,
        scored_on: run.scorer.place(),
    }
}

/// Figures of nothing, for the base of a run that never had one.
fn empty_figures(range: u16, tier_count: usize) -> PathFigures {
    PathFigures {
        table_up: TableUpFigures {
            brilliance_pct: 0.0,
            fire_index: 0.0,
            scintillation_pct: 0.0,
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            doubling_arcmin: 0.0,
            aset: None,
            fire_and_scintillation_measured: false,
        },
        pattern: PatternFigures::default(),
        pattern_second_grid: PatternFigures::default(),
        dark_pocket_pct: 0.0,
        small_tilt_windowing_pct: None,
        tilt: TiltWindow {
            max_tilt_deg: range,
            axes: Vec::new(),
        },
        tilt_means: TiltMeans {
            brilliance: 0.0,
            windowing: 0.0,
            extinction: 0.0,
        },
        tilt_rating_range_deg: range,
        shape: ShapeFigures {
            volumetric_yield: None,
            carat_weight: None,
            depth_pct: None,
            table_width_pct: None,
            crown_height_pct: None,
            pavilion_depth_pct: None,
            girdle_thickness_pct: None,
            facet_count: 0,
            tier_count,
            smallest_facet_area_w2: None,
            smallest_facet_mm: None,
        },
    }
}

/// The slot of a block in a block mask: crown 0, pavilion 1, girdle 2.
const fn block_slot(block: Block) -> usize {
    match block {
        Block::Crown => 0,
        Block::Pavilion => 1,
        Block::Girdle => 2,
    }
}

/// The blocks a candidate touches against the base: those of its new or changed tiers and of the
/// tiers it removed.
pub(super) fn touched_blocks(base: &BaseAnalysis, candidate: &Design) -> [bool; BLOCK_SLOTS] {
    let blocks = classify_blocks(&candidate.meet_tier_inputs());
    let mut touched = [false; BLOCK_SLOTS];
    for (at, tier) in candidate.tiers.iter().enumerate() {
        let old = candidate
            .tier_id_at(at)
            .and_then(|id| base.design.index_of_tier_id(id))
            .and_then(|from| base.design.tiers.get(from));
        let changed = old.is_none_or(|held| {
            held.angle_deg.to_bits() != tier.angle_deg.to_bits() || held.indices != tier.indices
        });
        if changed && let Some(&block) = blocks.get(at) {
            touched[block_slot(block)] = true;
        }
    }
    for (at, &block) in base.blocks.iter().enumerate() {
        let kept = base
            .design
            .tier_id_at(at)
            .is_some_and(|id| candidate.index_of_tier_id(id).is_some());
        if !kept {
            touched[block_slot(block)] = true;
        }
    }
    touched
}

/// The pattern term a refinement of a path that addresses `kind` carries.
fn pattern_term_for(kind: WeaknessKind) -> Option<PatternTerm> {
    pattern_goal_for(kind).map(|goal| PatternTerm {
        goal,
        weight: REFINE_PATTERN_WEIGHT_START,
        request: PatternRequest::screening(),
    })
}

/// The tiers a refinement of `seed` may vary under `scope`, as positions in the seed's design.
///
/// `Seed` is the seed's `refine_tiers`. `Blocks` adds every variable tier whose block is one the move
/// touched ([`touched_blocks`] against `base`). `Stone` is every variable tier.
#[must_use]
pub(super) fn refine_tier_set(
    scope: RefineScope,
    base: &BaseAnalysis,
    seed: &Seed,
) -> BTreeSet<usize> {
    let mut tiers = seed.refine_tiers.clone();
    let design = &seed.design;
    match scope {
        RefineScope::Seed => {}
        RefineScope::Blocks => {
            let touched = touched_blocks(base, design);
            let blocks = classify_blocks(&design.meet_tier_inputs());
            for (at, tier) in design.tiers.iter().enumerate() {
                let in_touched = blocks
                    .get(at)
                    .is_some_and(|&block| touched[block_slot(block)]);
                if in_touched && angle_is_variable(tier.angle_deg) {
                    tiers.insert(at);
                }
            }
        }
        RefineScope::Stone => {
            for (at, tier) in design.tiers.iter().enumerate() {
                if angle_is_variable(tier.angle_deg) {
                    tiers.insert(at);
                }
            }
        }
    }
    tiers
}

/// The positions of the tiers whose angle differs, by bits, between `before` and `after`.
///
/// A refinement changes angles only, so the positions of the two designs match.
#[must_use]
pub(super) fn changed_tiers(before: &Design, after: &Design) -> BTreeSet<usize> {
    before
        .tiers
        .iter()
        .zip(&after.tiers)
        .enumerate()
        .filter(|(_, (old, new))| old.angle_deg.to_bits() != new.angle_deg.to_bits())
        .map(|(at, _)| at)
        .collect()
}

/// The tiers the cutting-error test moves: the seed's `refine_tiers`, and with a scope wider than
/// `Seed` and a refinement that ran, every tier whose angle the refinement changed.
#[must_use]
fn robustness_tiers(
    scope: RefineScope,
    job: &Job,
    seed_stone: &GatedStone,
    stone: &GatedStone,
    refined: bool,
) -> BTreeSet<usize> {
    let mut tiers = job.seed.refine_tiers.clone();
    if refined && scope != RefineScope::Seed {
        tiers.extend(changed_tiers(&seed_stone.design, &stone.design));
    }
    tiers
}

/// The jobs of `ranked` dealt rank by rank across the families, at most `per_family` of each, cut to
/// `cap`.
///
/// Within a family the order is utility descending, then the lower job number; the families deal in
/// the order of their index. The result is in dealing order.
#[must_use]
pub(super) fn deal_by_family(ranked: &[Ranked], per_family: usize, cap: usize) -> Vec<usize> {
    let mut lists: BTreeMap<usize, Vec<&Ranked>> = BTreeMap::new();
    for entry in ranked {
        lists.entry(entry.family).or_default().push(entry);
    }
    for list in lists.values_mut() {
        list.sort_by(|a, b| {
            b.utility
                .total_cmp(&a.utility)
                .then_with(|| a.job.cmp(&b.job))
        });
    }
    let mut order: Vec<usize> = Vec::new();
    for rank in 0..per_family {
        order.extend(
            lists
                .values()
                .filter_map(|list| list.get(rank).map(|entry| entry.job)),
        );
    }
    order.truncate(cap);
    order
}

/// The probe pool: per family the best `per_family` screened jobs, dealt rank by rank, cut to what
/// `solves` pays for at `evaluations` solves each.
#[must_use]
pub(super) fn probe_pool(
    ranked: &[Ranked],
    per_family: usize,
    solves: u32,
    evaluations: usize,
) -> Vec<usize> {
    let cap = usize::try_from(solves)
        .unwrap_or(usize::MAX)
        .checked_div(evaluations)
        .unwrap_or(0);
    deal_by_family(ranked, per_family, cap)
}

/// `seeds` ranked by the better of each job's seed utility and its probed utility in `probed`.
///
/// A job without a probe keeps its seed utility.
#[must_use]
pub(super) fn probed_ranking(seeds: &[Ranked], probed: &BTreeMap<usize, f32>) -> Vec<Ranked> {
    seeds
        .iter()
        .map(|entry| Ranked {
            utility: probed
                .get(&entry.job)
                .map_or(entry.utility, |&probe| entry.utility.max(probe)),
            ..*entry
        })
        .collect()
}

/// The kept jobs of `ranked` in dealing order: the best `keep_per_family` of each family (never
/// fewer than one), dealt rank by rank and cut to the `finalist_cap` the final scoring pays for.
#[must_use]
pub(super) fn kept_jobs(
    ranked: &[Ranked],
    keep_per_family: usize,
    finalist_cap: usize,
) -> Vec<usize> {
    deal_by_family(ranked, keep_per_family.max(1), finalist_cap)
}

/// The evaluations each kept job still gets, by job, from the `solves_left` after the probes.
///
/// `order` is the kept jobs in dealing order. A job of the probe pool (`pooled`) continues for
/// `refine - probe` evaluations, any other job refines for `refine`. The first in line are paid for;
/// a job that no longer fits is skipped. A job with nothing to do has no entry.
#[must_use]
pub(super) fn continuations(
    order: &[usize],
    pooled: &BTreeSet<usize>,
    solves_left: u32,
    refine: usize,
    probe: usize,
) -> BTreeMap<usize, usize> {
    let mut left = solves_left;
    let mut paid = BTreeMap::new();
    for &job in order {
        let evaluations = if pooled.contains(&job) {
            refine.saturating_sub(probe)
        } else {
            refine
        };
        let cost = u32::try_from(evaluations).unwrap_or(u32::MAX);
        if cost > 0 && cost <= left {
            left -= cost;
            paid.insert(job, evaluations);
        }
    }
    paid
}

/// The signed angle range a refinement may search a tier of `angle_deg` in: within `span_deg` of it
/// ([`REFINE_ANGLE_SPAN_DEG`] or [`REFINE_NEIGHBOUR_SPAN_DEG`]), a pavilion tier kept
/// `SAFE_MARGIN_DEG` above the critical angle.
#[must_use]
pub(super) fn refine_bounds(angle_deg: f64, critical_deg: f64, span_deg: f64) -> (f64, f64) {
    let magnitude = angle_deg.abs();
    let mut low = magnitude - span_deg;
    let high = (magnitude + span_deg).min(MAX_SAFE_CANDIDATE_ANGLE_DEG - 0.5);
    if angle_deg < 0.0 {
        low = low.max(critical_deg + SAFE_MARGIN_DEG);
    }
    low = low.clamp(0.5, high);
    if angle_deg < 0.0 {
        (-high, -low)
    } else {
        (low, high)
    }
}

/// The best `count` jobs of `ranked` over every family: utility descending, then the lower job.
#[must_use]
pub(super) fn best_jobs(ranked: &[Ranked], count: usize) -> Vec<usize> {
    let mut order: Vec<&Ranked> = ranked.iter().collect();
    order.sort_by(|a, b| {
        b.utility
            .total_cmp(&a.utility)
            .then_with(|| a.job.cmp(&b.job))
    });
    order
        .into_iter()
        .take(count)
        .map(|entry| entry.job)
        .collect()
}

/// The probe pool of a later design: the best `count` jobs over every family, cut to what `solves`
/// pays for at `evaluations` solves each.
#[must_use]
pub(super) fn node_probe_pool(
    ranked: &[Ranked],
    count: usize,
    solves: u32,
    evaluations: usize,
) -> Vec<usize> {
    let cap = usize::try_from(solves)
        .unwrap_or(usize::MAX)
        .checked_div(evaluations)
        .unwrap_or(0);
    best_jobs(ranked, count.min(cap))
}

/// The kept jobs of a later design, best first: the best `keep` over every family, with no
/// one-per-family rule.
#[must_use]
pub(super) fn node_kept_jobs(ranked: &[Ranked], keep: usize) -> Vec<usize> {
    best_jobs(ranked, keep)
}

/// The refinement solves of one later design: its probes, and the rest of the evaluations of every
/// kept child.
#[must_use]
pub(super) fn node_solves(budget: &ExploreBudget) -> u32 {
    let probes = budget
        .later_probe_per_design
        .saturating_mul(budget.probe_evaluations);
    let rest = budget.later_keep_per_design.saturating_mul(
        budget
            .refine_evaluations
            .saturating_sub(budget.probe_evaluations),
    );
    u32::try_from(probes.saturating_add(rest)).unwrap_or(u32::MAX)
}

/// The jobs whose stone hash in `hashes` (`None`: no stone) is already in `visited`.
#[must_use]
pub(super) fn seen_jobs(hashes: &[Option<u64>], visited: &BTreeSet<u64>) -> Vec<usize> {
    hashes
        .iter()
        .enumerate()
        .filter(|(_, hash)| hash.is_some_and(|value| visited.contains(&value)))
        .map(|(job, _)| job)
        .collect()
}

/// What a screening traces for both `a` and `b`: each trace either asks for.
#[must_use]
pub(super) const fn combined_kind(a: ScreenKind, b: ScreenKind) -> ScreenKind {
    ScreenKind {
        full_table_up: a.full_table_up || b.full_table_up,
        region_lightness: a.region_lightness || b.region_lightness,
    }
}

/// The sign of the change of the facet count from `base` to `now`: -1, 0 or 1.
#[must_use]
pub(super) fn facet_sign(base: usize, now: usize) -> i32 {
    match now.cmp(&base) {
        Compared::Less => -1,
        Compared::Equal => 0,
        Compared::Greater => 1,
    }
}

impl<'a> Search<'a> {
    /// Stage 1: the base analysis, its sensing and its screening score.
    fn begin(
        design: &Design,
        material: &'a GemMaterial,
        run: &'a ExploreRun<'a>,
        from: Option<&Path>,
    ) -> Result<Self, Early> {
        let range = rating_range(run.config);
        let cancel = run.hooks.cancel;
        let (lanes, threads) = lane_plan(run.config.max_lanes);
        let steps = run.config.budget.steps.clamp(1, MAX_STEPS);
        (run.hooks.on_progress)(ExploreProgress {
            stage: ExploreStage::Sensing,
            family: None,
            done: 0,
            total: 1,
            step: 1,
            steps,
        });
        let analysis = BaseAnalysis::build(design, material).ok_or(Early::Failed)?;
        let sensed = from.map_or_else(
            || sense_design(design, material, range, None, cancel),
            |path| sense_stored(&analysis, &path.figures, material, range, cancel),
        );
        let Some(sense) = sensed else {
            return Err(if cancel() {
                Early::Cancelled
            } else {
                Early::Failed
            });
        };
        (run.hooks.on_base)(&sense);
        let kind = screen_kind_for(&sense.weaknesses);
        let screen = screen_design(
            &analysis.design,
            &analysis.solved,
            material,
            kind,
            None,
            cancel,
        )
        .ok_or(Early::Cancelled)?;
        let facts = base_facts(&analysis, sense.inputs.figures.shape);
        let base_screen =
            screening_inputs(&sense.inputs, &analysis.cut_meets, &facts, &screen, range);
        (run.hooks.on_progress)(ExploreProgress {
            stage: ExploreStage::Sensing,
            family: None,
            done: 1,
            total: 1,
            step: 1,
            steps,
        });
        Ok(Self {
            material,
            run,
            range,
            lanes,
            threads,
            base: analysis.with_sense(sense.clone()),
            sense,
            kind,
            base_screen,
            prefix: from.map_or_default(|path| path.chain.clone()),
            parent: from.map(|path| path.id),
            root: None,
            step: 1,
            steps,
        })
    }

    /// The search of a design a multi-step run carries on, for its expansion in `step`.
    ///
    /// `stone` is the design as gated and `figures` its full figures, which it is sensed from as
    /// "Explore Further" senses a path. Its screenings trace what the run's base and its own
    /// weaknesses both ask for. `run` is the root's request with the design's own optimizer seed and
    /// later-step seed count; `girdle_in_chain` says whether the chain so far holds a girdle move.
    /// `None` when the design does not solve or the run was cancelled.
    pub(super) fn begin_node(
        root: &'a Self,
        run: &'a ExploreRun<'a>,
        stone: &GatedStone,
        figures: &PathFigures,
        girdle_in_chain: bool,
        step: usize,
    ) -> Option<Self> {
        let cancel = run.hooks.cancel;
        let analysis = BaseAnalysis::build(&stone.design, root.material)?;
        let sense = sense_stored(&analysis, figures, root.material, root.range, cancel)?;
        let kind = combined_kind(root.kind, screen_kind_for(&sense.weaknesses));
        let screen = screen_design(
            &analysis.design,
            &analysis.solved,
            root.material,
            kind,
            None,
            cancel,
        )?;
        let facts = base_facts(&analysis, sense.inputs.figures.shape);
        let base_screen = screening_inputs(
            &sense.inputs,
            &analysis.cut_meets,
            &facts,
            &screen,
            root.range,
        );
        Some(Self {
            material: root.material,
            run,
            range: root.range,
            lanes: root.lanes,
            threads: root.threads,
            base: analysis.with_sense(sense.clone()),
            sense,
            kind,
            base_screen,
            prefix: Vec::new(),
            parent: root.parent,
            root: Some(Root {
                base: &root.base,
                girdle_in_chain,
            }),
            step,
            steps: root.steps,
        })
    }

    /// The screening inputs of this search's design at `kind`: its own when `kind` is its kind,
    /// else a new screening. `None` when the run was cancelled.
    pub(super) fn base_screen_as(&self, kind: ScreenKind) -> Option<SenseInputs> {
        if kind == self.kind {
            return Some(self.base_screen.clone());
        }
        let screen = screen_design(
            &self.base.design,
            &self.base.solved,
            self.material,
            kind,
            None,
            self.run.hooks.cancel,
        )?;
        let facts = base_facts(&self.base, self.sense.inputs.figures.shape);
        Some(screening_inputs(
            &self.sense.inputs,
            &self.base.cut_meets,
            &facts,
            &screen,
            self.range,
        ))
    }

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
            return self.finish(state, Vec::new(), true);
        }
        let (scores, place) = self.score_stage(&finalists);
        state.scored_on = place;
        let paths = self.choose(&state, &finalists, &scores);
        let stopped = self.cancelled();
        self.finish(state, paths, stopped)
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
                let facts = candidate_facts(stone)?;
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

    // -----------------------------------------------------------------------------------------
    // Stage 6: keep, refine, robustness
    // -----------------------------------------------------------------------------------------

    /// The kept seeds of a run without probes: the best of each family by screening utility, never
    /// fewer than one per family that has a screened seed, cut to what the final scoring budget pays
    /// for. Those first in line are the ones refinement is paid for.
    fn keep_set(&self, state: &Collected, screened: &[Option<Screened>]) -> Kept {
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
    pub(super) fn finalist_cap(&self) -> usize {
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
        let hinges = tier_hinges_in(design, &input.stone.solved, &reading.planes, &reading.mesh);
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
        let facts = candidate_facts(&stone)?;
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
    fn refine_stage(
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
    fn refine_probed(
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

    // -----------------------------------------------------------------------------------------
    // Stage 7: the final score
    // -----------------------------------------------------------------------------------------

    /// Measures `stones` with `scorer` over the lanes, counting progress of step `step` from 0.
    ///
    /// The second value is whether the scorer said it is unavailable; the stage then stops handing
    /// out work. An entry is `None` for a stone that was not measured.
    pub(super) fn final_stage(
        &self,
        scorer: &dyn FinalScorer,
        stones: &[&GatedStone],
        step: usize,
    ) -> (Vec<Option<MeasuredFigures>>, bool) {
        let total = stones.len();
        self.progress_at(step, ExploreStage::Scoring, None, 0, total);
        let unavailable = AtomicBool::new(false);
        let done = AtomicUsize::new(0);
        let halted = || self.cancelled() || unavailable.load(Ordering::Relaxed);
        let results = run_indexed(total, self.lanes, &halted, &|at| {
            let measured = scorer.measure_with_threads(
                stones[at],
                self.material,
                self.range,
                self.threads,
                self.run.hooks.cancel,
            );
            match measured {
                Ok(figures) => {
                    let count = done.fetch_add(1, Ordering::Relaxed) + 1;
                    self.progress_at(step, ExploreStage::Scoring, None, count, total);
                    Some(figures)
                }
                Err(ScoreFailure::Unavailable) => {
                    unavailable.store(true, Ordering::Relaxed);
                    None
                }
                Err(ScoreFailure::Cancelled) => None,
            }
        });
        (
            results.into_iter().map(Option::flatten).collect(),
            unavailable.load(Ordering::Relaxed),
        )
    }

    /// The full figures of every finalist, and where they were measured (the one-place rule).
    fn score_stage(&self, finalists: &[Finalist]) -> (Vec<Option<MeasuredFigures>>, ScoredOn) {
        let all: Vec<usize> = (0..finalists.len()).collect();
        let (unique, alias) = dedupe_by_hash(&all, |at| finalists[at].stone.gated.planes_hash);
        let stones: Vec<&GatedStone> = unique.iter().map(|&at| &finalists[at].stone).collect();
        let scorer = self.run.scorer;
        let (mut figures, unavailable) = self.final_stage(scorer, &stones, self.step);
        let mut place = scorer.place();
        if unavailable {
            scorer.gave_up();
            place = ScoredOn::ThisComputer;
            figures = if self.cancelled() {
                vec![None; stones.len()]
            } else {
                self.final_stage(&LocalScorer, &stones, self.step).0
            };
        }
        let per_finalist = alias
            .iter()
            .map(|&at| figures.get(at).cloned().flatten())
            .collect();
        (per_finalist, place)
    }

    // -----------------------------------------------------------------------------------------
    // Stage 8: selection and the result
    // -----------------------------------------------------------------------------------------

    /// The utility, guards and selection entry of one finalist; `None` when guard 8 drops it.
    fn evaluate(
        &self,
        state: &Collected,
        at: usize,
        finalist: &Finalist,
        measured: MeasuredFigures,
    ) -> Option<Scored> {
        let (figures, region_lightness) = final_figures(measured, &finalist.facts);
        if new_facets_too_small(self.base.tier_count(), &figures.shape) {
            return None;
        }
        let inputs = candidate_inputs(
            &self.sense.inputs,
            &finalist.stone.gated.meets,
            &finalist.facts,
            figures.clone(),
            region_lightness,
        );
        let family = state.jobs[finalist.job].family;
        let target = state.plan.family(family).target;
        let utility = path_utility(&self.sense.inputs, &inputs, target, &self.others_of(target));
        let facet_change = facet_sign(
            self.sense.inputs.figures.shape.facet_count,
            figures.shape.facet_count,
        );
        let families = BTreeSet::from([family]);
        let vector = descriptor(
            &families,
            touched_blocks(&self.base, &finalist.stone.design),
            facet_change,
            figure_deltas(&self.sense.inputs.figures, &figures),
        );
        let contender = Contender {
            family,
            lead_family: family,
            chain_families: families,
            steps: 1,
            prefixes: Vec::new(),
            target,
            utility: utility.utility,
            gain: utility.gain,
            guards: utility.guards.clone(),
            descriptor: vector,
            planes_hash: finalist.stone.gated.planes_hash,
        };
        Some(Scored {
            finalist: at,
            figures,
            utility,
            contender,
        })
    }

    /// The path of a selected finalist.
    fn make_path(&self, state: &Collected, finalist: &Finalist, item: &Scored, id: PathId) -> Path {
        let job = &state.jobs[finalist.job];
        let mut gated = finalist.stone.gated.clone();
        gated.shape = finalist.facts.shape;
        Path {
            id,
            parent: self.parent,
            family: job.family,
            params: job.seed.params.clone(),
            chain: extend_chain(&self.prefix, &job.seed.params),
            steps: vec![PathStep {
                family: job.family,
                params: job.seed.params.clone(),
                design: finalist.stone.design.clone(),
                utility: item.utility.utility,
                full_figures: true,
                figures: Some(item.figures.clone()),
            }],
            design: finalist.stone.design.clone(),
            addresses: item.contender.target,
            figures: item.figures.clone(),
            base_figures: self.sense.inputs.figures.clone(),
            gated,
            utility: item.utility.utility,
            costs: item.utility.costs.clone(),
        }
    }

    /// Scores every finalist that has full figures, runs the selection and builds the paths.
    fn choose(
        &self,
        state: &Collected,
        finalists: &[Finalist],
        scores: &[Option<MeasuredFigures>],
    ) -> Vec<Path> {
        self.progress(ExploreStage::Choosing, None, 0, 1);
        let mut evaluated: Vec<Scored> = Vec::new();
        for (at, finalist) in finalists.iter().enumerate() {
            let Some(measured) = scores.get(at).and_then(Option::as_ref) else {
                continue;
            };
            evaluated.extend(self.evaluate(state, at, finalist, measured.clone()));
        }
        let contenders: Vec<Contender> = evaluated
            .iter()
            .map(|item| item.contender.clone())
            .collect();
        let order: Vec<WeaknessKind> = self
            .sense
            .weaknesses
            .iter()
            .map(|weakness| weakness.kind)
            .collect();
        let rules = SelectionRules {
            max_paths: self.run.config.max_paths.clamp(1, MAX_PATHS),
            nothing_fired: state.plan.nothing_fired,
            weakness_order: &order,
        };
        let paths = select_paths(&contenders, &rules)
            .into_iter()
            .enumerate()
            .map(|(place, picked)| {
                let item = &evaluated[picked];
                let id = PathId(u32::try_from(place).unwrap_or(u32::MAX));
                self.make_path(state, &finalists[item.finalist], item, id)
            })
            .collect();
        self.progress(ExploreStage::Choosing, None, 1, 1);
        paths
    }

    /// The result of a run of one step.
    fn finish(&self, state: Collected, paths: Vec<Path>, stopped_early: bool) -> ExploreResult {
        let tried = tried_summary(&state, &paths);
        let place = state.scored_on;
        self.result(tried, paths, stopped_early, place)
    }

    /// The result of a run with this search's design as its base.
    pub(super) fn result(
        &self,
        tried: TriedSummary,
        paths: Vec<Path>,
        stopped_early: bool,
        scored_on: ScoredOn,
    ) -> ExploreResult {
        ExploreResult {
            base: BaseSummary {
                figures: self.sense.inputs.figures.clone(),
                floating: self.base.floating.clone(),
                girdle: self.base.girdle_state(),
                tier_count: self.base.tier_count(),
                facet_count: self.base.shape.facet_count,
            },
            weaknesses: self.sense.weaknesses.clone(),
            paths,
            tried,
            stopped_early,
            model_version: EXPLORE_MODEL_VERSION,
            tilt_rating_range_deg: self.range,
            scored_on,
        }
    }
}

/// What one expansion tried, per family, without the paths: seeds, gate failures, too sensitive and
/// same as earlier. `shown` and `worse` stay 0 until [`settle_tried`].
#[must_use]
pub(super) fn tried_counts(state: &Collected) -> TriedSummary {
    let families = MoveFamily::ALL
        .iter()
        .map(|&family| {
            let entry = state.plan.family(family);
            if let Some(reason) = entry.skipped {
                return FamilyTried::skipped(family, reason);
            }
            let mut tried = FamilyTried::tried(family);
            for (at, _) in state
                .jobs
                .iter()
                .enumerate()
                .filter(|(_, job)| job.family == family)
            {
                tried.seeds += 1;
                if let Some(Some(Err(failure))) = state.gates.get(at) {
                    *tried.gate_failures.entry(failure.kind).or_insert(0) += 1;
                }
            }
            tried.too_sensitive = state
                .fragile
                .iter()
                .filter(|&&job| state.jobs[job].family == family)
                .count();
            tried.same_as_earlier = state
                .same
                .iter()
                .filter(|&&job| state.jobs[job].family == family)
                .count();
            tried
        })
        .collect();
    TriedSummary { families }
}

/// Fills `shown` (the paths whose last move is of the family) and `worse` of every tried family.
///
/// The summary then adds up: every seed of a tried family is a gate failure, too sensitive, the
/// same as an earlier stone, a path shown, or counted under `worse` (every other way a seed ends
/// without a path: not screened, not kept, not carried on, dropped by a guard or by the selection).
pub(super) fn settle_tried(summary: &mut TriedSummary, paths: &[Path]) {
    for tried in summary
        .families
        .iter_mut()
        .filter(|tried| tried.not_tried.is_none())
    {
        tried.shown = paths
            .iter()
            .filter(|path| path.family == tried.family)
            .count();
        tried.worse = tried.seeds.saturating_sub(
            tried.gate_failure_count() + tried.too_sensitive + tried.same_as_earlier + tried.shown,
        );
    }
}

/// What a run of one step tried, per family; it adds up as [`settle_tried`] says.
fn tried_summary(state: &Collected, paths: &[Path]) -> TriedSummary {
    let mut summary = tried_counts(state);
    settle_tried(&mut summary, paths);
    summary
}
