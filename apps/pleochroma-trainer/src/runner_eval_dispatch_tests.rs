use std::sync::{Mutex, atomic::Ordering};

use super::{super::EvalCase, *};

fn case(index: usize, entry: usize, restored: bool) -> DesignResult {
    DesignResult::Failed(EvalCase {
        design_id: i64::try_from(entry).unwrap(),
        failure: Some(format!(
            "{} {index}",
            if restored { "restored" } else { "pending" },
        )),
        ..EvalCase::default()
    })
}

#[test]
fn score_reduction_preserves_small_paired_gains_and_rejects_missing_pairs() {
    fn figures(before: f32, after: f32, sampled: Option<f32>) -> DesignResult {
        DesignResult::Figures(super::super::DesignFigures {
            case: EvalCase {
                deployment_base_score: Some(before),
                deployed_score: Some(after),
                ..EvalCase::default()
            },
            base_score: before,
            final_score: after,
            base: Optics::default(),
            fin: Optics::default(),
            sampled_final_score: sampled,
            oracle_final_score: None,
            model_evaluations: 0,
            model_steps: 0,
        })
    }
    let passes = EvalPasses {
        sampled: true,
        ..Default::default()
    };
    let big = 1e20;
    for reverse in [false, true] {
        let mut outcomes = vec![
            Ok(figures(big, big, None)),
            Ok(figures(10.0, 9.5, Some(9.25))),
            Ok(figures(3.0, 2.5, Some(2.75))),
        ];
        if reverse {
            outcomes.reverse();
        }
        let report = reduce(EvalFidelity::Fast, passes, outcomes).unwrap();
        assert_eq!(report.mean_base_score, report.mean_final_score);
        assert!((report.mean_improvement - 1.0 / 3.0).abs() < 1e-7);
        assert_eq!(report.mean_improvement_sampled, Some(0.5));
        assert_eq!(report.mean_counts.unwrap().sampled, 2);
        assert!(report.mean_deployed_score.is_some());
    }
    let partial = reduce(
        EvalFidelity::Fast,
        passes,
        vec![Ok(figures(2.0, 1.0, None)), Ok(case(0, 1, false))],
    )
    .unwrap();
    assert!(partial.mean_improvement_sampled.is_none());
    assert!(partial.mean_deployed_score.is_none());
}

fn weights(index: usize) -> Option<ObjectiveWeights> {
    (!index.is_multiple_of(2)).then(|| pleochroma_cut_core::ObjectivePreset::ALL[index].weights())
}

#[test]
fn partial_recovery_preserves_case_indices_and_counts_restores_before_pending_work() {
    // Repeated entries model an objective sweep; journal indices identify individual cases.
    let entries = [31, 11, 31, 7, 11, 41];
    let restored = [true, false, true, false, false, true];
    let tasks = entries
        .iter()
        .enumerate()
        .map(|(index, &entry)| {
            (
                entry,
                weights(index),
                restored[index].then(|| case(index, entry, true)),
            )
        })
        .collect();
    let progress = TrainingProgress::default();
    progress.phase("CPU evaluation", entries.len());
    let called = Mutex::new(Vec::new());
    let results = run_pending_cases(
        tasks,
        &progress,
        |entry| entry as u64,
        |index, entry, objective, current| {
            // Serialize these quick assertions so the first callback observes the pool before
            // any other pending callback can complete, independently of its CPU worker count.
            {
                let mut called = called.lock().unwrap();
                if called.is_empty() {
                    assert_eq!(progress.snapshot().completed_tasks, 3);
                    assert_eq!(current.tail.unfinished.load(Ordering::Relaxed), 3);
                }
                assert!(
                    !restored[index],
                    "restored cases must not be evaluated again"
                );
                assert_eq!(entry, entries[index]);
                assert_eq!(current.case, index + 1);
                assert_eq!(current.entry, entry);
                assert_eq!(format!("{objective:?}"), format!("{:?}", weights(index)));
                called.push(index);
            }
            Ok(case(index, entry, false))
        },
    );
    let mut called = called.into_inner().unwrap();
    called.sort_unstable();
    assert_eq!(called, [1, 3, 4]);
    assert_eq!(progress.snapshot().completed_tasks, entries.len());
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.validation_cases.len(), entries.len());
    for (index, progress_case) in snapshot.validation_cases.iter().enumerate() {
        assert_eq!(progress_case.case, index + 1);
        assert!(progress_case.result_completed);
        if restored[index] {
            // DOC-07: a restored whole-case result implies no synthetic pass history.
            assert!(
                progress_case.passes.is_empty(),
                "restored case {} has pass history",
                index + 1,
            );
            assert!(progress_case.result_durable);
        } else {
            assert!(!progress_case.result_durable);
        }
    }
    let report = reduce(EvalFidelity::Fast, EvalPasses::default(), results).unwrap();
    assert_eq!(report.failed, entries.len());
    assert_eq!(report.first_failure.as_deref(), Some("restored 0"));
    for (index, actual) in report.cases.iter().enumerate() {
        let DesignResult::Failed(expected) = case(index, entries[index], restored[index]) else {
            unreachable!();
        };
        assert_eq!(actual.design_id, expected.design_id);
        assert_eq!(actual.failure, expected.failure);
    }
}

#[test]
fn one_pending_case_can_share_spare_workers_despite_many_restored_cases() {
    let total = pool::pool_threads() + 3;
    let pending_index = total / 2;
    let tasks = (0..total)
        .map(|index| {
            (
                index,
                None,
                (index != pending_index).then(|| case(index, index, true)),
            )
        })
        .collect();
    let progress = TrainingProgress::default();
    progress.phase("CPU evaluation", total);
    let results = run_pending_cases(
        tasks,
        &progress,
        |entry| {
            assert_eq!(entry, pending_index);
            1
        },
        |index, entry, _, current| {
            assert_eq!(index, pending_index);
            assert_eq!(progress.snapshot().completed_tasks, total - 1);
            assert_eq!(current.tail.unfinished.load(Ordering::Relaxed), 1);
            assert_eq!(current.tail.is_active(), pool::pool_threads() > 1);
            Ok(case(index, entry, false))
        },
    );
    assert_eq!(results.len(), total);
    assert_eq!(progress.snapshot().completed_tasks, total);
}

#[test]
fn fully_restored_cases_need_no_cost_estimates_or_evaluation() {
    let tasks = (0..3)
        .map(|index| (index, None, Some(case(index, index, true))))
        .collect();
    let progress = TrainingProgress::default();
    progress.phase("CPU evaluation", 3);
    let results = run_pending_cases(
        tasks,
        &progress,
        |_| panic!("completed cases do not need scheduling"),
        |_, _, _, _| panic!("completed cases do not need evaluation"),
    );
    assert_eq!(results.len(), 3);
    assert_eq!(progress.snapshot().completed_tasks, 3);
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.validation_cases.len(), 3);
    for (index, progress_case) in snapshot.validation_cases.iter().enumerate() {
        assert_eq!(progress_case.case, index + 1);
        // DOC-07: a restored whole-case result leaves passes empty and is completed and durable.
        assert!(progress_case.passes.is_empty());
        assert!(progress_case.result_completed && progress_case.result_durable);
    }
}
