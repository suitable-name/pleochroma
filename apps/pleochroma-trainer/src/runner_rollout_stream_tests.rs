//! Regression cases for streamed admission, ordering and slot ownership.

use super::*;

#[test]
fn streamed_respawn_keeps_its_schedule_when_a_design_fails() {
    use pleochroma_ai::model::{ModelTier, TrainingMode};
    let split = crate::runner::tests::corpus_with_failed_start();
    let mut cfg = RunConfig::new(TrainingMode::Optimizer, ModelTier::Small);
    cfg.workers = 2;
    let (fallback, warnings) = build_stream_slot(&cfg, &split, None, 0, 4, 7).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(fallback.entry, 1);
    let (next, warnings) =
        build_stream_slot(&cfg, &split, None, 0, fallback.position.next_start(&cfg), 9).unwrap();
    assert_eq!(warnings, [] as [String; 0]);
    assert_eq!(next.entry, 2);
}

#[test]
fn unexpected_job_panic_reports_lost_slot_and_prevents_partial_restore() {
    let event = catch_job(7, || panic!("injected outer worker panic"));
    let DoneItem::LostSlot {
        slot_index,
        message,
    } = event
    else {
        panic!("expected a lost-slot event");
    };
    assert_eq!(slot_index, 7);
    assert!(message.contains("injected outer worker panic"));
    let error = restore_owned_slots(vec![None], Some(&message))
        .err()
        .expect("missing slot must fail");
    let description = error.to_string();
    assert!(description.contains("injected outer worker panic"));
    assert!(description.contains("restore the last committed recovery"));
}

#[test]
fn fixed_quotas_cover_the_rollout_without_fast_slot_stealing() {
    for (rollout, slots) in [(256, 27), (17, 6), (3, 12), (1024, 1024)] {
        let quotas = fixed_quotas(rollout, slots);
        assert_eq!(quotas.iter().sum::<usize>(), rollout);
        assert!(quotas.iter().max().unwrap() - quotas.iter().min().unwrap() <= 1);
        for local_step in 0..quotas.iter().copied().max().unwrap_or(0) {
            let active = quotas
                .iter()
                .enumerate()
                .filter_map(|(slot, &quota)| (local_step < quota).then_some(slot))
                .count();
            assert_eq!(
                active,
                slots.min(rollout.saturating_sub(local_step * slots))
            );
        }
    }
}

#[test]
fn remaining_quota_counts_only_unfinished_slots_and_steps() {
    assert_eq!(remaining_quota(&[3, 2, 1, 0], &[3, 1, 0, 0]), (2, 2));
    assert_eq!(remaining_quota(&[3, 2, 1], &[3, 2, 1]), (0, 0));
}

#[test]
fn uneven_quotas_follow_the_serial_slot_cadence() {
    for (steps, workers) in [(16, 12), (31, 7), (27, 27), (256, 27), (3, 12)] {
        let slots = workers.min(steps);
        let quotas = fixed_quotas(steps, slots);
        for every in 0..=5 {
            let mut phases: Vec<_> = (0..slots)
                .map(|w| super::super::teacher::slot_phase(every, 0, w))
                .collect();
            let mut completed = vec![0; slots];
            let mut attempts = vec![0; slots];
            for round in 0..7 {
                for w in 0..slots {
                    let quota = if round == 2 {
                        quotas[w].saturating_sub(w % 2)
                    } else {
                        quotas[w]
                    };
                    for local in 0..quota {
                        let observed = stream_labelled(every, phases[w], local);
                        let expected =
                            every != 0 && (w + completed[w] + local).is_multiple_of(every);
                        assert_eq!(
                            observed, expected,
                            "slot {w}, local step {local}, round {round}"
                        );
                        attempts[w] += usize::from(observed);
                    }
                    completed[w] += quota;
                    phases[w] = advance_phase(every, phases[w], quota);
                }
                if (steps, workers, every, round) == (16, 12, 2, 1) {
                    assert_eq!(attempts, [2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1]);
                }
            }
        }
    }
}

#[test]
fn coordinator_carries_each_slots_actual_teacher_cadence_through_recovery() {
    use crate::runner::slot_tests::{cpu_config, isolated_split_with_training};

    let mut cfg = cpu_config();
    cfg.workers = 12;
    cfg.rollout_size = 16;
    cfg.label_every = 2;
    let split = isolated_split_with_training(12);
    let mut control = TrainingRunner::new(cfg, split).unwrap();
    let first = collect(&mut control, &mut || true).unwrap().unwrap();
    assert_real_teacher_round(&control, &first, &[0; 12], 16);
    control.record_drained_rollout(first);
    let directory = tempfile::tempdir().unwrap();
    control.save_recovery(directory.path()).unwrap();
    let mut restored =
        TrainingRunner::new_for_recovery(control.cfg.clone(), control.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(restored.label_phases, control.label_phases);
    assert_eq!(restored.rng, control.rng);

    let completed = fixed_quotas(16, 12);
    let second = collect(&mut control, &mut || true).unwrap().unwrap();
    let resumed = collect(&mut restored, &mut || true).unwrap().unwrap();
    assert_real_teacher_round(&control, &second, &completed, 16);
    assert_eq!(resumed.teacher_eligible, second.teacher_eligible);
    assert_eq!(resumed.teacher_attempts, second.teacher_attempts);
    assert_eq!(resumed.diagnostics, second.diagnostics);
    assert_eq!(restored.label_phases, control.label_phases);
    assert_eq!(restored.rng, control.rng);
    assert_eq!(
        rmp_serde::to_vec(&restored.aggregate).unwrap(),
        rmp_serde::to_vec(&control.aggregate).unwrap(),
    );
}

#[test]
fn ppo_diagnostics_follow_the_same_slot_cadence() {
    use crate::runner::{
        Algorithm,
        slot_tests::{cpu_config, isolated_split_with_training},
    };

    let mut cfg = cpu_config();
    cfg.algo = Algorithm::Ppo;
    cfg.ppo.mini_batch_size = 4;
    cfg.workers = 3;
    cfg.rollout_size = 4;
    cfg.label_every = 2;
    let mut runner = TrainingRunner::new(cfg, isolated_split_with_training(3)).unwrap();
    let first = runner.collect_rollout(&mut || true).unwrap().unwrap();
    assert_real_teacher_round(&runner, &first, &[0; 3], 4);
    runner.record_drained_rollout(first);
    let second = runner.collect_rollout(&mut || true).unwrap().unwrap();
    assert_real_teacher_round(&runner, &second, &[2, 1, 1], 4);
    assert!(runner.aggregate.is_empty());
}

fn assert_real_teacher_round(
    runner: &TrainingRunner,
    rollout: &RolloutStats,
    previous: &[usize],
    steps: usize,
) {
    use std::collections::BTreeMap;

    let expected =
        previous
            .iter()
            .enumerate()
            .fold(BTreeMap::new(), |mut counts, (slot, &before)| {
                let n = steps / previous.len() + usize::from(slot < steps % previous.len());
                let count = (before..before + n)
                    .filter(|step| (slot + step).is_multiple_of(2))
                    .count();
                if count > 0 {
                    counts.insert((slot, slot, runner.split.family_by_entry()[slot]), count);
                }
                counts
            });
    let observed =
        rollout
            .teacher_eligible
            .iter()
            .fold(BTreeMap::new(), |mut counts, &(slot, entry)| {
                *counts
                    .entry((slot, entry, runner.split.family_by_entry()[entry]))
                    .or_insert(0) += 1;
                counts
            });
    assert_eq!(observed, expected);
    assert_eq!(rollout.steps, steps);
    assert_eq!(
        rollout.diagnostics.labels_eligible,
        rollout.teacher_eligible.len()
    );
    assert_eq!(
        rollout.diagnostics.label_attempts,
        rollout.teacher_attempts.len()
    );
    assert_eq!(
        rollout.diagnostics.labels_eligible,
        rollout.diagnostics.label_attempts + rollout.diagnostics.labels_reused,
    );
    assert!(rollout.diagnostics.labels_added <= rollout.diagnostics.fresh_labels_usable);
    assert!(rollout.diagnostics.fresh_labels_usable <= rollout.diagnostics.label_attempts);
    for &(slot, entry) in &rollout.teacher_attempts {
        assert_eq!(slot, entry);
    }
}

#[test]
fn paused_and_cancelled_coordinators_commit_the_admitted_slots_teacher_phase() {
    use crate::runner::{EnvError, slot_tests::cpu_config, tests::fixture_runner_with};
    use std::sync::atomic::Ordering;

    for cancelled in [false, true] {
        let cfg = cpu_config();
        let mut runner = fixture_runner_with(|config| {
            *config = cfg;
            config.workers = 3;
            config.rollout_size = 5;
        });
        let start = runner.rng.clone();
        let flag = Arc::clone(&runner.cancellation);
        let selected = coordinator_count(3, 5, pool::pool_threads());
        let mut polls = 0;
        let result = runner.iterate(&mut || {
            polls += 1;
            let admit = polls <= selected + 1;
            if !admit && cancelled {
                flag.store(true, Ordering::Relaxed);
            }
            admit
        });
        if cancelled {
            assert!(matches!(result, Err(RunnerError::Env(EnvError::Cancelled))));
            assert!(runner.needs_resync());
        } else {
            assert!(result.unwrap().is_none());
            assert!(!runner.needs_resync());
        }
        assert_eq!(runner.slots.len(), 3);
        assert_eq!(runner.stats.total_steps, 1);
        assert_eq!(runner.label_phases, [1, 1, 0]);
        assert_ne!(runner.rng, start);
        assert_eq!(runner.stats.iteration, 0);
    }
}

#[test]
fn action_streams_do_not_depend_on_completion_order() {
    let expected: Vec<_> = (0..8)
        .map(|slot| {
            let mut rng = stream_rng(71, ACTION_STREAM, 12, slot, 5);
            (0..4).map(|_| rng.next_f32()).collect::<Vec<_>>()
        })
        .collect();
    let mut observed = vec![Vec::new(); 8];
    for slot in [7, 1, 6, 0, 5, 2, 4, 3] {
        let mut rng = stream_rng(71, ACTION_STREAM, 12, slot, 5);
        observed[slot] = (0..4).map(|_| rng.next_f32()).collect();
    }
    assert_eq!(observed, expected);
}

#[test]
fn variable_completion_order_commits_records_canonically() {
    let mut completed = vec![(2, 0), (0, 1), (1, 1), (0, 0), (2, 1), (1, 0)];
    canonical_slot_order(&mut completed, |&(slot, step)| (slot, step));
    assert_eq!(completed, [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)]);
}

#[test]
fn a_slow_slot_does_not_block_an_unrelated_ready_slot() {
    // Slots 0 and 27 are unrelated: while slot 0 is in flight, a free coordinator
    // must still take slot 27.
    let mut ready: VecDeque<_> = (0..54).collect();
    assert_eq!(
        take_ready_batch(&mut ready, 27),
        (0..27).collect::<Vec<_>>()
    );
    assert_eq!(take_ready_batch(&mut ready, 1), [27]);
}

#[test]
fn coordinator_count_is_bounded_with_many_slots() {
    for (slots, rollout, cpus) in [(27, 256, 9), (1024, 1024, 9), (256, 8, 4), (12, 256, 1)] {
        let coordinators = coordinator_count(slots, rollout, cpus);
        assert!(coordinators <= slots.min(rollout).max(1));
        assert!(coordinators <= MAX_PENDING_WORK);
    }
}

#[test]
fn merged_probe_intervals_measure_wall_clock_union_within_rollout_elapsed() {
    let elapsed = 2.0f32;
    let intervals = [(0.1, 1.4), (0.3, 1.8), (1.9, 2.5)];
    let wall = merge_probe_intervals(intervals, elapsed);
    assert!((wall - 1.8).abs() < 1e-5, "wall={wall}");
    assert!(wall <= elapsed);
}
