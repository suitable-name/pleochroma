//! The Optimize tab's ranked candidate list: one row per candidate, the starting stone as
//! a row of its own, the outcome a selected candidate stands for, and the sentence that
//! sums a run up.

use super::{
    OptimizeResultLine, after_evaluations, changes::candidate_change_count, direction_of,
    look_badge::LookBadge, polish_sentence, score_direction,
};
use crate::figure_change::OPTIMIZE_PATTERN_ROW_NOISE_POINTS;
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{FaceUpTone, PatternFigures},
};
use pleochroma_cut_core::{
    Design, OptimizeCandidate, OptimizeOutcome, OptimizeResult, ToneGoal, optimize::display_score,
};

/// One row of the candidate list, every cell already formatted.
///
/// The `*_direction` fields are `1` when the figure is better than the starting stone's,
/// `-1` when it is worse and `0` when both read the same at the precision the cell shows
/// (or the row is the starting stone itself), so a front end can color a cell without
/// parsing the text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CandidateLine {
    /// `"Start"` for the starting stone, else the rank: `"1"` is the best candidate.
    pub rank: String,
    /// The combined score as a person reads it: `100 - loss`, higher is better.
    pub score: String,
    /// Windowing, as a percentage; lower is better.
    pub windowing: String,
    /// Tilt brilliance, as a percentage; higher is better.
    pub brilliance: String,
    /// Extinction, as a percentage; lower is better.
    pub extinction: String,
    /// Yield loss, as a percentage; lower is better.
    pub yield_loss: String,
    /// How many tiers applying the candidate changes, relation followers and mast-only
    /// changes included; `"-"` for the starting stone or a candidate that no longer fits
    /// the design.
    pub changed: String,
    /// Direction of the score against the starting stone, judged on the displayed score
    /// rounded to two decimals; when either loss is off the 0..100 scale, the loss decides.
    pub score_direction: i32,
    /// Direction of the windowing figure, judged at the one decimal the cell shows.
    pub windowing_direction: i32,
    /// Direction of the brilliance figure, judged at the one decimal the cell shows.
    pub brilliance_direction: i32,
    /// Direction of the extinction figure, judged at the one decimal the cell shows.
    pub extinction_direction: i32,
    /// Direction of the yield loss figure, judged at the one decimal the cell shows.
    pub yield_direction: i32,
    /// The face-up lightness, `"L* 62.3"`; `"-"` when the run did not measure the tone.
    pub tone: String,
    /// Direction of the tone against the starting stone, judged at one decimal: on L* for a
    /// lighter goal and on chroma for a deeper one, `0` when the tone was not weighted or
    /// for the start row.
    pub tone_direction: i32,
    /// The swatch of the face-up color, display sRGB; `None` without a tone.
    pub tone_srgb: Option<[u8; 3]>,
    /// Whether the candidate keeps the design's look; `None` for the start row, for a
    /// keep-look run (every candidate keeps it) and until [`super::attach_look_badges`] runs.
    pub look: Option<LookBadge>,
}

/// The tone cell: `"L* 62.3"`, or `"-"` without a tone.
#[must_use]
pub fn tone_text(tone: Option<&FaceUpTone>) -> String {
    tone.map_or_else(|| "-".to_string(), |t| format!("L* {:.1}", t.l_star))
}

/// A percentage cell: one decimal and a percent sign.
fn percent(value: f32) -> String {
    format!("{value:.1}%")
}

/// The row of the starting stone: the figures before any change.
#[must_use]
pub fn baseline_line(result: &OptimizeResult) -> CandidateLine {
    let outcome = &result.outcome;
    CandidateLine {
        tone: tone_text(result.tone_before.as_ref()),
        tone_srgb: result.tone_before.map(|t| t.srgb),
        rank: "Start".to_string(),
        score: format!("{:.2}", display_score(outcome.before_score)),
        windowing: percent(outcome.before.windowing_pct),
        brilliance: percent(outcome.before.tilt_brilliance_pct),
        extinction: percent(outcome.before.extinction_pct),
        yield_loss: percent(outcome.before_yield_loss_pct),
        changed: "-".to_string(),
        ..CandidateLine::default()
    }
}

/// The candidate rows of `result`, best first, each compared with the starting stone.
///
/// `design` is the design the run started from: the `changed` cell counts every tier
/// applying the candidate would change, relation followers and mast-only changes
/// included, and reads `"-"` when the candidate no longer fits that design. Every
/// direction is judged at the precision its cell shows, so two cells that read the same
/// figure are never colored as better or worse.
#[must_use]
pub fn candidate_lines(result: &OptimizeResult, design: &Design) -> Vec<CandidateLine> {
    let before = &result.outcome;
    let tone_direction = |candidate: &OptimizeCandidate| match (
        result.tone_goal,
        result.tone_before,
        candidate.tone,
    ) {
        (Some(ToneGoal::Lighter), Some(start), Some(now)) => {
            direction_of(start.l_star, now.l_star, 1, true)
        }
        (Some(ToneGoal::Deeper), Some(start), Some(now)) => {
            direction_of(start.chroma, now.chroma, 1, true)
        }
        _ => 0,
    };
    result
        .candidates
        .iter()
        .enumerate()
        .map(|(position, candidate)| CandidateLine {
            rank: (position + 1).to_string(),
            score: format!("{:.2}", display_score(candidate.score)),
            windowing: percent(candidate.after.windowing_pct),
            brilliance: percent(candidate.after.tilt_brilliance_pct),
            extinction: percent(candidate.after.extinction_pct),
            yield_loss: percent(candidate.yield_loss_pct),
            changed: candidate_change_count(design, candidate)
                .map_or_else(|_| "-".to_string(), |count| count.to_string()),
            score_direction: score_direction(before.before_score, candidate.score),
            windowing_direction: direction_of(
                before.before.windowing_pct,
                candidate.after.windowing_pct,
                1,
                false,
            ),
            brilliance_direction: direction_of(
                before.before.tilt_brilliance_pct,
                candidate.after.tilt_brilliance_pct,
                1,
                true,
            ),
            extinction_direction: direction_of(
                before.before.extinction_pct,
                candidate.after.extinction_pct,
                1,
                false,
            ),
            yield_direction: direction_of(
                before.before_yield_loss_pct,
                candidate.yield_loss_pct,
                1,
                false,
            ),
            tone: tone_text(candidate.tone.as_ref()),
            tone_direction: tone_direction(candidate),
            tone_srgb: candidate.tone.map(|t| t.srgb),
            look: None,
        })
        .collect()
}

/// The outcome that selecting `candidate` stands for.
///
/// It is `base`'s run facts (the starting figures and score, the yield loss, the
/// evaluation count and the cancellation and polish figures) with the candidate's
/// changes, figures and provenance in place of the best result's. Every field is copied
/// on its own, so `base`'s provenance and change list are never cloned; a new field of
/// [`OptimizeOutcome`] forces the choice here at compile time. This is what the preview,
/// the compare window and the table of changed tiers read, all of which take an outcome.
#[must_use]
pub fn candidate_outcome(base: &OptimizeOutcome, candidate: &OptimizeCandidate) -> OptimizeOutcome {
    OptimizeOutcome {
        provenance: candidate.provenance.clone(),
        before: base.before,
        before_score: base.before_score,
        before_yield_loss_pct: base.before_yield_loss_pct,
        after: candidate.after,
        after_score: candidate.score,
        after_yield_loss_pct: candidate.yield_loss_pct,
        evaluations: base.evaluations,
        changes: candidate.changes.clone(),
        cancelled: base.cancelled,
        polish_evaluations: base.polish_evaluations,
        polish_improvement: base.polish_improvement,
    }
}

/// The sentence above the candidate list: what the run found, in plain words.
///
/// A cancelled run says first that it was stopped: after how many evaluations (or before
/// its first), how many candidates it kept and how many tiers the best changes, or that
/// nothing was changed. A finished run that found nothing better says so plainly and says
/// nothing was changed. A run that found candidates says how many, in how many evaluations
/// and starts, and how many tiers the best changes, relation followers and mast-only
/// changes included; its clause says the candidate no longer fits when it cannot be
/// materialized against `design`. `elapsed_secs` is the wall time of the run, when known.
///
/// The sentence is one plain sentence for the cutter: geometry facts, polish figures and
/// search counters are in [`optimize_run_details`], not in brackets after it.
#[must_use]
pub fn optimize_run_status(
    result: &OptimizeResult,
    design: &Design,
    elapsed_secs: Option<f32>,
) -> String {
    let outcome = &result.outcome;
    let time = elapsed_secs.map_or_else(String::new, |secs| format!(", {secs:.1} s"));
    if outcome.cancelled {
        let stopped = after_evaluations(outcome.evaluations);
        return result.candidates.first().map_or_else(
            || format!("Optimize was stopped {stopped}; nothing was changed."),
            |best| {
                format!(
                    "Optimize was stopped {stopped}. It kept {} candidate{}; the best {}.",
                    result.candidates.len(),
                    if result.candidates.len() == 1 {
                        ""
                    } else {
                        "s"
                    },
                    best_change_phrase(result, best, design)
                )
            },
        );
    }
    match result.candidates.first() {
        None if outcome.evaluations == 0 => "Nothing could be changed with these settings: no \
             tier was free to move. Check \"Only Selected Tiers\" and the angle ranges."
            .to_string(),
        None if result.keep_look => format!(
            "No better design keeps this look in {} evaluation{}{}{time}. Turn off Keep the \
             Design's Look to let Optimize reshape it. No meets were relaxed.",
            outcome.evaluations,
            if outcome.evaluations == 1 { "" } else { "s" },
            starts_note(result, false)
        ),
        None => format!(
            "No better arrangement found in {} evaluation{}{}{time}. The tiers it was allowed to \
             change produced no better feasible result within this budget, so nothing was changed. \
             No meets were relaxed.",
            outcome.evaluations,
            if outcome.evaluations == 1 { "" } else { "s" },
            starts_note(result, false)
        ),
        Some(best) => format!(
            "Found {} candidate{} in {} evaluation{}{}{time}. The best {}.",
            result.candidates.len(),
            if result.candidates.len() == 1 {
                ""
            } else {
                "s"
            },
            outcome.evaluations,
            if outcome.evaluations == 1 { "" } else { "s" },
            starts_note(result, true),
            best_change_phrase(result, best, design)
        ),
    }
}

/// "changes K tiers" (or "candidate no longer fits this design") for the status sentence:
/// the count is the best candidate's materialized changed tiers, relation followers and
/// mast-only changes included, with the keep-look clause when the run searched for a look.
fn best_change_phrase(
    result: &OptimizeResult,
    best: &OptimizeCandidate,
    design: &Design,
) -> String {
    candidate_change_count(design, best).map_or_else(
        |_| "candidate no longer fits this design".to_string(),
        |count| {
            format!(
                "changes {count} tier{}{}",
                if count == 1 { "" } else { "s" },
                if result.keep_look {
                    " and keeps the design's look"
                } else {
                    ""
                }
            )
        },
    )
}

/// How a search ended, for the kind of its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEnding {
    /// The run finished and its best candidate scores better than the starting stone.
    Found,
    /// The run finished and its best candidate scores no better than the starting stone.
    NoGain,
    /// The run finished without a candidate.
    Nothing,
    /// The run was stopped before it finished.
    Stopped,
}

/// The ending of a run that was `cancelled` or not, kept candidates (`has_candidates`) or
/// not, and whose best candidate scores better than the start (`best_gains`) or not.
#[must_use]
pub const fn run_ending(cancelled: bool, has_candidates: bool, best_gains: bool) -> RunEnding {
    if cancelled {
        RunEnding::Stopped
    } else if !has_candidates {
        RunEnding::Nothing
    } else if best_gains {
        RunEnding::Found
    } else {
        RunEnding::NoGain
    }
}

/// The status line of a run: `summary` (see [`optimize_run_status`]), led by the warning
/// that the best candidate should not be applied when it gains nothing.
#[must_use]
pub fn run_status(ending: RunEnding, summary: &str) -> String {
    if ending == RunEnding::NoGain {
        format!(
            "The best candidate scores no better than the starting stone, so applying it is \
             not recommended. {summary}"
        )
    } else {
        summary.to_owned()
    }
}

/// The message shown when a run lands, from its `status` line ([`run_status`]).
#[must_use]
pub fn run_message(ending: RunEnding, status: &str) -> String {
    if ending == RunEnding::Found {
        format!("Optimize finished. {status}")
    } else {
        status.to_owned()
    }
}

/// "1 tier" or "N tiers".
fn counted_tiers(tiers: usize) -> String {
    format!("{tiers} tier{}", if tiers == 1 { "" } else { "s" })
}

/// The status line after Apply. `picked` is the applied candidate's place in the list
/// (counted from one) and the length of the list, when known.
#[must_use]
pub fn applied_status(picked: Option<(usize, usize)>, tiers: usize) -> String {
    let changed = counted_tiers(tiers);
    picked.map_or_else(
        || format!("Applied: {changed} changed."),
        |(place, count)| format!("Applied: candidate {place} of {count}, {changed} changed."),
    )
}

/// The message shown after Apply changed `tiers` tiers.
#[must_use]
pub fn applied_message(tiers: usize) -> String {
    let noun = if tiers == 1 { "change" } else { "changes" };
    format!("Applied {tiers} tier {noun} from Optimize.")
}

/// The run's geometry facts and search counters as short detail lines, one per fact, for
/// a details view or the log under the status sentence.
///
/// The polish sentence comes first when the polish stage ran. With provenance the lines
/// add what the geometry gate measured on the accepted state (original meets kept, new
/// boundary points, the largest meet gap at four decimals, in mm or design units) and,
/// when any rating was attempted, how many trial stones were refused before rating and how
/// many were rated. Counters that do not survive serialization read as zero and that line
/// is left out rather than reported as a fact. Empty without polish work and provenance.
#[must_use]
pub fn optimize_run_details(result: &OptimizeResult) -> Vec<String> {
    let outcome = &result.outcome;
    let mut lines: Vec<String> = polish_sentence(outcome).into_iter().collect();
    let Some(provenance) = &outcome.provenance else {
        return lines;
    };
    let facts = provenance.preservation;
    lines.push(format!(
        "{} original meet{} kept.",
        facts.original_meets,
        if facts.original_meets == 1 { "" } else { "s" }
    ));
    lines.push(if facts.added_meets == 0 {
        "No new boundary points.".to_string()
    } else {
        format!(
            "{} new boundary point{}.",
            facts.added_meets,
            if facts.added_meets == 1 { "" } else { "s" }
        )
    });
    lines.push(facts.max_residual_mm.map_or_else(
        || {
            format!(
                "Largest meet gap {:.4} design units.",
                facts.max_residual_units
            )
        },
        |mm| format!("Largest meet gap {mm:.4} mm."),
    ));
    // Phase 4 of `SearchDiagnostics` counts the fast-optics ratings; the field is
    // skipped on the wire, so a deserialized result reads zero for both counters.
    let refused = provenance.diagnostics.rejected;
    let rated = provenance.diagnostics.phase_calls[4];
    if refused + rated > 0 {
        lines.push(format!(
            "{refused} trial stone{} refused before rating; {rated} rated.",
            if refused == 1 { "" } else { "s" }
        ));
    }
    lines
}

/// The line under the pattern rows of the Optimize result.
pub const PATTERN_ROWS_NOTE: &str =
    "Pattern rows are rated table up and rocked under the grading tray.";

/// The displayed score gain, in points, under which a run counts as a small gain.
const OFFER_SMALL_GAIN_POINTS: f32 = 0.5;

/// The largest angle change, in degrees, under which a small-gain run's offer says it
/// changed little instead of only a small gain.
const OFFER_SMALL_ANGLE_DEG: f64 = 1.0;

/// One pattern row: the figure rounded to whole points, the signed change and a verdict.
///
/// `None` when a figure is not a number, so a row is left out rather than printed as noise.
fn pattern_row(
    label: &str,
    before: f32,
    after: f32,
    higher_is_better: bool,
) -> Option<OptimizeResultLine> {
    if !before.is_finite() || !after.is_finite() {
        return None;
    }
    let before = before.round();
    let after = after.round();
    let delta = after - before;
    let direction = if delta.abs() <= f64_to_f32(OPTIMIZE_PATTERN_ROW_NOISE_POINTS) {
        0
    } else if (delta > 0.0) == higher_is_better {
        1
    } else {
        -1
    };
    let verdict = match direction {
        1 => "better",
        -1 => "worse",
        _ => "same",
    };
    Some(OptimizeResultLine {
        label: label.to_string(),
        before: format!("{before:.0}"),
        after: format!("{after:.0} ({delta:+.0}, {verdict})"),
        direction,
    })
}

/// The pattern rows under the result table: Contrast, the viewer's reflection, the static area
/// and the light mix of the center, each before and after.
///
/// `figures` is the pattern figures of the starting stone and of the shown candidate, rated
/// table up and rocked under the grading tray; `None` gives no rows. `contrast` is the face's
/// Contrast (0 to 100) of the same two stones, and the Contrast row is left out without it.
#[must_use]
pub fn pattern_result_rows(
    figures: Option<(&PatternFigures, &PatternFigures)>,
    contrast: Option<(f32, f32)>,
) -> Vec<OptimizeResultLine> {
    let Some((before, after)) = figures else {
        return Vec::new();
    };
    [
        contrast.map(|(was, now)| ("Contrast", was, now, true)),
        Some((
            "Viewer's reflection (center)",
            before.center.observer_pct,
            after.center.observer_pct,
            false,
        )),
        Some((
            "Static area (center)",
            before.center.static_pct,
            after.center.static_pct,
            false,
        )),
        Some((
            "Light mix (center)",
            before.center.zone_evenness * 100.0,
            after.center.zone_evenness * 100.0,
            true,
        )),
    ]
    .into_iter()
    .flatten()
    .filter_map(|(label, was, now, higher_is_better)| {
        pattern_row(label, was, now, higher_is_better)
    })
    .collect()
}

/// The sentence of the "Explore Paths" offer after a run that found no candidate or a
/// small gain, or `None` when the run found a real gain (and for a cancelled run, which is
/// not finished).
///
/// The offer leads to the Paths mode, which tries the structural changes Optimize cannot make.
/// The checks run in this order: a cancelled run offers nothing; a run with no candidate
/// says it found no better angles; a best candidate whose displayed gain is at least
/// `OFFER_SMALL_GAIN_POINTS` is a real result and offers nothing; a gain under that with
/// no tier moved by `OFFER_SMALL_ANGLE_DEG` or more says the run changed little; any other
/// small gain says only that it is small.
#[must_use]
pub fn explore_paths_offer(result: &OptimizeResult) -> Option<String> {
    if result.outcome.cancelled {
        return None;
    }
    let Some(best) = result.candidates.first() else {
        return Some("Optimize found no better angles.".to_string());
    };
    let gain = display_score(best.score) - display_score(result.outcome.before_score);
    if gain >= OFFER_SMALL_GAIN_POINTS {
        return None;
    }
    let gain = gain.max(0.0);
    let largest_deg = best
        .changes
        .iter()
        .map(|change| (change.to_deg - change.from_deg).abs())
        .fold(0.0_f64, f64::max);
    if largest_deg < OFFER_SMALL_ANGLE_DEG {
        Some(format!(
            "Optimize changed little: the best candidate moves no tier by more than {:.1}° and \
             gains {:.2} points.",
            largest_deg.max(0.1),
            gain
        ))
    } else {
        Some(format!(
            "Optimize found only a small gain: {gain:.2} points."
        ))
    }
}

/// " across 8 starts (the best came from start 4)" for a run that tried several starting
/// arrangements, nothing for a single start. Start 1 is the design's own descent.
/// `with_origin` adds the clause naming where the best came from.
fn starts_note(result: &OptimizeResult, with_origin: bool) -> String {
    if result.starts_run <= 1 {
        return String::new();
    }
    if with_origin {
        format!(
            " across {} starts (the best came from start {})",
            result.starts_run,
            result.best_start + 1
        )
    } else {
        format!(" across {} starts", result.starts_run)
    }
}

#[cfg(test)]
mod tests;
