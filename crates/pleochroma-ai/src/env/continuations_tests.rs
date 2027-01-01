use super::*;
use crate::env::{DEFAULT_LINE_SEARCH, GemstoneRlEnv, test_fixtures::fixture_env};

#[test]
fn staged_steps_match_ordered_search_and_commit_once() {
    let mut expected = fixture_env();
    let mut actual = fixture_env();
    let action = ContinuousTierAction::new(vec![-0.4; actual.current_design().tiers.len()]);
    for _ in 0..3 {
        let before = actual.current_design().clone();
        let mut work = actual.prepare_step_scaled(&action, &DEFAULT_LINE_SEARCH);
        assert!(actual.advance_step(&mut work).expect("current work"));
        assert_eq!(actual.current_design(), &before);
        let got = actual.complete_step(work).expect("ready work");
        let want = expected.step_scaled(&action, &DEFAULT_LINE_SEARCH);
        assert_eq!(got, want);
        assert_eq!(actual.current_design(), expected.current_design());
    }
}

#[test]
fn staged_teacher_retains_coordinates_rescue_and_evaluation_counts() {
    let env = fixture_env();
    let count = env.current_design().tiers.len();
    let probes: Vec<_> = (0..count).map(|tier| env.probe_tier(tier, 0.25)).collect();
    for scales in [&DEFAULT_LINE_SEARCH[..], &[][..]] {
        let expected = env.teacher_label_from_probes(0.25, &probes, scales);
        for parallel in [false, true] {
            let mut work = env.prepare_teacher_label_adaptive(0.25, &probes, scales, &|| parallel);
            while !env
                .advance_teacher_label_adaptive(&mut work, &|| parallel)
                .expect("current work")
            {
                assert!(
                    work.poll(),
                    "CPU fixture has no asynchronous optical request"
                );
            }
            let actual = env.complete_teacher_label(work).expect("ready work");
            // NaN denotes unavailable components in both paths; JSON preserves the mask as null.
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                serde_json::to_value(&expected).unwrap()
            );
        }
    }
}

#[test]
fn foreign_steps_and_teacher_work_fail_without_changing_either_episode() {
    let source = fixture_env();
    let mut other = fixture_env();
    let before = other.build_observation();
    let action = ContinuousTierAction::new(vec![0.0; before.tiers.len()]);

    let mut step = source.prepare_step_scaled(&action, &[1.0]);
    assert_eq!(other.advance_step(&mut step), Err(StagedWorkError::Stale));
    assert!(source.advance_step(&mut step).unwrap());
    assert_eq!(other.complete_step(step), Err(StagedWorkError::Stale));

    let tier = source.movable_tier_indices()[0];
    let probe = source.prepare_tier_probe(tier, 0.1);
    assert_eq!(
        other.complete_tier_probe(probe),
        Err(StagedWorkError::Stale)
    );
    let probes = vec![TierProbe::default(); before.tiers.len()];
    let mut teacher = source.prepare_teacher_label(0.1, &probes, &[1.0]);
    assert_eq!(
        other.advance_teacher_label(&mut teacher),
        Err(StagedWorkError::Stale)
    );
    assert!(matches!(
        other.complete_teacher_label(teacher),
        Err(StagedWorkError::Stale)
    ));

    assert_eq!(source.build_observation(), before);
    assert_eq!(other.build_observation(), before);
    assert_eq!(source.step_count(), 0);
    assert_eq!(other.step_count(), 0);
}

#[test]
fn reset_and_restore_each_invalidate_prepared_tickets_even_at_the_same_step() {
    let mut env = fixture_env();
    let before = env.build_observation();
    let saved = env.snapshot_episode().unwrap();
    let action = ContinuousTierAction::new(vec![0.0; before.tiers.len()]);
    let unready = env.prepare_step_scaled(&action, &[1.0]);
    assert_eq!(env.complete_step(unready), Err(StagedWorkError::NotReady));

    for reset in [true, false] {
        let mut work = env.prepare_step_scaled(&action, &[1.0]);
        assert!(env.advance_step(&mut work).unwrap());
        if reset {
            env.reset(7);
        } else {
            env.restore_episode(&saved).unwrap();
        }
        assert_eq!(env.advance_step(&mut work), Err(StagedWorkError::Stale));
        assert_eq!(env.complete_step(work), Err(StagedWorkError::Stale));
        assert_eq!(env.build_observation(), before);
        assert_eq!(env.step_count(), 0);
    }
}

#[test]
fn simultaneous_rejections_in_either_order_commit_only_one_transition() {
    for reverse in [false, true] {
        let mut env = fixture_env();
        let zero = ContinuousTierAction::new(vec![0.0; env.current_design().tiers.len()]);
        let malformed = ContinuousTierAction::new(Vec::new());
        let mut first = env.prepare_step_scaled(&zero, &[1.0]);
        let mut second = env.prepare_step_scaled(&malformed, &[1.0]);
        assert!(env.advance_step(&mut first).unwrap());
        assert!(env.advance_step(&mut second).unwrap());
        let (first, second) = if reverse {
            (second, first)
        } else {
            (first, second)
        };
        let committed = env.complete_step(first).unwrap();
        assert!(committed.info.rejection.is_some());
        assert_eq!(env.complete_step(second), Err(StagedWorkError::Stale));
        assert_eq!(env.build_observation(), committed.observation);
        assert_eq!(env.step_count(), 1);
    }
}

#[test]
fn abandoning_prepared_work_does_not_mutate_an_episode() {
    let env = fixture_env();
    let before = env.current_design().clone();
    let action = ContinuousTierAction::new(vec![0.2; before.tiers.len()]);
    drop(env.prepare_step_scaled(&action, &DEFAULT_LINE_SEARCH));
    assert_eq!(env.current_design(), &before);
}
