//! Stamping: which facts are reused, which states are validated again, and what the result
//! reads after a candidate is dropped.

use super::{
    super::{
        AngleChange, MastChange, OptimizeCandidate, OptimizeResult, authoring_identity,
        materialize_candidate, materialize_outcome, provenance::StampBasis,
    },
    stamped::{
        baseline_of, bipyramid, candidate, components, facts_of, stamp, stretched, unstamped,
    },
};
use crate::{
    design::Design,
    meet_preservation::{PreservationFacts, telemetry::PhaseSlot},
};

/// The original and three states that keep its meets, one per candidate.
fn states() -> (Design, [Design; 3]) {
    let original = bipyramid();
    let states = [1.02, 1.03, 1.04].map(|axial| stretched(&original, axial, |_| true));
    (original, states)
}

/// Facts no validation gives, so a stamp that holds them reused them.
fn marker(original: &Design, original_meets: usize) -> PreservationFacts {
    PreservationFacts {
        original_meets,
        ..facts_of(original, original)
    }
}

fn candidates_of(original: &Design, states: &[Design; 3]) -> Vec<OptimizeCandidate> {
    states
        .iter()
        .zip([1.0_f32, 2.0, 3.0])
        .map(|(state, score)| candidate(original, state, score))
        .collect()
}

fn stamped_facts(result: &OptimizeResult) -> Vec<PreservationFacts> {
    result
        .candidates
        .iter()
        .map(|c| c.provenance.as_ref().expect("stamped").preservation)
        .collect()
}

/// Fails when facts are reused by position alone: the second entry
/// differs in tier ids only, the third is another state. Also fails when the diagnostics hold
/// work from before the run.
#[test]
fn facts_are_reused_only_for_the_very_state_that_was_scored() {
    let (original, states) = states();
    let mut renumbered = states[1].clone();
    renumbered.tier_ids.reverse();
    let baseline = baseline_of(&original);
    // Work done before the run, which no stamp may count.
    baseline
        .validate(
            &original,
            crate::meet_preservation::PreservationPolicy::OPTIMIZE,
        )
        .expect("the original validates");
    let start = baseline.diagnostics();
    let solves = PhaseSlot::Solve as usize;
    assert!(start.phase_calls[solves] > 0);
    let basis = StampBasis {
        diagnostics_start: start.clone(),
        original_facts: marker(&original, 999),
        scored: vec![
            (states[0].clone(), marker(&original, 101), 5),
            (renumbered, marker(&original, 102), 6),
            (states[0].clone(), marker(&original, 103), 7),
        ],
    };
    let mut result = unstamped(candidates_of(&original, &states));
    let before = result.outcome.clone();
    stamp(&original, &baseline, &basis, &mut result);

    assert_eq!(
        stamped_facts(&result),
        [
            marker(&original, 101),
            facts_of(&original, &states[1]),
            facts_of(&original, &states[2]),
        ]
    );
    let done = baseline.diagnostics().since(&start).phase_calls[solves];
    assert!(done > 0, "two states were validated here");
    let last = result.candidates[2].provenance.as_ref().expect("stamped");
    assert_eq!(last.diagnostics.phase_calls[solves], done);
    // Nothing was dropped, so the outcome is the search's own.
    assert_eq!(result.best_start, 9);
    assert_eq!(result.outcome.changes, before.changes);
    assert_eq!(result.outcome.polish_improvement, before.polish_improvement);
    assert_eq!(result.outcome.provenance, result.candidates[0].provenance);
}

/// Fails when missing evidence drops a candidate or borrows
/// another's facts: only the first of three entries is known.
#[test]
fn candidates_without_evidence_are_validated_here() {
    let (original, states) = states();
    let baseline = baseline_of(&original);
    let basis = StampBasis {
        diagnostics_start: baseline.diagnostics(),
        original_facts: marker(&original, 999),
        scored: vec![(states[0].clone(), marker(&original, 101), 5)],
    };
    let mut result = unstamped(candidates_of(&original, &states));
    stamp(&original, &baseline, &basis, &mut result);
    assert_eq!(
        stamped_facts(&result),
        [
            marker(&original, 101),
            facts_of(&original, &states[1]),
            facts_of(&original, &states[2]),
        ]
    );
}

/// The two ways a candidate is lost.
#[derive(Debug, Clone, Copy)]
enum Loss {
    /// Tier `A` turns to 89.8 degrees: its follower may not.
    Unsettled,
    /// One crown mast moves alone: a four-facet apex splits.
    Split,
}

fn lost(original: &Design, loss: Loss) -> OptimizeCandidate {
    let mut bad = candidate(original, original, 0.5);
    match loss {
        Loss::Unsettled => bad.changes.push(AngleChange {
            index: 0,
            from_deg: 45.0,
            to_deg: 89.8,
        }),
        Loss::Split => bad.mast_changes.push(MastChange {
            index: 0,
            from_mast: 0.5,
            to_mast: 0.55,
        }),
    }
    bad
}

/// The stamped result of three candidates with those at `lose` replaced by bad ones. The
/// candidates were seen on the starts 5, 6 and 7.
fn with_losses(lose: &[(usize, Loss)]) -> (Design, [Design; 3], OptimizeResult) {
    let (original, states) = states();
    let mut candidates = candidates_of(&original, &states);
    for &(position, loss) in lose {
        candidates[position] = lost(&original, loss);
    }
    let baseline = baseline_of(&original);
    let basis = StampBasis {
        diagnostics_start: baseline.diagnostics(),
        original_facts: marker(&original, 999),
        scored: states
            .iter()
            .zip([5_usize, 6, 7])
            .map(|(state, start)| (state.clone(), facts_of(&original, state), start))
            .collect(),
    };
    let mut result = unstamped(candidates);
    stamp(&original, &baseline, &basis, &mut result);
    (original, states, result)
}

/// Fails when the discarded winner stays in the outcome, the order
/// of the survivors changes, the start of a dropped candidate is named, or the polish figure
/// of the dropped winner survives.
#[test]
fn the_first_survivor_is_promoted_with_its_own_figures() {
    for (lose, kept, start) in [(0, [1, 2], 6), (1, [0, 2], 5), (2, [0, 1], 5)] {
        for loss in [Loss::Unsettled, Loss::Split] {
            let (original, states, result) = with_losses(&[(lose, loss)]);
            let label = format!("{loss:?} at {lose}");
            assert_eq!(result.candidates.len(), 2, "{label}");
            for (survivor, &position) in result.candidates.iter().zip(&kept) {
                let expected = [1.0_f32, 2.0, 3.0][position];
                assert_eq!(survivor.score.to_bits(), expected.to_bits(), "{label}");
                let stamp = survivor.provenance.as_ref().expect("stamped");
                assert_eq!(
                    stamp.candidate,
                    authoring_identity(&states[position]).expect("serializes"),
                    "{label}"
                );
                let (trial, _, _) = materialize_candidate(&original, survivor)
                    .expect("a kept candidate applies to the original");
                assert_eq!(trial, states[position], "{label}");
            }
            let best = [1.0_f32, 2.0, 3.0][kept[0]];
            assert_eq!(result.best_start, start, "{label}");
            assert_eq!(result.outcome.after, components(best), "{label}");
            assert_eq!(result.outcome.after_score.to_bits(), best.to_bits());
            assert_eq!(
                result.outcome.after_yield_loss_pct.to_bits(),
                (best + 0.5).to_bits()
            );
            assert_eq!(result.outcome.changes, result.candidates[0].changes);
            assert_eq!(result.mast_changes, result.candidates[0].mast_changes);
            assert_eq!(result.outcome.polish_improvement, 0.0, "{label}");
            assert_eq!(result.outcome.provenance, result.candidates[0].provenance);
        }
    }
}

/// Fails when a result with every candidate dropped keeps a change,
/// the dropped winner's figures or no stamp: it is the original, stamped with the facts the
/// run measured of it.
#[test]
fn dropping_every_candidate_publishes_a_stamped_original() {
    let (original, _, result) =
        with_losses(&[(0, Loss::Split), (1, Loss::Unsettled), (2, Loss::Split)]);
    assert_eq!(result.candidates.len(), 0);
    let outcome = &result.outcome;
    assert_eq!(result.best_start, 0);
    assert_eq!(outcome.after, outcome.before);
    assert_eq!(
        outcome.after_score.to_bits(),
        outcome.before_score.to_bits()
    );
    assert_eq!(
        outcome.after_yield_loss_pct.to_bits(),
        outcome.before_yield_loss_pct.to_bits()
    );
    assert_eq!(outcome.changes, []);
    assert_eq!(result.mast_changes, []);
    assert_eq!(outcome.polish_improvement, 0.0);
    let stamp = outcome.provenance.as_ref().expect("still stamped");
    assert_eq!(stamp.preservation, marker(&original, 999));
    assert_eq!(stamp.masts, []);
    assert_eq!(
        stamp.candidate,
        authoring_identity(&original).expect("serializes")
    );
    let (trial, _, count) =
        materialize_outcome(&original, outcome).expect("the original applies to itself");
    assert_eq!((trial, count), (original, 0));
}
