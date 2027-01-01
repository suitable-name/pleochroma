//! The stones a search starts from: the Shift result, the largest valid part of it, the design
//! as it is, the largest part that keeps the design's look, and the whole change of the
//! critical angle.

use super::{SearchError, SearchInputs, StartPoint};
use crate::retarget::{
    check::{AnalysisResult, Attempt, best_attempt, shift_attempt},
    look::look_report,
    plan::build_plan_at,
    validity::{InvalidReason, RetargetStrategy, RetargetValidity, StoneAnalysis},
};
use pleochroma_cut_core::LookBaseline;

/// How many times the Shift change is halved while looking for the largest valid part of it.
const PARTIAL_STEPS: usize = 5;

/// A stone a search starts from.
pub(super) struct Start {
    /// The stone and what the gate says about it.
    pub(super) attempt: Attempt,
    /// Where on the Shift change it lies.
    pub(super) point: StartPoint,
    /// How much of the Shift change it is: `1.0` is the Shift result, `0.0` the design as it is.
    pub(super) fraction: f64,
}

impl Start {
    /// The full Shift result.
    const fn shift(attempt: Attempt) -> Self {
        Self {
            attempt,
            point: StartPoint::Shift,
            fraction: 1.0,
        }
    }

    /// `fraction` of the Shift change, or the design as it is when no part was found.
    pub(super) fn part(
        inputs: &SearchInputs<'_>,
        original: &StoneAnalysis,
        found: Option<(f64, Attempt)>,
    ) -> Self {
        match found {
            Some((fraction, attempt)) => {
                // `fraction` is a bisection point within 0..=1, so the percentage is within
                // 0..=100.
                let percent = pleochroma::cast::f64_to_u32((fraction * 100.0).round());
                Self {
                    attempt,
                    // A part too small to round to a percent is still a part, not nothing.
                    point: StartPoint::Partial {
                        percent: percent.max(1),
                    },
                    fraction,
                }
            }
            None => Self {
                attempt: Attempt::unchanged(inputs.design, original),
                point: StartPoint::Unchanged,
                fraction: 0.0,
            },
        }
    }

    /// How the stone compares with the look `look`, when it has a look that can be read.
    pub(super) fn keeps_look(&self, look: &LookBaseline) -> Option<bool> {
        keeps_look(look, &self.attempt)
    }
}

/// Whether the stone of `attempt` keeps the look `look`: every facet row its share of its zone,
/// the rows their order. `None` when the stone has no look that can be read.
pub(super) fn keeps_look(look: &LookBaseline, attempt: &Attempt) -> Option<bool> {
    let analysis = attempt.analysis.as_ref().ok()?;
    look_report(look, analysis)
        .as_ref()
        .map(pleochroma_cut_core::LookReport::shares_and_order_kept)
}

/// The largest part of the Shift change, at most `upper` of it, whose stone passes the gate and
/// `accepts`, found by halving. `None` when not even a small part does.
pub(super) fn largest_part(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    upper: f64,
    accepts: &dyn Fn(&Attempt) -> bool,
    should_stop: &dyn Fn() -> bool,
) -> Result<Option<(f64, Attempt)>, SearchError> {
    let (mut low, mut high) = (0.0_f64, upper);
    let mut best: Option<(f64, Attempt)> = None;
    for _ in 0..PARTIAL_STEPS {
        if should_stop() {
            return Err(SearchError::Cancelled);
        }
        let middle = f64::midpoint(low, high);
        let moves = inputs.plan.moving_angles_at(middle);
        match best_attempt(
            inputs.design,
            &moves,
            original,
            inputs.settings.girdle,
            should_stop,
        ) {
            Ok(None) => return Err(SearchError::Cancelled),
            Ok(Some(attempt)) if attempt.reasons.is_empty() && accepts(&attempt) => {
                low = middle;
                best = Some((middle, attempt));
            }
            Ok(Some(_)) | Err(_) => high = middle,
        }
    }
    Ok(best)
}

/// The largest part of the Shift change that passes the gate, found by halving, or the design
/// as it is when not even a small part does.
fn partial_start(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Result<Start, SearchError> {
    let found = largest_part(inputs, original, 1.0, &|_| true, should_stop)?;
    Ok(Start::part(inputs, original, found))
}

/// A second start for a search that keeps the design's look, when `start` itself changes it.
///
/// A search only accepts stones which keep the look `look` and beat its start, so from a start
/// that has left the look already it often finds nothing. The second start is the largest part
/// of the Shift change, up to `start`, that passes the gate and keeps the look, or the design as
/// it is when not even a small part does. `None` when `start` keeps the look, or has none that
/// can be read: there is no other start to try.
pub(super) fn look_keeping_start(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    look: &LookBaseline,
    start: &Start,
    should_stop: &dyn Fn() -> bool,
) -> Result<Option<Start>, SearchError> {
    if start.keeps_look(look) != Some(false) {
        return Ok(None);
    }
    let keeps = |attempt: &Attempt| keeps_look(look, attempt) == Some(true);
    let found = largest_part(inputs, original, start.fraction, &keeps, should_stop)?;
    Ok(Some(Start::part(inputs, original, found)))
}

/// The second start of every search whose Shift moves the pavilion only part of the way: the
/// whole change of the critical angle.
///
/// A descent keeps to the basin of its start, and the Shift's own stone lies on the edge of
/// what the search may try (the pavilion floor), so a more brilliant valid stone can be one
/// start away. The whole change is the plan of [`build_plan_at`] at a part of `1.0` with the
/// plan's own target and crown policy; its stone is a start only when the gate has nothing to
/// say about it (a whole change the gate refuses is no start). `None` when the Shift is the
/// whole change already (`plan.part >= 1.0`), when the whole change moves no angle either, or
/// when the gate refuses it.
///
/// The fraction of the Shift change it lies at is `1 / plan.part`, beyond the Shift result.
pub(super) fn whole_start(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Result<Option<Start>, SearchError> {
    let plan = inputs.plan;
    if plan.part >= 1.0 {
        return Ok(None);
    }
    let target = inputs.target_material().map_err(SearchError::Unusable)?;
    let whole = build_plan_at(inputs.design, plan.n_from, target, plan.crown, 1.0)
        .map_err(|error| SearchError::Unusable(InvalidReason::Optics(error.to_string())))?;
    if whole.changes_nothing() {
        return Ok(None);
    }
    match best_attempt(
        inputs.design,
        &whole.moving_angles(),
        original,
        inputs.settings.girdle,
        should_stop,
    ) {
        Ok(None) => Err(SearchError::Cancelled),
        Ok(Some(attempt)) if attempt.reasons.is_empty() => Ok(Some(Start {
            attempt,
            point: StartPoint::Whole,
            fraction: 1.0 / plan.part,
        })),
        Ok(Some(_)) | Err(_) => Ok(None),
    }
}

/// The verdict on the Shift attempt of `original`: the gate's reasons and figures, the girdle
/// allowance's rung and whether the meets were kept ([`RetargetValidity::with_meets_kept`]).
pub(super) fn shift_verdict(original: &StoneAnalysis, attempt: &Attempt) -> RetargetValidity {
    RetargetValidity::judged(
        original,
        &attempt.analysis,
        attempt.reasons.clone(),
        attempt.strategy,
    )
    .with_girdle_thickened(attempt.girdle_step)
    .with_meets_kept(attempt.meets_kept)
}

/// Picks the start stone: the full Shift result when it is valid, else the largest valid part
/// of it. A Shift that changes no angle starts the search from the design as it is. Also
/// returns the verdict on the full Shift result.
///
/// The Shift stone is the one the Shift's own check chose (`check::shift_attempt`). When the
/// search was handed a check made for the same design, plan and girdle allowance
/// ([`SearchInputs::checked`]) that stone is taken from the handover instead of being checked
/// again.
pub(super) fn choose_start(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    should_stop: &dyn Fn() -> bool,
) -> Result<(Start, RetargetValidity), SearchError> {
    // The same stone the Shift's own check gives, the floor held (`check::shift_attempt`).
    let shift = inputs
        .checked
        .filter(|checked| checked.matches(inputs.design, inputs.plan, inputs.settings.girdle))
        .map_or_else(
            || {
                shift_attempt(
                    inputs.design,
                    inputs.plan,
                    original,
                    inputs.settings.girdle,
                    should_stop,
                )
            },
            |checked| checked.shift().clone(),
        );
    let judged = match shift {
        Ok(None) => return Err(SearchError::Cancelled),
        Ok(Some(attempt)) => {
            let verdict = shift_verdict(original, &attempt);
            if verdict.allows_apply() {
                // Projection can return the original stone even when the plan asked
                // for a turn. In that case the Shift is a material change alone.
                let start = if verdict.strategy == RetargetStrategy::Unchanged {
                    Start::part(inputs, original, None)
                } else {
                    Start::shift(attempt)
                };
                return Ok((start, verdict));
            }
            verdict
        }
        Err(error) => {
            let reason = InvalidReason::RelationFails(crate::session::relation_message(&error));
            let none: AnalysisResult = Err(reason.clone());
            RetargetValidity::judged(original, &none, vec![reason], RetargetStrategy::Failed)
        }
    };
    let start = partial_start(inputs, original, should_stop)?;
    Ok((start, judged))
}
