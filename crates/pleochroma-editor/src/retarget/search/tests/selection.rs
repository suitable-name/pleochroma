//! The options a frontier offers when more points qualify than were asked for, and what the
//! pick counts as removed.

use super::*;
use crate::retarget::search::selection::{Scores, frontier_of, select};
use pleochroma_cut_core::meet_preservation::{PreservationPolicy, PreservationViolation};

/// Six points on one frontier: the losses 10 to 15 and shape distances falling as the score
/// worsens, so no point is beaten on both numbers. Each has its own angle.
fn six_frontier_points() -> Vec<(SearchCandidate, f64)> {
    [
        (10.0_f32, 0.50),
        (11.0, 0.30),
        (12.0, 0.20),
        (13.0, 0.12),
        (14.0, 0.05),
        (15.0, 0.0),
    ]
    .into_iter()
    .map(|(loss, distance)| {
        let mut point = listed_option(CandidateKind::Optimized, loss, false);
        point.angles = vec![(0, f64::from(loss))];
        (point, distance)
    })
    .collect()
}

fn losses(options: &[SearchCandidate]) -> Vec<f32> {
    options.iter().map(|option| option.numbers.score).collect()
}

#[test]
fn a_long_frontier_keeps_as_many_options_as_were_asked_for() {
    let points = six_frontier_points();

    // The roles: loss 10 is the best optics, loss 15 the closest. The other points are scaled
    // over the frontier's own ranges (score 10..=15, distance 0..=0.50) and added:
    //   loss 11: 0.2 + 0.6  = 0.80  Balanced
    //   loss 12: 0.4 + 0.4  = 0.80
    //   loss 13: 0.6 + 0.24 = 0.84
    //   loss 14: 0.8 + 0.10 = 0.90
    // The tie goes to the better score, loss 11. The room left after the three named roles
    // goes to the unnamed points nearest the ideal corner: loss 12, then 13, then 14.

    let one = frontier_of(points.clone(), 1);
    assert_eq!(losses(&one), vec![10.0]);
    assert_eq!(one[0].role, Some(CandidateRole::BestOptics));

    let two = frontier_of(points.clone(), 2);
    assert_eq!(losses(&two), vec![10.0, 15.0]);
    assert_eq!(
        two.iter().map(|option| option.role).collect::<Vec<_>>(),
        vec![
            Some(CandidateRole::BestOptics),
            Some(CandidateRole::Closest)
        ]
    );

    let three = frontier_of(points.clone(), 3);
    assert_eq!(losses(&three), vec![10.0, 11.0, 15.0]);
    assert_eq!(
        three.iter().map(|option| option.role).collect::<Vec<_>>(),
        vec![
            Some(CandidateRole::BestOptics),
            Some(CandidateRole::Balanced),
            Some(CandidateRole::Closest),
        ]
    );

    let four = frontier_of(points.clone(), 4);
    assert_eq!(losses(&four), vec![10.0, 11.0, 12.0, 15.0]);
    let extra = four
        .iter()
        .find(|option| option.numbers.score == 12.0)
        .expect("the nearest unnamed point is kept");
    assert_eq!(extra.role, None);

    let five = frontier_of(points.clone(), 5);
    assert_eq!(losses(&five), vec![10.0, 11.0, 12.0, 13.0, 15.0]);
    for option in &five {
        if option.numbers.score == 12.0 || option.numbers.score == 13.0 {
            assert_eq!(option.role, None);
        }
    }

    let six = frontier_of(points, 6);
    assert_eq!(losses(&six), vec![10.0, 11.0, 12.0, 13.0, 14.0, 15.0]);
    assert_eq!(six.iter().filter(|option| option.role.is_none()).count(), 3);

    for capacity in 1..=6 {
        let kept = frontier_of(six_frontier_points(), capacity);
        assert_eq!(kept.len(), capacity, "capacity {capacity}");
        assert!(
            kept.windows(2)
                .all(|pair| pair[0].numbers.score < pair[1].numbers.score),
            "capacity {capacity}: {kept:?}"
        );
    }
}

#[test]
fn a_result_better_than_the_start_but_not_the_design_is_counted_not_listed() {
    let design = brilliant_at(1.72);
    let baseline = MeetPreservationBaseline::capture(&design).expect("the meet network captures");
    let facts = baseline
        .validate(&design, PreservationPolicy::RETARGET)
        .expect("the design keeps its meets");
    let mut candidate = listed_option(CandidateKind::Optimized, 27.0, false);
    candidate.angles = vec![(0, 0.5)];
    candidate.preservation = Some(facts);
    let selection = select(
        vec![candidate],
        &baseline,
        Scores {
            design: 25.0,
            start: 30.0,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert!(selection.offered.is_empty(), "{:?}", selection.offered);
    assert_eq!(selection.not_better, 1);
    assert_eq!(selection.not_scored, 0);
    assert!(selection.refused.is_empty(), "{:?}", selection.refused);
}

#[test]
fn a_candidate_that_loses_an_original_meet_is_refused_with_its_reason() {
    let design = brilliant_at(1.72);
    let baseline = MeetPreservationBaseline::capture(&design).expect("the meet network captures");
    let mut turned = design;
    let star = tier_named(&turned, "Star");
    turned.tiers[star].angle_deg += 20.0;
    let mut candidate = listed_option(CandidateKind::Optimized, 20.0, false);
    candidate.angles = vec![(star, turned.tiers[star].angle_deg)];
    candidate.design = turned;
    let selection = select(
        vec![candidate],
        &baseline,
        Scores {
            design: 25.0,
            start: 30.0,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert!(selection.offered.is_empty(), "{:?}", selection.offered);
    assert_eq!(selection.refused.len(), 1, "{:?}", selection.refused);
    match selection.refused[0].as_slice() {
        [InvalidReason::Preservation(reason)] => {
            assert_ne!(reason, &PreservationViolation::Cancelled);
        }
        other => panic!("expected a preservation reason, got {other:?}"),
    }
}

#[test]
fn select_reuses_the_facts_a_result_carries() {
    let design = brilliant_at(1.72);
    let baseline = MeetPreservationBaseline::capture(&design).expect("the meet network captures");
    let mut facts = baseline
        .validate(&design, PreservationPolicy::RETARGET)
        .expect("the design keeps its meets");
    facts.shape_distance = 0.123_456;
    let mut candidate = listed_option(CandidateKind::Optimized, 20.0, false);
    candidate.angles = vec![(0, 0.5)];
    candidate.preservation = Some(facts);
    let selection = select(
        vec![candidate],
        &baseline,
        Scores {
            design: 25.0,
            start: 30.0,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert_eq!(selection.offered.len(), 1);
    assert_eq!(selection.offered[0].preservation, Some(facts));
}

#[test]
fn on_a_score_tie_the_closer_shape_is_listed_alone() {
    let design = brilliant_at(1.72);
    let baseline = MeetPreservationBaseline::capture(&design).expect("the meet network captures");
    let facts = baseline
        .validate(&design, PreservationPolicy::RETARGET)
        .expect("the design keeps its meets");
    let option = |loss: f32, angle: f64, distance: f64| {
        let mut candidate = listed_option(CandidateKind::Optimized, loss, false);
        candidate.angles = vec![(0, angle)];
        candidate.preservation = Some(pleochroma_cut_core::meet_preservation::PreservationFacts {
            shape_distance: distance,
            ..facts
        });
        candidate
    };
    let scores = Scores {
        design: 25.0,
        start: 30.0,
    };
    // Same score, different shape distances: the closer one is listed alone, whichever comes
    // first in the candidates.
    for order in [
        vec![option(20.0, 0.5, 0.2), option(20.0, 0.6, 0.1)],
        vec![option(20.0, 0.6, 0.1), option(20.0, 0.5, 0.2)],
    ] {
        let selection = select(order, &baseline, scores, 3, false, &AtomicBool::new(false))
            .expect("not cancelled");
        assert_eq!(selection.offered.len(), 1, "{:?}", selection.offered);
        assert_eq!(selection.offered[0].angles, vec![(0, 0.6)]);
        assert_eq!(
            selection.offered[0]
                .preservation
                .map(|facts| facts.shape_distance),
            Some(0.1)
        );
    }
    // Equal in both: only the first is kept.
    let selection = select(
        vec![option(20.0, 0.5, 0.15), option(20.0, 0.7, 0.15)],
        &baseline,
        scores,
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert_eq!(selection.offered.len(), 1);
    assert_eq!(selection.offered[0].angles, vec![(0, 0.5)]);
}

/// The meet network of the standard brilliant for the selections built by hand.
fn captured_baseline() -> MeetPreservationBaseline {
    MeetPreservationBaseline::capture(&brilliant_at(1.72)).expect("the meet network captures")
}

#[test]
fn select_leaves_the_warnings_as_they_were() {
    let baseline = captured_baseline();
    let mut candidate = option_at(20.0, 0.1, 0.5);
    candidate.validity.warnings = vec!["x".to_string()];
    let selection = select(
        vec![candidate],
        &baseline,
        Scores {
            design: 25.0,
            start: 30.0,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert_eq!(selection.offered.len(), 1);
    assert_eq!(
        selection.offered[0].validity.warnings,
        vec!["x".to_string()],
        "picking the options adds nothing to an option's warnings"
    );
}

#[test]
fn select_drops_a_result_that_does_not_beat_the_design_by_the_floor() {
    let baseline = captured_baseline();
    // 24.96 + 0.05 = 25.01 does not beat the design (25.0); 24.0 + 0.05 does.
    let candidates = vec![option_at(24.96, 0.2, 0.5), option_at(24.0, 0.1, 0.6)];
    let selection = select(
        candidates,
        &baseline,
        Scores {
            design: 25.0,
            start: 25.0,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert_eq!(losses(&selection.offered), vec![24.0]);
    assert_eq!(selection.not_better, 0);
    assert_eq!(selection.not_scored, 0);
}

#[test]
fn select_drops_a_score_that_is_not_a_number() {
    let baseline = captured_baseline();
    let selection = select(
        vec![option_at(f32::NAN, 0.1, 0.5)],
        &baseline,
        Scores {
            design: 25.0,
            start: 30.0,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert!(selection.offered.is_empty(), "a NaN score offers nothing");
    assert_eq!(selection.not_scored, 1);
}

#[test]
fn select_drops_a_change_it_already_offers() {
    let baseline = captured_baseline();
    // Equal angles and anchors: the second one changes nothing the first does not already.
    let offered = option_at(10.0, 0.1, 0.5);
    let repeated = option_at(11.0, 0.05, 0.5);
    assert_eq!(offered.angles, repeated.angles);
    assert_eq!(offered.anchors, repeated.anchors);
    let selection = select(
        vec![repeated, offered],
        &baseline,
        Scores {
            design: 25.0,
            start: 30.0,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert_eq!(losses(&selection.offered), vec![10.0]);
}

#[test]
fn select_with_the_look_preferred_lists_the_keepers_first_and_fills_the_room() {
    let baseline = captured_baseline();
    let changes = |loss: f32, distance: f64, angle: f64| {
        let mut candidate = option_at(loss, distance, angle);
        candidate.validity = listed_option(CandidateKind::Optimized, loss, true).validity;
        candidate
    };
    let candidates = vec![
        option_at(20.0, 0.2, 1.0),
        option_at(21.0, 0.1, 2.0),
        changes(30.0, 0.30, 3.0),
        changes(31.0, 0.20, 4.0),
        changes(32.0, 0.10, 5.0),
    ];
    let selection = select(
        candidates,
        &baseline,
        Scores {
            design: 40.0,
            start: 45.0,
        },
        4,
        true,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    let angles: Vec<f64> = selection
        .offered
        .iter()
        .map(|option| option.angles[0].1)
        .collect();
    assert_eq!(
        angles,
        vec![1.0, 2.0, 3.0, 5.0],
        "the two that keep the look first, then the two changers nearest the ideal corner"
    );
    assert_eq!(selection.offered[0].role, Some(CandidateRole::BestOptics));
    assert_eq!(selection.offered[1].role, Some(CandidateRole::Closest));
    assert_eq!(selection.offered[2].role, None);
    assert_eq!(selection.offered[3].role, None);
}

#[test]
fn select_of_nothing_is_nothing() {
    let baseline = captured_baseline();
    let selection = select(
        Vec::new(),
        &baseline,
        Scores {
            design: 25.0,
            start: 30.0,
        },
        3,
        true,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert!(
        selection.offered.is_empty(),
        "nothing to select offers nothing"
    );
    assert_eq!(selection.not_better, 0);
    assert_eq!(selection.not_scored, 0);
    assert!(
        selection.refused.is_empty(),
        "nothing to select refuses nothing"
    );
}

#[test]
fn a_not_finite_design_score_offers_nothing() {
    let baseline = captured_baseline();
    let selection = select(
        vec![option_at(20.0, 0.1, 0.5)],
        &baseline,
        Scores {
            design: f32::NAN,
            start: 30.0,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert!(
        selection.offered.is_empty(),
        "a non-finite design score offers nothing"
    );
    assert_eq!(selection.not_scored, 1);
}
