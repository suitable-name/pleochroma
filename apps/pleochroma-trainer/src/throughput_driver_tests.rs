use super::*;

#[test]
fn explicit_sync_reports_its_own_update_and_retains_production_lag() {
    let input = ["--database", "unused.sqlite", "--output", "unused-output"].map(str::to_owned);
    let args = crate::throughput_args::parse(&input).unwrap().unwrap();
    let mut config = args.config();
    config.device = DeviceChoice::Cpu;
    config.workers = 1;
    config.rollout_size = 4;
    config.label_every = 1;
    config.imitation.mini_batch_size = 4;
    config.imitation.updates_per_round = 1;
    let mut runner = TrainingRunner::new(config, DatasetSplit::fixture()).unwrap();
    for number in 1..=2 {
        let report = runner.iterate(&mut || true).unwrap().unwrap();
        let lagged = iteration(&report, number, true, 1.0, 0.0, None);
        assert_eq!(lagged["update_attribution"], "production_install_lag");
        assert_eq!(
            lagged["reported_update_of_iteration_zero_based"],
            json!(report.update_of_iteration)
        );
        runner.sync_update().unwrap();
        let row = iteration(&report, number, true, 1.0, 0.5, Some(runner.stats()));
        assert_eq!(row["update_attribution"], "explicit_same_iteration");
        assert_eq!(
            row["reported_update_of_iteration_zero_based"],
            json!(number - 1)
        );
        assert_eq!(
            row["production_reported_update"]["iteration_zero_based"],
            json!(report.update_of_iteration)
        );
        assert_eq!(row["imitation"], json!(runner.stats().last_imitation));
        // A final no-op drain must retain the last completed update's diagnostics.
        let final_update = update_diagnostics(runner.stats());
        runner.sync_update().unwrap();
        assert_eq!(update_diagnostics(runner.stats()), final_update);
        assert_eq!(final_update["iteration_zero_based"], json!(number - 1));
    }
}
#[test]
fn targeted_pipeline_keeps_global_padding_and_rejects_nontraining_entries() {
    let input = ["--database", "unused.sqlite", "--output", "unused-output"].map(str::to_owned);
    let mut args = crate::throughput_args::parse(&input).unwrap().unwrap();
    let original = crate::runner::slot_tests::isolated_split();
    let mut split = original.clone();
    let baseline = original.semantic_identity_fields();
    for &chosen in &original.train {
        split = original.clone();
        args.entries = Some(vec![chosen]);
        select_pipeline_entries(&args, &mut split).unwrap();
        assert_eq!(split.train, [chosen]);
        assert_eq!(split.max_tiers, original.max_tiers);
        assert!(split.is_training_entry(chosen));
        assert_ne!(split.recovery_identity(), original.recovery_identity());
        let mut identity = split.semantic_identity_fields();
        assert_eq!(identity.remove("train"), Some(chosen.to_string()));
        assert_eq!(
            identity,
            baseline
                .iter()
                .filter(|(k, _)| k.as_str() != "train")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        );
    }
    let prior = split.recovery_identity();
    for outside in [original.val[0], original.test[0], original.entries.len()] {
        args.entries = Some(vec![outside]);
        assert!(select_pipeline_entries(&args, &mut split).is_err());
        assert_eq!(split.recovery_identity(), prior);
    }
    args.entries = Some(vec![split.train[0]; 2]);
    assert!(select_pipeline_entries(&args, &mut split).is_err());
    assert_eq!(split.recovery_identity(), prior);
    let mut smoke = DatasetSplit::fixture();
    args.entries = Some(vec![0]);
    select_pipeline_entries(&args, &mut smoke).unwrap();
    assert!(smoke.is_shared_smoke_fixture());
}

#[test]
fn projection_route_differences_are_diagnostic_but_invalid_results_and_unstable_repeats_fail() {
    use pleochroma_ai::env::{
        ContinuousTierAction, ProjectionActionReport, ProjectionAttemptReport,
        ProjectionComparison, ProjectionProbeConfig, ProjectionProbeReport,
    };
    let mut report = ProjectionProbeReport {
        config: ProjectionProbeConfig::default(),
        tier_count: 1,
        candidate_route: "cuda_geometry",
        move_space_setup_ms: 0.0,
        cuda_prepare_ms: 0.0,
        active_wall_ms: 0.0,
        observer_wall_ms: 0.0,
        geometry_before: None,
        geometry_after: None,
        actions: vec![ProjectionActionReport {
            action: ContinuousTierAction::new(vec![0.1]),
            proposal_error: None,
            cpu_reference: None,
            candidate_first: None,
            candidate_repeats: Vec::new(),
            comparison: Some(ProjectionComparison {
                same_acceptance: false,
                exact_output_equal: None,
                finite_differences: None,
                max_angle_difference_deg: None,
                max_pinned_mast_difference: None,
            }),
            repeat_matches_first: vec![true],
        }],
    };
    assert_eq!(projection_failures(&report), [] as [String; 0]);
    report.actions[0].repeat_matches_first[0] = false;
    assert_eq!(projection_failures(&report).len(), 1);
    report.actions[0].candidate_first = Some(ProjectionAttemptReport {
        wall_ms: 0.0,
        accepted: true,
        returned_noop: false,
        refusal_kind: None,
        refusal: None,
        verification_wall_ms: 0.0,
        original_gate_accepts: Some(true),
        original_gate_refusal_kind: None,
        original_gate_refusal: None,
        finite_authored_parameters: Some(false),
        requested_bounds_accepts: Some(true),
        step_limit_accepts: Some(true),
        validation_passed: Some(false),
        geometry_after: None,
    });
    assert_eq!(projection_failures(&report).len(), 2);
}

fn assert_update_ledger(summary: &Value, iterations: &[Value], warmup: usize) {
    // Every round's update is recorded once; the measured window counts only the updates of
    // measured rollouts, so the warm-up drain's applied steps are excluded.
    let updates = summary["final_stats"]["telemetry"]["updates"]
        .as_array()
        .expect("update ledger");
    assert_eq!(updates.len(), iterations.len());
    for (index, event) in updates.iter().enumerate() {
        assert_eq!(
            usize::try_from(event["rollout"].as_u64().unwrap()).expect("rollout fits in usize"),
            index
        );
    }
    let delta = |event: &Value| {
        event["adam_after"].as_u64().unwrap() - event["adam_before"].as_u64().unwrap()
    };
    let measured_delta: u64 = updates
        .iter()
        .filter(|event| {
            usize::try_from(event["rollout"].as_u64().unwrap()).expect("rollout fits in usize")
                >= warmup
        })
        .map(delta)
        .sum();
    let warmup_delta: u64 = updates
        .iter()
        .filter(|event| {
            usize::try_from(event["rollout"].as_u64().unwrap()).expect("rollout fits in usize")
                < warmup
        })
        .map(delta)
        .sum();
    let total_delta: u64 = updates.iter().map(delta).sum();
    assert!(warmup_delta > 0 && measured_delta > 0);
    assert_eq!(
        summary["measured_committed_adam_steps"].as_u64().unwrap(),
        measured_delta
    );
    assert_eq!(measured_delta + warmup_delta, total_delta);
    assert_eq!(
        usize::try_from(
            summary["warmup_drained_update"]["iteration_zero_based"]
                .as_u64()
                .unwrap()
        )
        .expect("iteration fits in usize"),
        warmup - 1
    );
}

/// P2-03: warm-up and measured windows include their boundary drains, report steps, accepted
/// moves and candidate evaluations from the same window, and the committed Adam steps count
/// only updates of measured rollouts.
#[test]
fn pipeline_windows_include_their_drains_and_count_applied_measured_adam_steps() {
    let input = [
        "--database",
        "unused.sqlite",
        "--output",
        "unused-output",
        "--device",
        "cpu",
        "--workers",
        "1",
        "--warmup",
        "1",
        "--iterations",
        "2",
        "--batch-size",
        "8",
        "--mini-batch",
        "8",
        "--updates-per-round",
        "1",
        "--label-every",
        "1",
    ]
    .map(str::to_owned);
    let mut args = crate::throughput_args::parse(&input).unwrap().unwrap();
    let temporary = tempfile::tempdir().unwrap();
    args.output = temporary.path().join("probe-output");
    let output = Output::create(&args.output, &metadata::initial(&args)).unwrap();
    let mut completion = Vec::new();
    run_started(&args, output, Instant::now(), |session| {
        let summary = pipeline(session, DatasetSplit::fixture())?;
        assert_eq!(summary["case_error_count"], 0);
        let iterations = summary["iterations"].as_array().expect("iteration rows");
        assert_eq!(iterations.len(), 3, "one warm-up and two measured iterations");
        let mut warmup_steps = 0_usize;
        let mut warmup_timing_secs = 0.0_f64;
        let mut measured_steps = 0_usize;
        let mut measured_timing_secs = 0.0_f64;
        let mut measured_accepted = 0_usize;
        let mut measured_evaluations = 0_usize;
        for (index, row) in iterations.iter().enumerate() {
            let timing = &row["complete_iteration_timing"];
            assert_eq!(timing["complete"], true);
            let steps = usize::try_from(timing["steps"].as_u64().unwrap()).expect("steps fit in usize");
            let secs = timing["secs"].as_f64().unwrap();
            if index < args.warmup {
                assert_eq!(row["measured"], false);
                warmup_steps += steps;
                warmup_timing_secs += secs;
            } else {
                assert_eq!(row["measured"], true);
                measured_steps += steps;
                measured_timing_secs += secs;
                measured_accepted += usize::try_from(timing["accepted"].as_u64().unwrap()).expect("accepted fit in usize");
                measured_evaluations += usize::try_from(timing["evaluations"].as_u64().unwrap()).expect("evaluations fit in usize");
            }
        }
        assert!(warmup_steps > 0 && measured_steps > 0);
        let warmup_window = &summary["warmup_window"];
        let measured_window = &summary["measured_window"];
        assert_eq!(usize::try_from(warmup_window["steps"].as_u64().unwrap()).expect("steps fit in usize"), warmup_steps);
        assert_eq!(usize::try_from(measured_window["steps"].as_u64().unwrap()).expect("steps fit in usize"), measured_steps);
        assert_eq!(usize::try_from(measured_window["accepted"].as_u64().unwrap()).expect("accepted fit in usize"), measured_accepted);
        assert_eq!(usize::try_from(measured_window["evaluations"].as_u64().unwrap()).expect("evaluations fit in usize"), measured_evaluations);
        assert_eq!(usize::try_from(summary["measured_steps"].as_u64().unwrap()).expect("steps fit in usize"), measured_steps);
        let warmup_wall = warmup_window["wall_secs"].as_f64().unwrap();
        let measured_wall = measured_window["wall_secs"].as_f64().unwrap();
        let warmup_sync = summary["warmup_sync_update_wall_secs"].as_f64().unwrap();
        let final_sync = summary["final_sync_update_wall_secs"].as_f64().unwrap();
        assert_eq!(summary["measured_window_wall_secs"].as_f64().unwrap(), measured_wall);
        assert!(warmup_sync > 0.0 && final_sync > 0.0, "both update drains were timed");
        assert!(
            warmup_wall >= warmup_timing_secs + warmup_sync,
            "the warm-up window includes its boundary drain: {warmup_wall} >= {warmup_timing_secs} + {warmup_sync}"
        );
        assert!(
            measured_wall >= measured_timing_secs + final_sync,
            "the measured window includes the final drain: {measured_wall} >= {measured_timing_secs} + {final_sync}"
        );
        let rate = summary["measured_steps_per_second"].as_f64().unwrap();
        assert!((rate - measured_steps as f64 / measured_wall).abs() < 1e-9);
        assert!((measured_window["steps_per_second"].as_f64().unwrap() - rate).abs() < 1e-9);
        assert!((measured_window["accepted_per_second"].as_f64().unwrap()
            - measured_accepted as f64 / measured_wall).abs() < 1e-9);
        assert!((measured_window["evaluations_per_second"].as_f64().unwrap()
            - measured_evaluations as f64 / measured_wall).abs() < 1e-9);
        let warmup_rate = warmup_window["steps_per_second"].as_f64().unwrap();
        assert!((warmup_rate - warmup_steps as f64 / warmup_wall).abs() < 1e-9);
        assert_update_ledger(&summary, iterations, args.warmup);
        Ok(json!({"case_error_count": 0}))
    }, &mut completion).unwrap();
    let completion = std::str::from_utf8(&completion).unwrap();
    assert!(
        completion.contains("\"event\":\"run_complete\""),
        "the probe completed its run: {completion}"
    );
}
