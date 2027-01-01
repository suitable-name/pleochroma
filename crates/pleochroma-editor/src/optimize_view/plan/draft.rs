//! The two halves of a run: the form is read and checked without a solve, then the draft is
//! completed against the solved design.

use super::{
    CANDIDATE_SEPARATION_DEG, CUSTOM_PRESET_INDEX, DEFAULT_GIRDLE_FRACTION, LIVELY_PRESET_INDEX,
    MAX_CANDIDATES, MAX_STARTS, RunForm, RunPlan, SOLVE_FIRST_TEXT, measure_anchor_hinges,
    parse_budget, parse_seed, validate_selection, weights_for_preset,
};
use crate::{
    optimize_view::{
        Toggle, parse_optimize_weights,
        ranges::{RangeInput, check_ranges, range_bounds},
    },
    rating::RATING_LIGHTING,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{
    Design, OptimizeConfig, OptimizeOptions, free_tier_indices_with,
    optimize::{lively_pattern_term, lively_tile_term},
};
use std::collections::BTreeSet;

/// The Optimize form, read and checked. It still waits for the solved design.
#[derive(Debug, Clone, PartialEq)]
pub struct RunDraft {
    /// The search knobs: weights, budget, seed, polish.
    pub config: OptimizeConfig,
    /// What may change, the selection included; `prepare` adds the hinges and ranges.
    pub options: OptimizeOptions,
    /// The ranges the cutter typed.
    ranges: Vec<RangeInput>,
}

/// Reads and checks the form for `design`, restricted to `only` (`None`: every tier).
///
/// Nothing is solved here, so this is the half a window thread may run. A typed range that
/// cannot be read is named at once, for every tier that could move.
///
/// # Errors
///
/// A message naming the field that cannot be read, or a missing selected tier.
pub fn read_run_form(
    design: &Design,
    form: &RunForm<'_>,
    only: Option<&BTreeSet<usize>>,
) -> Result<RunDraft, String> {
    // Only "Lively" and a Custom weight above zero carry the pattern term.
    let pattern_term = match form.preset_index {
        LIVELY_PRESET_INDEX => lively_tile_term(),
        CUSTOM_PRESET_INDEX => lively_pattern_term(form.weight_lively),
        _ => None,
    };
    let weights = match weights_for_preset(form.preset_index) {
        Some(weights) => weights,
        None => parse_optimize_weights(
            form.weight_windowing,
            form.weight_extinction,
            form.weight_tilt_brilliance,
            form.yield_weight,
            form.tone,
            pattern_term.is_some(),
        )?,
    };
    let max_evaluations = parse_budget(form.budget_text)?;
    let seed = parse_seed(form.seed_text)?;

    let mut config = OptimizeConfig {
        weights,
        seed,
        max_evaluations,
        starts: form.starts.clamp(1, MAX_STARTS),
        lighting: RATING_LIGHTING,
        ..OptimizeConfig::default()
    };
    if !form.toggles.is_on(Toggle::Polish) {
        config.polish_start_step_deg = None;
    }
    let mut options = OptimizeOptions {
        vary_anchored: form.toggles.is_on(Toggle::VaryAnchored),
        min_girdle_fraction: form
            .toggles
            .is_on(Toggle::KeepGirdle)
            .then_some(DEFAULT_GIRDLE_FRACTION),
        // The form has one "keep the girdle" choice: the thinnest point takes the same fraction.
        min_girdle_thinnest_fraction: None,
        keep_candidates: form.candidates.clamp(1, MAX_CANDIDATES),
        candidate_separation_deg: Some(CANDIDATE_SEPARATION_DEG),
        // The design's look is kept by the keep-look gates (`with_look_mode`), not by a score
        // penalty.
        shape_target: None,
        pattern_term,
        ..OptimizeOptions::default()
    }
    .with_look_mode(form.toggles.is_on(Toggle::KeepLook));
    validate_selection(design, only)?;
    options.only_tiers = only.cloned();
    check_ranges(design, options.vary_anchored, only, form.ranges)?;
    Ok(RunDraft {
        config,
        options,
        ranges: form.ranges.to_vec(),
    })
}

impl RunDraft {
    /// Completes the draft against `design`: the hinges from `solved` when anchored tiers may
    /// vary, then the angle ranges and the number of movable tiers. Nothing is solved here.
    ///
    /// # Errors
    ///
    /// Anchored tiers may vary and `solved` is absent or unusable, a selected tier is
    /// missing, or a typed range cannot be read.
    pub fn prepare(
        self,
        design: &Design,
        solved: Option<&[SolvedTier]>,
    ) -> Result<RunPlan, String> {
        let Self {
            config,
            mut options,
            ranges,
        } = self;
        if options.vary_anchored {
            let solved = solved.ok_or_else(|| SOLVE_FIRST_TEXT.to_string())?;
            measure_anchor_hinges(&mut options, design, solved, None)?;
        }
        options.angle_bounds = range_bounds(design, &options, &ranges)?;
        let movable_tiers = free_tier_indices_with(design, &options).len();
        Ok(RunPlan {
            config,
            options,
            movable_tiers,
        })
    }
}
