#[test]
fn the_evaluation_thread_count_is_the_core_count_capped_by_the_designs() {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    assert_eq!(evaluation_threads(0), 0);
    assert_eq!(evaluation_threads(1), 1);
    for designs in [2, 5, 100, 5000] {
        assert_eq!(evaluation_threads(designs), cores.min(designs));
    }
}

#[test]
fn a_retarget_episode_can_be_judged_in_its_sampled_source_material() {
    let design = Design::concave_fixture();
    let mut cfg = config_with(|c| c.same_material_frac = 1.0);
    for seed in 0..8 {
        let target = pick_target(&cfg, seed, &design, None)
            .unwrap()
            .expect("a retarget episode has a target");
        let (source_name, source_material, augmentation) =
            sampled_source_material(seed, &design, None).unwrap();
        assert_eq!(target.name, source_name);
        assert_eq!(target.material, source_material);
        assert_eq!(target.augmentation, augmentation);
    }

    // Without the share the target is drawn from the spectrum, reproducibly.
    cfg.same_material_frac = 0.0;
    let first = pick_target(&cfg, 3, &design, None).unwrap().unwrap();
    let again = pick_target(&cfg, 3, &design, None).unwrap().unwrap();
    assert_eq!(first.name, again.name);
    assert!(
        MINERAL_SPECTRUM
            .iter()
            .any(|entry| entry.name == first.name)
    );

    // With the spectrum off it is the fixed material.
    cfg.universal_spectrum = false;
    cfg.fixed_target = "Topaz".to_owned();
    assert_eq!(
        pick_target(&cfg, 3, &design, None).unwrap().unwrap().name,
        "Topaz"
    );
    cfg.fixed_target = "Unobtainium".to_owned();
    assert!(matches!(
        pick_target(&cfg, 3, &design, None),
        Err(RunnerError::Dataset(_))
    ));

    // The optimizer task has no target at all.
    cfg.mode = TrainingMode::Optimizer;
    assert!(pick_target(&cfg, 3, &design, None).unwrap().is_none());
}

#[test]
fn historical_or_partial_validation_cannot_manufacture_a_matched_gap() {
    let cfg = super::slot_tests::cpu_config();
    let mut runner = TrainingRunner::new(cfg, super::slot_tests::isolated_split()).unwrap();
    runner.stats.recent_improvements.push_back(0.4);
    runner.stats.last_validation = Some(EvalReport {
        designs: MIN_GAP_DESIGNS * 7,
        distinct_entries: MIN_GAP_DESIGNS,
        distinct_families: MIN_GAP_DESIGNS,
        mean_improvement: 0.2,
        mean_improvement_sampled: Some(0.1),
        ..EvalReport::default()
    });
    assert_eq!(runner.generalization_gap(), None);
    runner.stats.last_validation.as_mut().unwrap().mean_improvement_sampled = None;
    assert_eq!(runner.generalization_gap(), None);
    assert_eq!(runner.generalization_gap_reason(), "no matched sampled diagnostic");
}

fn reference_cache_fixture() -> (EvalReport, OracleCache) {
    let current = EvalCase {
        design_id: 12,
        seed: 7,
        base_score: Some(10.0),
        final_score: Some(9.0),
        accepted_steps: 2,
        ..EvalCase::default()
    };
    let mut saved = current.clone();
    saved.final_score = Some(1.0);
    saved.accepted_steps = 77;
    saved.oracle_final_score = Some(7.0);
    saved.oracle_evaluations = Some(301);
    saved.oracle_evaluations_exact = Some(true);
    saved.oracle_attempted_scales = Some(300);
    saved.oracle_speculative_evaluations = Some(3);
    saved.oracle_steps = Some(2);
    saved.oracle_seconds = Some(0.1);
    saved.noise_final_score = Some(8.0);
    saved.noise_evaluations = Some(255);
    saved.noise_evaluations_exact = Some(false);
    saved.noise_attempted_scales = Some(280);
    saved.noise_speculative_evaluations = Some(0);
    let cfg = config_with(|_| {});
    (
        EvalReport {
            designs: 1,
            cases: vec![current],
            ..EvalReport::default()
        },
        OracleCache {
            key: eval::OracleKey::new(&cfg, &[0], 7, 0.5),
            drop: Some(3.0),
            noise_drop: Some(2.0),
            cases: vec![saved],
        },
    )
}

#[test]
fn cached_references_preserve_current_model_results_and_require_exact_context() {
    let (original, cache) = reference_cache_fixture();
    let mut report = original.clone();
    validation::restore_references(&mut report, &cache);
    assert_eq!(report.mean_improvement_oracle, Some(3.0));
    assert_eq!(report.mean_improvement_noise, Some(2.0));
    assert!(report.oracle_cached && report.noise_cached && report.cases[0].references_cached);
    assert_eq!(report.cases[0].oracle_final_score, Some(7.0));
    assert_eq!(report.cases[0].noise_final_score, Some(8.0));
    let reused = &report.cases[0];
    assert_eq!(reused.oracle_evaluations, Some(301));
    assert_eq!(reused.oracle_evaluations_exact, Some(true));
    assert_eq!(reused.oracle_attempted_scales, Some(300));
    assert_eq!(reused.oracle_speculative_evaluations, Some(3));
    assert_eq!(reused.noise_evaluations, Some(255));
    assert_eq!(reused.noise_evaluations_exact, Some(false));
    assert_eq!(reused.noise_attempted_scales, Some(280));
    assert_eq!(reused.noise_speculative_evaluations, Some(0));
    assert_eq!(report.cases[0].final_score, Some(9.0));
    assert_eq!(report.cases[0].accepted_steps, 2);

    // A cached oracle does not authorize overwriting a freshly measured noise reference.
    let mut oracle_only = cache.clone();
    oracle_only.noise_drop = None;
    let mut fresh_noise = original.clone();
    fresh_noise.mean_improvement_noise = Some(1.0);
    fresh_noise.cases[0].noise_final_score = Some(9.0);
    fresh_noise.cases[0].noise_evaluations = Some(9);
    fresh_noise.cases[0].noise_evaluations_exact = Some(true);
    validation::restore_references(&mut fresh_noise, &oracle_only);
    assert_eq!(fresh_noise.mean_improvement_noise, Some(1.0));
    assert_eq!(fresh_noise.cases[0].noise_final_score, Some(9.0));
    assert_eq!(fresh_noise.cases[0].noise_evaluations, Some(9));
    assert_eq!(fresh_noise.cases[0].noise_evaluations_exact, Some(true));
    assert!(fresh_noise.oracle_cached && !fresh_noise.noise_cached);

    let changes: [fn(&mut EvalCase); 13] = [
        |case| case.design_id += 1,
        |case| case.seed += 1,
        |case| case.objective.push('x'),
        |case| case.target_material.push('x'),
        |case| case.source_material.push('x'),
        |case| case.material_augmentation.push('x'),
        |case| case.target_augmentation.push('x'),
        |case| case.lighting.push('x'),
        |case| case.shape_target.push('x'),
        |case| case.base_score = Some(10.5),
        |case| case.failure = Some("failed".into()),
        |case| case.oracle_final_score = None,
        |case| case.noise_final_score = None,
    ];
    for change in changes {
        let mut damaged = cache.clone();
        change(&mut damaged.cases[0]);
        let mut report = original.clone();
        validation::restore_references(&mut report, &damaged);
        assert_eq!(report.mean_improvement_oracle, None);
        assert_eq!(report.mean_improvement_noise, None);
        assert!(!report.cases[0].references_cached);
    }
    let mut failed = original.clone();
    failed.failed = 1;
    validation::restore_references(&mut failed, &cache);
    assert_eq!(failed.mean_improvement_noise, None);
    let mut invalid_mean = cache;
    invalid_mean.noise_drop = Some(f32::NAN);
    let mut report = original;
    validation::restore_references(&mut report, &invalid_mean);
    assert_eq!(report.mean_improvement_noise, None);
}
