use super::*;

#[test]
fn rfc3339_known_instants() {
    assert_eq!(rfc3339_from_unix(0), "1970-01-01T00:00:00Z");
    assert_eq!(rfc3339_from_unix(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(rfc3339_from_unix(1_700_000_000), "2023-11-14T22:13:20Z");
}

#[test]
fn major_version_is_compared() {
    assert_eq!(major("0.7.2"), "0");
    assert_eq!(major("1.0.0"), "1");
}

/// A metric point in the format of telemetry files that predate the diagnostic fields.
const OLD_POINT: &str = r#"{"iteration":3,"episode":7,"total_steps":300,
    "steps_per_sec":12.5,"mean_return":-4.5,"best_score":2.0,"policy_loss":0.1,
    "value_loss":2.0,"entropy":1.0,"clip_fraction":0.2,"approx_kl":0.01,
    "solid_closed":true,"brilliance":50.0,"windowing":3.0,"extinction":4.0,
    "yield_pct":60.0}"#;

#[test]
fn a_metric_point_from_before_the_diagnostic_fields_still_loads() {
    let point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    assert_eq!(point.iteration, 3);
    assert!(
        (point.mean_step_reward + 4.5).abs() < 1e-6,
        "alias mean_return"
    );
    assert!(point.explained_variance.is_none());
    assert!(point.mean_improvement.is_none());
    assert!(point.val_improvement.is_none() && point.val_improvement_sampled.is_none());
    assert_eq!(point.val_designs, 0);
    assert_eq!(point.rej_not_improved, 0);
    assert_eq!(point.diagnostics, TrainingDiagnostics::default());
    assert!(!point.early_stopped);
}

#[test]
fn the_imitation_and_utilisation_fields_default_in_old_files() {
    let point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    assert_eq!(point.imitation_loss, 0.0);
    assert_eq!(point.sens_mse, 0.0);
    assert_eq!(point.action_loss, 0.0);
    assert_eq!(point.action_samples, 0);
    assert_eq!(point.gain_loss, 0.0);
    assert_eq!(point.zero_loss, 0.0);
    assert_eq!(point.zero_sens, 0.0);
    assert_eq!(point.zero_action, 0.0);
    assert_eq!(point.zero_gain, 0.0);
    assert!(point.train_cosine.is_none());
    assert_eq!(point.labelled_samples, 0);
    assert_eq!(point.labels_this_round, 0);
    assert!(point.oracle_gain_mean.is_none());
    assert!(point.val_improvement_oracle.is_none());
    assert!(point.val_evaluations_per_step.is_none());
    assert_eq!(point.rollout_secs, 0.0);
    assert_eq!(point.label_secs, 0.0);
    assert_eq!(point.update_secs, 0.0);
    assert_eq!(point.evaluations_this_round, 0);
    assert_eq!(point.workers, 0);
}

#[test]
fn a_point_with_the_removed_teacher_fields_still_loads() {
    let mut value: serde_json::Value = serde_json::from_str(OLD_POINT).unwrap();
    let object = value.as_object_mut().unwrap();
    object.insert("teacher_cosine".to_owned(), 0.42.into());
    object.insert("teacher_loss".to_owned(), 1.5.into());
    let point: IterationMetricPoint = serde_json::from_value(value).unwrap();
    assert_eq!(point.iteration, 3);
    let text = serde_json::to_string(&point).unwrap();
    assert!(
        !text.contains("teacher_cosine") && !text.contains("teacher_loss"),
        "the removed fields are not written any more"
    );
}

#[test]
fn the_diagnostic_fields_round_trip() {
    let mut point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    point.diagnostics = TrainingDiagnostics {
        preservation_rejected: 7,
        unchanged_proposals: 8,
        labels_added: 9,
        labels_reused: 10,
        labels_eligible: 11,
        label_attempts: 12,
        fresh_labels_usable: 13,
        candidate_scales_attempted: 14,
        speculative_evaluations: 15,
        evaluation_counts_exact: Some(true),
        stalled_episodes: 2,
        stepped_entries: 4,
        stepped_families: 3,
        fresh_label_entries: 2,
    };
    point.rej_manufacturability = 9;
    point.val_improvement_sampled = Some(1.25);
    point.early_stopped = true;
    let text = serde_json::to_string(&point).unwrap();
    let back: IterationMetricPoint = serde_json::from_str(&text).unwrap();
    assert_eq!(back.rej_manufacturability, 9);
    assert_eq!(back.diagnostics, point.diagnostics);
    assert_eq!(back.val_improvement_sampled, Some(1.25));
    assert!(back.early_stopped);
}

#[test]
fn old_collection_diagnostics_default_the_new_coverage_counts_to_zero() {
    let old: TrainingDiagnostics = serde_json::from_str(
        r#"{"preservation_rejected":0,"unchanged_proposals":2,"labels_added":1,"labels_reused":0,"stalled_episodes":0}"#,
    ).unwrap();
    assert_eq!(
        (
            old.stepped_entries,
            old.stepped_families,
            old.fresh_label_entries
        ),
        (0, 0, 0)
    );
}

#[test]
fn the_imitation_and_utilisation_fields_round_trip() {
    let mut point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    point.imitation_loss = 0.75;
    point.sens_mse = 0.5;
    point.train_cosine = Some(0.625);
    point.action_loss = 0.125;
    point.action_samples = 128;
    point.gain_loss = 0.25;
    point.zero_loss = 1.25;
    point.zero_sens = 1.0;
    point.zero_action = 0.125;
    point.zero_gain = 0.125;
    point.labelled_samples = 4096;
    point.labels_this_round = 512;
    point.oracle_gain_mean = Some(1.5);
    point.val_improvement_oracle = Some(6.5);
    point.val_evaluations_per_step = Some(1.75);
    point.rollout_secs = 12.5;
    point.label_secs = 8.25;
    point.update_secs = 1.5;
    point.evaluations_this_round = 9000;
    point.workers = 16;
    let text = serde_json::to_string(&point).unwrap();
    let back: IterationMetricPoint = serde_json::from_str(&text).unwrap();
    assert_eq!(back.imitation_loss, 0.75);
    assert_eq!(back.sens_mse, 0.5);
    assert_eq!(back.train_cosine, Some(0.625));
    assert_eq!(back.action_loss, 0.125);
    assert_eq!(back.action_samples, 128);
    assert_eq!(back.gain_loss, 0.25);
    assert_eq!(back.zero_loss, 1.25);
    assert_eq!(back.zero_sens, 1.0);
    assert_eq!(back.zero_action, 0.125);
    assert_eq!(back.zero_gain, 0.125);
    assert_eq!(back.labelled_samples, 4096);
    assert_eq!(back.labels_this_round, 512);
    assert_eq!(back.oracle_gain_mean, Some(1.5));
    assert_eq!(back.val_improvement_oracle, Some(6.5));
    assert_eq!(back.val_evaluations_per_step, Some(1.75));
    assert_eq!(back.rollout_secs, 12.5);
    assert_eq!(back.label_secs, 8.25);
    assert_eq!(back.update_secs, 1.5);
    assert_eq!(back.evaluations_this_round, 9000);
    assert_eq!(back.workers, 16);
}

#[test]
fn evaluations_per_second_require_complete_wall_time_and_measure_zero() {
    let mut point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    assert!(point.evaluations_per_sec().is_none(), "nothing recorded");
    point.evaluations_this_round = 9000;
    assert!(point.evaluations_per_sec().is_none(), "no time recorded");
    point.rollout_secs = 8.0;
    point.update_secs = 1.0;
    point.label_secs = 5.0;
    assert!(
        point.evaluations_per_sec().is_none(),
        "historical partial time"
    );
    point.timing = Some(observations::IterationTiming {
        secs: 18.0,
        complete: true,
        evaluations: 9000,
        ..Default::default()
    });
    let rate = point.evaluations_per_sec().unwrap();
    assert!((rate - 500.0).abs() < 1e-3, "{rate}");
    point.timing.as_mut().unwrap().evaluations = 0;
    assert_eq!(point.evaluations_per_sec(), Some(0.0));
    point.timing.as_mut().unwrap().complete = false;
    assert_eq!(point.evaluations_per_sec(), None);
}

#[test]
fn the_update_wait_fields_default_in_old_files_and_round_trip() {
    let mut point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    assert_eq!(point.update_wait_secs, 0.0);
    assert!(point.update_of_iteration.is_none());
    point.update_wait_secs = 0.25;
    point.update_of_iteration = Some(6);
    let text = serde_json::to_string(&point).unwrap();
    let back: IterationMetricPoint = serde_json::from_str(&text).unwrap();
    assert_eq!(back.update_wait_secs, 0.25);
    assert_eq!(back.update_of_iteration, Some(6));
}

#[test]
fn throughput_uses_the_wait_not_the_update_when_the_update_overlaps() {
    let mut point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    point.evaluations_this_round = 9000;
    point.rollout_secs = 8.0;
    // The update ran 6 s on its own thread during the rollout and the main thread waited 1 s.
    point.update_secs = 6.0;
    point.update_wait_secs = 1.0;
    point.update_of_iteration = Some(2);
    assert!((point.main_thread_secs() - 9.0).abs() < 1e-6);
    assert!(point.has_update());
    assert_eq!(point.evaluations_per_sec(), None);
    point.timing = Some(observations::IterationTiming {
        secs: 10.0,
        complete: true,
        evaluations: 9000,
        ..Default::default()
    });
    assert_eq!(point.evaluations_per_sec(), Some(900.0));
    point.timing = None;
    // Iteration 0: no update installed, the rollout alone counts.
    point.update_secs = 0.0;
    point.update_wait_secs = 0.0;
    point.update_of_iteration = None;
    assert!((point.main_thread_secs() - 8.0).abs() < 1e-6);
    assert!(!point.has_update());
}

#[test]
fn the_drop_ratio_is_the_model_over_the_oracle() {
    assert_eq!(drop_ratio(3.0, Some(6.0)), Some(0.5));
    assert_eq!(drop_ratio(6.0, Some(6.0)), Some(1.0));
    assert_eq!(drop_ratio(-0.5, Some(2.0)), Some(-0.25));
    assert_eq!(drop_ratio(3.0, None), None);
    assert_eq!(drop_ratio(3.0, Some(0.0)), None, "nothing to gain");
    assert_eq!(drop_ratio(3.0, Some(MIN_ORACLE_DROP)), None);
    assert_eq!(drop_ratio(3.0, Some(f32::NAN)), None);
    assert_eq!(drop_ratio(3.0, Some(f32::INFINITY)), None);
}

#[test]
fn the_three_drops_are_described_with_their_ratio() {
    assert_eq!(
        describe_drops(4.2, Some(6.1), Some(1.3)),
        "drop model 4.20 / oracle 6.10 / sampled 1.30 (model/oracle 0.69)"
    );
    // Missing figures read as a dash; the ratio needs the oracle.
    assert_eq!(
        describe_drops(4.2, None, Some(1.3)),
        "drop model 4.20 / oracle - / sampled 1.30"
    );
    assert_eq!(
        describe_drops(4.2, Some(6.1), None),
        "drop model 4.20 / oracle 6.10 / sampled - (model/oracle 0.69)"
    );
    assert_eq!(
        describe_drops(0.0, Some(0.0), Some(0.0)),
        "drop model 0.00 / oracle 0.00 / sampled 0.00"
    );
}

/// A run record with every field set, to exercise the (de)serialisation of the whole file.
fn sample_run() -> TrainingRunStats {
    TrainingRunStats {
        telemetry: None,
        version: STATS_VERSION.to_owned(),
        timestamp_rfc3339: "2026-10-13T08:30:00Z".to_owned(),
        mode: "Retarget".to_owned(),
        model_tier: "M".to_owned(),
        device: "CPU (Flex SIMD)".to_owned(),
        build_provenance: Some(crate::provenance::BuildProvenance::current(Some(
            "CPU (Flex SIMD)",
        ))),
        active_design_title: "Test".to_owned(),
        active_design_filename: "test.asc".to_owned(),
        target_material: "Diamond".to_owned(),
        total_iterations: 3,
        total_episodes: 7,
        total_steps: 300,
        best_score: Some(2.0),
        best_improvement: Some(5.0),
        final_return: -1.0,
        baseline_brilliance: 50.0,
        baseline_windowing: 3.0,
        baseline_extinction: 4.0,
        baseline_yield_pct: 60.0,
        final_brilliance: 55.0,
        final_windowing: 2.0,
        final_extinction: 3.5,
        final_yield_pct: 59.0,
        val_score: Some(4.0),
        val_deployed_score: Some(4.5),
        generalization_gap: None,
        train_designs_count: 10,
        val_designs_count: 2,
        test_designs_count: 1,
        split_seed: 7,
        holdout_lineage: HoldoutLineage::Isolated,
        corpus_identity: None,
        weight_source: None,
        legacy_evaluation_counts: false,
        algo: "imitation".to_owned(),
        label_every: 2,
        objectives: "mixed".to_owned(),
        train_fidelity: "fast".to_owned(),
        full_fidelity_frac: 0.0,
        validation_fidelity: "fast".to_owned(),
        shape_target_sampling: "episode-seeded".to_owned(),
        lighting_sampling: "episode-seeded".to_owned(),
        objective_sweep: false,
        classical_budget: None,
        explore_std: 0.3,
        max_rejected_steps: 8,
        max_step_deg: 0.5,
        recent_rewards: vec![0.5, 0.25],
        metrics_history: vec![serde_json::from_str(OLD_POINT).unwrap()],
        event_logs: vec![("t".to_owned(), "INFO".to_owned(), "m".to_owned())],
    }
}

#[test]
fn algorithm_exploration_has_versioned_applicability_and_preserves_legacy_unknown() {
    use crate::runner::{Algorithm, DeviceChoice, RunConfig, TrainingRunner, slot_tests};
    use observations::Exploration;
    use pleochroma_ai::model::{ModelTier, TrainingMode};
    for algorithm in [Algorithm::Imitation, Algorithm::Ppo] {
        let mut config = RunConfig::new(TrainingMode::Optimizer, ModelTier::Small);
        config.device = DeviceChoice::Cpu;
        config.workers = 1;
        config.rollout_size = 8;
        config.ppo.mini_batch_size = 8;
        config.algo = algorithm;
        config.explore_std = 0.431;
        let runner = TrainingRunner::new(config, slot_tests::isolated_split()).unwrap();
        let stats = runner.export_stats(&[], &[]);
        let back: TrainingRunStats =
            serde_json::from_slice(&serde_json::to_vec(&stats).unwrap()).unwrap();
        let observed = back.telemetry.unwrap().exploration.unwrap();
        match algorithm {
            Algorithm::Imitation => {
                assert!(
                    matches!(observed, Exploration::Imitation { standard_deviation } if (standard_deviation - 0.431).abs() < 1e-6)
                );
                assert!((back.explore_std - 0.431).abs() < 1e-6);
            }
            Algorithm::Ppo => {
                assert!(
                    matches!(observed, Exploration::Ppo { mean_policy_log_std } if mean_policy_log_std.is_finite())
                );
                assert_eq!(back.explore_std, 0.0);
            }
        }
    }
    let raw = serde_json::to_vec(&sample_run()).unwrap();
    let legacy: TrainingRunStats = serde_json::from_slice(&raw).unwrap();
    assert!(legacy.telemetry.is_none());
    assert_eq!(legacy.explore_std, 0.3);
}

#[test]
fn the_run_record_keeps_the_algorithm_fields() {
    let text = serde_json::to_string(&sample_run()).unwrap();
    let back: TrainingRunStats = serde_json::from_str(&text).unwrap();
    assert_eq!(back.algo, "imitation");
    assert!(back.build_provenance.is_some());
    assert_eq!(back.label_every, 2);
    assert_eq!(back.objectives, "mixed");
    assert_eq!(back.explore_std, 0.3);
    assert_eq!(back.max_rejected_steps, 8);
    assert!(
        !text.contains("teacher_every"),
        "the removed field is not written any more"
    );
}

#[test]
fn a_run_record_from_the_teacher_era_still_loads() {
    let mut value = serde_json::to_value(sample_run()).unwrap();
    let object = value.as_object_mut().unwrap();
    for key in [
        "build_provenance",
        "algo",
        "label_every",
        "objectives",
        "explore_std",
        "max_rejected_steps",
    ] {
        assert!(
            object.remove(key).is_some(),
            "{key} is a field of the record"
        );
    }
    object.insert("teacher_every".to_owned(), 4.into());
    let back: TrainingRunStats = serde_json::from_value(value).unwrap();
    assert!(back.build_provenance.is_none());
    assert_eq!(back.algo, "");
    assert_eq!(back.label_every, 0);
    assert_eq!(back.objectives, "");
    assert_eq!(back.explore_std, 0.0);
    assert_eq!(back.max_rejected_steps, 0);
    assert_eq!(back.total_iterations, 3);
}

/// MET-01: a legacy point's raw scalar has unknown support and is never shown as a measured
/// loss; typed observations without a ledger are refused on load.
#[test]
fn a_legacy_point_has_no_measured_imitation_loss() {
    let point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    assert!(point.imitation_loss_availability.is_none());
    assert_eq!(point.imitation_loss, 0.0);
    assert_eq!(point.measured_imitation_loss(), None);
    let mut typed = point;
    typed.imitation_loss = 0.75;
    assert_eq!(
        typed.measured_imitation_loss(),
        None,
        "a raw scalar alone is not a measurement"
    );
    typed.imitation_loss_availability = Some(observations::LossAvailability::Measured(0.0));
    assert_eq!(typed.measured_imitation_loss(), Some(0.0));
    typed.imitation_loss_availability = Some(observations::LossAvailability::Measured(f32::NAN));
    assert_eq!(typed.measured_imitation_loss(), None);

    let temporary = tempfile::tempdir().unwrap();
    let typed_point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    let mut run = sample_run();
    run.metrics_history = vec![typed_point];
    let path = temporary.path().join("typed-without-ledger.json");
    std::fs::write(&path, serde_json::to_vec(&run).unwrap()).unwrap();
    assert!(
        TrainingRunStats::load_from_file(path.to_str().unwrap()).is_ok(),
        "a legacy point without availability still loads"
    );
    let mut counted_point: IterationMetricPoint = serde_json::from_str(OLD_POINT).unwrap();
    counted_point.update_counts = Some(observations::UpdateCounts {
        attempted: 1,
        applied: 1,
        skipped: 0,
        refused: 0,
        unsupported: 0,
    });
    run.metrics_history = vec![counted_point];
    std::fs::write(&path, serde_json::to_vec(&run).unwrap()).unwrap();
    assert!(matches!(
        TrainingRunStats::load_from_file(path.to_str().unwrap()),
        Err(super::io::StatsError::InvalidObservations)
    ));
}

fn stats_runner(
    algo: crate::runner::Algorithm,
    rollout_size: usize,
    epochs: usize,
) -> crate::runner::TrainingRunner {
    use crate::runner::{Algorithm, DeviceChoice, RunConfig, TrainingRunner};
    use pleochroma_ai::model::{ModelTier, TrainingMode};
    let mut config = RunConfig::new(TrainingMode::Retarget, ModelTier::Small);
    config.device = DeviceChoice::Cpu;
    config.workers = 1;
    config.universal_spectrum = false;
    config.fixed_target = "Sapphire".to_owned();
    config.algo = algo;
    config.rollout_size = rollout_size;
    config.label_every = usize::from(algo == Algorithm::Imitation);
    config.imitation.mini_batch_size = rollout_size;
    config.imitation.updates_per_round = 1;
    config.ppo.mini_batch_size = rollout_size;
    config.ppo.epochs_per_batch = epochs;
    TrainingRunner::new(config, crate::dataset::DatasetSplit::fixture()).unwrap()
}

fn load_mutated(
    directory: &tempfile::TempDir,
    name: &str,
    value: &serde_json::Value,
) -> std::result::Result<TrainingRunStats, super::io::StatsError> {
    let path = directory.path().join(name);
    std::fs::write(&path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    TrainingRunStats::load_from_file(path.to_str().unwrap())
}

/// MET-06: exported observation sets validate; malformed ordering and counter arithmetic are
/// refused on load.
#[test]
fn malformed_observation_ordering_and_counter_arithmetic_are_refused_on_load() {
    use crate::runner::Algorithm;
    let temporary = tempfile::tempdir().unwrap();

    // Imitation: two recorded updates, each applying one Adam step.
    let mut imitation = stats_runner(Algorithm::Imitation, 2, 1);
    let mut history = Vec::new();
    for _ in 0..2 {
        imitation
            .iterate(&mut || true)
            .unwrap()
            .expect("rollout completes");
        history.push(imitation.metric_point(0.0));
    }
    imitation.drain_update().unwrap();
    imitation.drain_update().unwrap();
    let exported = imitation.export_stats(&history, &[]);
    let base = serde_json::to_value(&exported).unwrap();
    let baseline = temporary.path().join("imitation.json");
    std::fs::write(&baseline, serde_json::to_vec_pretty(&base).unwrap()).unwrap();
    assert!(TrainingRunStats::load_from_file(baseline.to_str().unwrap()).is_ok());
    let updates = base["telemetry"]["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 2);
    let first_after = updates[0]["adam_after"].as_u64().unwrap();
    let second_applied = updates[1]["imitation"]["updates"].as_u64().unwrap();

    // (i) swapped rollout attribution breaks increasing rollout order.
    let rollouts: Vec<u64> = updates
        .iter()
        .map(|event| event["rollout"].as_u64().unwrap())
        .collect();
    assert!(rollouts[0] < rollouts[1]);
    let mut swapped = base.clone();
    swapped["telemetry"]["updates"][0]["rollout"] = serde_json::json!(rollouts[1]);
    swapped["telemetry"]["updates"][1]["rollout"] = serde_json::json!(rollouts[0]);
    assert!(matches!(
        load_mutated(&temporary, "swapped-rollouts.json", &swapped),
        Err(super::io::StatsError::InvalidObservations)
    ));

    // (ii) an Adam counter gap inside one generation breaks optimizer continuity.
    let mut gap = base.clone();
    let gap_before = first_after + 5;
    gap["telemetry"]["updates"][1]["adam_before"] = serde_json::json!(gap_before);
    gap["telemetry"]["updates"][1]["adam_after"] = serde_json::json!(gap_before + second_applied);
    assert_eq!(
        gap["telemetry"]["updates"][1]["adam_generation"],
        gap["telemetry"]["updates"][0]["adam_generation"]
    );
    assert!(matches!(
        load_mutated(&temporary, "adam-gap.json", &gap),
        Err(super::io::StatsError::InvalidObservations)
    ));

    // (iii) a point whose recorded availability disagrees with its ledger event (MET-01).
    let mut inconsistent = base.clone();
    let measured = inconsistent["metrics_history"][1]["imitation_loss_availability"]["measured"]
        .as_f64()
        .expect("the point records a measured loss");
    inconsistent["metrics_history"][1]["imitation_loss_availability"]["measured"] =
        serde_json::json!(measured + 1.0);
    assert!(matches!(
        load_mutated(&temporary, "inconsistent-availability.json", &inconsistent),
        Err(super::io::StatsError::InvalidObservations)
    ));

    // (iv) a PPO update whose applied mini-batches disagree with the Adam delta.
    let mut ppo = stats_runner(Algorithm::Ppo, 2, 2);
    let mut history = Vec::new();
    for _ in 0..2 {
        ppo.iterate(&mut || true)
            .unwrap()
            .expect("rollout completes");
        history.push(ppo.metric_point(0.0));
    }
    let exported = ppo.export_stats(&history, &[]);
    let base = serde_json::to_value(&exported).unwrap();
    let baseline = temporary.path().join("ppo.json");
    std::fs::write(&baseline, serde_json::to_vec_pretty(&base).unwrap()).unwrap();
    assert!(TrainingRunStats::load_from_file(baseline.to_str().unwrap()).is_ok());
    let updates = base["telemetry"]["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 2);
    let applied = updates[0]["ppo"]["applied_minibatches"].as_u64().unwrap();
    assert!(updates[0]["ppo"]["attempted_minibatches"].as_u64().unwrap() >= applied);
    let before = updates[0]["adam_before"].as_u64().unwrap();
    // Any Adam delta other than the reported applied mini-batches is a mismatch.
    let changed = if applied == 1 { 2 } else { 1 };
    let first_after = before + changed;
    let second_applied = updates[1]["ppo"]["applied_minibatches"].as_u64().unwrap();
    let mut mismatch = base.clone();
    mismatch["telemetry"]["updates"][0]["adam_after"] = serde_json::json!(first_after);
    mismatch["telemetry"]["updates"][1]["adam_before"] = serde_json::json!(first_after);
    mismatch["telemetry"]["updates"][1]["adam_after"] =
        serde_json::json!(first_after + second_applied);
    assert!(matches!(
        load_mutated(&temporary, "ppo-applied-mismatch.json", &mismatch),
        Err(super::io::StatsError::InvalidObservations)
    ));
}
