use super::{
    super::{DesignFigures, EvalCase, Optics},
    *,
};

fn completed() -> DesignResult {
    DesignResult::Figures(DesignFigures {
        case: EvalCase {
            design_id: 9,
            final_score: Some(0.123_456_79),
            ..EvalCase::default()
        },
        base_score: 10.1,
        final_score: 0.123_456_79,
        base: Optics::default(),
        fin: Optics::default(),
        sampled_final_score: Some(1.5),
        oracle_final_score: Some(0.1),
        model_evaluations: 7,
        model_steps: 4,
    })
}

#[test]
fn reopening_reuses_only_completed_cases_and_retains_the_exact_result() {
    let directory = tempfile::tempdir().unwrap();
    let result = completed();
    {
        let journal = Journal::open_identity(directory.path(), b"same job").unwrap();
        assert!(journal.load(0, 9, None).unwrap().is_none());
        journal.save(0, 9, None, &result).unwrap();
        // A write that never reached publication is not a completed case.
        fs::write(directory.path().join("pending-unpublished"), b"partial").unwrap();
    }
    let restored = Journal::open_identity(directory.path(), b"same job").unwrap();
    let got = restored.load(0, 9, None).unwrap().unwrap();
    assert_eq!(encode(&got).unwrap(), encode(&result).unwrap());
    assert!(restored.load(1, 9, None).unwrap().is_none());
}

#[test]
fn changed_identity_or_case_binding_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open_identity(directory.path(), b"original job").unwrap();
    journal.save(0, 9, None, &completed()).unwrap();
    assert!(Journal::open_identity(directory.path(), b"different job").is_err());
    assert!(journal.load(0, 8, None).is_err());
    let mut record: CaseRecord = decode(&fs::read(journal.path(0)).unwrap()).unwrap();
    record.index = 1;
    fs::write(journal.path(0), encode(&record).unwrap()).unwrap();
    assert!(journal.load(0, 9, None).is_err());
}

#[test]
fn corrupt_or_trailing_payload_bytes_are_refused() {
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open_identity(directory.path(), b"job").unwrap();
    journal.save(0, 9, None, &completed()).unwrap();
    let mut record: CaseRecord = decode(&fs::read(journal.path(0)).unwrap()).unwrap();
    record.payload[0] ^= 1;
    fs::write(journal.path(0), encode(&record).unwrap()).unwrap();
    assert!(journal.load(0, 9, None).is_err());
    journal.save(0, 9, None, &completed()).unwrap();
    let mut bytes = fs::read(journal.path(0)).unwrap();
    bytes.push(0);
    fs::write(journal.path(0), bytes).unwrap();
    assert!(journal.load(0, 9, None).is_err());
}

#[test]
fn an_identity_cannot_be_recreated_beside_existing_case_results() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("case-000000.mpk"), b"orphan").unwrap();
    assert!(Journal::open_identity(directory.path(), b"job").is_err());
}

#[test]
fn an_old_case_schema_cannot_be_reused_under_a_current_identity() {
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open_identity(directory.path(), b"job").unwrap();
    journal.save(0, 9, None, &completed()).unwrap();
    let mut record: CaseRecord = decode(&fs::read(journal.path(0)).unwrap()).unwrap();
    record.version = 1;
    fs::write(journal.path(0), encode(&record).unwrap()).unwrap();
    assert!(journal.load(0, 9, None).is_err());
}

fn job<'a>(runner: &'a crate::runner::TrainingRunner, backend: &'static str) -> EvalJob<'a> {
    EvalJob {
        net: &runner.net,
        backend,
        inference: None,
        execution: runner.execution.as_ref(),
        split: &runner.split,
        cfg: &runner.cfg,
        fidelity: super::super::EvalFidelity::Fast,
        seed: 7,
        passes: super::super::EvalPasses::default(),
        progress: &runner.progress,
        cancellation: &runner.cancellation,
    }
}

#[test]
fn completed_cases_are_bound_to_the_resolved_policy_backend() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let directory = tempfile::tempdir().unwrap();
    let cpu = job(&runner, crate::runner::CPU_LABEL);
    let original = Journal::open(directory.path(), cpu, &[0], &[(0, None)]).unwrap();
    original.save(0, 0, None, &completed()).unwrap();
    for backend in [crate::runner::GPU_LABEL, crate::runner::CUDA_LABEL] {
        let different = Journal::open(
            directory.path(),
            EvalJob { backend, ..cpu },
            &[0],
            &[(0, None)],
        )
        .unwrap();
        assert_ne!(different.directory, original.directory);
        assert!(different.load(0, 0, None).unwrap().is_none());
    }
    assert!(original.load(0, 0, None).unwrap().is_some());
}

#[test]
fn legacy_journal_migration_reuses_completed_case_and_partial_records_after_overrides() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let root = tempfile::tempdir().unwrap();
    let first = job(&runner, crate::runner::CPU_LABEL);
    let entries = [0];
    let tasks = [(0, None)];
    let corpus = runner.split.recovery_identity();
    let legacy = legacy_identity(first, &entries, &tasks, None, corpus.clone());
    let bytes = encode(&legacy).unwrap();
    let mut previous = Journal::open_identity(root.path(), &bytes).unwrap();
    previous.legacy_references = true;
    previous.save(0, 0, None, &completed()).unwrap();
    let case = previous.case(0, 0, None);
    case.save("pass-sampled", &42_u64).unwrap();
    case.save("oracle-teacher-000001", &17_u64).unwrap();
    let original_case = fs::read(previous.path(0)).unwrap();

    for (lr, norm) in [(true, false), (false, true), (true, true)] {
        let mut cfg = runner.cfg.clone();
        if lr {
            cfg.imitation.learning_rate *= 0.5;
        }
        if norm {
            cfg.imitation.max_grad_norm *= 2.0;
        }
        let current = EvalJob { cfg: &cfg, ..first };
        let resumed = Journal::open_with_legacy(
            root.path(),
            current,
            &entries,
            &tasks,
            Some((&legacy.config, &corpus)),
        )
        .unwrap();
        assert_eq!(resumed.identity_stamp, previous.identity_stamp);
        assert!(resumed.load(0, 0, None).unwrap().is_some());
        assert_eq!(
            resumed
                .case(0, 0, None)
                .load::<u64>("pass-sampled")
                .unwrap(),
            Some(42)
        );
        assert_eq!(
            resumed
                .case(0, 0, None)
                .load::<u64>("oracle-teacher-000001")
                .unwrap(),
            Some(17)
        );
    }
    assert_eq!(fs::read(root.path().join("identity.mpk")).unwrap(), bytes);
    assert_eq!(fs::read(previous.path(0)).unwrap(), original_case);
    fs::write(root.path().join("semantic-identity.mpk"), b"broken").unwrap();
    assert!(Journal::open(root.path(), first, &entries, &tasks).is_err());
}

#[test]
fn equivalent_legacy_reference_reopens_the_original_probe_file() {
    use crate::runner::envs::EnvKind;
    use pleochroma_ai::env::TeacherSearchSnapshot;

    let runner = crate::runner::tests::fixture_runner_with(|cfg| cfg.max_step_deg = Some(0.025));
    let original = job(&runner, crate::runner::CPU_LABEL);
    let items = [0];
    let tasks = [(0, None)];
    assert!(legacy_inputs_equivalent(original, &items));
    let directory = tempfile::tempdir().unwrap();
    let corpus = runner.split.recovery_identity();
    let mut old_identity = legacy_identity(original, &items, &tasks, None, corpus.clone());
    old_identity.version = PREVIOUS_VERSION;
    let mut old =
        Journal::open_identity(directory.path(), &encode(&old_identity).unwrap()).unwrap();
    old.legacy_references = true;
    old.historical_contract = true;
    old.reference_directory =
        Some(references::open_corpus(directory.path(), corpus.as_bytes()).unwrap());
    let original_reference = old.reference_case(original, 0, None).unwrap();

    let EnvKind::Retarget(env) = &runner.slots[0].env else {
        panic!("retarget fixture");
    };
    let scales = &runner.cfg.line_search;
    let h = runner
        .cfg
        .label_h_deg
        .unwrap_or_else(|| env.config().max_step_deg);
    let part = "oracle-teacher-000000";
    let interrupted =
        env.teacher_label_with_recovery_adaptive(h, scales, None, &|| false, &|snapshot| {
            assert_eq!(snapshot.completed_units(), 1);
            let mut bytes = encode(snapshot).unwrap();
            let marker = b"canonical-teacher-search-v3";
            let offset = bytes
                .windows(marker.len())
                .position(|value| value == marker)
                .unwrap();
            bytes[offset + marker.len() - 1] = b'2';
            let legacy_snapshot: TeacherSearchSnapshot = decode(&bytes).unwrap();
            original_reference.save(part, &legacy_snapshot).unwrap();
            Err("test interruption".into())
        });
    assert!(matches!(interrupted, Err(error) if error == "test interruption"));

    let mut cfg = runner.cfg.clone();
    cfg.imitation.learning_rate *= 0.5;
    cfg.imitation.max_grad_norm *= 2.0;
    let current = EvalJob {
        cfg: &cfg,
        ..original
    };
    let resumed = Journal::open_with_legacy(
        directory.path(),
        current,
        &items,
        &tasks,
        Some((&old_identity.config, &corpus)),
    )
    .unwrap();
    let reference = resumed.reference_case(current, 0, None).unwrap();
    let saved: TeacherSearchSnapshot = reference
        .load(part)
        .unwrap()
        .expect("historical probe file");
    assert_eq!(saved.completed_units(), 1);
    let expected = env.teacher_label(h, scales);
    let actual = env
        .teacher_label_with_recovery_adaptive(h, scales, Some(saved), &|| false, &|_| Ok(()))
        .unwrap();
    assert_eq!(actual.evaluations, expected.evaluations);
    assert_eq!(actual.action_target, expected.action_target);
    assert_eq!(actual.oracle_gain, expected.oracle_gain);

    let mut changed = runner.cfg.clone();
    changed.max_step_deg = Some(1.0);
    let incompatible = EvalJob {
        cfg: &changed,
        ..original
    };
    assert!(!legacy_inputs_equivalent(incompatible, &items));
    let new = Journal::open(directory.path(), incompatible, &items, &tasks).unwrap();
    assert_ne!(new.directory, old.directory);
    assert!(
        original_reference
            .load::<TeacherSearchSnapshot>(part)
            .unwrap()
            .is_some()
    );
}

#[test]
fn canonical_jobs_ignore_training_knobs_and_skip_text_but_separate_changed_work() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let original = runner.split.with_test_changes(|data| {
        data.skipped.push(crate::dataset::SkippedRecord {
            title: "Skipped geometry".to_owned(),
            reason: "old wording".to_owned(),
        });
    });
    let directory = tempfile::tempdir().unwrap();
    let first = EvalJob {
        split: &original,
        ..job(&runner, crate::runner::CPU_LABEL)
    };
    let entries = [0];
    let tasks = [(0, None)];
    let opened = Journal::open(directory.path(), first, &entries, &tasks).unwrap();
    let split = original.with_test_changes(|data| {
        data.skipped[0].reason = "new wording".to_owned();
    });
    let mut cfg = runner.cfg.clone();
    cfg.imitation.learning_rate *= 0.5;
    cfg.imitation.max_grad_norm *= 2.0;
    let changed = EvalJob {
        cfg: &cfg,
        split: &split,
        ..first
    };
    let resumed = Journal::open(directory.path(), changed, &entries, &tasks).unwrap();
    assert_eq!(resumed.directory, opened.directory);
    let changed_model = runner.cfg.tier.init_network(995);
    let changed = EvalJob {
        net: &changed_model,
        ..changed
    };
    let different = Journal::open(directory.path(), changed, &entries, &tasks).unwrap();
    assert_ne!(different.directory, opened.directory);
    let different =
        Journal::open(directory.path(), first, &[0, 0], &[(0, None), (0, None)]).unwrap();
    assert_ne!(different.directory, opened.directory);
}

#[test]
fn restoring_a_complete_cuda_journal_does_not_initialize_or_call_a_gpu() {
    let runner = crate::runner::tests::fixture_runner_with(|_| {});
    let directory = tempfile::tempdir().unwrap();
    let job = job(&runner, crate::runner::CUDA_LABEL);
    let journal = Journal::open(directory.path(), job, &[0], &[(0, None)]).unwrap();
    journal.save(0, 0, None, &completed()).unwrap();
    let report = super::super::evaluate_designs(job, &[0], Some(directory.path())).unwrap();
    assert_eq!(report.designs, 1);
    assert_eq!(report.cases[0].final_score, Some(0.123_456_79));
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct PartialEpisode {
    step: usize,
    measurements: Vec<f64>,
    completed_probes: Vec<Option<bool>>,
}

#[test]
fn fragments_round_trip_and_replace_without_changing_legacy_cases() {
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open_identity(directory.path(), b"version-three job").unwrap();
    let completed = completed();
    journal.save(0, 9, None, &completed).unwrap();
    let identity_before = fs::read(directory.path().join("identity.mpk")).unwrap();
    let case_before = fs::read(journal.path(0)).unwrap();
    let parts = journal.case(0, 9, None);
    assert!(
        parts
            .load::<PartialEpisode>("oracle-step")
            .unwrap()
            .is_none()
    );
    let mut state = PartialEpisode {
        step: 1,
        measurements: vec![0.123_456_789_012_345_66, -0.0],
        completed_probes: vec![Some(false), None, Some(true)],
    };
    parts.save("oracle-step", &state).unwrap();
    state.step = 2;
    state.completed_probes[1] = Some(false);
    parts.save("oracle-step", &state).unwrap();
    fs::write(directory.path().join("pending-partial-probe"), b"partial").unwrap();
    let reopened = Journal::open_identity(directory.path(), b"version-three job").unwrap();
    let restored = reopened
        .case(0, 9, None)
        .load::<PartialEpisode>("oracle-step")
        .unwrap()
        .unwrap();
    assert_eq!(restored, state);
    assert_eq!(restored.measurements[1].to_bits(), (-0.0f64).to_bits());
    assert_eq!(
        fs::read(directory.path().join("identity.mpk")).unwrap(),
        identity_before
    );
    assert_eq!(fs::read(journal.path(0)).unwrap(), case_before);
    assert_eq!(
        encode(&reopened.load(0, 9, None).unwrap().unwrap()).unwrap(),
        encode(&completed).unwrap()
    );
}

#[test]
fn fragments_reject_invalid_names_and_wrong_case_or_part_binding() {
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open_identity(directory.path(), b"job").unwrap();
    let parts = journal.case(0, 9, None);
    for name in [
        "",
        ".",
        "..",
        "../outside",
        "a/b",
        "a\\b",
        "C:outside",
        "a\0b",
    ] {
        assert!(parts.save(name, &7usize).is_err());
        assert!(parts.load::<usize>(name).is_err());
    }
    assert!(parts.save(&"x".repeat(97), &7usize).is_err());
    parts.save("model", &7usize).unwrap();
    assert!(journal.case(0, 8, None).load::<usize>("model").is_err());
    assert!(
        journal
            .case(1, 9, None)
            .load::<usize>("model")
            .unwrap()
            .is_none()
    );
    let bytes = fs::read(parts.path("model").unwrap()).unwrap();
    fs::write(parts.path("sampled").unwrap(), bytes).unwrap();
    assert!(parts.load::<usize>("sampled").is_err());
}

#[test]
fn corrupt_fragment_versions_payloads_and_trailing_bytes_are_refused() {
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open_identity(directory.path(), b"job").unwrap();
    let parts = journal.case(0, 9, None);
    for mutation in 0..3 {
        parts.save("oracle", &7usize).unwrap();
        let path = parts.path("oracle").unwrap();
        let mut record: PartRecord = decode(&fs::read(&path).unwrap()).unwrap();
        if mutation == 0 {
            record.version += 1;
        } else {
            record.payload[0] ^= 1;
        }
        let mut bytes = encode(&record).unwrap();
        if mutation == 2 {
            bytes.push(0);
        }
        fs::write(path, bytes).unwrap();
        assert!(parts.load::<usize>("oracle").is_err());
    }
}

#[test]
fn continuation_write_failures_are_not_hidden() {
    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open_identity(directory.path(), b"job").unwrap();
    let parts = journal.case(0, 9, None);
    fs::create_dir(parts.path("oracle").unwrap()).unwrap();
    assert!(parts.save("oracle", &1usize).is_err());
    assert!(parts.load::<usize>("oracle").is_err());
}

#[cfg(unix)]
#[test]
fn journal_directory_and_payload_symlinks_are_refused() {
    use std::os::unix::fs::symlink;
    let directory = tempfile::tempdir().unwrap();
    let actual = directory.path().join("actual");
    fs::create_dir(&actual).unwrap();
    let linked = directory.path().join("linked");
    symlink(&actual, &linked).unwrap();
    assert!(Journal::open_identity(&linked.join("nested"), b"job").is_err());
    let journal = Journal::open_identity(&actual, b"job").unwrap();
    let parts = journal.case(0, 9, None);
    let outside = directory.path().join("untouched");
    fs::write(&outside, b"keep").unwrap();
    symlink(&outside, parts.path("oracle").unwrap()).unwrap();
    assert!(parts.save("oracle", &1usize).is_err());
    assert!(parts.load::<usize>("oracle").is_err());
    assert_eq!(fs::read(outside).unwrap(), b"keep");
}
