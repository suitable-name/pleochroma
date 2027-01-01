//! Change the angles, keep the meets.
//!
//! This is the one step every retarget goes through: the user's Retarget (preview, verdict and
//! Apply), and a template created in a material other than its own
//! (`templates::create_from_template`).
//!
//! A retarget turns facets and re-anchors depths about the girdle, and its projection holds the
//! finished stone's junctions. A point a tier was cut to on the stone cut so far is not always
//! one of them (a later tier can cut it away, as the round brilliant's culet cuts away the
//! mains' point), so a meet-point design could come out with tiers that have no meet point.
//! [`keep_meets`] puts each tier that met a point of the original back at the same distance from
//! the point of the same three planes ([`Design::reanchor_meets`] with the original's
//! [`StoneAnalysis::meet_targets`]), and judges the RESULT with the Retarget's own validity gate
//! ([`judge`]). When the gate refuses the re-anchored stone, the changed stone is kept as it came:
//! re-anchoring never turns an accepted retarget into a refused one, and never changes how a
//! stone is judged. Whether the meets were kept is measured on the stone that is kept
//! ([`meets_kept_in`]), never taken from the branch that was taken; a verdict of a stone that
//! lost a meet carries [`MEETS_NOT_KEPT`] as a warning.

use super::validity::{
    AnalysisStop, InvalidReason, StoneAnalysis, analyze_controlled, analyze_solved_controlled,
    judge,
};
use pleochroma::geometry::meet_solver::{SolveControl, SolvedTier};
use pleochroma_cut_core::{CutMeet, Design, MeetTarget};

/// What a retarget's verdict and an adapted template's headline add when tiers no longer reach
/// the meet points they met on the stone cut so far: the angles moved, but the meets were not
/// kept.
pub const MEETS_NOT_KEPT: &str =
    "The meet points could not be kept: some tiers no longer reach the point they met.";

/// What [`keep_meets`] gave.
#[derive(Debug, Clone)]
pub struct KeptMeets {
    /// The re-anchored design when the gate accepts it, else the changed design as it came.
    pub design: Design,
    /// The analysis of [`Self::design`].
    pub analysis: Result<StoneAnalysis, InvalidReason>,
    /// The gate's reasons against [`Self::design`] (empty: valid).
    pub reasons: Vec<InvalidReason>,
    /// Whether every tier that met a point of the original still meets one on the stone cut so
    /// far ([`meets_kept_in`]), measured on [`Self::design`]. `true` when the original had no
    /// meet point to keep.
    pub kept: bool,
}

/// Puts every tier that met a point of the original back on it after the angles changed, and
/// judges the result.
///
/// `changed` is `original_design` with its angles moved (and whatever depths the change itself
/// re-anchored); `original` is the ORIGINAL stone's analysis, with its meet baseline and
/// [`StoneAnalysis::meet_targets`] (`analyze(original_design, true)`). The steps: solve
/// `changed`, [`Design::reanchor_meets`] in cutting order, analyse and [`judge`] the result. The
/// re-anchored stone is kept when the gate accepts it; otherwise `changed` is analysed and
/// judged as it came. `changed` is solved once: its solve goes to the analysis whenever the
/// stone that is judged is `changed` itself (nothing needed re-anchoring, or the re-anchored
/// stone was refused), so a change that needs no re-anchor is solved only in `changed`'s own
/// analysis; the re-anchored stone is solved once for its own analysis. `control` is read by
/// every solve. [`KeptMeets::kept`] is measured on the stone that is kept ([`meets_kept_in`]),
/// whatever branch gave it. Returns `None` if the caller cancelled.
#[must_use]
pub fn keep_meets(
    original_design: &Design,
    original: &StoneAnalysis,
    changed: Design,
    control: &SolveControl<'_>,
) -> Option<KeptMeets> {
    keep_meets_with_targets(
        original_design,
        original,
        changed,
        &original.meet_targets,
        control,
    )
}

/// Repair only the authorized depths. The verdict and the reported meet
/// status always use the full operation-start network.
pub(super) fn keep_meets_with_targets(
    original_design: &Design,
    original: &StoneAnalysis,
    changed: Design,
    targets: &[MeetTarget],
    control: &SolveControl<'_>,
) -> Option<KeptMeets> {
    let judged = |design: Design, solved: Option<Vec<SolvedTier>>| -> Option<KeptMeets> {
        let analysis = match solved.map_or_else(
            || analyze_controlled(&design, false, control),
            |solved| analyze_solved_controlled(&design, solved, false, control),
        ) {
            Ok(stone) => Ok(stone),
            Err(AnalysisStop::Invalid(reason)) => Err(reason),
            Err(AnalysisStop::Cancelled) => return None,
        };
        let reasons = judge(original_design, original, &analysis);
        let kept = original.meet_targets.is_empty()
            || analysis
                .as_ref()
                .is_ok_and(|stone| meets_kept_in(&design, &stone.solved, &original.meet_targets));
        Some(KeptMeets {
            design,
            analysis,
            reasons,
            kept,
        })
    };
    match reanchored(&changed, targets, control)? {
        (Reanchored::Moved(design), solved) => {
            let result = judged(*design, None)?;
            if result.reasons.is_empty() {
                return Some(result);
            }
            judged(changed, solved)
        }
        (Reanchored::Unneeded | Reanchored::Failed, solved) => judged(changed, solved),
    }
}

/// Whether every tier of `targets` (recorded with [`Design::meet_targets`] before the angles
/// changed) still meets a point of the stone cut so far in `design`, read from `solved` (the
/// solve of `design`).
///
/// `true` for no targets. `false` when the stone does not close.
#[must_use]
pub fn meets_kept_in(design: &Design, solved: &[SolvedTier], targets: &[MeetTarget]) -> bool {
    if targets.is_empty() {
        return true;
    }
    let Some(meets) = design.cut_meets(solved) else {
        return false;
    };
    targets
        .iter()
        .all(|target| matches!(meets.tiers.get(target.tier), Some(CutMeet::Meets(_))))
}

/// [`meets_kept_in`] after solving `design`.
///
/// Whether every tier of `targets` (recorded with [`Design::meet_targets`] before the angles
/// changed) still meets a point of the stone cut so far in `design`.
///
/// `true` for no targets. `false` when `design` does not solve or close.
#[must_use]
pub fn meets_kept(design: &Design, targets: &[MeetTarget]) -> bool {
    if targets.is_empty() {
        return true;
    }
    let Ok(solved) = design.solve() else {
        return false;
    };
    meets_kept_in(design, &solved, targets)
}

/// What re-anchoring a changed design gave.
enum Reanchored {
    /// Some tier moved: the re-anchored design (boxed: a design is large, the other variants
    /// carry nothing).
    Moved(Box<Design>),
    /// Every tier is already where it belongs (or there is nothing to re-anchor).
    Unneeded,
    /// The design does not solve or close, or a point could not be recomputed.
    Failed,
}

/// `design` with every tier of `targets` put back on its point ([`Design::reanchor_meets`]),
/// and the solve of `design` when it solved (`None` when there was nothing to re-anchor, the
/// solve did not run, or it failed). The solve is the one [`analyze_solved_controlled`]
/// takes for the design it belongs to; it is never the re-anchored stone's solve.
/// An outer `None` means the solve was cancelled and must not be retried.
fn reanchored(
    design: &Design,
    targets: &[MeetTarget],
    control: &SolveControl<'_>,
) -> Option<(Reanchored, Option<Vec<SolvedTier>>)> {
    if control.is_cancelled() {
        return None;
    }
    if targets.is_empty() {
        return Some((Reanchored::Unneeded, None));
    }
    let solved = match design.solve_with(control) {
        Ok(solved) => solved,
        Err(error) if error.is_cancelled() => return None,
        Err(_) => return Some((Reanchored::Failed, None)),
    };
    let mut candidate = design.clone();
    let result = match candidate.reanchor_meets(targets, &solved) {
        None => Reanchored::Failed,
        Some(moves) if moves.is_empty() => Reanchored::Unneeded,
        Some(_) => Reanchored::Moved(Box::new(candidate)),
    };
    Some((result, Some(solved)))
}

#[cfg(test)]
mod tests;
