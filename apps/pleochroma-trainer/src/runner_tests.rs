//! Unit tests of the training runner.
//!
//! They cover configuration, the learning-rate schedule, the rejection
//! and label counters, the target and weight draws, and the runner on the built-in fixture (an
//! imitation round, a PPO round, the three-way validation, the threaded evaluation). The
//! labelling schedule is tested in `runner_teacher.rs`, the labelled aggregate in
//! `runner_imitation.rs`, the objective draws in `runner_objective.rs`, the thread pools in
//! `runner_pool.rs` and the evaluation reduction in `runner_eval.rs`.

use pleochroma_ai::{
    env::{
        DEFAULT_LINE_SEARCH, StepInfo, StepRejection, TeacherLabel, TierSensitivity,
        objective_coefficients, weight_fractions,
    },
    training::{ImitationConfig, LrSchedule, TrainingMetrics},
};
use pleochroma_cut_core::{Design, ObjectivePreset};

use super::{
    config::{
        DEFAULT_VALIDATION_DESIGNS, DEFAULT_VALIDATION_EVERY, MAX_LABEL_EVERY, default_workers,
        linear_schedule_for,
    },
    envs::sampled_source_material,
    objective::TRAINABLE_PRESETS,
    types::{Bucket, bucket},
    *,
};
use crate::dataset::MINERAL_SPECTRUM;

#[test]
fn the_linear_schedule_counts_one_update_per_mini_batch_and_epoch() {
    // 200 iterations x 4 epochs x (1024 / 128 = 8 mini-batches).
    assert_eq!(
        linear_schedule_for(200, 1024, 128, 4),
        LrSchedule::Linear {
            total_updates: 6400
        }
    );
    // 300 steps in mini-batches of 128 are 3 batches (the last one short): 100 x 2 x 3.
    assert_eq!(
        linear_schedule_for(100, 300, 128, 2),
        LrSchedule::Linear { total_updates: 600 }
    );
    // An empty run still has a valid (non-zero) schedule.
    assert_eq!(
        linear_schedule_for(0, 128, 64, 4),
        LrSchedule::Linear { total_updates: 1 }
    );
}

#[test]
fn a_resumed_linear_schedule_ends_later_by_the_updates_already_done() {
    assert_eq!(
        resumed_schedule(LrSchedule::Linear { total_updates: 100 }, 50),
        LrSchedule::Linear { total_updates: 150 }
    );
    assert_eq!(
        resumed_schedule(LrSchedule::Constant, 50),
        LrSchedule::Constant
    );
    assert_eq!(
        resumed_schedule(LrSchedule::Linear { total_updates: 10 }, u64::MAX),
        LrSchedule::Linear {
            total_updates: u64::MAX
        }
    );
}

/// A default retarget configuration with `edit` applied.
fn config_with(edit: impl FnOnce(&mut RunConfig)) -> RunConfig {
    let mut cfg = RunConfig::new(TrainingMode::Retarget, ModelTier::Small);
    edit(&mut cfg);
    cfg
}

/// Whether `edit` makes the default configuration invalid.
fn refused(edit: impl FnOnce(&mut RunConfig)) -> bool {
    config_with(edit).validate().is_err()
}

#[test]
fn the_config_defaults() {
    let cfg = config_with(|_| {});
    assert_eq!(cfg.workers, default_workers());
    assert!((1..=MAX_WORKERS).contains(&cfg.workers));
    assert_eq!(cfg.validation_every, DEFAULT_VALIDATION_EVERY);
    assert_eq!(cfg.validation_every, 10);
    assert_eq!(cfg.validation_designs, DEFAULT_VALIDATION_DESIGNS);
    assert_eq!(cfg.max_step_deg, None);
    assert_eq!(cfg.ppo.lr_schedule, LrSchedule::Constant);
    assert_eq!(cfg.algo, Algorithm::Imitation);
    assert_eq!(cfg.imitation, ImitationConfig::default());
    assert_eq!(cfg.label_every, 2);
    assert_eq!(cfg.label_h_deg, None);
    assert_eq!(cfg.label_capacity, 50_000);
    assert_eq!(cfg.explore_std, 0.3);
    assert_eq!(cfg.max_rejected_steps, 8);
    assert_eq!(cfg.line_search, DEFAULT_LINE_SEARCH);
    assert_eq!(cfg.objectives, ObjectiveSampling::Mixed);
    assert_eq!(cfg.same_material_frac, 0.25);
    assert!(cfg.validate().is_ok());
    assert_eq!(MAX_WORKERS, 1024);
}

#[test]
fn the_worker_count_is_limited_to_the_documented_range() {
    assert!(refused(|c| c.workers = 0));
    assert!(refused(|c| c.workers = MAX_WORKERS + 1));
    assert!(!refused(|c| c.workers = MAX_WORKERS));
    assert!(!refused(|c| c.workers = 1));
    assert!(refused(|c| c.rollout_size = 0));
    assert!(refused(|c| c.validation_every = 0));
    assert!(refused(|c| c.validation_designs = 0));
}

#[test]
fn the_step_limit_must_be_a_positive_number_of_degrees() {
    for bad in [
        0.0,
        -0.5,
        f64::NAN,
        f64::INFINITY,
        f64::MAX,
        f64::MIN_POSITIVE,
        f64::from(f32::from_bits(45)),
    ] {
        assert!(
            refused(|c| c.max_step_deg = Some(bad)),
            "{bad} must be refused"
        );
    }
    assert!(!refused(|c| c.max_step_deg = Some(0.25)));
}

#[test]
fn the_ppo_mini_batch_must_fit_the_rollout_only_in_ppo_mode() {
    let too_big = |c: &mut RunConfig| {
        c.rollout_size = 32;
        c.ppo.mini_batch_size = 64;
    };
    assert!(
        !refused(too_big),
        "imitation does not read the PPO mini-batch"
    );
    assert!(refused(|c| {
        too_big(c);
        c.algo = Algorithm::Ppo;
    }));
    // The imitation mini-batch is capped by the data, not by the rollout.
    assert!(!refused(|c| {
        c.rollout_size = 8;
        c.imitation.mini_batch_size = 256;
    }));
    assert!(refused(|c| c.imitation.mini_batch_size = 0));
    assert!(refused(|c| c.imitation.learning_rate = f32::NAN));
}

#[test]
fn the_label_period_is_limited_and_imitation_needs_labels() {
    assert!(!refused(|c| c.label_every = MAX_LABEL_EVERY));
    assert!(refused(|c| c.label_every = MAX_LABEL_EVERY + 1));
    assert_eq!(MAX_LABEL_EVERY, 64);
    // Without labels an imitation run has nothing to learn from; PPO ignores them.
    assert!(refused(|c| c.label_every = 0));
    assert!(!refused(|c| {
        c.label_every = 0;
        c.algo = Algorithm::Ppo;
    }));
    assert!(refused(|c| c.label_capacity = 0));
    assert!(!refused(|c| c.label_capacity = 1));
}

#[test]
fn the_probe_size_must_be_a_positive_number_of_degrees_when_set() {
    for bad in [
        0.0,
        -0.25,
        f64::NAN,
        f64::INFINITY,
        f64::MAX,
        f64::MIN_POSITIVE,
        f64::from(f32::from_bits(45)),
    ] {
        assert!(
            refused(|c| c.label_h_deg = Some(bad)),
            "{bad} must be refused"
        );
    }
    assert!(!refused(|c| c.label_h_deg = Some(0.25)));
    assert!(!refused(|c| c.label_h_deg = None));
}

#[test]
fn the_exploration_noise_must_be_finite_and_not_negative() {
    for bad in [-0.1, f32::NAN, f32::INFINITY] {
        assert!(refused(|c| c.explore_std = bad), "{bad} must be refused");
    }
    assert!(!refused(|c| c.explore_std = 0.0));
    assert!(!refused(|c| c.explore_std = 1.5));
}

#[test]
fn checkpoint_exports_the_probe_displacement_in_the_training_observation() {
    for probe in [None, Some(0.125)] {
        let runner = fixture_runner_with(|cfg| {
            cfg.max_step_deg = Some(0.375);
            cfg.label_h_deg = probe;
        });
        assert_eq!(
            runner.checkpoint().probe_scale_deg,
            Some(f64::from(runner.slots[0].obs.global.probe_scale_deg))
        );
    }
}

#[test]
fn the_line_search_needs_at_least_one_positive_finite_scale() {
    assert!(refused(|c| c.line_search = Vec::new()));
    for bad in [0.0, -0.5, f64::NAN, f64::INFINITY] {
        assert!(
            refused(|c| c.line_search = vec![1.0, bad]),
            "{bad} must be refused"
        );
    }
    assert!(!refused(|c| c.line_search = vec![1.0]));
    assert!(!refused(|c| c.line_search = vec![2.0, 0.5, 0.1, 0.01]));
}

#[test]
fn the_same_material_share_is_a_fraction() {
    for bad in [-0.1, 1.1, f32::NAN] {
        assert!(
            refused(|c| c.same_material_frac = bad),
            "{bad} must be refused"
        );
    }
    assert!(!refused(|c| c.same_material_frac = 0.0));
    assert!(!refused(|c| c.same_material_frac = 1.0));
}

#[test]
fn every_rejection_reason_has_its_bucket() {
    let wrong_length = StepRejection::WrongActionLength {
        expected: 3,
        got: 2,
    };
    for (rejection, want) in [
        (None, Bucket::Accepted),
        (Some(StepRejection::UnsafeAngle), Bucket::Unsafe),
        (Some(StepRejection::NoUsableMast), Bucket::Unsafe),
        (Some(StepRejection::NonFiniteDelta), Bucket::Unsafe),
        (Some(StepRejection::PreservationViolation), Bucket::Unsafe),
        (Some(wrong_length), Bucket::Unsafe),
        (Some(StepRejection::Unsolvable), Bucket::Unsolvable),
        (Some(StepRejection::RelationsUnsolvable), Bucket::Unsolvable),
        (Some(StepRejection::NotClosed), Bucket::NotClosed),
        (Some(StepRejection::NonFiniteScore), Bucket::NotClosed),
        (Some(StepRejection::GirdleViolation), Bucket::Girdle),
        (
            Some(StepRejection::ManufacturabilityRegression),
            Bucket::Manufacturability,
        ),
        (Some(StepRejection::NotImproved), Bucket::NotImproved),
    ] {
        assert_eq!(bucket(rejection), want, "{rejection:?}");
    }
}

#[test]
fn a_rollout_counts_each_step_in_one_bucket() {
    let info = |rejection| StepInfo {
        rejection,
        ..StepInfo::default()
    };
    let mut rollout = RolloutStats::default();
    for step in [
        info(None),
        info(Some(StepRejection::NonFiniteScore)),
        info(Some(StepRejection::GirdleViolation)),
        info(Some(StepRejection::NotImproved)),
        info(Some(StepRejection::NotImproved)),
        info(Some(StepRejection::UnsafeAngle)),
    ] {
        rollout.count_rejection(step.rejection);
    }
    assert_eq!(rollout.accepted, 1);
    assert_eq!(rollout.rej_not_closed, 1);
    assert_eq!(rollout.rej_girdle, 1);
    assert_eq!(rollout.rej_not_improved, 2);
    assert_eq!(rollout.rej_unsafe, 1);
    assert_eq!(rollout.rej_unsolvable + rollout.rej_manufacturability, 0);
    // Every step is in exactly one bucket.
    let counted = rollout.accepted
        + rollout.rej_unsafe
        + rollout.rej_unsolvable
        + rollout.rej_not_closed
        + rollout.rej_girdle
        + rollout.rej_manufacturability
        + rollout.rej_not_improved;
    assert_eq!(counted, 6);
}

/// A label of `evaluations` candidates with one tier of the given score slope.
fn label(score: f32, gain: Option<f32>, evaluations: usize) -> TeacherLabel {
    let tier = TierSensitivity {
        components: [score; 7],
        score,
        forward_probe: true,
    };
    TeacherLabel {
        tiers: vec![Some(tier)],
        oracle_gain: gain,
        oracle_scale: gain.map(|_| 1.0),
        action_target: None,
        evaluations,
    }
}

#[test]
fn the_oracle_gain_of_a_rollout_is_the_mean_over_its_labels() {
    let mut rollout = RolloutStats::default();
    assert!(rollout.mean_oracle_gain().is_none());
    assert_eq!(rollout.total_evaluations(), 0);

    assert!(rollout.record_label(&label(1.0, Some(2.0), 7)));
    assert!(rollout.record_label(&label(-1.0, Some(4.0), 5)));
    // A label with a slope but no oracle step still teaches, and costs its candidates.
    assert!(rollout.record_label(&label(0.5, None, 3)));
    assert_eq!(rollout.labels, 3);
    assert_eq!(rollout.oracle_gain_n, 2);
    assert!((rollout.mean_oracle_gain().unwrap() - 3.0).abs() < 1e-6);
    assert_eq!(rollout.label_evaluations, 15);
    rollout.evaluations = 10;
    assert_eq!(rollout.total_evaluations(), 25);
}

#[test]
fn a_label_without_anything_to_learn_costs_evaluations_but_is_not_counted() {
    let mut rollout = RolloutStats::default();
    let empty = TeacherLabel {
        tiers: vec![None, None],
        oracle_gain: None,
        oracle_scale: None,
        action_target: None,
        evaluations: 4,
    };
    assert!(!rollout.record_label(&empty));
    // A gain that is not a number is no gain.
    assert!(!rollout.record_label(&TeacherLabel {
        oracle_gain: Some(f32::NAN),
        ..empty.clone()
    }));
    assert_eq!(rollout.labels, 0);
    assert_eq!(rollout.oracle_gain_n, 0);
    assert!(rollout.mean_oracle_gain().is_none());
    assert_eq!(rollout.label_evaluations, 8);
}

// Keep the existing test filters while grouping evaluation fixtures and regressions.
include!("runner_tests_evaluation.rs");

#[test]
fn the_same_material_share_of_the_draws_follows_the_fraction() {
    let design = Design::concave_fixture();
    let cfg = config_with(|c| c.same_material_frac = 0.25);
    let draws: u64 = 2000;
    let same = (0..draws)
        .filter(|&seed| {
            let source_name = sampled_source_material(seed, &design, None).unwrap().0;
            pick_target(&cfg, seed, &design, None)
                .unwrap()
                .is_some_and(|target| target.name == source_name)
        })
        .count();
    let share = same as f64 / draws as f64;
    // The spectrum draw can pick the design's own species by chance, so the share is a little
    // above the fraction.
    assert!((0.2..0.36).contains(&share), "{share}");
}

/// A CPU runner on the built-in fixture, retargeted to sapphire, with `edit` applied to its
/// configuration (one worker unless the edit says otherwise).
pub(super) fn fixture_runner_with(edit: impl FnOnce(&mut RunConfig)) -> TrainingRunner {
    let mut cfg = config_with(|c| {
        c.device = DeviceChoice::Cpu;
        c.workers = 1;
        c.universal_spectrum = false;
        c.fixed_target = "Sapphire".to_owned();
    });
    edit(&mut cfg);
    TrainingRunner::new(cfg, DatasetSplit::fixture()).expect("the fixture builds a CPU runner")
}

/// Four training positions with one design that always fails environment construction.
pub(super) fn corpus_with_failed_start() -> DatasetSplit {
    DatasetSplit::fixture().with_test_changes(|split| {
        split.entries = vec![split.entries[0].clone(); 4].into();
        split.entries_mut()[0].design.tiers.clear();
        split.train = vec![0, 1, 2, 3];
        split.val.clear();
        split.test.clear();
    })
}

#[test]
fn skipped_designs_do_not_shift_future_corpus_coverage() {
    let cfg = config_with(|cfg| cfg.workers = 27);
    let train_len = 2322;
    let mut scheduled_counts = vec![0; train_len];
    for worker in 0..cfg.effective_workers() {
        let mut position = EpisodePosition::scheduled(worker);
        for _ in 0..86 {
            if position.scheduled == 0 {
                position = position.fallback(train_len);
            }
            scheduled_counts[position.scheduled] += 1;
            position = EpisodePosition::scheduled(position.next_start(&cfg) % train_len);
        }
        assert_eq!(position.scheduled, worker);
    }
    assert!(scheduled_counts.into_iter().all(|count| count == 1));
}

#[test]
fn every_episode_draws_its_own_objective_weights_into_its_environment() {
    let runner = fixture_runner_with(|c| {
        c.workers = 4;
        c.objectives = ObjectiveSampling::Presets;
    });
    let presets: Vec<_> = TRAINABLE_PRESETS.iter().map(|p| p.weights()).collect();
    for slot in &runner.slots {
        let weights = *slot.env.weights();
        assert!(presets.contains(&weights), "{weights:?}");
        // The observation carries the same weights as coefficients: the first six are the
        // fractions of the optical, yield and tone weights (the fixture's block preform makes
        // the yield measurable), the seventh is the episode's continuous sampled shape weight.
        let global = &slot.obs.global;
        assert_eq!(global.yield_available, 1.0);
        assert!(
            global.shape_weight == 0.0 || (0.1..2.0).contains(&global.shape_weight),
            "{}",
            global.shape_weight
        );
        assert_eq!(
            global.weight_fractions,
            objective_coefficients(&weights, true, global.shape_weight)
        );
        assert_eq!(
            global.weight_fractions[..6],
            weight_fractions(&weights)[..6]
        );
        assert_eq!(global.weight_fractions[6], global.shape_weight);
    }
    assert!(runner.display_weights().is_some());

    let balanced = fixture_runner_with(|c| c.objectives = ObjectiveSampling::Balanced);
    assert_eq!(
        balanced.display_weights().copied(),
        Some(ObjectivePreset::Balanced.weights())
    );
}

#[test]
fn hyperparameters_are_the_imitation_ones_in_imitation_mode() {
    let mut runner = fixture_runner_with(|_| {});
    let before = runner.hyperparams();
    assert_eq!(before.mini_batch, runner.config().imitation.mini_batch_size);
    assert_eq!(
        before.ppo_epochs,
        runner.config().imitation.epochs_per_round
    );
    assert_eq!(
        before.learning_rate,
        runner.config().imitation.learning_rate
    );

    let ppo_before = runner.config().ppo.clone();
    let edited = Hyperparams {
        mini_batch: 32,
        ppo_epochs: 3,
        learning_rate: 1e-3,
        rollout_size: 64,
        clip_epsilon: 0.1,
        ..before
    };
    runner.set_hyperparams(&edited).expect("valid values");
    let cfg = runner.config();
    assert_eq!(cfg.imitation.mini_batch_size, 32);
    assert_eq!(cfg.imitation.epochs_per_round, 3);
    assert_eq!(cfg.imitation.learning_rate, 1e-3);
    assert_eq!(cfg.rollout_size, 64);
    // The PPO mini-batch, epochs and learning rate stay; clip epsilon and GAE lambda always come
    // from `Hyperparams`.
    assert_eq!(cfg.ppo.mini_batch_size, ppo_before.mini_batch_size);
    assert_eq!(cfg.ppo.epochs_per_batch, ppo_before.epochs_per_batch);
    assert_eq!(cfg.ppo.learning_rate, ppo_before.learning_rate);
    assert_eq!(cfg.ppo.clip_epsilon, 0.1);
    assert_eq!(runner.hyperparams(), edited);

    // A value the imitation trainer refuses changes nothing.
    let bad = Hyperparams {
        mini_batch: 0,
        ..edited.clone()
    };
    assert!(runner.set_hyperparams(&bad).is_err());
    assert_eq!(runner.hyperparams(), edited);
}

#[test]
fn hyperparameters_are_the_ppo_ones_in_ppo_mode() {
    let mut runner = fixture_runner_with(|c| {
        c.algo = Algorithm::Ppo;
        c.rollout_size = 64;
    });
    let before = runner.hyperparams();
    assert_eq!(before.mini_batch, runner.config().ppo.mini_batch_size);
    assert_eq!(before.ppo_epochs, runner.config().ppo.epochs_per_batch);
    assert_eq!(before.learning_rate, runner.config().ppo.learning_rate);

    let imitation_before = runner.config().imitation.clone();
    let edited = Hyperparams {
        mini_batch: 16,
        ppo_epochs: 2,
        learning_rate: 5e-5,
        ..before
    };
    runner.set_hyperparams(&edited).expect("valid values");
    assert_eq!(runner.config().ppo.mini_batch_size, 16);
    assert_eq!(runner.config().ppo.epochs_per_batch, 2);
    assert_eq!(runner.config().ppo.learning_rate, 5e-5);
    assert_eq!(runner.config().imitation, imitation_before);
    assert_eq!(runner.cfg.ppo.mini_batch_size, 16);

    // The PPO mini-batch still has to fit the rollout.
    let too_big = Hyperparams {
        mini_batch: 65,
        ..edited.clone()
    };
    assert!(runner.set_hyperparams(&too_big).is_err());
    assert_eq!(runner.hyperparams(), edited);
}

#[test]
fn an_interrupted_rollout_trains_nothing() {
    let mut runner = fixture_runner_with(|_| {});
    assert!(runner.iterate(&mut || false).unwrap().is_none());
    assert_eq!(runner.stats().iteration, 0);
    assert!(runner.aggregate.is_empty());
}

#[path = "runner_metrics_tests.rs"]
mod metrics;
