//! The user-visible search configuration and the evaluation budgets derived from it.

use crate::optimize::{
    multistart::{effective_starts as effective_starts_for, polished_starts, screening_draws},
    objective::{CANONICAL_LIGHTING_PRESET, ObjectiveWeights},
};
use pleochroma::optics::raytracer::LightingPreset;

#[cfg(doc)]
use super::{SearchHooks, optimize_design, run_search};
#[cfg(doc)]
use crate::optimize::options::OptimizeOptions;

/// User-visible search configuration.
///
/// `seed` is required rather than taken from the clock,
/// so one input always gives one result (see the "Determinism" section of the `optimize` module
/// docs, in `optimize/mod.rs`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OptimizeConfig {
    /// Weights blended into the objective score.
    pub weights: ObjectiveWeights,
    /// Seed for the search's deterministic pseudo-random choices.
    pub seed: u64,
    /// Approximate cap on the number of candidate evaluations this search will
    /// perform, regardless of whether it has converged -- the one knob that bounds
    /// wall-clock time directly. A soft cap: each tier decision evaluates its
    /// `+step`/`-step` pair together, checked once BEFORE a pair starts, so the
    /// true count can exceed this value by at most one pair (2). The row search a keep-look
    /// run may ask for ([`OptimizeOptions::row_search`]) is paid from this figure: it takes
    /// its share first and the per-tier stages get the rest.
    pub max_evaluations: usize,
    /// Initial per-tier angle step, in degrees, for the coordinate search. Halved each
    /// time a full sweep produces no accepted improvement, down to `min_step_deg`.
    pub initial_step_deg: f64,
    /// Smallest per-tier angle step, in degrees, before the coordinate search stops halving.
    pub min_step_deg: f64,
    /// The coordinate stage's own step threshold for handing off to the polish
    /// stage -- see [`optimize_design`]'s "Two stages" doc section. Once a sweep's
    /// halved `step_deg` first drops below this value, the coordinate stage stops
    /// early (rather than continuing to grind down to `min_step_deg`) and a
    /// deterministic Nelder-Mead simplex search takes over from its best point.
    /// `None` or a non-positive value disables the polish stage entirely, in which
    /// case the coordinate stage runs exactly as it did before this stage existed
    /// (see [`run_search`]'s own doc comment).
    pub polish_start_step_deg: Option<f64>,
    /// Caps the polish stage's own evaluation count, independent of
    /// `max_evaluations` (the coordinate stage's budget), and a hard cap: the stage
    /// never evaluates more often than this. `None` uses `3 *
    /// free_tier_indices(design).len() + 20` -- enough for the initial simplex (one
    /// evaluation per free tier) plus a modest number of reflect/expand/contract
    /// iterations. Has no effect when the polish stage is disabled.
    pub polish_max_evaluations: Option<usize>,
    /// The lighting the run toned under: the face-up tone is computed under this preset, and
    /// the result records it. Every figure and pattern term of the search is rated under the
    /// standard whatever it is, so it reaches a score only through a tone weight. Defaults to
    /// [`CANONICAL_LIGHTING_PRESET`], which the desktop app passes for every run, so that
    /// scores stay comparable between runs.
    pub lighting: LightingPreset,
    /// How many different starting arrangements the search tries; `0` and `1` (the
    /// default) run the single descent from the design itself, bit for bit as before
    /// this field existed. Above one the run screens extra starting points and splits
    /// [`Self::max_evaluations`] between the starts (see the parent module's "Several
    /// starts" section). Reduced automatically by [`effective_starts`] when the budget
    /// is too small to give every start a few sweeps.
    pub starts: usize,
    /// How many starts run side by side on their own threads in a multi-start run;
    /// `0` (the default) picks half of the available parallelism. The result never
    /// depends on this number. Ignored by a single-start run and on `wasm32`.
    pub max_lanes: usize,
}

impl Default for OptimizeConfig {
    fn default() -> Self {
        Self {
            weights: ObjectiveWeights::default(),
            seed: 0,
            max_evaluations: 200,
            initial_step_deg: 2.0,
            min_step_deg: 0.125,
            polish_start_step_deg: Some(0.5),
            polish_max_evaluations: None,
            lighting: CANONICAL_LIGHTING_PRESET,
            starts: 1,
            max_lanes: 0,
        }
    }
}

impl OptimizeConfig {
    /// This configuration with the values that would break a run replaced: a step that is
    /// not a finite positive number (which would end the descent on the budget alone, or
    /// skip it) takes its default, and a non-finite polish threshold switches the polish
    /// stage off. A valid configuration is returned unchanged.
    pub(in crate::optimize) fn sanitised(&self) -> Self {
        let defaults = Self::default();
        let positive = |value: f64, fallback: f64| {
            if value.is_finite() && value > 0.0 {
                value
            } else {
                fallback
            }
        };
        Self {
            initial_step_deg: positive(self.initial_step_deg, defaults.initial_step_deg),
            min_step_deg: positive(self.min_step_deg, defaults.min_step_deg),
            polish_start_step_deg: self.polish_start_step_deg.filter(|step| step.is_finite()),
            ..*self
        }
    }
}

/// How many starts a run with `config` and `free_tier_count` free tiers really uses.
///
/// [`OptimizeConfig::starts`] capped so every start gets at least `8 * free_tier_count`
/// evaluations (fewer than four sweeps), and never below one. `1` means the run is exactly the
/// single-start search.
#[must_use]
pub fn effective_starts(config: &OptimizeConfig, free_tier_count: usize) -> usize {
    effective_starts_for(config.starts, config.max_evaluations, free_tier_count)
}

/// The inclusive evaluation budget across both search stages for a design with
/// `free_tier_count` tiers free to move.
///
/// [`OptimizeConfig::max_evaluations`] (the coordinate stage) plus the polish
/// stage's own cap, computed the same way [`optimize_design`] itself would (`0`
/// when the polish stage is disabled) -- see
/// [`OptimizeConfig::polish_max_evaluations`]'s own default.
///
/// A caller reporting progress via [`SearchHooks::on_progress`]
/// needs this to show an honest "N of ~M evaluations" once the polish stage's own
/// evaluations are included in `N` -- `config.max_evaluations` alone would silently
/// exclude the polish stage's budget, reading as the counter blowing past its own
/// stated maximum.
///
/// For a multi-start run ([`effective_starts`] above one) the figure also holds the
/// screening draws (`4 * (starts - 1)`, at most 64) and one polish budget per polished
/// start; this function assumes one polished start (the default
/// [`OptimizeOptions::keep_candidates`]), [`inclusive_max_evaluations_for`] takes the
/// real one. A single-start run is unchanged.
#[must_use]
pub fn inclusive_max_evaluations(config: &OptimizeConfig, free_tier_count: usize) -> usize {
    inclusive_max_evaluations_for(config, 1, free_tier_count)
}

/// [`inclusive_max_evaluations`] for a request that keeps `keep_candidates` candidates.
///
/// A multi-start run polishes the best `max(1, keep_candidates)` of its starts, each
/// with its own polish budget. Identical to [`inclusive_max_evaluations`] for a
/// single-start run, whatever `keep_candidates` is.
#[must_use]
pub fn inclusive_max_evaluations_for(
    config: &OptimizeConfig,
    keep_candidates: usize,
    free_tier_count: usize,
) -> usize {
    let polish_max = config
        .polish_start_step_deg
        .filter(|&step| step > 0.0)
        .map_or(0, |_| {
            config
                .polish_max_evaluations
                .unwrap_or_else(|| default_polish_evaluations(free_tier_count))
        });
    let starts = effective_starts(config, free_tier_count);
    if starts <= 1 {
        return config.max_evaluations.saturating_add(polish_max);
    }
    config
        .max_evaluations
        .saturating_add(screening_draws(starts))
        .saturating_add(polished_starts(starts, keep_candidates).saturating_mul(polish_max))
}

/// The polish stage's evaluation cap when [`OptimizeConfig::polish_max_evaluations`] is
/// `None`: `3 * free_tier_count + 20`, saturating.
pub(super) const fn default_polish_evaluations(free_tier_count: usize) -> usize {
    free_tier_count.saturating_mul(3).saturating_add(20)
}
