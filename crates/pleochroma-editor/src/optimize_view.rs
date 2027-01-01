//! Optimize's view models: the availability hint, the result SUMMARY table
//! ([`optimize_result_rows`]/[`optimize_status_text`]), the per-tier change table
//! ([`optimize_change_rows`]).
//!
//! The "Preview" candidate design ([`build_optimize_preview_design`]), the weight-form
//! parser ([`parse_optimize_weights`]), and the solved design's facet count
//! ([`facet_count_from_solved`]).
//!
//! The front end's pure logic lives in its submodules, re-exported here:
//! [`plan`] (the tab's state turned into a run, defaults, the time estimate),
//! [`ranges`] (the per-tier angle ranges), [`ranking`] (the ranked candidate rows and the
//! run's status sentence), [`toggles`] (the tab's check boxes), [`changes`] (the change
//! table and the one changed-tier count the Optimize surfaces share), [`candidate_apply`]
//! (previewing and applying one candidate, relations included) and [`look_badge`] (the
//! "Look kept" / "Look changed" badge of a candidate row).

mod candidate_apply;
mod changes;
mod look_badge;
mod plan;
mod ranges;
mod ranking;
mod toggles;

#[cfg(test)]
pub(crate) mod test_support;
pub use candidate_apply::{apply_candidate, build_candidate_preview_design};
pub use changes::{
    OptimizeChangeLine, candidate_change_count, change_rows_between, optimize_change_rows,
};
pub use look_badge::{
    LOOK_CHANGED, LOOK_KEPT, LOOK_KEPT_TOOLTIP, LookBadge, attach_look_badges, look_badge,
    look_lines,
};
pub use plan::{
    CUSTOM_PRESET_INDEX, DEFAULT_BUDGET, DEFAULT_CANDIDATES, DEFAULT_GIRDLE_FRACTION,
    DEFAULT_STARTS, EstimateRequest, LIVELY_PRESET_INDEX, MAX_CANDIDATES, MAX_STARTS, MeasuredRate,
    RunDraft, RunForm, RunPlan, build_run_plan, build_run_plan_for, default_vary_anchored,
    estimate_pattern_text, estimate_run_seconds, estimate_text, fill_anchor_hinges,
    format_duration, measure_anchor_hinges, measured_hinges, measured_ms_per_evaluation, optimize_availability, parse_budget,
    parse_seed, parse_starts, planned_lanes, prepare_anchor_hinges, preset_description,
    preset_hints, preset_index_without_lively, preset_labels, preset_labels_without_lively,
    read_run_form, selected_scope,
    weights_for_preset,
};
pub use ranges::{
    DEFAULT_RANGE_DEG, MIN_RANGE_ANGLE_DEG, RangeInput, RangeRow, default_range,
    estimated_movable_tiers, format_range_value, parse_range, range_bounds, range_rows,
    range_summary,
};
pub use ranking::{
    CandidateLine, PATTERN_ROWS_NOTE, RunEnding, applied_message, applied_status, baseline_line,
    candidate_lines, candidate_outcome, explore_paths_offer, optimize_run_details,
    optimize_run_status, pattern_result_rows, run_ending, run_message, run_status, tone_text,
};
#[cfg(test)]
pub(crate) use test_support::certified_candidate;
pub use toggles::{Toggle, Toggles};

use crate::{
    loading::{NumberExprError, eval_number},
    material_lookup::design_stone_material,
    rating::{GRADING_TRAY, PreparedStone},
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design, ObjectiveWeights, OptimizeCandidate, OptimizeOutcome, OptimizeResult, ToneGoal,
    optimize::{MaterializeError, SearchStage, StartProgress, display_score},
};

/// One row of the Optimize result table.
///
/// A metric's before figure, its after figure with a signed delta and a plain-English
/// verdict, and the direction the row is colored by (`1` better, `-1` worse, `0`
/// unchanged).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptimizeResultLine {
    /// The metric's label.
    pub label: String,
    /// The starting figure.
    pub before: String,
    /// The final figure plus its signed delta and verdict.
    pub after: String,
    /// `1` better, `-1` worse, `0` unchanged.
    pub direction: i32,
}

/// `value` rounded once to `decimals` decimal places, the precision it is shown with.
fn rounded(value: f32, decimals: i32) -> f32 {
    let scale = 10f32.powi(decimals);
    (value * scale).round() / scale
}

/// `1`, `-1` or `0` for a delta's sign under a metric's polarity (`higher_is_better`).
fn signed_direction(delta: f32, higher_is_better: bool) -> i32 {
    if delta == 0.0 {
        0
    } else if (higher_is_better && delta > 0.0) || (!higher_is_better && delta < 0.0) {
        1
    } else {
        -1
    }
}

/// `1` when the change from `before` to `after` is an improvement, `-1` when it is worse
/// and `0` when both read the same at `decimals` decimal places. `higher_is_better` is the
/// metric's own polarity.
///
/// Both figures are rounded once to the precision they are shown with, and the direction
/// is the sign of their rounded difference.
fn direction_of(before: f32, after: f32, decimals: i32, higher_is_better: bool) -> i32 {
    signed_direction(
        rounded(after, decimals) - rounded(before, decimals),
        higher_is_better,
    )
}

/// The verdict word of a `direction`.
const fn verdict_word(direction: i32) -> &'static str {
    match direction {
        1 => "better",
        -1 => "worse",
        _ => "unchanged",
    }
}

/// `delta` with an explicit sign at `decimals` decimal places. A value that rounds to
/// zero reads `0.00`: never `-0.00` or `+0.00`.
fn signed_delta(delta: f32, decimals: usize) -> String {
    if rounded(delta, i32::try_from(decimals).unwrap_or(i32::MAX)) == 0.0 {
        format!("{:.*}", decimals, 0.0_f32)
    } else {
        format!("{delta:+.decimals$}")
    }
}

/// Formats one objective component's "after" cell as the shown value plus a signed delta
/// and a plain-English verdict -- "9.25% (-3.25%, better)" rather than a bare number the
/// cutter has to subtract by hand and remember the polarity of.
///
/// `higher_is_better` distinguishes tilt brilliance (higher is better) from every other
/// component (lower is better). Both values are rounded once to the two decimals shown,
/// and the delta and verdict come from the rounded pair; a rounded zero delta reads
/// "0.00" and is "unchanged". The blended score is shown as [`display_score`] (higher is
/// better) and goes through [`score_row`] instead.
#[must_use]
fn after_with_delta(before: f32, after: f32, higher_is_better: bool, unit: &str) -> (String, i32) {
    let shown_before = rounded(before, 2);
    let shown_after = rounded(after, 2);
    let direction = direction_of(before, after, 2, higher_is_better);
    (
        delta_cell(shown_after, shown_after - shown_before, direction, unit),
        direction,
    )
}

/// The "after" cell text: the value, its signed delta (a rounded zero reads "0.00") and
/// the verdict word for `direction`.
fn delta_cell(after: f32, delta: f32, direction: i32, unit: &str) -> String {
    format!(
        "{after:.2}{unit} ({}{unit}, {})",
        signed_delta(delta, 2),
        verdict_word(direction)
    )
}

/// The Optimize result table's rows from a completed or cancelled run's
/// [`OptimizeOutcome`].
///
/// Windowing, extinction, tilt brilliance and yield loss each get their OWN row, and the
/// blended score comes last as a clearly separate row: an optimizer that improved
/// windowing by wrecking extinction must be visibly doing that, never collapsed into a
/// single figure.
///
/// The "Yield loss" row is shown UNCONDITIONALLY, even at a zero yield weight --
/// `before_yield_loss_pct`/`after_yield_loss_pct` are real measurements of the
/// starting/final design either way.
#[must_use]
pub fn optimize_result_rows(outcome: &OptimizeOutcome) -> Vec<OptimizeResultLine> {
    vec![
        metric_row(
            "Windowing",
            outcome.before.windowing_pct,
            outcome.after.windowing_pct,
            false,
            "%",
        ),
        metric_row(
            "Extinction",
            outcome.before.extinction_pct,
            outcome.after.extinction_pct,
            false,
            "%",
        ),
        metric_row(
            "Tilt brilliance",
            outcome.before.tilt_brilliance_pct,
            outcome.after.tilt_brilliance_pct,
            true,
            "%",
        ),
        metric_row(
            "Yield loss",
            outcome.before_yield_loss_pct,
            outcome.after_yield_loss_pct,
            false,
            "%",
        ),
        score_row(outcome.before_score, outcome.after_score),
    ]
}

/// The blended-score row, shown on the person's scale: `100 - loss`, higher is better.
///
/// `before_loss` and `after_loss` are the internal losses ([`ObjectiveWeights::score`]).
/// On the 0..100 scale the cells, the printed delta and the verdict use the displayed
/// scores (`100 - loss`), rounded once to two decimals, so the arithmetic on screen adds
/// up. When either loss lies outside 0..=100 the shown score is clamped: the delta text
/// reads "off the scale" (never "+0.00, better") and the verdict still follows the loss,
/// so a clamped pair never reads "unchanged" while the optimizer saw a difference.
fn score_row(before_loss: f32, after_loss: f32) -> OptimizeResultLine {
    let before = rounded(display_score(before_loss), 2);
    let after = rounded(display_score(after_loss), 2);
    let direction = score_direction(before_loss, after_loss);
    let after_text = if off_score_scale(before_loss) || off_score_scale(after_loss) {
        format!("{after:.2} (off the scale, {})", verdict_word(direction))
    } else {
        delta_cell(after, after - before, direction, "")
    };
    OptimizeResultLine {
        label: "Blended score".to_string(),
        before: format!("{before:.2}"),
        after: after_text,
        direction,
    }
}

/// Whether `loss` lies outside the 0..=100 range the displayed score is clamped to.
fn off_score_scale(loss: f32) -> bool {
    !(0.0..=100.0).contains(&loss)
}

/// The direction of a blended-score change: on the displayed scores rounded to two
/// decimals, or, when either loss is off the scale, on the loss delta itself (lower is
/// better), because the clamped display scores carry no difference.
fn score_direction(before_loss: f32, after_loss: f32) -> i32 {
    if off_score_scale(before_loss) || off_score_scale(after_loss) {
        signed_direction(after_loss - before_loss, false)
    } else {
        direction_of(
            display_score(before_loss),
            display_score(after_loss),
            2,
            true,
        )
    }
}

/// One row of [`optimize_result_rows`]. `higher_is_better` is the metric's own
/// polarity, not a property of the numbers: windowing and extinction going DOWN is
/// an improvement, tilt brilliance going up is.
fn metric_row(
    label: &str,
    before: f32,
    after: f32,
    higher_is_better: bool,
    unit: &str,
) -> OptimizeResultLine {
    let (after_text, direction) = after_with_delta(before, after, higher_is_better, unit);
    OptimizeResultLine {
        label: label.to_string(),
        before: format!("{:.2}{unit}", rounded(before, 2)),
        after: after_text,
        direction,
    }
}

/// The one-line summary shown above [`optimize_result_rows`]'s table.
///
/// A cancelled run says first that it was stopped, and whether the best partial result
/// found so far is shown or nothing was changed. A finished run says how many tiers
/// changed or that no improving move was found, and in how many evaluations. A run whose
/// polish stage ran adds its sentence with a real plural.
#[must_use]
pub fn optimize_status_text(outcome: &OptimizeOutcome) -> String {
    let polish = polish_sentence(outcome).map_or_else(String::new, |line| format!(" {line}"));
    if outcome.cancelled {
        let ending = if outcome.changes.is_empty() {
            "nothing was changed"
        } else {
            "showing the best result found so far"
        };
        return format!(
            "Optimize was stopped {}; {ending}.{polish}",
            after_evaluations(outcome.evaluations)
        );
    }
    if outcome.changes.is_empty() {
        format!(
            "Optimize found no improving move in {} evaluation{}. This design's \
             free tiers were already at (or very near) a local optimum for these \
             weights.{polish}",
            outcome.evaluations,
            if outcome.evaluations == 1 { "" } else { "s" }
        )
    } else {
        format!(
            "Optimize changed {} tier{} in {} evaluation{}.{polish}",
            outcome.changes.len(),
            if outcome.changes.len() == 1 { "" } else { "s" },
            outcome.evaluations,
            if outcome.evaluations == 1 { "" } else { "s" }
        )
    }
}

/// "after N evaluations" with a real plural, or "before its first evaluation" for zero.
fn after_evaluations(evaluations: usize) -> String {
    if evaluations == 0 {
        "before its first evaluation".to_string()
    } else {
        format!(
            "after {evaluations} evaluation{}",
            if evaluations == 1 { "" } else { "s" }
        )
    }
}

/// "The polish stage added 0.42 points in 31 evaluations.", or `None` when the stage did
/// not run.
fn polish_sentence(outcome: &OptimizeOutcome) -> Option<String> {
    (outcome.polish_evaluations > 0).then(|| {
        format!(
            "The polish stage added {:.2} points in {} evaluation{}.",
            outcome.polish_improvement,
            outcome.polish_evaluations,
            if outcome.polish_evaluations == 1 {
                ""
            } else {
                "s"
            }
        )
    })
}

/// The outcome's complete certified geometry, including angle and mast changes,
/// shown before the cutter commits to Apply.
///
/// Never touches `History`/`Edit` at all: this is a display-only candidate, never
/// something an Undo could need to unwind. Missing tiers, stale source identity
/// and unpreserved meets are errors, just as for Apply; a stale parameter names its
/// tier and parameter as the tier table names them, with the sentence Apply gives.
///
/// # Errors
///
/// A message when the outcome is stale, lacks provenance, fails the geometry gate
/// or leaves a delivered angle inconsistent with its relation.
pub fn build_optimize_preview_design(
    design: &Design,
    outcome: &OptimizeOutcome,
) -> Result<Design, String> {
    let refusal = |error: &MaterializeError| {
        candidate_apply::materialize_refusal(
            design,
            error,
            &outcome.changes,
            outcome
                .provenance
                .iter()
                .flat_map(|source| &source.masts)
                .map(|&(index, from, _)| (index, from)),
        )
    };
    let (preview, _, _) = pleochroma_cut_core::optimize::materialize_outcome(design, outcome)
        .map_err(|error| refusal(&error))?;
    crate::session::check_delivered_relations(&preview).map_err(|error| refusal(&error))?;
    Ok(preview)
}

/// The most the yield weight may be: the scale of the presets (Keep Weight uses it).
pub const MAX_YIELD_WEIGHT: f32 = 3.0;

/// Parses the Optimize weight form's text fields and its yield and tone values into an
/// [`ObjectiveWeights`].
///
/// `tone` is signed: negative asks for a lighter stone face-up ([`ToneGoal::Lighter`]),
/// positive for a stronger color ([`ToneGoal::Deeper`]), the magnitude is the weight and
/// `0` leaves the tone out (bit-identical results). Tone must be a finite number between
/// `-3` and `3`, yield a finite number between `0` and [`MAX_YIELD_WEIGHT`], and at least
/// one of the five weights must be above zero unless the run has a pattern term: a request
/// without any term would otherwise silently score with equal weights.
///
/// `has_pattern_term` is whether the run carries a pattern term, the Lively weight of
/// "Custom"; it is `false` where the app has no such slider.
///
/// The three text fields must be finite and non-negative. Only their ratios matter, and a
/// negative one would silently invert that component's polarity. A plain number is read
/// with the `f32` parse, so it keeps its exact bits. Arithmetic (`1 + 0.5`, `4 / 2`) goes
/// through [`crate::loading::eval_number`]; text that is not a number is quoted back in
/// the message.
///
/// # Errors
///
/// A message naming the offending field or the range.
pub fn parse_optimize_weights(
    windowing: &str,
    extinction: &str,
    tilt_brilliance: &str,
    yield_weight: f32,
    tone: f32,
    has_pattern_term: bool,
) -> Result<ObjectiveWeights, String> {
    fn parse_weight(label: &str, text: &str) -> Result<f32, String> {
        let trimmed = text.trim();
        let value: f32 = if let Ok(value) = trimmed.parse::<f32>() {
            value
        } else {
            let value = eval_number(trimmed, None)
                .map_err(|error| error.message(&format!("{label} weight"), trimmed))?;
            pleochroma::cast::f64_to_f32(value)
        };
        if !value.is_finite() || value < 0.0 {
            return Err(format!(
                "{label} weight must be a non-negative, finite number."
            ));
        }
        Ok(value)
    }
    let windowing = parse_weight("Windowing", windowing)?;
    let extinction = parse_weight("Extinction", extinction)?;
    let tilt_brilliance = parse_weight("Tilt brilliance", tilt_brilliance)?;
    if !(0.0..=MAX_YIELD_WEIGHT).contains(&yield_weight) {
        return Err(format!(
            "Yield weight must be between 0 and {MAX_YIELD_WEIGHT}."
        ));
    }
    if !tone.is_finite() || tone.abs() > 3.0 {
        return Err("Tone must be a number between -3 and 3.".to_string());
    }
    if windowing == 0.0
        && extinction == 0.0
        && tilt_brilliance == 0.0
        && yield_weight == 0.0
        && tone == 0.0
        && !has_pattern_term
    {
        return Err("At least one weight must be above zero.".to_string());
    }
    Ok(ObjectiveWeights {
        windowing,
        extinction,
        tilt_brilliance,
        yield_weight,
        tone_weight: tone.abs(),
        tone_goal: if tone > 0.0 {
            ToneGoal::Deeper
        } else {
            ToneGoal::Lighter
        },
    })
}

/// Reads one Optimize form number (`Tone`, `Yield weight`), arithmetic allowed.
///
/// A blank field is an error. Plain numbers are read directly as `f32`, as the weight
/// boxes are; arithmetic (`-1 - 1`) goes through [`crate::loading::eval_number`] and the
/// message quotes what was typed. Non-finite results are refused. There is no sign rule:
/// the caller's range check decides.
///
/// # Errors
///
/// A message naming the field that is not a number.
pub fn parse_form_number(label: &str, text: &str) -> Result<f32, String> {
    let trimmed = text.trim();
    if let Ok(value) = trimmed.parse::<f32>()
        && value.is_finite()
    {
        return Ok(value);
    }
    let parsed = eval_number(trimmed, None).map_err(|error| error.message(label, trimmed))?;
    let value = pleochroma::cast::f64_to_f32(parsed);
    if value.is_finite() {
        Ok(value)
    } else {
        Err(NumberExprError::NotANumber.message(label, trimmed))
    }
}

/// The signed tone slider value (`-3..=3`) a set of weights stands for.
///
/// The inverse of [`parse_optimize_weights`]'s `tone` argument. Negative is [`ToneGoal::Lighter`],
/// positive is [`ToneGoal::Deeper`], the magnitude is the weight, and `0.0` is "off".
#[must_use]
pub fn signed_tone(weights: &ObjectiveWeights) -> f32 {
    if weights.tone_weight <= 0.0 || !weights.tone_weight.is_finite() {
        return 0.0;
    }
    match weights.tone_goal {
        ToneGoal::Lighter => -weights.tone_weight,
        ToneGoal::Deeper => weights.tone_weight,
    }
}

/// Whether `material` has any body color: some absorption band of some set with a peak
/// above zero. A colorless material gives the tone objective nothing to work on.
#[must_use]
pub fn material_has_body_color(material: &GemMaterial) -> bool {
    let tensor = &material.absorption;
    let sets = [
        Some(&tensor.o_ray),
        Some(&tensor.e_ray),
        tensor.beta_ray.as_ref(),
    ];
    sets.into_iter()
        .flatten()
        .any(|bands| bands.iter().any(|band| band.peak > 0.0))
}

/// Whether the tone objective sees `material`'s color: `false` for a zoned material.
///
/// The tone figure reads the material's `absorption`, the base zone of a zoned material, and
/// nothing in the color metrics knows zones, so a stone with a color pattern is rated on its
/// base color only.
#[must_use]
pub const fn tone_sees_material(material: &GemMaterial) -> bool {
    material.zoning.is_none()
}

/// The tone slider explains the material's limitations or the size and light used to rate it.
/// Without a girdle width the swatch calibration assumes a 7 mm stone.
#[must_use]
pub fn tone_scale_note(design: &Design, material: &GemMaterial) -> String {
    if !tone_sees_material(material) {
        return "The tone objective does not see color zones yet: it rates the base color only. \
                Remove the stone's color pattern, or leave Tone at zero."
            .to_string();
    }
    if !material_has_body_color(material) {
        return "The material has no body color, so the tone objective has nothing to work on. \
                Pick a color in the Stone tab."
            .to_string();
    }
    let light = tone_lighting_label();
    match design.girdle_diameter_mm {
        Some(mm) if mm > 0.0 && mm.is_finite() => {
            format!("Face-up color is worked out for a {mm:.1} mm stone (Stone tab), {light}.")
        }
        _ => format!(
            "No stone size set. Face-up color is worked out for a 7 mm stone (the swatch \
             calibration), {light}. Set the Girdle Width in the Stone tab to size it."
        ),
    }
}

/// The swatch caption names the light used for all tone ratings.
#[must_use]
pub fn tone_lighting_label() -> String {
    format!("under {GRADING_TRAY}")
}

/// The two face-up tone rows of the result table for `candidate` against the start:
/// "Face-Up Lightness L*" and "Face-Up Color Strength C*".
///
/// Only the figure the run's goal pulls on is judged better or worse (lighter: L*, deeper:
/// C*); the other row, and both rows of a run whose tone was not weighted, show the change
/// without a verdict (direction `0`). Empty when either tone is missing.
#[must_use]
pub fn tone_result_rows(
    result: &OptimizeResult,
    candidate: &OptimizeCandidate,
) -> Vec<OptimizeResultLine> {
    let (Some(before), Some(after)) = (result.tone_before, candidate.tone) else {
        return Vec::new();
    };
    let (lightness_judged, chroma_judged) = match result.tone_goal {
        Some(ToneGoal::Lighter) => (Some(true), None),
        Some(ToneGoal::Deeper) => (None, Some(true)),
        None => (None, None),
    };
    vec![
        tone_row(
            "Face-Up Lightness L*",
            before.l_star,
            after.l_star,
            lightness_judged,
        ),
        tone_row(
            "Face-Up Color Strength C*",
            before.chroma,
            after.chroma,
            chroma_judged,
        ),
    ]
}

/// One tone row: judged like [`metric_row`] when `higher_is_better` is given, else the
/// shown figures and their signed change (a rounded zero reads "0.00") with direction `0`.
fn tone_row(
    label: &str,
    before: f32,
    after: f32,
    higher_is_better: Option<bool>,
) -> OptimizeResultLine {
    higher_is_better.map_or_else(
        || {
            let before = rounded(before, 2);
            let after = rounded(after, 2);
            OptimizeResultLine {
                label: label.to_string(),
                before: format!("{before:.2}"),
                after: format!("{after:.2} ({})", signed_delta(after - before, 2)),
                direction: 0,
            }
        },
        |higher| metric_row(label, before, after, higher, ""),
    )
}

/// The design's total facet count after gear/symmetry expansion: the length of
/// [`Design::planes_from_solved`] minus the preform's own bounding planes (which it
/// always prepends).
///
/// An uncut preform has zero facets, not the preform's plane count. Zero when `solved` is
/// not one entry per tier.
#[must_use]
pub fn facet_count_from_solved(design: &Design, solved: &[SolvedTier]) -> usize {
    let Some(masts) = pleochroma_cut_core::AlignedMasts::new(design, solved) else {
        return 0;
    };
    design
        .planes_from_aligned(&masts)
        .len()
        .saturating_sub(design.preform.planes_offset(design.preform_y_offset).len())
}

/// Material for an Optimize or Explore Paths run, sized once for the starting stone.
#[derive(Clone, Debug, PartialEq)]
pub struct OptimizeMaterial {
    /// Pass this directly to the search without applying overrides or sizing again.
    pub gem: GemMaterial,
    /// The source sentence for [`optimize_start_status`]. Named choices need no note.
    pub source_note: Option<String>,
}

/// Resolve the design's own selection and size it for the supplied starting solve.
/// A schedule match keeps the matched material's optics and leaves the selection untouched.
///
/// # Errors
///
/// Returns the catalog diagnostic or the reason the supplied solve cannot be rated.
pub fn prepare_optimize_material(
    design: &Design,
    solved: &[SolvedTier],
    custom: &[GemMaterial],
) -> Result<OptimizeMaterial, String> {
    let material = design_stone_material(design, custom).map_err(|error| error.sentence())?;
    let stone = PreparedStone::new(design, solved)?;
    Ok(OptimizeMaterial {
        gem: material.rated(design, stone.finished().geometry().planes),
        source_note: material.source_note(),
    })
}

/// The first progress line, with the source note from [`prepare_optimize_material`].
#[must_use]
pub fn optimize_start_status(material_note: Option<&str>) -> String {
    const START: &str = "Optimizing... 0 evaluations, 0.0s elapsed";
    material_note.map_or_else(|| START.to_owned(), |note| format!("{START}. {note}"))
}

/// The running "Optimizing..." status line for one progress tick.
///
/// Names `stage` explicitly: the two full-fidelity scorings report no progress ticks, so an
/// evaluation fraction would sit frozen and read as a hang. The
/// coordinate and polish stages show `max_evaluations` (a single combined figure, the
/// coordinate cap plus the polish stage's own, `inclusive_max_evaluations`) so the polish
/// stage's evaluations climbing does not read as sailing past the run's own stated
/// budget.
///
/// `start` is the last [`StartProgress`] of a run with several starts (`None` for a single
/// start): the coordinate and polish lines then read "start 3 of 8, best 87.59, 412 of ~983
/// evaluations", the best score on the person's scale ([`display_score`], higher is better).
/// `max_evaluations` must then be `inclusive_max_evaluations_for`.
#[must_use]
pub fn optimize_progress_status(
    stage: SearchStage,
    evaluations: usize,
    max_evaluations: usize,
    start: Option<StartProgress>,
    elapsed_secs: f32,
) -> String {
    // "start 3 of 8, best 87.59, " -- the start index is zero-based in the search, one-based here.
    let which = start.map_or_else(String::new, |start| {
        format!(
            "start {} of {}, best {:.2}, ",
            start.index + 1,
            start.count,
            display_score(start.best_fast_score)
        )
    });
    match stage {
        SearchStage::BaselineFull => {
            format!(
                "Optimizing... scoring the starting point at full fidelity, {elapsed_secs:.1}s elapsed"
            )
        }
        SearchStage::Coordinate => format!(
            "Optimizing... {which}{evaluations} of ~{max_evaluations} evaluations, {elapsed_secs:.1}s elapsed"
        ),
        SearchStage::Polish => format!(
            "Optimizing (polish)... {which}{evaluations} of ~{max_evaluations} evaluations, {elapsed_secs:.1}s elapsed"
        ),
        SearchStage::Rows => format!(
            "Optimizing (rows)... {which}{evaluations} of ~{max_evaluations} evaluations, {elapsed_secs:.1}s elapsed"
        ),
        SearchStage::FinalFull => {
            format!("Optimizing... scoring the result at full fidelity, {elapsed_secs:.1}s elapsed")
        }
        // The draws are `min(64, 4 * (starts - 1))`; a caller that knows the planned number of
        // starts passes it as `start.count` to get the "of" form.
        SearchStage::Screening => start.map_or_else(
            || {
                format!(
                    "Optimizing... screening starting points, {evaluations} drawn, {elapsed_secs:.1}s elapsed"
                )
            },
            |start| {
                format!(
                    "Optimizing... screening {evaluations} of {} starting points, {elapsed_secs:.1}s elapsed",
                    (4 * start.count.saturating_sub(1)).min(64)
                )
            },
        ),
    }
}

/// Optimize availability for the default search with no selection or moving anchors.
/// For a prepared run, pass its options to [`optimize_availability`].
#[must_use]
pub fn optimize_hint(design: &Design, max_evaluations: usize) -> (bool, String) {
    optimize_availability(
        design,
        max_evaluations,
        &pleochroma_cut_core::OptimizeOptions::default(),
    )
}

#[cfg(test)]
mod tests;
