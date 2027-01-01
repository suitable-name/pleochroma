//! Tests of the overlap of rollout and update (`runner_update.rs`).
//!
//! They check which weights a rollout acts
//! with, that the timing of an install changes nothing, cancellation, the sync points and the
//! equality of the thread's PPO update with a direct call. They run on the built-in fixture with
//! the CPU trainer.

use super::{
    imitation::{LabelledSample, LabelledStates},
    tests::fixture_runner_with,
    update::{OwnedImitationBatch, UpdateJob},
    *,
};
use crate::stats::{TrainingRunStats, observations::LossAvailability};
use pleochroma_ai::{
    env::{TeacherLabel, flat_len},
    training::ImitationConfig,
};

/// A small imitation runner: one worker, 8 steps a rollout, every state labelled.
fn small_imitation_runner() -> TrainingRunner {
    fixture_runner_with(|c| {
        c.rollout_size = 8;
        c.label_every = 1;
        c.imitation.mini_batch_size = 8;
    })
}

/// Asserts that the rollout copy of the model of `runner` holds exactly the weights of `net`:
/// it gives the very numbers a reference model built from `net` on the same device gives, and
/// that is what a rollout acts with.
fn assert_rollout_acts_with(runner: &TrainingRunner, net: &GemstoneSetAttentionNetwork) {
    let (mut reference, _, _) = build_trainer(
        &runner.cfg.ppo,
        runner.cfg.tier,
        runner.split.max_tiers,
        DeviceChoice::Cpu,
        runner.cfg.seed,
    )
    .expect("a CPU trainer builds");
    reference.load_weights(net).expect("the shapes agree");
    let reference = reference.rollout_model();
    let states: Vec<Vec<f32>> = runner
        .slots
        .iter()
        .map(|slot| slot.obs.try_flatten(runner.split.max_tiers).unwrap())
        .collect();
    let n_tiers: Vec<usize> = runner.slots.iter().map(|s| s.obs.tiers.len()).collect();
    let mine = runner
        .rollout_model
        .forward_host(&states, &n_tiers)
        .unwrap();
    let theirs = reference.forward_host(&states, &n_tiers).unwrap();
    assert_eq!(mine.means, theirs.means);
    assert_eq!(mine.log_stds, theirs.log_stds);
    assert_eq!(mine.values, theirs.values);
}

fn iterate_once(runner: &mut TrainingRunner) -> IterationReport {
    runner
        .iterate(&mut || true)
        .expect("the round runs")
        .expect("it was not interrupted")
}

#[test]
fn a_rollout_acts_with_the_weights_of_the_update_before_the_last() {
    let mut runner = small_imitation_runner();
    let initial = runner.net.clone();
    assert_rollout_acts_with(&runner, &initial);

    // Iteration 0: update 0 is in flight, nothing is installed, rollout 1 still has the
    // initial weights.
    let first = iterate_once(&mut runner);
    assert_eq!(first.update_of_iteration, None);
    assert_eq!(runner.updater.in_flight(), Some(0));
    assert_eq!(runner.net, initial);
    assert_rollout_acts_with(&runner, &initial);

    // Iteration 1: update 0 is installed at the end of rollout 1 (which acted with the initial
    // weights), update 1 starts, rollout 2 will act with the weights of update 0.
    let second = iterate_once(&mut runner);
    assert_eq!(second.update_of_iteration, Some(0));
    assert_eq!(runner.updater.in_flight(), Some(1));
    let after_first = runner.net.clone();
    assert_ne!(after_first, initial, "update 0 moved the weights");
    assert_rollout_acts_with(&runner, &after_first);

    // Somebody syncs (a validation, a checkpoint): the network moves on to update 1, the rollout
    // copy does not, so the sequence of rollouts does not depend on when anybody looks.
    runner.sync_update().expect("the update finishes");
    assert!(runner.updater.in_flight().is_none());
    let after_second = runner.net.clone();
    assert_ne!(after_second, after_first, "update 1 moved the weights");
    assert_rollout_acts_with(&runner, &after_first);

    // The next wait point points the rollout copy at the installed weights, and the figures of
    // the update that was installed by the sync reach the report.
    let third = iterate_once(&mut runner);
    assert_eq!(third.update_of_iteration, Some(1));
    assert_rollout_acts_with(&runner, &after_second);
}

#[test]
fn the_weights_do_not_depend_on_when_the_update_is_installed() {
    // One run lets the updates finish on their own schedule; the other waits for every update
    // right after its iteration. Same rollouts, same updates, same weights.
    let mut free = small_imitation_runner();
    let mut waiting = small_imitation_runner();
    for _ in 0..3 {
        iterate_once(&mut free);
        iterate_once(&mut waiting);
        waiting.sync_update().expect("the update finishes");
        assert!(waiting.updater.in_flight().is_none());
    }
    free.sync_update().expect("the update finishes");
    assert_eq!(free.net, waiting.net);
    assert_eq!(free.stats().total_steps, waiting.stats().total_steps);
    assert_eq!(free.aggregate.len(), waiting.aggregate.len());
}

#[test]
fn cancelling_a_rollout_installs_the_update_in_flight() {
    let mut runner = small_imitation_runner();
    let initial = runner.net.clone();
    iterate_once(&mut runner);
    assert_eq!(runner.updater.in_flight(), Some(0));

    assert!(runner.iterate(&mut || false).unwrap().is_none());
    assert!(runner.updater.in_flight().is_none());
    assert_ne!(runner.net, initial, "update 0 was installed, not abandoned");
    let installed = runner.net.clone();
    assert_rollout_acts_with(&runner, &installed);
    assert_eq!(
        runner.stats().iteration,
        1,
        "the cancelled rollout counts for nothing"
    );

    // Its figures arrive with the next report.
    let next = iterate_once(&mut runner);
    assert_eq!(next.update_of_iteration, Some(0));
    assert!(next.imitation.is_some());
}

#[test]
fn validation_waits_for_the_update_in_flight() {
    let mut runner = small_imitation_runner();
    let initial = runner.net.clone();
    iterate_once(&mut runner);
    assert_eq!(runner.updater.in_flight(), Some(0));
    // No designs to play: the call only has to install the update.
    assert!(runner.validate(0).unwrap().is_none());
    assert!(runner.updater.in_flight().is_none());
    assert_ne!(runner.net, initial);
}

#[test]
fn a_restart_keeps_the_weights_of_the_update_in_flight() {
    let mut runner = small_imitation_runner();
    let initial = runner.net.clone();
    iterate_once(&mut runner);
    runner.reset().expect("the environments rebuild");
    assert!(runner.updater.in_flight().is_none());
    assert_ne!(runner.net, initial);
    let installed = runner.net.clone();
    assert_rollout_acts_with(&runner, &installed);
    // The figures belong to the statistics that were reset.
    assert!(runner.installed_update.is_none());
    assert_eq!(runner.stats().iteration, 0);
    let after = iterate_once(&mut runner);
    assert_eq!(after.update_of_iteration, None);
}

#[test]
fn a_ppo_update_on_the_thread_is_the_update_a_direct_call_makes() {
    let mut runner = fixture_runner_with(|c| {
        c.algo = Algorithm::Ppo;
        c.workers = 2;
        c.rollout_size = 8;
        c.label_every = 0;
        c.ppo.mini_batch_size = 8;
        c.ppo.epochs_per_batch = 1;
    });
    let initial = runner.net.clone();
    runner
        .collect_rollout(&mut || true)
        .expect("the rollout runs")
        .expect("it was not interrupted");
    let UpdateJob::Ppo(batch) = runner.ppo_job().expect("the batch builds") else {
        panic!("a PPO run builds a PPO job");
    };

    // The serial path: a fresh trainer like the thread's, the same batch, a direct call.
    let (mut direct, _, _) = build_trainer(
        &runner.cfg.ppo,
        runner.cfg.tier,
        runner.split.max_tiers,
        DeviceChoice::Cpu,
        runner.cfg.seed,
    )
    .expect("a CPU trainer builds");
    direct.load_weights(&initial).expect("the shapes agree");
    let mut expected = direct
        .train_rollout_epochs(&batch.as_batch())
        .expect("the direct update runs");
    let expected_net = direct.model.export_to_set_attention().unwrap();

    runner.updater.start(0, UpdateJob::Ppo(batch)).unwrap();
    runner.sync_update().unwrap();
    assert_eq!(runner.net, expected_net);
    assert_ne!(runner.net, initial);
    let installed = runner
        .installed_update
        .take()
        .expect("the update was installed");
    assert!(installed.train.packing_ms.is_finite() && installed.train.packing_ms >= 0.0);
    assert!(installed.train.update_ms.is_finite() && installed.train.update_ms >= 0.0);
    expected.packing_ms = 0.0;
    expected.update_ms = 0.0;
    let mut installed_metrics = installed.train;
    installed_metrics.packing_ms = 0.0;
    installed_metrics.update_ms = 0.0;
    assert_eq!(installed_metrics, expected);
}

#[test]
fn synchronized_metrics_show_pending_update_then_iteration_reports_it_once() {
    let mut runner = small_imitation_runner();
    let _ = iterate_once(&mut runner);
    runner.stats.last_train = pleochroma_ai::training::TrainingMetrics {
        policy_loss: -1.0,
        ..Default::default()
    };
    runner.stats.last_imitation = Some(pleochroma_ai::training::ImitationMetrics {
        loss: -2.0,
        sens_mse: 1.5,
        zero_loss: 0.75,
        zero_sens: 0.5,
        zero_action: 0.125,
        zero_gain: 0.125,
        component_support: [3, 2, 3, 3, 0, 0, 0],
        ..Default::default()
    });
    runner.sync_update().unwrap();
    let installed = runner
        .installed_update
        .as_ref()
        .expect("sync installed the completed update");
    let update_id = installed.iteration;
    let train = installed.train.clone();
    let imitation = installed
        .imitation
        .expect("the imitation update has metrics");

    assert_eq!(runner.stats().last_train, train);
    assert_eq!(runner.stats().last_imitation, Some(imitation));
    assert_eq!(runner.stats().update_of_iteration, Some(update_id));
    assert_eq!(runner.stats().update_secs, installed.secs);

    let point = runner.metric_point(0.0);
    assert_eq!(point.update_of_iteration, Some(update_id));
    assert_eq!(point.policy_loss, train.policy_loss);
    assert_eq!(point.imitation_loss, imitation.loss);
    assert_eq!(point.sens_mse, imitation.sens_mse);
    assert_eq!(point.component_support, imitation.component_support);
    assert_eq!(point.zero_loss, imitation.zero_loss);
    assert_eq!(point.zero_sens, imitation.zero_sens);
    assert_eq!(point.zero_action, imitation.zero_action);
    assert_eq!(point.zero_gain, imitation.zero_gain);
    assert_eq!(point.update_secs, installed.secs);
    assert_eq!(point.weight_export_ms, installed.export_secs * 1_000.0);
    assert_eq!(point.packing_ms, imitation.packing_ms);
    assert_eq!(point.training_host_ms, imitation.update_ms);

    let report = iterate_once(&mut runner);
    assert_eq!(report.update_of_iteration, Some(update_id));
    assert_eq!(report.train, train);
    assert_eq!(report.imitation, Some(imitation));
    assert_eq!(
        runner.metric_point(0.0).update_of_iteration,
        Some(update_id)
    );
}

#[test]
fn production_phase_delays_appear_once_in_iteration_wall_time() {
    use crate::stats::observations::{Phase, with_phase_delay};
    use std::time::{Duration, Instant};
    let mut runner = fixture_runner_with(|config| {
        config.algo = Algorithm::Ppo;
        config.rollout_size = 8;
        config.label_every = 0;
        config.ppo.mini_batch_size = 8;
        config.ppo.epochs_per_batch = 1;
    });
    let delay = Duration::from_millis(6);
    let phases = [
        Phase::Rollout,
        Phase::Bootstrap,
        Phase::Gae,
        Phase::Snapshot,
        Phase::Queue,
        Phase::Wait,
        Phase::Install,
        Phase::PolicyRefresh,
    ];
    for phase in phases {
        let outer = Instant::now();
        let previous_total = runner.stats().telemetry.training_wall_secs;
        let _ = with_phase_delay(phase, delay, || iterate_once(&mut runner));
        let independently_observed = outer.elapsed().as_secs_f64();
        let telemetry = &runner.stats().telemetry;
        let timing = telemetry.last_iteration.as_ref().unwrap();
        assert!(timing.secs >= delay.as_secs_f64() && timing.secs <= independently_observed);
        assert!((telemetry.training_wall_secs - previous_total - timing.secs).abs() < 1e-10);
        let injected: Vec<_> = timing
            .phases
            .iter()
            .filter(|interval| interval.phase == phase && interval.secs >= delay.as_secs_f64())
            .collect();
        // PPO refreshes for bootstrap and after its own update; instrumented work is real in both.
        let count = if phase == Phase::PolicyRefresh { 2 } else { 1 };
        assert_eq!(injected.len(), count, "{phase:?}");
        assert!(
            injected
                .iter()
                .all(|span| span.start_secs.unwrap() + span.secs <= timing.secs)
        );
    }
}

#[test]
fn overlap_and_explicit_final_drain_share_the_same_outer_wall_denominator() {
    use crate::stats::observations::{Phase, with_phase_delay};
    use std::time::{Duration, Instant};
    let mut runner = small_imitation_runner();
    let outer = Instant::now();
    let _ = iterate_once(&mut runner);
    let _ = with_phase_delay(Phase::Rollout, Duration::from_millis(6), || {
        iterate_once(&mut runner)
    });
    let before_drain = runner.stats().telemetry.training_wall_secs;
    let drain_started = Instant::now();
    with_phase_delay(Phase::FinalDrain, Duration::from_millis(6), || {
        runner.drain_update()
    })
    .unwrap();
    let drain_outer = drain_started.elapsed().as_secs_f64();
    let duration = outer.elapsed().as_secs_f64();
    let telemetry = &runner.stats().telemetry;
    let uncovered = telemetry.training_wall_secs - before_drain;
    assert!((0.006..=drain_outer).contains(&uncovered));
    assert!(telemetry.training_wall_secs <= duration);
    assert_eq!(telemetry.updates.len(), 2);
    assert!(
        telemetry
            .external_phases
            .iter()
            .any(|span| span.phase == Phase::FinalDrain)
    );
}

#[test]
fn first_batch_ppo_refusal_reports_attempt_without_install_or_export() {
    let mut runner = fixture_runner_with(|config| {
        config.algo = Algorithm::Ppo;
        config.rollout_size = 8;
        config.label_every = 0;
        config.ppo.mini_batch_size = 8;
        config.ppo.epochs_per_batch = 1;
    });
    let _ = runner.collect_rollout(&mut || true).unwrap().unwrap();
    let UpdateJob::Ppo(mut batch) = runner.ppo_job().unwrap() else {
        panic!("PPO did not build its own job");
    };
    for old in &mut batch.old_log_probs {
        *old += 0.8;
    }
    let before = runner.net.clone();
    runner.updater.start(0, UpdateJob::Ppo(batch)).unwrap();
    runner.drain_update().unwrap();
    let event = runner.stats().telemetry.updates.last().unwrap();
    let ppo = event.ppo.as_ref().unwrap();
    assert_eq!(ppo.attempted_minibatches, 1);
    assert_eq!(ppo.refused_minibatches, 1);
    assert_eq!(event.applied(), 0);
    assert_eq!(event.weight_export_secs, 0.0);
    assert_eq!(event.imitation_loss(), LossAvailability::Ppo);
    assert_eq!(event.imitation_loss().value(), None);
    assert_eq!(runner.net, before);
    assert_eq!(runner.updater.update_count().unwrap(), 0);
}

#[test]
fn rg14_update_events_survive_validation_save_resume_and_the_final_drain() {
    use crate::stats::{TrainingRunStats, observations::UpdateBoundary};
    let mut runner = fixture_runner_with(|config| {
        config.rollout_size = 2;
        config.imitation.updates_per_round = 1;
        config.imitation.mini_batch_size = 2;
        config.label_every = 1;
    });
    let temporary = tempfile::tempdir().unwrap();
    let recovery = tempfile::tempdir().unwrap();
    let id = runner.stats().telemetry.run_id.clone();
    let mut history = Vec::new();
    for number in 1_usize..=11 {
        let report = iterate_once(&mut runner);
        let mut point = runner.metric_point(0.0);
        let source = number.checked_sub(2);
        assert_eq!(report.update_of_iteration, source);
        assert_eq!(point.update_of_iteration, source);
        let recorded = (
            point.imitation_loss,
            point.grad_norm,
            point.update_secs,
            point.packing_ms,
        );
        if matches!(number, 9 | 10) {
            let _ = runner.validate(1).unwrap().unwrap();
            let validation_point = runner.metric_point(0.0);
            point.attach_validation(&validation_point);
            assert_eq!(
                point.validation_identity.as_ref().unwrap().iteration,
                number
            );
            assert_eq!(point.update_of_iteration, source);
            assert_eq!(
                recorded,
                (
                    point.imitation_loss,
                    point.grad_norm,
                    point.update_secs,
                    point.packing_ms
                )
            );
        }
        history.push(point);
        if number == 9 {
            runner.save_recovery(recovery.path()).unwrap();
            let mut resumed =
                TrainingRunner::new_for_recovery(runner.cfg.clone(), runner.split.clone()).unwrap();
            resumed.restore_recovery(recovery.path()).unwrap();
            assert_eq!(resumed.stats().telemetry.run_id, id);
            runner = resumed;
        }
    }
    let captured = serde_json::to_value(&history).unwrap();
    runner.drain_update().unwrap();
    runner.drain_update().unwrap();
    let stats = runner.export_stats(&history, &[]);
    assert_eq!(
        serde_json::to_value(&stats.metrics_history).unwrap(),
        captured
    );
    let path = temporary.path().join("rg14.json");
    stats.save_to_path(&path).unwrap();
    let imported = TrainingRunStats::load_from_file(path.to_str().unwrap()).unwrap();
    let telemetry = imported.telemetry.unwrap();
    assert_eq!(telemetry.run_id, id);
    assert_eq!(
        telemetry
            .updates
            .iter()
            .map(|event| event.rollout)
            .collect::<Vec<_>>(),
        (0..11).collect::<Vec<_>>()
    );
    assert_eq!(
        telemetry.updates.last().unwrap().boundary,
        UpdateBoundary::Drain
    );
    for point in imported.metrics_history.iter().skip(1) {
        let source = point.update_of_iteration.unwrap();
        let event = &telemetry.updates[source];
        let imitation = event.imitation.as_ref().unwrap();
        assert_eq!(point.imitation_loss.to_bits(), imitation.loss.to_bits());
        assert_eq!(point.grad_norm.to_bits(), imitation.grad_norm.to_bits());
        assert_eq!(point.update_secs.to_bits(), event.host_secs.to_bits());
    }
}

/// A labelled row with only a verified positive action on a mobile tier: no component
/// slopes, no gain.
fn action_only_sample() -> LabelledSample {
    let mut state = vec![0.0; flat_len(1)];
    state[0] = 0.25;
    state[pleochroma_ai::env::GLOBAL_DIM + pleochroma_ai::env::MOBILITY_INDEX] = 1.0;
    let label = TeacherLabel {
        tiers: vec![None],
        oracle_gain: None,
        oracle_scale: None,
        action_target: Some(vec![0.4]),
        evaluations: 0,
    };
    LabelledSample::new(state, vec![true], &label)
}

/// MET-06: an imitation round whose rows have no support for any enabled term takes no
/// optimizer step, exports no weights and records a no-supervision ledger event that survives
/// a stats save and reload.
#[test]
fn an_imitation_round_without_supervision_reports_no_applied_step_and_keeps_recovery_truthful() {
    let mut runner = small_imitation_runner();
    let before = runner.net.clone();
    let mut replay =
        LabelledStates::with_budget(4, crate::runner::config::MAX_LABEL_BYTES, 1).unwrap();
    replay.push(action_only_sample()).unwrap();
    let config = ImitationConfig {
        action_coeff: 0.0,
        cosine_coeff: 0.0,
        gain_coeff: 0.0,
        mini_batch_size: 1,
        updates_per_round: 1,
        ..runner.cfg.imitation.clone()
    };
    let batch = OwnedImitationBatch::snapshot(&replay, 7, Some(1)).unwrap();
    runner
        .updater
        .start(0, UpdateJob::Imitation { batch, config })
        .unwrap();
    runner.drain_update().unwrap();
    let event = runner.stats().telemetry.updates.last().unwrap();
    assert_eq!(event.rollout, 0);
    let imitation = event.imitation.as_ref().unwrap();
    assert_eq!(imitation.updates, 0);
    assert_eq!(
        imitation.attempted_minibatches, 0,
        "the no-draw gate returns before any attempt"
    );
    assert_eq!(imitation.unsupported_minibatches, 0);
    assert_eq!(event.applied(), 0);
    assert_eq!(event.weight_export_secs, 0.0);
    assert_eq!(runner.net, before);
    assert_eq!(event.imitation_loss(), LossAvailability::NoSupervision);
    assert_eq!(event.imitation_loss().value(), None);
    assert_eq!(
        event.counts().unwrap().describe(),
        "0 applied / 0 attempted, 0 refused, 0 nonfinite, 0 without support"
    );
    let point = runner.metric_point(0.0);
    assert_eq!(point.update_of_iteration, Some(0));
    assert_eq!(
        point
            .update_counts
            .map(crate::stats::observations::UpdateCounts::describe)
            .as_deref(),
        Some("0 applied / 0 attempted, 0 refused, 0 nonfinite, 0 without support")
    );
    let stats = runner.export_stats(std::slice::from_ref(&point), &[]);
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("no-support.json");
    stats.save_to_path(&path).unwrap();
    let loaded = TrainingRunStats::load_from_file(path.to_str().unwrap()).unwrap();
    let telemetry = loaded.telemetry.unwrap();
    let saved = telemetry.updates.last().unwrap();
    assert_eq!(saved.rollout, 0);
    assert_eq!(saved.imitation_loss(), LossAvailability::NoSupervision);
    assert_eq!(saved.applied(), 0);
    assert_eq!(saved.weight_export_secs, 0.0);
    assert_eq!(saved.imitation.as_ref().unwrap().updates, 0);
    assert_eq!(
        loaded
            .metrics_history
            .last()
            .unwrap()
            .update_counts
            .unwrap()
            .describe(),
        "0 applied / 0 attempted, 0 refused, 0 nonfinite, 0 without support"
    );
}

/// MET-06: a drawn mini-batch without support is attempted and counted as unsupported while
/// the supported mini-batch of the same round applies its single Adam step.
#[test]
fn an_unsupported_drawn_minibatch_is_counted_while_a_supported_one_still_applies() {
    let mut runner = small_imitation_runner();
    let mut replay =
        LabelledStates::with_budget(4, crate::runner::config::MAX_LABEL_BYTES, 1).unwrap();
    replay.push(action_only_sample()).unwrap();
    let mut gain_state = vec![0.0; flat_len(1)];
    gain_state[0] = 0.5;
    let gain_label = TeacherLabel {
        tiers: vec![None],
        oracle_gain: Some(0.7),
        oracle_scale: Some(1.0),
        action_target: None,
        evaluations: 0,
    };
    replay
        .push(LabelledSample::new(gain_state, vec![true], &gain_label))
        .unwrap();
    let config = ImitationConfig {
        action_coeff: 0.0,
        cosine_coeff: 0.0,
        gain_coeff: 0.1,
        mini_batch_size: 1,
        epochs_per_round: 1,
        updates_per_round: 0,
        ..runner.cfg.imitation.clone()
    };
    let batch = OwnedImitationBatch::snapshot(&replay, 11, None).unwrap();
    runner
        .updater
        .start(0, UpdateJob::Imitation { batch, config })
        .unwrap();
    runner.drain_update().unwrap();
    let event = runner.stats().telemetry.updates.last().unwrap();
    let imitation = event.imitation.as_ref().unwrap();
    assert_eq!(imitation.attempted_minibatches, 2);
    assert_eq!(imitation.unsupported_minibatches, 1);
    assert_eq!(imitation.updates, 1);
    assert_eq!(event.applied(), 1);
    assert!(event.imitation_loss().value().is_some());
}
