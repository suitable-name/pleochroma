//! Normal runner entry points and their telemetry contracts.

use super::*;

#[test]
fn one_imitation_round_labels_states_and_trains_on_them() {
    let mut runner = fixture_runner_with(|c| {
        c.workers = 2;
        c.rollout_size = 8;
        c.label_every = 1;
        c.label_capacity = 5;
        c.imitation.mini_batch_size = 8;
    });
    let first = runner
        .iterate(&mut || true)
        .expect("the round runs")
        .expect("it was not interrupted");
    assert_eq!(first.steps, 8);
    assert!(first.labels_this_round > 0, "{first:?}");
    assert_eq!(first.diagnostics.stepped_entries, 1);
    assert_eq!(first.diagnostics.stepped_families, 1);
    assert_eq!(first.diagnostics.fresh_label_entries, 1);
    assert!(first.evaluations_this_round > 0);
    assert!(
        first
            .oracle_gain_mean
            .is_none_or(|gain| gain.is_finite() && gain >= 0.0)
    );
    assert!(first.rollout_secs > 0.0);
    assert!(first.label_secs <= first.rollout_secs);
    // The update of iteration 0 trains during rollout 1: nothing to report yet.
    assert_eq!(first.update_of_iteration, None);
    assert!(first.imitation.is_none() && first.update_secs == 0.0);
    assert!(runner.stats().last_imitation.is_none());

    // The second iteration installs the update of the first.
    let report = runner
        .iterate(&mut || true)
        .expect("the round runs")
        .expect("it was not interrupted");
    assert_eq!(report.update_of_iteration, Some(0));
    assert!(report.update_secs > 0.0 && report.update_wait_secs >= 0.0);

    // The update was the imitation one: its metrics are there and finite, the PPO ones zero.
    let metrics = report
        .imitation
        .expect("imitation mode reports its metrics");
    for (name, value) in [
        ("loss", metrics.loss),
        ("sens_mse", metrics.sens_mse),
        ("cosine", metrics.cosine),
        ("gain_loss", metrics.gain_loss),
        ("grad_norm", metrics.grad_norm),
        ("zero_loss", metrics.zero_loss),
        ("zero_sens", metrics.zero_sens),
        ("zero_action", metrics.zero_action),
        ("zero_gain", metrics.zero_gain),
    ] {
        assert!(value.is_finite(), "{name} = {value}");
    }
    assert!(
        metrics.updates > 0 && metrics.labelled_tiers > 0,
        "{metrics:?}"
    );
    // The batch carries real labels, so the zero prediction cannot be lossless: both the raw
    // per-entry baseline and the composed zero-baseline total are strictly positive. A
    // collapsed run would report its trained loss exactly at that total.
    assert!(
        metrics.zero_sens > 0.0 && metrics.zero_loss > 0.0,
        "{metrics:?}"
    );
    assert_eq!(report.train, TrainingMetrics::default());

    // The aggregate holds the labelled states, newest 5 at most.
    let stats = runner.stats();
    assert_eq!(stats.labelled_samples, runner.aggregate.len());
    assert_eq!(
        stats.labelled_samples,
        (first.diagnostics.labels_added + report.diagnostics.labels_added).min(5)
    );
    assert!(stats.last_imitation.is_some());
    assert_eq!(stats.iteration, 2);
    assert!(
        runner.buffer.is_empty(),
        "imitation does not fill the PPO buffer"
    );

    // The telemetry point carries the round.
    let point = runner.metric_point(10.0);
    assert_eq!(point.labelled_samples, stats.labelled_samples);
    assert_eq!(point.labels_this_round, report.labels_this_round);
    assert_eq!(point.train_cosine, Some(metrics.cosine));
    assert_eq!(point.imitation_loss, metrics.loss);
    assert_eq!(point.evaluations_this_round, report.evaluations_this_round);
    assert_eq!(point.workers, 2);
    assert!(point.val_improvement_oracle.is_none() && point.val_evaluations_per_step.is_none());

    // A restart empties the aggregate along with the statistics.
    runner.reset().expect("the environments rebuild");
    assert!(runner.aggregate.is_empty());
    assert_eq!(runner.stats().labelled_samples, 0);
}

#[test]
fn one_ppo_round_trains_the_policy_and_leaves_the_aggregate_alone() {
    let mut runner = fixture_runner_with(|c| {
        c.algo = Algorithm::Ppo;
        c.workers = 2;
        c.rollout_size = 8;
        c.label_every = 0;
        c.ppo.mini_batch_size = 8;
        c.ppo.epochs_per_batch = 1;
    });
    let report = runner
        .iterate(&mut || true)
        .expect("the round runs")
        .expect("it was not interrupted");
    assert_eq!(report.steps, 8);
    // PPO is on-policy: its update runs on this rollout and is installed before iterate returns.
    assert_eq!(report.update_of_iteration, Some(0));
    assert!(runner.updater.in_flight().is_none());
    assert!(report.imitation.is_none());
    assert_eq!(report.labels_this_round, 0);
    assert_eq!(report.diagnostics.stepped_entries, 1);
    assert_eq!(report.diagnostics.stepped_families, 1);
    assert_eq!(report.diagnostics.fresh_label_entries, 0);
    assert!(report.oracle_gain_mean.is_none());
    assert!(report.train.policy_loss.is_finite() && report.train.value_loss.is_finite());
    assert!(runner.aggregate.is_empty());
    assert!(runner.stats().last_imitation.is_none());
    // The telemetry of a PPO round has no imitation figures.
    let point = runner.metric_point(1.0);
    assert!(point.train_cosine.is_none());
    assert_eq!(point.labelled_samples, 0);
}

/// Three 60-step episodes of the fixture per design and pass (model, sampled, oracle) at `Fast`
/// fidelity. It is slow in the test profile, and it is the only check that the passes, the line
/// search and the oracle cache work together on a real episode.
#[test]
fn validation_reports_the_model_the_sampled_and_the_oracle_drop_and_caches_the_oracle() {
    let mut runner = fixture_runner_with(|_| {});
    let first = runner
        .validate(1)
        .expect("the validation runs")
        .expect("the fixture has a validation design");
    assert_eq!((first.designs, first.failed), (1, 0));
    assert!(!first.oracle_cached, "the first pass plays the oracle");
    let oracle = first
        .mean_improvement_oracle
        .expect("the oracle was played");
    let sampled = first
        .mean_improvement_sampled
        .expect("the sampled pass was played");
    for (name, drop) in [
        ("model", first.mean_improvement),
        ("sampled", sampled),
        ("oracle", oracle),
    ] {
        assert!(drop.is_finite() && drop >= 0.0, "{name} drop {drop}");
    }
    assert!(
        first.mean_evaluations_per_step > 0.0 && first.mean_evaluations_per_step <= 3.0,
        "{}",
        first.mean_evaluations_per_step
    );
    assert_eq!(runner.stats().val_oracle, Some(oracle));

    // The second pass takes the oracle from the cache: the very same figure.
    let second = runner.validate(1).unwrap().unwrap();
    assert!(second.oracle_cached);
    assert_eq!(second.mean_improvement_oracle, Some(oracle));
    assert!(second.mean_improvement_sampled.is_some());
    // The model has not changed, so its figures have not either.
    assert_eq!(second.mean_improvement, first.mean_improvement);
    assert_eq!(second.mean_base_score, first.mean_base_score);

    // The telemetry carries the cached oracle drop and the evaluations per step.
    let point = runner.metric_point(1.0);
    assert_eq!(point.val_improvement_oracle, Some(oracle));
    assert_eq!(
        point.val_evaluations_per_step,
        Some(second.mean_evaluations_per_step)
    );

    // The runner keeps the oracle drop under the key of what it depends on (the key itself is
    // tested in `runner_eval_tests.rs`).
    let cache = runner
        .oracle_cache
        .as_ref()
        .expect("the oracle drop is cached");
    assert_eq!(cache.drop, Some(oracle));
}

/// Five 60-step episodes of the fixture at `Fast` fidelity; the test is slow in the test profile.
/// It is the only check that the threaded evaluation reports the figures of the serial one. The
/// line search has the single unit scale.
#[test]
fn evaluation_gives_the_same_figures_for_one_and_for_four_copies_of_a_design() {
    let runner = fixture_runner_with(|c| c.line_search = vec![1.0]);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4 * (1.0 + a.abs());
    let sampled = EvalPasses {
        sampled: true,
        oracle: false,
        noise: false,
    };

    let one = runner
        .evaluate(&[0], EvalFidelity::Fast, 7, sampled)
        .expect("one design");
    let four = runner
        .evaluate(&[0, 0, 0, 0], EvalFidelity::Fast, 7, sampled)
        .expect("four copies");
    assert_eq!((one.designs, four.designs), (1, 4));
    assert!(near(one.mean_base_score, four.mean_base_score));
    assert!(near(one.mean_final_score, four.mean_final_score));
    assert!(near(one.mean_improvement, four.mean_improvement));
    assert!(near(
        one.mean_improvement_sampled.unwrap(),
        four.mean_improvement_sampled.unwrap()
    ));
    assert!(near(
        one.final_optics.brilliance,
        four.final_optics.brilliance
    ));
    assert!(near(
        one.mean_evaluations_per_step,
        four.mean_evaluations_per_step
    ));

    // The sampled pass does not disturb the deterministic one, and is absent when not asked for.
    let plain = runner
        .evaluate(&[0], EvalFidelity::Fast, 7, EvalPasses::default())
        .expect("without the sampled pass");
    assert!(plain.mean_improvement_sampled.is_none());
    assert!(plain.mean_improvement_oracle.is_none());
    assert!(near(plain.mean_final_score, one.mean_final_score));
}

#[path = "runner_empty_eval_tests.rs"]
mod empty_eval;
