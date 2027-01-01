//! Turning the Optimize tab's state into a run: the objective preset, what may change,
//! the budget and seed, the number of candidates, and how long it will take.
//!
//! Everything here is a plain function of plain values: the caller passes the time and
//! the number of threads the machine offers, so the tab's rules (a preset beats the
//! weight boxes, anchored tiers are varied by default only when nothing else is free, a
//! driven tier is never offered) are tested without a window.

use super::{
    Toggles,
    ranges::{RangeInput, estimated_movable_tiers},
};
use crate::{
    depth_rule::{DepthSource, depth_source},
    loading::eval_number,
    rating::GRADING_TRAY,
    solve_policy::usable_geometry,
};
use glam::DVec3;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{
    Design, ObjectivePreset, ObjectiveWeights, OptimizeConfig, OptimizeOptions,
    design::tier_hinge_points,
    free_tier_indices, free_tier_indices_with,
    optimize::{
        LIVELY_DESCRIPTION, LIVELY_HINT, LIVELY_LABEL, effective_starts, inclusive_max_evaluations_for,
        lively_weights,
    },
};
use std::collections::{BTreeMap, BTreeSet};

mod draft;
mod text;
pub use draft::{RunDraft, read_run_form};
pub use text::{estimate_pattern_text, estimate_text, format_duration};

/// The combo box position of "Lively", after the presets.
pub const LIVELY_PRESET_INDEX: usize = ObjectivePreset::ALL.len();

/// The combo box position of "Custom", after the presets and "Lively".
pub const CUSTOM_PRESET_INDEX: usize = ObjectivePreset::ALL.len() + 1;

/// How many candidates a run keeps unless the cutter changes it.
pub const DEFAULT_CANDIDATES: usize = 3;

/// The most candidates a run keeps. Each one costs another full-quality scoring.
pub const MAX_CANDIDATES: usize = 5;

/// The smallest share of the starting girdle's thickness a candidate may keep when
/// "Keep the girdle" is on.
pub const DEFAULT_GIRDLE_FRACTION: f64 = 0.5;

/// The evaluation budget of a run unless the cutter changes it.
pub const DEFAULT_BUDGET: usize = 800;

/// How many starting arrangements a run tries unless the cutter changes it. The search
/// lowers it by itself when the budget or the design is too small to afford them.
pub const DEFAULT_STARTS: usize = 8;

/// The most starting arrangements a run may ask for.
pub const MAX_STARTS: usize = 32;

/// The largest evaluation budget a field may hold; more is a typing slip.
const MAX_BUDGET: usize = 100_000;

/// [`MAX_BUDGET`] as a floating-point number, to compare a parsed field value against.
const MAX_BUDGET_F64: f64 = 100_000.0;

/// The largest seed a field may hold; more is a typing slip.
const MAX_SEED: f64 = 9.0e15;

/// Two candidates count as different when some angle differs by at least this many
/// degrees. Wider than the search's finest step so the list offers real alternatives and
/// not the same stone four times.
const CANDIDATE_SEPARATION_DEG: f64 = 0.5;

/// A design with this many tiers costs [`SMALL_DESIGN_EVALUATION_MS`] per evaluation.
const SMALL_DESIGN_TIERS: f64 = 12.0;

/// Cost of one isolated candidate evaluation, in milliseconds. This is the slowest median
/// (rutile) from the Linux optical-model-2 calibration on 12-tier designs.
///
/// It covers the solve, the solid, its checks and the quick view. The search also projects
/// and checks the meet constraints and can evaluate several candidates ahead on threads.
const SMALL_DESIGN_EVALUATION_MS: f64 = 155.6;

/// Extra milliseconds for one evaluation with the screening stack, from the slowest median
/// paired increment (rutile) in the same calibration.
const PATTERN_SCREENING_EVALUATION_MS: f64 = 159.5;

/// Seconds for full-quality scoring, from the slowest median (rutile) in the same calibration.
const FULL_SCORING_SECONDS: f64 = 30.08;

/// The names of the combo box entries: the presets, "Lively", then "Custom".
#[must_use]
pub fn preset_labels() -> Vec<&'static str> {
    ObjectivePreset::ALL
        .into_iter()
        .map(ObjectivePreset::label)
        .chain([LIVELY_LABEL, "Custom"])
        .collect()
}

/// The tooltip of each objective tile, in the order of [`preset_labels`].
#[must_use]
pub fn preset_hints() -> Vec<&'static str> {
    (0..=CUSTOM_PRESET_INDEX)
        .map(|index| {
            if index == LIVELY_PRESET_INDEX {
                LIVELY_HINT
            } else {
                preset_description(index)
            }
        })
        .collect()
}

/// The combo box entries of an app that does not offer "Lively": the presets, then "Custom".
#[must_use]
pub fn preset_labels_without_lively() -> Vec<&'static str> {
    ObjectivePreset::ALL
        .into_iter()
        .map(ObjectivePreset::label)
        .chain(["Custom"])
        .collect()
}

/// The [`RunForm::preset_index`] that a position in [`preset_labels_without_lively`] stands for.
///
/// Positions below [`LIVELY_PRESET_INDEX`] are themselves; every later one is "Custom".
#[must_use]
pub const fn preset_index_without_lively(position: usize) -> usize {
    if position < LIVELY_PRESET_INDEX {
        position
    } else {
        CUSTOM_PRESET_INDEX
    }
}

/// The one-line description under the combo box for the entry at `index`.
#[must_use]
pub const fn preset_description(index: usize) -> &'static str {
    if index < LIVELY_PRESET_INDEX {
        ObjectivePreset::from_index(index).description()
    } else if index == LIVELY_PRESET_INDEX {
        LIVELY_DESCRIPTION
    } else {
        "Custom: set the three weights, the yield weight, the tone and the Lively weight yourself."
    }
}

/// The weights of the entry at `index`: a preset's, or the Balanced weights of "Lively".
///
/// `None` for "Custom", whose weights are typed.
#[must_use]
pub const fn weights_for_preset(index: usize) -> Option<ObjectiveWeights> {
    match index {
        LIVELY_PRESET_INDEX => Some(lively_weights()),
        _ if index < LIVELY_PRESET_INDEX => Some(ObjectivePreset::from_index(index).weights()),
        _ => None,
    }
}

/// Whether "Vary anchored tiers" starts ticked for `design`.
///
/// It is ticked only when nothing else is free to move, which is every freshly imported
/// design (import pins every tier). A design with free tiers moves only those by default.
#[must_use]
pub fn default_vary_anchored(design: &Design) -> bool {
    free_tier_indices(design).is_empty()
}

/// Reads the evaluation budget field. Arithmetic is allowed (`100 * 4`); a blank field
/// means [`DEFAULT_BUDGET`].
///
/// # Errors
///
/// A message when the text is not a number or is outside 1 to 100000 evaluations.
pub fn parse_budget(text: &str) -> Result<usize, String> {
    if text.trim().is_empty() {
        return Ok(DEFAULT_BUDGET);
    }
    let value = eval_number(text, None).map_err(|error| error.message("Budget", text))?;
    if !(0.5..=MAX_BUDGET_F64).contains(&value) {
        return Err(format!(
            "Budget must be a number of evaluations from 1 to {MAX_BUDGET}."
        ));
    }
    Ok(pleochroma::cast::f64_to_usize(value.round()))
}

/// Reads the starts field: a whole number from 1 to [`MAX_STARTS`]. Arithmetic is allowed
/// (`2 * 4`); a blank field means [`DEFAULT_STARTS`]. A value within `1e-9` of a whole
/// number counts as that whole number.
///
/// # Errors
///
/// A message when the text is not a number or is not a whole number from 1 to 32.
pub fn parse_starts(text: &str) -> Result<usize, String> {
    if text.trim().is_empty() {
        return Ok(DEFAULT_STARTS);
    }
    let value = eval_number(text, None).map_err(|error| error.message("Starts", text))?;
    let whole = value.round();
    if !value.is_finite()
        || (value - whole).abs() > 1e-9
        || !(1.0..=MAX_STARTS as f64).contains(&whole)
    {
        return Err(format!(
            "Starts must be a whole number from 1 to {MAX_STARTS}."
        ));
    }
    Ok(pleochroma::cast::f64_to_usize(whole))
}

/// Reads the seed field: a whole number from 0 to 9000000000000000. Arithmetic is allowed
/// (`41 + 1`); a blank field means 0. A value within `1e-9` of a whole number counts as
/// that whole number.
///
/// # Errors
///
/// A message when the text is not a number or is not a whole number from 0 to
/// 9000000000000000.
pub fn parse_seed(text: &str) -> Result<u64, String> {
    if text.trim().is_empty() {
        return Ok(0);
    }
    let value = eval_number(text, None).map_err(|error| error.message("Seed", text))?;
    let whole = value.round();
    if !value.is_finite() || (value - whole).abs() > 1e-9 || !(0.0..=MAX_SEED).contains(&whole) {
        return Err("Seed must be a whole number from 0 to 9000000000000000.".to_string());
    }
    Ok(pleochroma::cast::f64_to_u64(whole))
}

/// The Optimize tab's state when "Optimize" is clicked, as plain values.
#[derive(Debug, Clone, Copy)]
pub struct RunForm<'a> {
    /// The combo box position: a preset, [`LIVELY_PRESET_INDEX`] or [`CUSTOM_PRESET_INDEX`].
    pub preset_index: usize,
    /// The windowing weight box (read only for "Custom").
    pub weight_windowing: &'a str,
    /// The extinction weight box (read only for "Custom").
    pub weight_extinction: &'a str,
    /// The tilt brilliance weight box (read only for "Custom").
    pub weight_tilt_brilliance: &'a str,
    /// The yield weight slider (read only for "Custom").
    pub yield_weight: f32,
    /// The tone slider, signed `-3..=3`: negative lighter, positive deeper, `0` off
    /// (read only for "Custom"; see [`parse_optimize_weights`](super::parse_optimize_weights)).
    pub tone: f32,
    /// The "Lively" weight slider, in objective points per unit of severity (read only for
    /// "Custom"; `0` leaves the pattern term out).
    pub weight_lively: f32,
    /// The ticked check boxes: "Vary anchored tiers" (move tiers pinned to a scale value too),
    /// "Keep the girdle" (reject a candidate that thins the girdle below half), "Keep the
    /// Design's Look" (fine-tune angles only) and "Polish".
    pub toggles: Toggles,
    /// The budget box.
    pub budget_text: &'a str,
    /// "Starts": how many starting arrangements to try, clamped to 1..=[`MAX_STARTS`].
    pub starts: usize,
    /// The seed box.
    pub seed_text: &'a str,
    /// "Candidates".
    pub candidates: usize,
    /// The ranges the cutter edited; a tier without an entry uses its default range.
    pub ranges: &'a [RangeInput],
}

/// A prepared run. The bounds and count use the same selection and hinges as the search.
#[derive(Debug, Clone, PartialEq)]
pub struct RunPlan {
    /// The search knobs: weights, budget, seed, polish.
    pub config: OptimizeConfig,
    /// Search options with a range for each independent angle the search can move.
    pub options: OptimizeOptions,
    /// Number of independent angles for these options.
    pub movable_tiers: usize,
}

/// Why anchored tiers cannot be prepared without a usable solve.
const SOLVE_FIRST_TEXT: &str = "Solve every tier before measuring the hinges.";

/// Builds the run for `form` against `design`. Measuring hinges solves the design
/// synchronously. Callers choose where this runs. Use [`build_run_plan_for`] for a selection.
///
/// Every run is rated under the grading tray. A preset beats the weight boxes (they are not
/// even read); "Custom" reads them through
/// [`parse_optimize_weights`](super::parse_optimize_weights). Every tier the run
/// may move gets an angle range, the default five degrees either side unless the cutter
/// edited it; a tier that follows a relation takes its angle from that relation and gets
/// no range of its own.
///
/// # Errors
///
/// An invalid field or a failure to prepare the hinges.
pub fn build_run_plan(design: &Design, form: &RunForm<'_>) -> Result<RunPlan, String> {
    build_run_plan_for(design, form, None)
}

/// Builds a run restricted to `only`, or to the whole design for `None`. Every run is
/// rated under the grading tray. Only ranges for eligible tiers in the selection are parsed.
///
/// It is [`read_run_form`] followed by [`RunDraft::prepare`], with the solve in between only
/// when anchored tiers may vary.
///
/// # Errors
///
/// An invalid field, a missing selected tier or a failure to prepare the hinges.
pub fn build_run_plan_for(
    design: &Design,
    form: &RunForm<'_>,
    only: Option<&BTreeSet<usize>>,
) -> Result<RunPlan, String> {
    let draft = read_run_form(design, form, only)?;
    let solved = draft
        .options
        .vary_anchored
        .then(|| {
            design
                .solve()
                .map_err(|error| format!("Cannot measure hinges. {error}"))
        })
        .transpose()?;
    draft.prepare(design, solved.as_deref())
}

/// Applies the selection to free and anchored angles alike. When no new selection
/// is supplied, keep the one already on the options.
fn select_tiers(options: &mut OptimizeOptions, only: Option<&BTreeSet<usize>>) {
    if let Some(selected) = only {
        options.only_tiers = Some(selected.clone());
    }
}

/// Installs measured hinges and restricts independent angles to the selected tiers.
///
/// Existing bounds for tiers that cannot move are discarded. A hinge is kept only for a
/// tier that exists, has a finite point and lies in the selection (or the whole design).
///
/// # Errors
///
/// A selected tier is missing. The options remain unchanged.
pub fn fill_anchor_hinges(
    options: &mut OptimizeOptions,
    design: &Design,
    hinges: &BTreeMap<usize, DVec3>,
    only: Option<&BTreeSet<usize>>,
) -> Result<(), String> {
    validate_selection(design, only.or(options.only_tiers.as_ref()))?;
    select_tiers(options, only);
    options.anchor_hinges = hinges
        .iter()
        .filter(|(index, point)| {
            **index < design.tiers.len()
                && design.tier_target(**index).is_none()
                && point.is_finite()
                && options
                    .only_tiers
                    .as_ref()
                    .is_none_or(|selected| selected.contains(*index))
        })
        .map(|(index, hinge)| (*index, *hinge))
        .collect();
    retain_movable_bounds(design, options);
    Ok(())
}

fn retain_movable_bounds(design: &Design, options: &mut OptimizeOptions) {
    if !options.angle_bounds.is_empty() {
        // Test eligibility without the bounds themselves. Dropping a zero-width
        // bound because it locks the angle would unlock it on the next search.
        let mut bounds = std::mem::take(&mut options.angle_bounds);
        bounds.retain(|&index, _| options.may_vary(design, index));
        options.angle_bounds = bounds;
    }
}

/// Measures the hinges of a solved design, even if anchored variation is off.
///
/// # Errors
///
/// A missing selected tier or masts unsuitable for measuring hinges.
pub fn measure_anchor_hinges(
    options: &mut OptimizeOptions,
    design: &Design,
    solved: &[SolvedTier],
    only: Option<&BTreeSet<usize>>,
) -> Result<(), String> {
    validate_selection(design, only.or(options.only_tiers.as_ref()))?;
    let hinges = measured_hinges(design, solved)?;
    fill_anchor_hinges(options, design, &hinges, only)
}

/// The hinges of the tiers measured from `solved`, to install with [`fill_anchor_hinges`].
///
/// # Errors
///
/// Masts unsuitable for measuring hinges.
pub fn measured_hinges(
    design: &Design,
    solved: &[SolvedTier],
) -> Result<BTreeMap<usize, DVec3>, String> {
    if !usable_geometry(design, solved) {
        return Err(SOLVE_FIRST_TEXT.to_string());
    }
    Ok(tier_hinge_points(design, solved))
}

pub(super) fn validate_selection(
    design: &Design,
    only: Option<&BTreeSet<usize>>,
) -> Result<(), String> {
    if only.is_some_and(|indices| indices.iter().any(|&i| i >= design.tiers.len())) {
        return Err(
            "A selected tier is missing. Select tiers from the current design.".to_string(),
        );
    }
    Ok(())
}

/// Restricts the search to the selected tiers and measures hinges if anchored tiers
/// may vary. With the switch off the selection still applies, without a solve.
///
/// # Errors
///
/// A missing selected tier or a failure to solve the design for hinges.
pub fn prepare_anchor_hinges(
    design: &Design,
    options: &mut OptimizeOptions,
    only: Option<&BTreeSet<usize>>,
) -> Result<(), String> {
    validate_selection(design, only.or(options.only_tiers.as_ref()))?;
    if !options.vary_anchored {
        select_tiers(options, only);
        options.anchor_hinges.clear();
        retain_movable_bounds(design, options);
        return Ok(());
    }
    let solved = design
        .solve()
        .map_err(|error| format!("Cannot measure hinges. {error}"))?;
    measure_anchor_hinges(options, design, &solved, only)
}

/// The tiers "Only Selected Tiers" limits a search to: `None` while it is off (every tier),
/// else the selection, which restricts to no tier when it is empty.
#[must_use]
pub fn selected_scope(only_selected: bool, selected: &BTreeSet<usize>) -> Option<BTreeSet<usize>> {
    only_selected.then(|| selected.clone())
}

/// Availability and button hint for a prepared search, including any selection.
///
/// The available hint says that every try is rated under the grading tray, whatever light
/// the viewport shows, so its figures can differ from the live view.
#[must_use]
pub fn optimize_availability(
    design: &Design,
    max_evaluations: usize,
    options: &OptimizeOptions,
) -> (bool, String) {
    let selection = options.only_tiers.as_ref();
    if let Err(message) = validate_selection(design, selection) {
        return (false, message);
    }
    let free = free_tier_indices_with(design, options);
    if free.is_empty() {
        if selection.is_some_and(BTreeSet::is_empty) {
            return (
                false,
                "Only Selected Tiers is ticked and no tier is selected. Select tiers in the tier table, or untick it."
                    .to_string(),
            );
        }
        if selection.is_some()
            && estimated_movable_tiers(design, true, selection) == 0
            && estimated_movable_tiers(design, true, None) > 0
        {
            return (
                false,
                "None of the selected tiers can change. Select another tier, or untick Only Selected Tiers."
                    .to_string(),
            );
        }
        let mut unbounded = options.clone();
        unbounded.angle_bounds.clear();
        let bounded_out = options
            .angle_bounds
            .keys()
            .any(|&i| unbounded.may_vary(design, i));
        unbounded.vary_anchored = true;
        let eligible_target = (0..design.tiers.len())
            .any(|i| design.tier_target(i).is_some() && unbounded.may_vary(design, i));
        let reason = if estimated_movable_tiers(design, true, selection) == 0 {
            "No independent tier angle can change with these settings."
        } else if bounded_out {
            "No independent tier angle can change within these ranges."
        } else if !options.vary_anchored && eligible_target {
            "Tick Vary Anchored Tiers to turn a tier while keeping its depth target."
        } else if options.vary_anchored {
            "No pinned tier has a usable hinge. Choose another tier or edit a meet."
        } else {
            "Every available angle is pinned. Turn on \"Vary Anchored Tiers\", or adopt a meet."
        };
        return (false, reason.to_string());
    }
    let anchored = free
        .iter()
        .filter(|&&i| matches!(depth_source(design, i), Some(DepthSource::Depth(_))))
        .count();
    let count = free.len();
    let targets = free
        .iter()
        .filter(|&&i| design.tier_target(i).is_some())
        .count();
    let angles = if count == 1 { "angle" } else { "angles" };
    let action = match (count, targets) {
        (1, 1) => "Turns 1 tier by angle only and keeps its depth target.".to_string(),
        (_, 0) => format!("Optimize can vary {count} tier {angles}."),
        (_, 1) => format!(
            "Optimize can vary {count} tier angles. One tier keeps its depth target and turns by angle only."
        ),
        (_, n) => format!(
            "Optimize can vary {count} tier angles. {n} tiers keep their depth targets and turn by angle only."
        ),
    };
    let pivots = match anchored {
        0 => String::new(),
        1 => " One pinned tier turns about its hinge near the girdle.".to_string(),
        n => format!(" {n} pinned tiers turn about their hinges near the girdle."),
    };
    (
        true,
        format!(
            "{action}{pivots} Every try is rated under {GRADING_TRAY}, whatever light the viewport shows, so its figures can differ from the live view: it scores windowing, extinction and tilt brilliance, plus tone when selected. The search shares its {max_evaluations}-evaluation budget across starting arrangements and can be cancelled."
        ),
    )
}

/// How many lanes a run with `config` and `free_tiers` free tiers uses.
///
/// One for a single start; otherwise `lanes_for` of the plan's `max_lanes`, the caller's
/// `available_threads` and the effective start count ([`effective_starts`]). A caller that
/// measured an earlier run stores its lanes ([`MeasuredRate`]) so the estimate can scale the
/// rate to another plan's lanes.
#[must_use]
pub fn planned_lanes(
    config: &OptimizeConfig,
    free_tiers: usize,
    available_threads: usize,
) -> usize {
    let effective = effective_starts(config, free_tiers);
    if effective > 1 {
        lanes_for(config.max_lanes, available_threads, effective)
    } else {
        1
    }
}

/// The rate of one evaluation measured on a finished run, with the lanes it was measured
/// on ([`planned_lanes`]).
///
/// A multi-start run on several lanes reports a wall-clock rate; the estimate scales it to
/// the lanes the planned run uses (`ms_per_evaluation * lanes / planned lanes`) before
/// applying it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasuredRate {
    /// The effective wall-clock cost of one evaluation on the measuring run, in
    /// milliseconds (see [`measured_ms_per_evaluation`]).
    pub ms_per_evaluation: f64,
    /// How many lanes the measuring run used.
    pub lanes: usize,
}

/// Everything the duration estimate needs: the design's size, the plan's own
/// configuration, the machine's threads and, when there is one, an earlier run's measured
/// rate.
#[derive(Debug, Clone, Copy)]
pub struct EstimateRequest<'a> {
    /// The whole design's tier count; it only scales the per-evaluation guess.
    pub tier_count: usize,
    /// How many tiers are free to move: the starts rule and the polish budget need it.
    pub free_tiers: usize,
    /// The plan's own configuration: the coordinate budget, the starts, and polish on or
    /// off. Screening draws and polish are added from it, never twice.
    pub config: &'a OptimizeConfig,
    /// How many candidates the run keeps.
    pub candidates: usize,
    /// How many threads the machine offers, passed by the caller because the editor reads
    /// no core count (one on the web, where the lanes run in turn).
    pub available_threads: usize,
    /// The rate of an earlier run on this design, when there is one.
    pub measured: Option<MeasuredRate>,
    /// Whether every score carries a pattern term ("Lively"), which adds the screening
    /// trace to the guessed cost of an evaluation.
    pub pattern_term: bool,
}

/// How long a run takes, in seconds, as a rough estimate.
///
/// `config.max_evaluations` is the coordinate budget, as the form gives it. The whole work
/// is counted with `inclusive_max_evaluations_for(config, candidates, free_tiers)`: a
/// single-start run adds the polish budget, several starts add the screening draws and a
/// polish per kept start, and nothing is added twice. The estimate budgets one full-quality
/// score for the starting stone and one per candidate requested, at `FULL_SCORING_SECONDS`
/// each. The search can take a different number of full scores if candidates need rechecking.
///
/// Without a measurement, one evaluation is guessed at `SMALL_DESIGN_EVALUATION_MS` on
/// a small design (12 tiers), growing with the square of the tier count, plus
/// `PATTERN_SCREENING_EVALUATION_MS` when `pattern_term` is set; the evaluations that run one
/// after the other are counted by `wall_evaluations`. A [`MeasuredRate`] replaces the guess: it
/// is wall time over all evaluations, so it applies to all of them, scaled from the lanes it
/// was measured on to the planned lanes ([`planned_lanes`]).
#[must_use]
pub fn estimate_run_seconds(request: &EstimateRequest<'_>) -> f64 {
    estimate_with(request, MEASURED_COSTS)
}

/// What the guessed estimate is made of.
#[derive(Debug, Clone, Copy)]
struct EvaluationCosts {
    /// One evaluation on a small design, milliseconds.
    base_ms: f64,
    /// What the screening stack adds to it, milliseconds.
    stack_ms: f64,
    /// One full-quality scoring, seconds.
    full_seconds: f64,
}

/// The costs the app estimates with.
const MEASURED_COSTS: EvaluationCosts = EvaluationCosts {
    base_ms: SMALL_DESIGN_EVALUATION_MS,
    stack_ms: PATTERN_SCREENING_EVALUATION_MS,
    full_seconds: FULL_SCORING_SECONDS,
};

/// How many evaluations, one after the other, a run takes as long as.
///
/// A single start is one descent and its polish: the whole count of
/// `inclusive_max_evaluations_for`. With several starts the search works in three phases with a
/// barrier after each, and a phase lasts as long as its busiest lane. With `L(n)` the lanes of
/// `n` tasks (`lanes_for`):
///
/// 1. Screening: each draw is one evaluation, on `L(draws)` lanes: `ceil(draws / L(draws))`.
/// 2. Descents: the starts are dealt to `L(starts)` lanes, so the busiest runs
///    `ceil(starts / L(starts))` of them, each with an equal share `budget / starts`.
/// 3. Polish: only the best `p` starts (at most the candidates kept), on `L(p)` lanes:
///    `ceil(p / L(p))` polishes of `each` evaluations.
///
/// `each` is what one start adds to the budget (the polish cap), `draws` is what the count with
/// polish off holds beyond the budget, and `p` is the rest of the count divided by `each`. On
/// one lane the three phases add up to the whole count.
fn wall_evaluations(
    config: &OptimizeConfig,
    candidates: usize,
    free_tiers: usize,
    available_threads: usize,
) -> f64 {
    let searched = inclusive_max_evaluations_for(config, candidates, free_tiers);
    let starts = effective_starts(config, free_tiers);
    if starts <= 1 {
        return searched as f64;
    }
    let lanes = |tasks| lanes_for(config.max_lanes, available_threads, tasks);
    let unpolished = OptimizeConfig {
        polish_start_step_deg: None,
        ..*config
    };
    let without_polish = inclusive_max_evaluations_for(&unpolished, candidates, free_tiers);
    let draws = without_polish.saturating_sub(config.max_evaluations);
    let single = OptimizeConfig {
        starts: 1,
        ..*config
    };
    let each = inclusive_max_evaluations_for(&single, 1, free_tiers)
        .saturating_sub(config.max_evaluations);
    let polished = searched
        .saturating_sub(without_polish)
        .checked_div(each)
        .unwrap_or(0);
    let screening = draws.div_ceil(lanes(draws));
    let polishing = polished.div_ceil(lanes(polished)) * each;
    let descents =
        starts.div_ceil(lanes(starts)) as f64 * config.max_evaluations as f64 / starts as f64;
    (screening + polishing) as f64 + descents
}

/// [`estimate_run_seconds`] with the costs given.
fn estimate_with(request: &EstimateRequest<'_>, costs: EvaluationCosts) -> f64 {
    let config = request.config;
    let candidates = request.candidates.clamp(1, MAX_CANDIDATES);
    let searched = inclusive_max_evaluations_for(config, candidates, request.free_tiers);
    let lanes = planned_lanes(config, request.free_tiers, request.available_threads);
    let scale = (request.tier_count as f64 / SMALL_DESIGN_TIERS).max(1.0);
    let extra = if request.pattern_term {
        costs.stack_ms
    } else {
        0.0
    };
    let search_ms = request.measured.map_or_else(
        || {
            wall_evaluations(
                config,
                candidates,
                request.free_tiers,
                request.available_threads,
            ) * costs.base_ms.mul_add(scale * scale, extra)
        },
        |rate| searched as f64 * (rate.ms_per_evaluation * rate.lanes as f64 / lanes as f64),
    );
    let scorings = (candidates + 1) as f64;
    scorings.mul_add(costs.full_seconds, search_ms / 1000.0)
}

/// How many starts run at once: `max_lanes` when the plan sets it, otherwise half of
/// `available_threads`, between one and `tasks` (the number of tasks).
///
/// This is the rule the search's own lane count applies to each of its phases, whose tasks are
/// the screening draws, the starts and the polishes. The thread count is a
/// parameter: the editor reads no core count, the caller passes how many threads the
/// machine offers (one on the web, where the lanes run in turn). A serial caller passes one
/// thread and gets one lane; zero threads also gives one, and an odd count uses half
/// rounded down. A configured `max_lanes` of the plan is used as it is, and the lane count
/// never exceeds the task count.
fn lanes_for(max_lanes: usize, available_threads: usize, tasks: usize) -> usize {
    let wanted = if max_lanes > 0 {
        max_lanes
    } else {
        available_threads / 2
    };
    wanted.clamp(1, tasks.max(1))
}

/// The cost of one evaluation, in milliseconds, worked out from a finished run.
///
/// It subtracts the estimated full-quality scoring time for the starting stone and the
/// candidates from the run's wall time, then divides by the reported evaluations (screening,
/// every start's descent and polish, which is `OptimizeResult::evaluations`). With several starts on
/// several threads that is the effective wall-clock rate, not the cost of one evaluation on
/// one thread: store it with the lanes the run used ([`planned_lanes`]) in a
/// [`MeasuredRate`], so the estimate scales it to another plan's lanes. `None` when the
/// run was too short to tell (under 20 evaluations, or no time left once the scorings are
/// taken off), so one odd run does not replace a better figure.
#[must_use]
pub fn measured_ms_per_evaluation(
    elapsed_secs: f64,
    evaluations: usize,
    candidates_found: usize,
) -> Option<f64> {
    if evaluations < 20 || !elapsed_secs.is_finite() {
        return None;
    }
    let scorings = (candidates_found.max(1) + 1) as f64 * FULL_SCORING_SECONDS;
    let searching = elapsed_secs - scorings;
    (searching > 0.0).then_some(searching / evaluations as f64 * 1000.0)
}

#[cfg(test)]
mod tests;
