#[test]
fn a_fresh_run_can_be_saved_before_the_first_optimizer_step() {
    let mut first = small_run(Algorithm::Imitation);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let mut second = small_run(Algorithm::Imitation);
    second.restore_recovery(directory.path()).unwrap();
    assert_same_learning_state(&first, &second);
}

#[test]
fn changed_data_or_hyperparameters_are_refused_before_resume() {
    let mut first = small_run(Algorithm::Imitation);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let mut changed = small_run(Algorithm::Imitation);
    changed.cfg.label_every += 1;
    assert!(
        changed
            .restore_recovery(directory.path())
            .unwrap_err()
            .to_string()
            .contains("configuration")
    );
    let changed_split = first.split.with_test_changes(|data| {
        data.entries_mut()[0].title.push_str(" changed");
    });
    let mut changed = TrainingRunner::new_for_recovery(first.cfg.clone(), changed_split).unwrap();
    assert!(
        changed
            .restore_recovery(directory.path())
            .unwrap_err()
            .to_string()
            .contains("dataset")
    );
}

#[test]
fn device_and_imitation_step_size_are_the_only_ignored_config_fields() {
    let mut runner = small_run(Algorithm::Imitation);
    let saved = config_identity(&runner);
    let semantic = recovery_identity::config_identity(&runner.cfg);
    let accepted = |cfg: &RunConfig| {
        matches_legacy_config(&saved, cfg)
            && semantic
                .changes(
                    &recovery_identity::config_identity(cfg),
                    recovery_identity::ADDED_CONFIG_FIELDS,
                )
                .is_empty()
    };
    runner.cfg.device = DeviceChoice::Cuda;
    runner.cfg.imitation.learning_rate *= 0.5;
    runner.cfg.imitation.max_grad_norm *= 4.0;
    assert!(accepted(&runner.cfg));
    let changes: [fn(&mut RunConfig); 5] = [
        |cfg| cfg.seed += 1,
        |cfg| cfg.ppo.learning_rate *= 0.5,
        |cfg| cfg.imitation.mini_batch_size += 1,
        |cfg| cfg.ppo.lr_floor = 0.1,
        |cfg| cfg.imitation.lr_floor = 0.5,
    ];
    for change in changes {
        let mut candidate = runner.cfg.clone();
        change(&mut candidate);
        assert!(!matches_legacy_config(&saved, &candidate));
        assert!(!accepted(&candidate));
    }
}

#[test]
fn a_bundle_whose_legacy_identities_no_longer_match_resumes_by_its_field_identities() {
    let mut first = small_run(Algorithm::Imitation);
    round(&mut first);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let path = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&path).unwrap();
    // Stale `Debug` strings: the field-level identities must still accept the bundle.
    state.config = state
        .config
        .replacen("RunConfig {", "RunConfig { retired_field: 1,", 1);
    state.corpus.push_str(" (older layout)");
    write_state(&path, &state).unwrap();

    let mut restored =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    restored.restore_recovery(directory.path()).unwrap();
    assert_same_learning_state(&first, &restored);

    // A real change is refused under both forms, and the message names the field.
    let mut changed =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    changed.cfg.label_every += 1;
    let error = changed
        .restore_recovery(directory.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("original run configuration"), "{error}");
    assert!(error.contains("label_every: 1 -> 2"), "{error}");
    let renamed_split = first.split.with_test_changes(|data| {
        data.entries_mut()[0].title.push_str(" renamed");
    });
    let mut renamed = TrainingRunner::new_for_recovery(first.cfg.clone(), renamed_split).unwrap();
    let error = renamed
        .restore_recovery(directory.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("unchanged dataset"), "{error}");
    assert!(error.contains("entries[0].title"), "{error}");
}

#[test]
fn restoring_keeps_the_new_process_warnings_beside_the_saved_ones() {
    let mut first = small_run(Algorithm::Imitation);
    first.warnings = vec!["saved warning".to_owned()];
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let mut restored =
        TrainingRunner::new_for_recovery(first.cfg.clone(), first.split.clone()).unwrap();
    let fallback = "GPU unavailable, training on the CPU: no adapter".to_owned();
    restored.warnings = vec![fallback.clone(), "saved warning".to_owned()];
    restored.restore_recovery(directory.path()).unwrap();
    assert_eq!(
        restored.warnings,
        vec!["saved warning".to_owned(), fallback]
    );
}

#[test]
fn corpus_reporting_metadata_can_resume_but_changed_sampling_inputs_cannot() {
    let original = small_run(Algorithm::Imitation);
    let split = original.split.with_test_changes(|data| {
        data.val.clear();
        data.test.clear();
    });
    let mut first = TrainingRunner::new(original.cfg.clone(), split).unwrap();
    drop(original);
    let directory = tempfile::tempdir().unwrap();
    first.save_recovery(directory.path()).unwrap();
    let same_split = first.split.with_test_changes(|data| {
        data.entries_mut()[0].physical_size_augmented = !data.entries[0].physical_size_augmented;
    });
    let mut same = TrainingRunner::new_for_recovery(first.cfg.clone(), same_split).unwrap();
    same.restore_recovery(directory.path()).unwrap();
    assert_same_learning_state(&first, &same);

    for material_change in [false, true] {
        let changed_split = first.split.with_test_changes(|data| {
            let entry = &mut data.entries_mut()[0];
            if material_change {
                entry.authored_material =
                    Some(pleochroma_ai::env::design_source_material(&entry.design));
            } else {
                entry.design.girdle_diameter_mm =
                    Some(entry.design.girdle_diameter_mm.unwrap_or(7.0) + 1.0);
            }
        });
        let mut changed = TrainingRunner::new_for_recovery(first.cfg.clone(), changed_split).unwrap();
        let error = changed
            .restore_recovery(directory.path())
            .unwrap_err()
            .to_string();
        assert!(error.contains("unchanged dataset"));
        assert!(error.contains("--warm-start"));
        assert!(
            changed.slots.is_empty(),
            "incompatible inputs cannot restore saved episodes"
        );
    }
}

#[test]
fn semantic_revision_and_optimizer_failures_leave_the_public_runner_usable() {
    let mut saved = small_run(Algorithm::Imitation);
    round(&mut saved);
    let directory = tempfile::tempdir().unwrap();
    saved.save_recovery(directory.path()).unwrap();
    let path = directory.path().join("runner-state.mpk");
    let mut state: RunnerState = read_state(&path).unwrap();
    let mut live = small_run(Algorithm::Imitation);
    let before = live.slots[0].obs.clone();
    let network = live.net.clone();

    state.semantic_config.as_mut().unwrap().revision += 1;
    write_state(&path, &state).unwrap();
    assert!(live.restore_recovery(directory.path()).unwrap_err().to_string().contains("identity revision"));
    state.semantic_config.as_mut().unwrap().revision -= 1;
    let semantic = state.semantic_corpus.take();
    write_state(&path, &state).unwrap();
    assert!(live.restore_recovery(directory.path()).unwrap_err().to_string().contains("Missing semantic identity"));
    state.semantic_corpus = semantic;
    state.network = live.cfg.tier.init_network(995);
    write_state(&path, &state).unwrap();
    assert!(live.restore_recovery(directory.path()).unwrap_err().to_string().contains("optimizer weights"));
    assert_eq!(live.slots[0].obs, before);
    assert_eq!(live.net, network);
    assert!(live.recovery_safe);
}

#[test]
fn warm_start_ignores_legacy_iteration_and_preserves_new_schedule() {
    let source = small_run(Algorithm::Ppo);
    let mut checkpoint = source.checkpoint();
    checkpoint.iteration = 999;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("weights.json");
    checkpoint.save(&path).unwrap();
    let mut target = small_run(Algorithm::Ppo);
    let original_config: RunConfig = target.cfg.clone();
    let original_rng = target.rng.clone();
    target.warm_start_checkpoint(&path).unwrap();
    assert_eq!(target.stats.iteration, 0);
    assert_eq!(target.rng, original_rng);
    assert_eq!(target.cfg.ppo.lr_schedule, original_config.ppo.lr_schedule);
    assert_eq!(target.net, source.net);
}
