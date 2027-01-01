//! The fallback of a concave design whose every state the `Full` gate refused: keep the part
//! of the move the tools allow ([`revert_refused`]).

use super::{
    AngleChange, Design, Gate, Passed, Rival, SearchHooks, SearchRunSummary, angle_changes,
    score_state,
};
use crate::optimize::candidate::{
    CandidateOutcome, build_free_angle_candidate, evaluate_in_context,
};
use pleochroma::color::metrics::WorkerSpawnError;

#[cfg(test)]
use crate::optimize::tests::trace;

/// How many reverted states [`revert_refused`] scores at most in one run.
const REVERT_ATTEMPTS: usize = 16;

/// The most changed tiers [`revert_refused`] takes apart: it tries every subset of them.
const REVERT_MAX_TIERS: u32 = 6;

/// The fallback of a concave design whose every state the `Full` gate refused: keep the part of
/// the move the tools allow.
///
/// The search descends on the quick score with the flat checks only, so it can settle on
/// states that move a tier the concave tools sit on. Any step of such a tier changes the
/// tools' warnings (a tool placed on a facet meets it exactly), and the gate, which counts
/// them, then refuses the whole state, including the moves of the other tiers that are clean
/// on their own. This puts the changed tiers of the end point (then of each rival) back to
/// their starting angles, the fewest first, and scores each such state as any other: the
/// states the `Full` gate accepts with the most of the move kept are the candidates.
///
/// Only a design with concave tiers pays for it, and at most [`REVERT_ATTEMPTS`] scorings.
/// Every way out, the early ones included, gives at most `keep` states, best score first.
/// Without it the concave fixture's search returns no candidate when every
/// end state moves the tier its groove sits on; its regression test is
/// `a_search_on_a_concave_design_returns_only_states_whose_carve_closes`.
pub(super) fn revert_refused(
    gate: &Gate<'_, '_>,
    current: &Design,
    rivals: &[Rival],
    keep: usize,
    summary: &SearchRunSummary,
    hooks: &SearchHooks<'_>,
) -> Result<Vec<Passed>, WorkerSpawnError> {
    let mut states: Vec<(&Design, usize)> = vec![(current, summary.best_start)];
    states.extend(rivals.iter().map(|rival| (&rival.design, rival.start)));
    let mut attempts = 0;
    for (state, start) in states {
        let changes = angle_changes(gate.design, state);
        let Ok(count) = u32::try_from(changes.len()) else {
            continue;
        };
        if !(2..=REVERT_MAX_TIERS).contains(&count) {
            continue;
        }
        for size in 1..count {
            let mut found: Vec<Passed> = Vec::new();
            for mask in 1_u32..(1_u32 << count) {
                if mask.count_ones() != size {
                    continue;
                }
                if attempts >= REVERT_ATTEMPTS || hooks.is_cancelled() {
                    return Ok(ranked(found, keep));
                }
                attempts += 1;
                let Some(reverted) = reverted_state(gate, &changes, mask) else {
                    #[cfg(test)]
                    trace::note(&format!(
                        "revert_refused: subset {mask:b} was refused early"
                    ));
                    continue;
                };
                if let Some(scored) = score_state(&reverted, gate.ctx, hooks, summary.evaluations)?
                    && gate.clears(&scored)
                    && let Some(entry) = gate.passed(&reverted, &scored, start)
                {
                    found.push(entry);
                }
            }
            if !found.is_empty() {
                return Ok(ranked(found, keep));
            }
        }
    }
    Ok(Vec::new())
}

/// The states that passed, best score first (ties keep the order they were tried in), at most
/// `keep` of them.
fn ranked(mut found: Vec<Passed>, keep: usize) -> Vec<Passed> {
    found.sort_by(|a, b| a.candidate.score.total_cmp(&b.candidate.score));
    found.truncate(keep);
    found
}

/// The state [`revert_refused`] tries: `changes` of the start applied except for the ones whose
/// bit is set in `mask`, built and projected as the search builds a proposal and accepted by
/// the candidate path; `None` when either refuses it.
fn reverted_state(gate: &Gate<'_, '_>, changes: &[AngleChange], mask: u32) -> Option<Box<Design>> {
    let free: Vec<usize> = changes.iter().map(|change| change.index).collect();
    let start: Vec<f64> = changes.iter().map(|change| change.from_deg).collect();
    let angles: Vec<f64> = changes
        .iter()
        .zip(0_u32..)
        .map(|(change, bit)| {
            if mask & (1_u32 << bit) == 0 {
                change.to_deg
            } else {
                change.from_deg
            }
        })
        .collect();
    let proposal = build_free_angle_candidate(gate.design, &free, &start, &angles, gate.ctx.space)?;
    match evaluate_in_context(&proposal, gate.ctx) {
        CandidateOutcome::Accepted { design, .. } => Some(design),
        CandidateOutcome::Rejected => None,
    }
}
