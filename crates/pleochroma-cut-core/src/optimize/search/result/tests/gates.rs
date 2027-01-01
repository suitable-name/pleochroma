//! The score and tone gates and the ranking of competing finalists.

use super::{
    stepped::{C2, C3, C4, P3, P4, Rig, run, score_of, stepped, turned},
    *,
};
use crate::{
    design::Design,
    optimize::{
        options::{PatternGoal, PatternTerm},
        pattern_term::pattern_penalty,
        scored_stone::ScoredStone,
    },
};
use pleochroma::{color::metrics::PatternRequest, geometry::meet_solver::MeetConstraint};

fn state_scoring(rig: &Rig, score: f32, tone: Option<FaceUpTone>) -> ScoredState {
    ScoredState {
        after: ObjectiveComponents {
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            tilt_brilliance_pct: 0.0,
        },
        score,
        yield_loss_pct: score,
        tone,
        look: None,
        facts: rig.baseline(0.0).facts,
    }
}

const fn tone(l_star: f32, chroma: f32) -> FaceUpTone {
    FaceUpTone {
        l_star,
        chroma,
        ..FaceUpTone::NONE
    }
}

/// Only a change of an angle the search owns, or of a mast, makes a candidate. Fails when
/// a relation follower's angle counts as a change, or a no-op becomes a candidate.
#[test]
fn a_candidate_needs_a_direct_or_mast_change() {
    let rig = Rig::new();
    let mut original = stepped();
    original.ensure_tier_ids();
    let relation = original
        .parse_relation("P3 - 9.76")
        .expect("the relation reads");
    let follower = original.tier_ids[P4];
    original.tier_relations.insert(follower, relation);
    for (position, angle_deg) in original.evaluate_relations().expect("it evaluates") {
        original.tiers[position].angle_deg = angle_deg;
    }
    assert!(original.is_tier_driven(P4));

    let scored = state_scoring(&rig, 1.0, None);
    let ctx = rig.context();
    let made = |state: &Design| candidate_from(&original, state, &scored, &ctx);
    assert!(made(&original).is_none(), "no change");
    assert!(
        made(&turned(&original, &[(P4, 0.1)])).is_none(),
        "driven only"
    );

    let mut deeper = original.clone();
    deeper.tiers[C2].constraint = MeetConstraint::ScaleReference(0.5);
    let mast_only = made(&deeper).expect("a mast change is a change");
    assert_eq!(mast_only.changes, [] as [AngleChange; 0]);
    assert_eq!(mast_only.mast_changes.len(), 1);
    assert_eq!(mast_only.mast_changes[0].index, C2);

    let direct = made(&turned(&original, &[(P3, 0.1), (P4, 0.1)])).expect("direct");
    assert_eq!(super::stepped::moved(&direct), [P3]);
}

/// A `Full` score no worse than the start's passes, a worse one is a near miss, and a
/// tone moved against the goal is neither. Fails when equality is refused, or a tone refusal
/// becomes a miss the back-off retries.
#[test]
fn the_gate_tells_a_pass_from_a_miss_and_from_a_tone_refusal() {
    let rig = Rig::new();
    let mut baseline = rig.baseline(5.0);
    baseline.tone_before = Some(tone(50.0, 30.0));
    let ctx = rig.context();
    let verdict = |goal, state: &ScoredState| {
        let gate = Gate {
            design: &rig.design,
            ctx: &ctx,
            baseline: &baseline,
            tone_goal: goal,
        };
        (gate.clears(state), gate.misses_on_score(state))
    };
    // Better, equal and worse by one step of the last place, without a tone goal.
    let pass = (true, false);
    let miss = (false, true);
    let neither = (false, false);
    assert_eq!(verdict(None, &state_scoring(&rig, 4.0, None)), pass);
    assert_eq!(verdict(None, &state_scoring(&rig, 5.0, None)), pass);
    assert_eq!(
        verdict(None, &state_scoring(&rig, 5.0_f32.next_up(), None)),
        miss
    );

    // Each goal reads its own figure, within a tolerance of 1e-3.
    let cases = [
        (ToneGoal::Lighter, tone(49.9991, 0.0), tone(49.998, 90.0)),
        (ToneGoal::Deeper, tone(0.0, 29.9991), tone(90.0, 29.998)),
    ];
    for (goal, within, beyond) in cases {
        let (goal, within, beyond) = (Some(goal), Some(within), Some(beyond));
        for score in [4.0, 5.0, 6.0] {
            let expected = if score <= 5.0 { pass } else { miss };
            assert_eq!(verdict(goal, &state_scoring(&rig, score, within)), expected);
            assert_eq!(verdict(goal, &state_scoring(&rig, score, None)), expected);
            assert_eq!(verdict(goal, &state_scoring(&rig, score, beyond)), neither);
        }
    }
}

/// A state the tone refuses is not backed off, a state refused for its score is. Fails
/// when a tone refusal joins the misses (more sweeps than the end point's one).
#[test]
fn a_tone_refusal_is_not_backed_off() {
    let mut rig = Rig::new();
    rig.weights.tone_weight = 1.0;
    rig.weights.tone_goal = ToneGoal::Lighter;
    let current = turned(&rig.design, &[(C3, 1.0)]);
    let ctx = rig.context();
    for (tone_before, sweeps) in [(Some(tone(200.0, 0.0)), 1), (None, 4)] {
        // No score is this low, so only the tone tells the two runs apart.
        let mut baseline = rig.baseline(-1.0);
        baseline.tone_before = tone_before;
        let before = full_sweep_runs::count();
        let (result, _) = run(
            &ctx,
            &baseline,
            &rig.design,
            &current,
            &[],
            1,
            &quiet_summary(),
        )
        .expect("the workers start");
        assert_eq!(full_sweep_runs::count() - before, sweeps);
        assert_eq!(result.candidates.len(), 0);
    }
}

/// The result of an end point (the last crown step flatter) against these rivals, with the
/// number of sweeps. Every state gains volume unless it turns a step steeper.
fn ranked(rig: &Rig, rivals: &[(usize, f64)], keep: usize) -> (usize, OptimizeResult, Vec<usize>) {
    let current = turned(&rig.design, &[(C4, -0.5)]);
    let rivals: Vec<Rival> = rivals
        .iter()
        .enumerate()
        .map(|(position, &change)| Rival {
            design: turned(&rig.design, &[change]),
            start: position + 1,
            screen_score: f32::NEG_INFINITY,
        })
        .collect();
    let mut summary = quiet_summary();
    summary.best_start = 4;
    summary.polish_improvement = 0.5;
    let before = full_sweep_runs::count();
    let (result, evidence) = run(
        &rig.context(),
        &rig.baseline(score_of(&rig.design)),
        &rig.design,
        &current,
        &rivals,
        keep,
        &summary,
    )
    .expect("the workers start");
    let starts = evidence.iter().map(|entry| entry.2).collect();
    (full_sweep_runs::count() - before, result, starts)
}

/// Rivals are scored only while fewer than `keep` states passed, candidates rank by their
/// `Full` score with the end point first on a tie, and only the end point gets the polish gain.
/// Fails when a rival is scored past `keep`, or a better rival is credited with the polish.
#[test]
fn rivals_are_scored_only_as_needed_and_ranked_by_their_full_score() {
    let rig = Rig::new();
    let gain = |changes: &[(usize, f64)]| score_of(&turned(&rig.design, changes));
    // Preconditions: the order of the three gains, worked out by hand.
    assert!(gain(&[(C2, -0.5)]) < gain(&[(C4, -0.5)]));
    assert!(gain(&[(C4, -0.5)]) < gain(&[(C4, -0.2)]));
    assert!(gain(&[(C3, 0.5)]) > score_of(&rig.design));

    let (sweeps, alone, starts) = ranked(&rig, &[(C2, -0.5)], 1);
    assert_eq!(
        (sweeps, starts),
        (1, vec![4]),
        "the end point fills the request"
    );
    assert_eq!(alone.best_start, 4);
    assert_eq!(
        alone.outcome.polish_improvement.to_bits(),
        0.5_f32.to_bits()
    );

    let (sweeps, better, starts) = ranked(&rig, &[(C2, -0.5), (C3, -0.5)], 2);
    assert_eq!(
        (sweeps, starts),
        (2, vec![1, 4]),
        "the third state is not scored"
    );
    assert_eq!(better.best_start, 1);
    assert!(better.candidates[0].score < better.candidates[1].score);
    assert_eq!(super::stepped::moved(&better.candidates[0]), [C2]);
    assert_eq!(
        better.outcome.polish_improvement.to_bits(),
        0.0_f32.to_bits()
    );

    let (_, worse, starts) = ranked(&rig, &[(C4, -0.2)], 2);
    assert_eq!(starts, [4, 1]);
    assert_eq!(
        worse.candidates[0], alone.candidates[0],
        "a worse rival changes nothing"
    );
    assert_eq!(worse.outcome, alone.outcome);

    let (_, tied, starts) = ranked(&rig, &[(C4, -0.5)], 2);
    assert_eq!(starts, [4, 1], "a tie keeps the end point first");
    assert_eq!(tied.best_start, 4);
    assert_eq!(tied.outcome.polish_improvement.to_bits(), 0.5_f32.to_bits());

    let (sweeps, missed, starts) = ranked(&rig, &[(C3, 0.5), (C2, -0.5)], 2);
    assert_eq!((sweeps, starts), (3, vec![2, 4]), "a miss does not count");
    assert_eq!(missed.candidates.len(), 2);
}

/// Three pool states whose screening order is the reverse of their `Full` order: the best on
/// screening loses volume, the two that gain read worse than the start on screening. The end
/// point is the start, so nothing but the pool is rated.
fn reversed_orders(rig: &Rig, start: f32) -> Vec<Rival> {
    [((C3, 0.5), -2.0), ((C4, -0.2), 1.0), ((C2, -0.5), 2.0)]
        .into_iter()
        .zip(1_usize..)
        .map(|((change, screen), position)| Rival {
            design: turned(&rig.design, &[change]),
            start: position,
            screen_score: start + screen,
        })
        .collect()
}

/// The `Full` ratings alone decide against the start and order the list, whatever the
/// screening scores say; a cancel during them publishes nothing. The yield loss of every state
/// is worked out from its facet planes. Fails when a state that reads worse than the start on
/// screening is refused, the screening order survives, or a cancelled run lists a state.
#[test]
fn final_fidelity_decides_the_winner() {
    check_final_fidelity(&Rig::new(), None);
}

/// The pattern penalty of `state` under `term`, traced apart from any run.
fn pattern_points(rig: &Rig, term: PatternTerm, state: &Design) -> f32 {
    let solved = state.solve().expect("pinned");
    let planes = state.planes_from_solved(&solved);
    let stone = ScoredStone::of(state, &solved, &planes);
    pattern_penalty(Some(term), stone.finished(), &rig.material, None).expect("not cancelled")
}

/// The same with a pattern term on: every full score is the yield loss worked out by hand
/// plus the pattern penalty of that state. Fails as above, and when the final ratings leave the
/// term out.
#[test]
fn final_fidelity_decides_the_winner_with_a_pattern_term() {
    let rig = Rig::new();
    let winner = turned(&rig.design, &[(C2, -0.5)]);
    // A goal the winner is weak in, so that leaving the term out would show.
    let term = [
        PatternGoal::CenterObserver,
        PatternGoal::CenterEvenness,
        PatternGoal::CenterStatic,
        PatternGoal::FaceSparkle,
        PatternGoal::DarkPocket,
    ]
    .map(|goal| PatternTerm {
        goal,
        weight: 0.05,
        request: PatternRequest::screening(),
    })
    .into_iter()
    .find(|&term| pattern_points(&rig, term, &winner) > 2e-3)
    .expect("the stone is weak in one of the goals");
    check_final_fidelity(&rig, Some(term));
}

fn check_final_fidelity(rig: &Rig, term: Option<PatternTerm>) {
    let score = |state: &Design| {
        score_of(state) + term.map_or(0.0, |term| pattern_points(rig, term, state))
    };
    let start = score(&rig.design);
    let full = |change: (usize, f64)| score(&turned(&rig.design, &[change]));
    assert!(full((C2, -0.5)) < full((C4, -0.2)), "premise");
    assert!(
        full((C4, -0.2)) < start && start < full((C3, 0.5)),
        "premise"
    );
    let rivals = reversed_orders(rig, start);
    let cancel = AtomicBool::new(false);
    let ctx = SearchContext {
        cancel: Some(&cancel),
        pattern_term: term,
        ..rig.context()
    };
    let baseline = rig.baseline(start);
    let rate = || {
        run(
            &ctx,
            &baseline,
            &rig.design,
            &rig.design,
            &rivals,
            3,
            &quiet_summary(),
        )
        .expect("the workers start")
    };

    let before = full_sweep_runs::count();
    let (result, evidence) = rate();
    assert_eq!(
        full_sweep_runs::count() - before,
        3,
        "every pool state is rated"
    );
    let starts: Vec<usize> = evidence.iter().map(|entry| entry.2).collect();
    assert_eq!(
        starts,
        [3, 2],
        "the Full order, without the state that loses"
    );
    assert_eq!(result.candidates.len(), 2);
    assert_eq!(super::stepped::moved(&result.candidates[0]), [C2]);
    assert_eq!(super::stepped::moved(&result.candidates[1]), [C4]);
    let outcome = &result.outcome;
    assert!((outcome.after_score - full((C2, -0.5))).abs() < 1e-3);
    assert!((result.candidates[1].score - full((C4, -0.2))).abs() < 1e-3);
    let delta = outcome.before_score - outcome.after_score;
    assert!((delta - (start - full((C2, -0.5)))).abs() < 1e-3, "{delta}");
    assert_eq!(outcome.after, result.candidates[0].after);
    assert_eq!(outcome.changes, result.candidates[0].changes);

    // The third rating is stopped after two states were rated.
    super::super::record::arm_fault(2, super::super::record::Fault::CancelAfterSweep);
    let (stopped, none) = rate();
    assert!(stopped.outcome.cancelled);
    assert_eq!(stopped.candidates.len(), 0);
    assert_eq!(none.len(), 0);
    assert_eq!(stopped.outcome.changes, []);
    assert_eq!(
        stopped.outcome.after_score.to_bits(),
        stopped.outcome.before_score.to_bits()
    );
}

/// A pool state that ties the start at `Full` is a gain only if it beat the start on
/// screening; one that is better at `Full` is a gain whatever screening said. Fails when a state
/// that gains on neither score is proposed, or a `Full` gain is refused for its screening score.
#[test]
fn a_tie_at_full_needs_a_screening_gain() {
    let rig = Rig::new();
    let baseline = rig.baseline(5.0);
    let ctx = rig.context();
    let gate = Gate {
        design: &rig.design,
        ctx: &ctx,
        baseline: &baseline,
        tone_goal: None,
    };
    for (score, screen, gains) in [
        (5.0, 4.0, true),
        (5.0, 5.0, false),
        (5.0, 6.0, false),
        (4.0, 6.0, true),
    ] {
        let state = state_scoring(&rig, score, None);
        assert_eq!(gate.gains(&state, screen), gains, "{score} {screen}");
    }
}
