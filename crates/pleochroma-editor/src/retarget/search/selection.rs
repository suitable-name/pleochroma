//! Picks the candidates the search offers: a small, deterministic optics/shape frontier.
use super::{CandidateKind, CandidateRole, SearchCandidate, SearchError};
use crate::retarget::validity::InvalidReason;
use pleochroma_cut_core::meet_preservation::{
    MeetPreservationBaseline, PreservationPolicy, PreservationViolation,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// A full-fidelity weighted score must improve by this many percentage-score points.
/// This prevents rounding noise from being presented as an improvement.
pub(super) const IMPROVEMENT_FLOOR: f32 = 0.05;

/// The least and the greatest of `values`.
fn range(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
        (lo.min(value), hi.max(value))
    })
}

/// The distance of every frontier point from the ideal corner: score and shape distance each
/// scaled to `0..=1` over the frontier's own range (a range of zero width scales to 0), then
/// added. Lower is nearer the ideal corner.
fn knee_costs(frontier: &[(f32, f64)]) -> Vec<f64> {
    let (score_lo, score_hi) = range(frontier.iter().map(|point| f64::from(point.0)));
    let (distance_lo, distance_hi) = range(frontier.iter().map(|point| point.1));
    let scaled = |value: f64, lo: f64, hi: f64| {
        if hi > lo {
            (value - lo) / (hi - lo)
        } else {
            0.0
        }
    };
    frontier
        .iter()
        .map(|&(score, distance)| {
            scaled(f64::from(score), score_lo, score_hi)
                + scaled(distance, distance_lo, distance_hi)
        })
        .collect()
}

/// The role of every point of a frontier given as `(score, shape_distance)` in score order
/// (best score first; lower is better for both numbers).
///
/// - the first point is [`CandidateRole::BestOptics`];
/// - the point with the least shape distance is [`CandidateRole::Closest`] (unless it is also
///   the first, which keeps the better-optics name);
/// - [`CandidateRole::Balanced`] is the remaining point nearest the ideal corner of the
///   frontier ([`knee_costs`]). Ties go to the earlier (better-scoring) point. A frontier of
///   one or two points has none.
pub(super) fn roles(frontier: &[(f32, f64)]) -> Vec<Option<CandidateRole>> {
    let mut roles = vec![None; frontier.len()];
    if frontier.is_empty() {
        return roles;
    }
    let closest = (0..frontier.len())
        .min_by(|&a, &b| frontier[a].1.total_cmp(&frontier[b].1))
        .unwrap_or(0);
    roles[0] = Some(CandidateRole::BestOptics);
    if closest != 0 {
        roles[closest] = Some(CandidateRole::Closest);
    }
    let costs = knee_costs(frontier);
    let balanced = (0..frontier.len())
        .filter(|&index| index != 0 && index != closest)
        .min_by(|&a, &b| costs[a].total_cmp(&costs[b]));
    if let Some(index) = balanced {
        roles[index] = Some(CandidateRole::Balanced);
    }
    roles
}

/// The two scores the options are compared with: the live design's in the target material
/// (the design as it is) and the start stone's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Scores {
    /// The combined score of the live design in the target material, lower is better.
    pub(super) design: f32,
    /// The combined score of the stone the search started from, lower is better.
    pub(super) start: f32,
}

/// What [`select`] kept and what it removed.
#[derive(Debug, Default)]
pub(super) struct Selection {
    /// The options the search offers, in the report's order.
    pub(super) offered: Vec<SearchCandidate>,
    /// Results better than the start stone but not better than the design as it is: they
    /// beat what the search started from, not what the cutter has already.
    pub(super) not_better: usize,
    /// Results whose score was not a finite number.
    pub(super) not_scored: usize,
    /// The reasons of the candidates whose meet network failed the preservation check.
    pub(super) refused: Vec<Vec<InvalidReason>>,
}

/// The options a search offers, out of `candidates`, and what was removed.
///
/// Every candidate has to change something, to have a finite score and to keep the original
/// meet network; a result of the search also has to beat `scores.design` by
/// [`IMPROVEMENT_FLOOR`]. A result that only beats the start stone (`scores.start`) is counted
/// under `not_better`; a candidate whose meet network fails the preservation check is counted
/// with its reason under `refused`; a candidate without a finite score is counted under
/// `not_scored`. A candidate that carries its preservation facts
/// (`SearchCandidate::preservation`) is not validated again. What is left forms a frontier of
/// score against shape distance ([`frontier_of`]), cut to `capacity` options.
///
/// With `prefer_look`, the options that keep the design's look
/// (`RetargetValidity::keeps_look`) are a frontier of their own and come first; options that
/// change it follow while there is room, best score first and without a role. When no
/// candidate keeps the look, the options are the plain frontier.
///
/// # Errors
///
/// [`SearchError::Cancelled`] when `cancel` was raised before the options were picked or
/// while a candidate's meet network was validated.
pub(super) fn select(
    candidates: Vec<SearchCandidate>,
    baseline: &MeetPreservationBaseline,
    scores: Scores,
    capacity: usize,
    prefer_look: bool,
    cancel: &AtomicBool,
) -> Result<Selection, SearchError> {
    let mut selection = Selection::default();
    if cancel.load(Ordering::Relaxed) {
        return Err(SearchError::Cancelled);
    }
    if !scores.design.is_finite() {
        selection.not_scored = candidates.len();
        return Ok(selection);
    }
    let mut measured: Vec<_> = Vec::new();
    for mut candidate in candidates {
        if !candidate.numbers.score.is_finite() {
            selection.not_scored += 1;
            continue;
        }
        if candidate.angles.is_empty() && candidate.anchors.is_empty() {
            continue;
        }
        if candidate.kind == CandidateKind::Optimized
            && candidate.numbers.score + IMPROVEMENT_FLOOR >= scores.design
        {
            if candidate.numbers.score + IMPROVEMENT_FLOOR < scores.start {
                selection.not_better += 1;
            }
            continue;
        }
        if crate::session::check_delivered_relations(&candidate.design).is_err() {
            continue;
        }
        let facts = match candidate.preservation {
            Some(facts) => facts,
            None => match baseline.validate_with(
                &candidate.design,
                PreservationPolicy::RETARGET,
                Some(cancel),
            ) {
                Ok(facts) => facts,
                Err(PreservationViolation::Cancelled) => return Err(SearchError::Cancelled),
                Err(error) => {
                    selection
                        .refused
                        .push(vec![InvalidReason::Preservation(error)]);
                    continue;
                }
            },
        };
        let distance = facts.shape_distance;
        candidate.preservation = Some(facts);
        measured.push((candidate, distance));
    }
    measured.sort_by(|a, b| {
        a.0.numbers
            .score
            .total_cmp(&b.0.numbers.score)
            .then_with(|| a.1.total_cmp(&b.1))
    });
    let capacity = capacity.max(1);
    if !prefer_look {
        selection.offered = frontier_of(measured, capacity);
        return Ok(selection);
    }
    let (kept, changed): (Vec<_>, Vec<_>) = measured
        .into_iter()
        .partition(|(candidate, _)| candidate.validity.keeps_look() == Some(true));
    if kept.is_empty() {
        selection.offered = frontier_of(changed, capacity);
        return Ok(selection);
    }
    let mut offered = frontier_of(kept, capacity);
    let room = capacity.saturating_sub(offered.len());
    if room > 0 {
        // The roles name what an option is best at among those that keep the look, so an
        // option that changes it has none.
        offered.extend(frontier_of(changed, room).into_iter().map(|mut candidate| {
            candidate.role = None;
            candidate
        }));
    }
    selection.offered = offered;
    Ok(selection)
}

/// The frontier of `measured` (candidates with their shape distance, best score first): every
/// candidate no other one beats on both numbers, each with its role ([`roles`]), cut to
/// `capacity` options. The named roles come first (best optics, closest, balanced, as many as
/// fit); the remaining room goes to the unnamed points nearest the ideal corner of the
/// frontier ([`knee_costs`]; ties go to the better score). The options kept come in score
/// order, and the options beyond the named roles carry no role.
pub(super) fn frontier_of(
    measured: Vec<(SearchCandidate, f64)>,
    capacity: usize,
) -> Vec<SearchCandidate> {
    let mut frontier: Vec<(SearchCandidate, f64)> = Vec::new();
    for (candidate, distance) in measured {
        if frontier
            .iter()
            .any(|(other, d)| *d <= distance && other.numbers.score <= candidate.numbers.score)
        {
            continue;
        }
        if frontier.iter().any(|(other, _)| {
            other.angles == candidate.angles && other.anchors == candidate.anchors
        }) {
            continue;
        }
        frontier.push((candidate, distance));
    }
    let points: Vec<(f32, f64)> = frontier
        .iter()
        .map(|(c, d)| (c.numbers.score, *d))
        .collect();
    let roles = roles(&points);
    for ((candidate, _), role) in frontier.iter_mut().zip(&roles) {
        candidate.role = *role;
    }
    if frontier.len() <= capacity {
        return frontier.into_iter().map(|(c, _)| c).collect();
    }
    // The named roles first, best optics first, then the unnamed points nearest the ideal
    // corner of the frontier.
    let mut keep: Vec<usize> = [
        CandidateRole::BestOptics,
        CandidateRole::Closest,
        CandidateRole::Balanced,
    ]
    .into_iter()
    .filter_map(|role| roles.iter().position(|&assigned| assigned == Some(role)))
    .collect();
    keep.truncate(capacity);
    let mut named = vec![false; frontier.len()];
    for &index in &keep {
        named[index] = true;
    }
    let costs = knee_costs(&points);
    let mut rest: Vec<usize> = named
        .iter()
        .enumerate()
        .filter_map(|(index, &is_named)| (!is_named).then_some(index))
        .collect();
    rest.sort_by(|&a, &b| costs[a].total_cmp(&costs[b]).then(a.cmp(&b)));
    keep.extend(rest.into_iter().take(capacity - keep.len()));
    keep.sort_unstable();
    let mut chosen = vec![false; frontier.len()];
    for &index in &keep {
        chosen[index] = true;
    }
    frontier
        .into_iter()
        .enumerate()
        .filter(|(index, _)| chosen[*index])
        .map(|(_, (candidate, _))| candidate)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_frontier_points_are_best_balanced_and_closest() {
        // Strictly better score means strictly larger distance: this is what a frontier is.
        let roles = roles(&[(10.0, 0.30), (12.0, 0.10), (20.0, 0.00)]);
        assert_eq!(
            roles,
            vec![
                Some(CandidateRole::BestOptics),
                Some(CandidateRole::Balanced),
                Some(CandidateRole::Closest),
            ]
        );
    }

    #[test]
    fn balanced_is_the_knee_not_the_middle_index() {
        // Five points; the third trades little optics for a lot of distance, the second is the
        // knee: close to the ideal corner on both numbers.
        let roles = roles(&[
            (10.0, 0.50),
            (10.5, 0.05),
            (18.0, 0.04),
            (19.0, 0.02),
            (20.0, 0.00),
        ]);
        assert_eq!(roles[0], Some(CandidateRole::BestOptics));
        assert_eq!(roles[1], Some(CandidateRole::Balanced));
        assert_eq!(roles[4], Some(CandidateRole::Closest));
        assert_eq!(roles[2], None);
        assert_eq!(roles[3], None);
    }

    #[test]
    fn a_short_frontier_has_no_balanced_point() {
        assert_eq!(roles(&[]), Vec::new());
        assert_eq!(roles(&[(10.0, 0.2)]), vec![Some(CandidateRole::BestOptics)]);
        assert_eq!(
            roles(&[(10.0, 0.2), (12.0, 0.1)]),
            vec![
                Some(CandidateRole::BestOptics),
                Some(CandidateRole::Closest)
            ]
        );
    }

    #[test]
    fn the_closest_point_keeps_the_better_optics_name_when_it_is_also_first() {
        // The first point is also the nearest one.
        let roles = roles(&[(10.0, 0.00), (12.0, 0.10), (20.0, 0.30)]);
        assert_eq!(roles[0], Some(CandidateRole::BestOptics));
        assert_eq!(
            roles
                .iter()
                .filter(|r| **r == Some(CandidateRole::Closest))
                .count(),
            0
        );
        assert_eq!(roles[1], Some(CandidateRole::Balanced));
        assert_eq!(roles[2], None);
    }
}
