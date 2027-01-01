//! Trusted replay parity and bounded row-visit measurements.

use std::{cell::Cell, time::Instant};

use super::*;

fn admitted(samples: &Samples, max_tiers: usize) -> ImitationReplay {
    let mut replay = ImitationReplay::new(max_tiers).unwrap();
    for row in 0..samples.states.len() {
        replay
            .push(
                ImitationRowData {
                    state: samples.states[row].clone(),
                    free: samples.free[row].clone(),
                    sensitivities: samples.sensitivities[row].clone(),
                    score_slopes: samples.slopes[row].clone(),
                    actions: samples.actions[row].clone(),
                    gain: samples.gains[row],
                    rejected: samples.rejected[row],
                },
                0,
            )
            .unwrap();
    }
    replay
}

fn verify_trusted_replay(device: &Device) {
    let device = device.clone();
    let fixture = Samples::uneven();
    let replay = admitted(&fixture, 8);
    for updates in [0, 5] {
        let config = ImitationConfig {
            mini_batch_size: 5,
            updates_per_round: updates,
            epochs_per_round: 2,
            ..config()
        };
        let mut trusted = trainer(device.clone(), 8);
        let mut checked = trainer(device.clone(), 8);
        checked.model = trusted.model.clone();
        let actual = trusted
            .train_imitation_replay(&replay, None, &config)
            .unwrap();
        let expected = checked
            .train_imitation_epochs(&fixture.batch(), &config)
            .unwrap();
        assert_eq!(actual.updates, expected.updates);
        assert_eq!(actual.attempted_minibatches, expected.attempted_minibatches);
        assert_eq!(
            actual.unsupported_minibatches,
            expected.unsupported_minibatches
        );
        assert_eq!(actual.labelled_tiers, expected.labelled_tiers);
        assert_eq!(actual.component_support, expected.component_support);
        assert_eq!(actual.action_samples, expected.action_samples);
        assert_eq!(
            actual.rejected_action_samples,
            expected.rejected_action_samples
        );
        assert_eq!(
            actual.applied_action_samples,
            expected.applied_action_samples
        );
        assert_eq!(trusted.update_count(), checked.update_count());
        assert_eq!(trusted.shuffle, checked.shuffle);
        if updates == 0 {
            assert_eq!(actual.attempted_minibatches, 6);
            assert_eq!(actual.stages.max_minibatch_rows, 5);
        }
        let losses = |m: ImitationMetrics| {
            [
                m.loss,
                m.sens_mse,
                m.cosine,
                m.action_loss,
                m.gain_loss,
                m.zero_loss,
                m.grad_norm,
            ]
        };
        close(&losses(actual), &losses(expected), TOLERANCE);
        compare_parameters(
            parameters(&trusted.model, None),
            parameters(&checked.model, None),
            WEIGHT_TOLERANCE,
        );
        compare_moments(
            captured_moments(&trusted),
            captured_moments(&checked),
            TOLERANCE,
        );
    }
}

#[test]
fn trusted_replay_preserves_cpu_learning_and_the_partial_epoch_tail() {
    verify_trusted_replay(&Device::flex());
}

#[test]
#[ignore = "opt-in trusted replay WGPU parity using the selected device"]
fn trusted_replay_preserves_wgpu_learning_and_the_partial_epoch_tail() {
    verify_trusted_replay(&Device::wgpu(burn::tensor::DeviceKind::default()));
}

#[test]
fn invalid_index_incompatible_layout_and_malformed_empty_columns_are_transactional() {
    let fixture = Samples::uneven();
    let replay = admitted(&fixture, 8);
    let mut learner = trainer(Device::flex(), 8);
    let config = ImitationConfig {
        updates_per_round: 1,
        mini_batch_size: replay.len(),
        ..config()
    };
    let seeded = learner
        .train_imitation_replay(&replay, None, &config)
        .unwrap();
    assert_eq!(seeded.updates, 1);
    let initial_weights = parameters(&learner.model, None);
    let initial_moments = captured_moments(&learner);
    let initial_rng = learner.shuffle.clone();
    let malformed = ImitationBatch {
        states: &[],
        ..fixture.batch()
    };
    assert!(matches!(
        learner.train_imitation_epochs(&malformed, &config),
        Err(TrainError::ShapeMismatch(_))
    ));
    assert!(matches!(
        learner.train_imitation_replay(&replay, Some(&[0, replay.len()]), &config),
        Err(TrainError::ShapeMismatch(_))
    ));
    let different_layout = ImitationReplay::new(4).unwrap();
    assert!(matches!(
        learner.train_imitation_replay(&different_layout, None, &config),
        Err(TrainError::ShapeMismatch(_))
    ));
    assert_eq!(learner.update_count(), 1);
    assert_eq!(learner.shuffle, initial_rng);
    compare_parameters(parameters(&learner.model, None), initial_weights, 0.0);
    compare_moments(captured_moments(&learner), initial_moments, 0.0);
}

struct CountedView<'a> {
    rows: &'a dyn ImitationRows,
    reads: Cell<usize>,
    support_reads: Cell<usize>,
}

impl ImitationRows for CountedView<'_> {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn row(&self, index: usize) -> RowRef<'_> {
        self.reads.set(self.reads.get() + 1);
        self.rows.row(index)
    }

    fn support(&self, index: usize) -> RowSupport {
        self.support_reads.set(self.support_reads.get() + 1);
        self.rows.support(index)
    }
}

fn measure_fixed_draws(rows: usize) -> (usize, usize, usize) {
    let mut fixture = Samples::new(rows, |_| 1);
    fixture.gains.fill(0.7);
    let replay = admitted(&fixture, 1);
    drop(fixture);
    let mut learner = trainer(Device::flex(), 1);
    let config = ImitationConfig {
        mini_batch_size: 3,
        updates_per_round: 2,
        ..config()
    };
    let (source, summary) = replay.view(None).unwrap();
    let counted = CountedView {
        rows: &source,
        reads: Cell::new(0),
        support_reads: Cell::new(0),
    };
    let started = Instant::now();
    let metrics = learner
        .train_imitation_rows(
            &counted,
            &config,
            PREPARED_ROUND_BUDGET_BYTES,
            &ImitationMemoryDiagnostics::default(),
            started,
            Some(summary),
        )
        .unwrap();
    let visits = (
        counted.reads.get(),
        counted.support_reads.get(),
        metrics.stages.max_source_tensor_bytes,
    );
    assert_eq!(metrics.stages.applied_rows, 6);
    assert!(visits.0 + visits.1 < rows);
    eprintln!(
        "replay fixed_draws population_rows={rows} replay_allocated_bytes={} row_reads={} \
         support_reads={} max_source_bytes={} applied_rows_per_s={:.1} elapsed_s={:.6}",
        replay.allocation_bytes(),
        visits.0,
        visits.1,
        visits.2,
        metrics.stages.applied_rows_per_second,
        started.elapsed().as_secs_f64(),
    );
    visits
}

#[test]
fn trusted_fixed_draws_visit_only_the_selected_rows() {
    let small = measure_fixed_draws(128);
    let large = measure_fixed_draws(512);
    assert_eq!(small.2, large.2);
    assert!(small.0 + small.1 < 60 && large.0 + large.1 < 60);
}

#[test]
#[ignore = "opt-in real CPU learner measurement across replay populations"]
fn trusted_fixed_draw_population_measurement() {
    let large = std::env::var("PLEOCHROMA_REPLAY_DRAW_MEASURE_ROWS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(8_192);
    for rows in [128, large.max(128)] {
        measure_fixed_draws(rows);
    }
}
