//! Imitation optimizer and recovery behavior on the CPU backend.

use super::*;

#[test]
fn a_batch_with_only_gains_trains_the_gain_head_and_reports_zero_for_the_rest() {
    let mut fx = Fixture::blank(8, MAX_TIERS);
    for (i, gain) in fx.oracle_gain.iter_mut().enumerate() {
        *gain = 2.0 + i as f32;
    }
    let mut trainer = trainer(MAX_TIERS, 1);
    let before = export(&trainer);
    let config = single_step(8);
    let metrics = trainer
        .train_imitation_epochs(&fx.batch(), &config)
        .unwrap();
    assert_eq!(metrics.updates, 1);
    assert_eq!(metrics.labelled_tiers, 0);
    assert_eq!(metrics.sens_mse, 0.0);
    assert_eq!(metrics.cosine, 0.0);
    assert!(metrics.gain_loss > 0.5, "gain loss {}", metrics.gain_loss);
    let gain_term = config.gain_coeff * metrics.gain_loss;
    assert!(
        (metrics.loss - gain_term).abs() < 1e-5,
        "loss {} vs gain term {gain_term}",
        metrics.loss
    );
    assert!(metrics.grad_norm.is_finite() && metrics.grad_norm > 0.0);
    // No NaN leaked into the weights through the empty sensitivity and direction terms.
    let after = export(&trainer);
    assert_ne!(after, before);
    assert!(after.sens_head.weights.iter().all(|w| w.is_finite()));
    assert!(after.tier_proj.weights.iter().all(|w| w.is_finite()));
}

#[test]
fn unlabelled_samples_are_ignored_and_the_labelled_ones_still_train() {
    let mut fx = Fixture::from_teacher(8, MAX_TIERS, 11);
    fx.clear_labels(2);
    fx.clear_labels(5);
    let expected: usize = (0..8)
        .filter(|&i| i != 2 && i != 5)
        .map(|i| fx.n_tiers[i])
        .sum();
    let mut trainer = trainer(MAX_TIERS, 1);
    let metrics = trainer
        .train_imitation_epochs(&fx.batch(), &single_step(8))
        .unwrap();
    assert_eq!(metrics.updates, 1);
    assert_eq!(metrics.labelled_tiers, expected);
    assert!(all_finite(&metrics), "{metrics:?}");
    assert!(metrics.sens_mse > 0.0 && metrics.grad_norm > 0.0);
}

#[test]
fn labels_of_tiers_that_are_not_free_do_not_change_the_result() {
    let mut pinned = Fixture::from_teacher(8, MAX_TIERS, 11);
    let mut garbage = Fixture::from_teacher(8, MAX_TIERS, 11);
    for free in pinned.free_tiers.iter_mut().chain(&mut garbage.free_tiers) {
        free[1] = false;
    }
    for sens in &mut garbage.sensitivities {
        sens[1] = component_row([100.0, -50.0, 25.0, 12.0]);
    }
    let config = ImitationConfig {
        mini_batch_size: 4,
        ..epoch_config()
    };
    let (mut first, mut second) = (trainer(MAX_TIERS, 3), trainer(MAX_TIERS, 3));
    let run_a = first
        .train_imitation_epochs(&pinned.batch(), &config)
        .unwrap();
    let run_b = second
        .train_imitation_epochs(&garbage.batch(), &config)
        .unwrap();
    assert_eq!(metric_core(run_a), metric_core(run_b)); // the timings differ from run to run
    assert_eq!(export(&first), export(&second));
}

#[test]
fn a_diverged_loss_is_reported_and_the_step_is_skipped() {
    let mut fx = Fixture::from_teacher(4, MAX_TIERS, 11);
    // (3e30)^2 overflows f32, so the regression loss is infinite.
    fx.sensitivities[0][0] = component_row([3.0e30, 0.0, 0.0, 0.0]);
    let mut trainer = trainer(MAX_TIERS, 1);
    let before = export(&trainer);
    let result = trainer.train_imitation_epochs(&fx.batch(), &ImitationConfig::default());
    // Every mini-batch holds sample 0, so every one is skipped and the round fails as a whole.
    assert!(
        matches!(result, Err(TrainError::NonFinite(_))),
        "{result:?}"
    );
    assert_eq!(trainer.update_count(), 0);
    assert_eq!(export(&trainer), before);
}

#[test]
fn a_diverged_mini_batch_is_skipped_and_the_others_still_train() {
    let mut fx = Fixture::from_teacher(8, MAX_TIERS, 11);
    // Only the mini-batch that holds sample 0 has an infinite loss.
    fx.sensitivities[0][0] = component_row([3.0e30, 0.0, 0.0, 0.0]);
    let config = ImitationConfig {
        mini_batch_size: 4,
        epochs_per_round: 1,
        ..epoch_config()
    };
    let mut via_call = trainer(MAX_TIERS, 5);
    let metrics = via_call
        .train_imitation_epochs(&fx.batch(), &config)
        .unwrap();
    assert_eq!((metrics.updates, metrics.skipped_minibatches), (1, 1));
    assert_eq!(via_call.update_count(), 1);
    assert!(all_finite(&metrics), "{metrics:?}");

    // The same schedule by hand with the poisoned mini-batch left out: equal weights show the
    // skipped mini-batch left the weights, the Adam moments and the schedule position alone.
    let mut by_hand = trainer(MAX_TIERS, 5);
    let batch = fx.batch();
    let mut order: Vec<usize> = (0..batch.len()).collect();
    by_hand.shuffle.shuffle(&mut order);
    for chunk in order.chunks(4).filter(|chunk| !chunk.contains(&0)) {
        let prepared = by_hand.pack_imitation(&batch, chunk);
        let outcome = by_hand.reference_update(prepared, &config).unwrap();
        assert!(outcome.stepped().is_some());
    }
    assert_eq!(by_hand.update_count(), 1);
    assert_eq!(export(&via_call), export(&by_hand));
}

#[test]
fn the_hand_built_batch_trains_and_counts_its_labelled_tiers() {
    let fx = hand_built();
    let mut trainer = trainer(4, 0);
    let metrics = trainer
        .train_imitation_epochs(&fx.batch(), &epoch_config())
        .unwrap();
    // Epoch mode, 2 epochs, one mini-batch of the 2 samples each.
    assert_eq!(metrics.updates, 2);
    assert_eq!(metrics.labelled_tiers, 3);
    assert_eq!(metrics.component_support, [3, 2, 3, 3, 0, 0, 0]);
    assert!(all_finite(&metrics), "{metrics:?}");
    assert!(metrics.sens_mse > 0.0 && metrics.gain_loss > 0.0);
}

#[test]
fn epochs_and_mini_batches_set_the_number_of_updates() {
    let fx = Fixture::from_teacher(10, MAX_TIERS, 11);
    let total_tiers: usize = fx.n_tiers.iter().sum();

    // 3 epochs x ceil(10 / 4) = 9 optimizer steps; the labelled tiers are counted once.
    let mut small = trainer(MAX_TIERS, 1);
    let config = ImitationConfig {
        mini_batch_size: 4,
        epochs_per_round: 3,
        ..epoch_config()
    };
    let metrics = small.train_imitation_epochs(&fx.batch(), &config).unwrap();
    assert_eq!(metrics.updates, 9);
    assert_eq!(small.update_count(), 9);
    assert_eq!(metrics.labelled_tiers, total_tiers);

    // A mini-batch larger than the batch is one step per epoch.
    let mut large = trainer(MAX_TIERS, 1);
    let default = epoch_config();
    let metrics = large.train_imitation_epochs(&fx.batch(), &default).unwrap();
    assert_eq!(metrics.updates, 2);
    assert_eq!(metrics.labelled_tiers, total_tiers);
}

#[test]
fn the_learning_rate_schedule_follows_the_trainer_update_counter() {
    let fx = Fixture::from_teacher(8, MAX_TIERS, 11);
    let config = ImitationConfig {
        learning_rate: 1e-2,
        lr_schedule: LrSchedule::Linear { total_updates: 1 },
        ..single_step(8)
    };
    let mut trainer = trainer(MAX_TIERS, 2);
    let start = export(&trainer);
    trainer
        .train_imitation_epochs(&fx.batch(), &config)
        .unwrap();
    let after_first = export(&trainer);
    assert_ne!(after_first, start, "the first update runs at the full rate");

    // Update index 1 is past the schedule's end: the rate is exactly zero, the weights stay put.
    trainer
        .train_imitation_epochs(&fx.batch(), &config)
        .unwrap();
    assert_eq!(export(&trainer), after_first);
    assert_eq!(trainer.update_count(), 2);
}

#[test]
fn thirty_updates_fit_a_fixed_teacher() {
    // 32 random Balanced states, labels from a teacher network of another seed. The metrics of a
    // call are the figures the update saw before its step, so the last entry is the state after
    // 29 updates.
    let fx = Fixture::from_teacher(32, MAX_TIERS, 11);
    let config = ImitationConfig {
        learning_rate: 1e-3,
        ..single_step(32)
    };
    let mut trainer = trainer(MAX_TIERS, 3);
    let history: Vec<ImitationMetrics> = (0..30)
        .map(|_| {
            trainer
                .train_imitation_epochs(&fx.batch(), &config)
                .unwrap()
        })
        .collect();

    assert!(history.iter().all(all_finite), "{history:?}");
    assert!(history.iter().all(|m| m.updates == 1));
    assert_eq!(trainer.update_count(), 30);
    let (first, last) = (history[0], history[29]);
    assert!(first.sens_mse > 0.0 && first.grad_norm > 0.0);
    assert!(
        last.sens_mse <= 0.5 * first.sens_mse,
        "sens_mse {} -> {}",
        first.sens_mse,
        last.sens_mse
    );
    assert!(
        last.cosine > first.cosine,
        "cosine {} -> {}",
        first.cosine,
        last.cosine
    );
    assert!(
        last.loss < first.loss,
        "loss {} -> {}",
        first.loss,
        last.loss
    );
}

#[test]
fn the_same_seed_gives_the_same_metrics_and_weights() {
    let fx = Fixture::from_teacher(24, MAX_TIERS, 11);
    let config = ImitationConfig {
        learning_rate: 1e-3,
        mini_batch_size: 8,
        epochs_per_round: 2,
        ..epoch_config()
    };
    let run = |seed: u64| {
        let mut trainer = trainer(MAX_TIERS, seed);
        let metrics = trainer
            .train_imitation_epochs(&fx.batch(), &config)
            .unwrap();
        (metrics, export(&trainer))
    };
    let (metrics_a, weights_a) = run(7);
    let (metrics_b, weights_b) = run(7);
    assert_eq!(metric_core(metrics_a), metric_core(metrics_b));
    assert_eq!(weights_a, weights_b);
    assert_eq!(metrics_a.updates, 6);

    // Another shuffle seed visits the mini-batches in another order.
    let (metrics_c, _) = run(8);
    assert_ne!(metric_core(metrics_a), metric_core(metrics_c));
}
