//! Design Paths: finding different, cuttable ways to continue a stuck design.
//!
//! Optimize changes facet angles. This module asks a different question: which structurally
//! different designs exist near this one, that a cutter could really cut, and what does each cost.
//! It senses what is weak in the design ([`sense`]), tries a library of structural moves ([`moves`]),
//! throws away every candidate that cannot be cut as the base is ([`gate`]), scores the rest
//! ([`score`], [`utility`]), and returns a few paths chosen to differ ([`select`], [`search`]).
//!
//! Like Optimize, the module takes a `&Design` and returns inert data. It never mutates a design;
//! `History` stays the only mutator, and a path is applied by the editor as one undo step.
//!
//! # The pieces
//!
//! - [`types`]: every shared data type, the run request and the run result included.
//! - [`base`]: [`BaseAnalysis`], the base design analysed once per run.
//! - [`gate`]: the gate, ten steps every candidate passes at every stage.
//! - [`helpers`]: [`depth_candidates`], [`adopt_in_place`] and [`index_candidates`], and the
//!   rules the builders share with the gate.
//! - [`moves`]: the [`Move`] trait, the seed types and [`builtin_moves`].
//! - [`sense`], [`plan`], [`utility`], [`search`], [`select`], [`score`]: sensing, which weakness
//!   asks for which moves, the path utility, the search, the diversity selection, and the scoring.
//! - [`deep`]: the run of several steps, which chains moves and scores every step against the
//!   run's base.
//!
//! # Determinism
//!
//! Seeds are enumerated in a fixed order, every map is a `BTreeMap`, results of parallel lanes are
//! collected by index, and nothing here reads the clock. The same `(Design, material,
//! ExploreConfig)` gives the same result on one machine.
//!
//! Every threshold, band, scale and weight in this module is a start value until the owner's
//! calibration sessions.

pub mod base;
pub mod deep;
pub mod gate;
pub mod helpers;
pub mod moves;
mod observations;
pub mod plan;
mod realized;
pub mod score;
pub mod search;
pub mod select;
pub mod sense;
mod sense_measurement;
pub mod types;
pub mod utility;

#[cfg(test)]
mod tests;

pub use base::{BaseAnalysis, planes_hash};
pub use gate::{GATE_MIN_GIRDLE_FRACTION, check_stone, check_with};
pub use helpers::{
    MAX_INDEX_SETS, adopt_in_place, angle_is_safe, depth_candidates, index_candidates,
    new_angle_is_safe, next_free_name, relations_hold, settle_relations,
};
pub use moves::{Applicability, BuildRefusal, Move, MoveProposer, Seed, SeedLimits, builtin_moves};
pub use observations::{ExploreObservations, FinalistObservationBatch};
pub use plan::{
    BASE_SENSE_UNITS, BASE_SENSE_UNITS_WIDE, CONTROL_FAMILIES, ExplorePlan, FINAL_SCORE_UNITS,
    FINAL_SCORE_UNITS_WIDE, FamilyPlan, NOTHING_FIRED_SEEDS_PER_FAMILY, PlanCounts,
    REFINE_EVALUATION_UNITS, SCREEN_UNITS, default_target, moves_for,
};
pub use realized::{applied_tier_params, realized_params};
pub use score::{
    CandidateFacts, FinalScorer, LocalScorer, Perturbed, ROBUSTNESS_KEEP_FRACTION,
    ROBUSTNESS_STEP_DEG, ScoreFailure, ScreenFigures, ScreenKind, candidate_facts,
    candidate_inputs, final_figures, gain_survives, measure_local, perturbed_design, screen_design,
    screening_inputs, solve_closed,
};
pub use search::{
    ExploreRun, MIN_RATING_RANGE_DEG, candidate_seed, explore_design_run, explore_design_with,
    explore_further_run, pattern_goal_for, run_cache_key, run_cache_key_on,
};
pub use select::{Contender, SelectionRules, select_paths};
pub use sense::{
    DARK_POCKET_MIN_POSES, MeasuredFigures, ROCK_STACK_POSES, SensedStone,
    dark_pocket_min_poses_for, detect, goal_severity, measure_stone, measure_stone_observed,
    path_figures, reference_fire_index, sense_design, sense_design_observed, weakness_severity,
    weakness_severity_second_grid,
};
pub use types::{
    BaseSummary, BudgetPreset, CARRY_FLOOR, CARRY_START, Cost, DEFAULT_MAX_PATHS, ExploreBudget,
    ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreResult, ExploreStage,
    FamilyTried, GateFailure, GateFailureKind, GateRules, Gated, GatedStone, GirdleState,
    GuardedFigure, MAX_PATHS, MAX_STEPS, MaterialFacts, MoveFamily, MoveParams, NotTried,
    OutlineWall, Path, PathFigures, PathId, PathStep, QUICK_CARRY, QUICK_FAMILIES,
    QUICK_FINAL_SCORING_UNITS, QUICK_GATE_CHECKS, QUICK_KEEP_PER_FAMILY,
    QUICK_LATER_KEEP_PER_DESIGN, QUICK_LATER_PROBE_PER_DESIGN, QUICK_LATER_SEEDS_PER_FAMILY,
    QUICK_PROBE_EVALUATIONS, QUICK_PROBE_PER_FAMILY, QUICK_REFINE_EVALUATIONS, QUICK_REFINE_SCOPE,
    QUICK_REFINEMENT_SOLVES, QUICK_REFINEMENT_UNITS, QUICK_SCREENING_UNITS, QUICK_SEEDS_PER_FAMILY,
    QUICK_STEPS, QUICK_TOTAL_UNITS, QUICK_TOTAL_UNITS_WIDE, RefineScope, Region, STANDARD_CARRY,
    STANDARD_FAMILIES, STANDARD_FINAL_SCORING_UNITS, STANDARD_GATE_CHECKS,
    STANDARD_KEEP_PER_FAMILY, STANDARD_LATER_KEEP_PER_DESIGN, STANDARD_LATER_PROBE_PER_DESIGN,
    STANDARD_LATER_SEEDS_PER_FAMILY, STANDARD_PROBE_EVALUATIONS, STANDARD_PROBE_PER_FAMILY,
    STANDARD_REFINE_EVALUATIONS, STANDARD_REFINE_SCOPE, STANDARD_REFINEMENT_SOLVES,
    STANDARD_REFINEMENT_UNITS, STANDARD_SCREENING_UNITS, STANDARD_SEEDS_PER_FAMILY, STANDARD_STEPS,
    STANDARD_TOTAL_UNITS, STANDARD_TOTAL_UNITS_WIDE, ScoredOn, SenseInputs, SenseResult,
    ShapeFigures, Switch, Switches, THOROUGH_CARRY, THOROUGH_FAMILIES,
    THOROUGH_FINAL_SCORING_UNITS, THOROUGH_GATE_CHECKS, THOROUGH_KEEP_PER_FAMILY,
    THOROUGH_LATER_KEEP_PER_DESIGN, THOROUGH_LATER_PROBE_PER_DESIGN,
    THOROUGH_LATER_SEEDS_PER_FAMILY, THOROUGH_PROBE_EVALUATIONS, THOROUGH_PROBE_PER_FAMILY,
    THOROUGH_REFINE_EVALUATIONS, THOROUGH_REFINE_SCOPE, THOROUGH_REFINEMENT_SOLVES,
    THOROUGH_REFINEMENT_UNITS, THOROUGH_SCREENING_UNITS, THOROUGH_SEEDS_PER_FAMILY, THOROUGH_STEPS,
    THOROUGH_TOTAL_UNITS, THOROUGH_TOTAL_UNITS_WIDE, TILT_RATING_WIDE_DEG, TableUpFigures,
    TriedSummary, WarningCounts, Weakness, WeaknessKind, WeaknessValue,
};
pub use utility::{Utility, path_utility, target_gain};

/// The version of the Design Paths model, in cache keys and in the result.
///
/// Bump it when a detector, a move, the gate, the utility or the selection changes what a run
/// returns for the same input.
///
/// Version 2: the refinement is ranked on its probed score and may vary more tiers, a path may hold
/// several steps, and the budgets and the plan counts carry the new fields.
///
/// Version 3: S1 also fires on a face that is mostly the viewer's reflection, the gain on a
/// weakness past full severity counts, and the pavilion move clears the critical angle.
///
/// Version 4: S5 uses the calibrated small-tilt windowing limit.
pub const EXPLORE_MODEL_VERSION: u32 = 4;
