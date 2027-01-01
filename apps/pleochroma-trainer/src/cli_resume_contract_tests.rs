//! End-to-end CLI planning, recovery and relocation tests.

use super::*;

fn fixture_args(directory: &Path) -> CliArgs {
    let mut configured = args();
    configured.dataset = crate::cli_args::DatasetSource::Fixture;
    configured.stats_path = directory.join("run.json").to_str().unwrap().to_owned();
    configured
}

#[test]
fn missing_pointer_keeps_every_payload_and_requires_explicit_selection() {
    let temp = tempfile::tempdir().unwrap();
    let configured = fixture_args(temp.path());
    let (saved, session) = prepare(configured.clone(), &[]).unwrap();
    let state = RunState {
        args: saved,
        identity: Some(session.identity.clone()),
        phase: ResumePhase::ValidationPending,
        ..state(20)
    };
    let generation = publish_state_stub(&session.root, &session.manifest, &state);
    let prefix = session.prefix.clone();
    let manifest = session.manifest.clone();
    drop(session);
    let files = fs::read_dir(&generation)
        .unwrap()
        .map(|file| {
            let path = file.unwrap().path();
            let bytes = fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect::<Vec<_>>();
    fs::remove_file(&manifest).unwrap();
    assert!(prepare(configured, &[]).is_err());
    let name = generation.file_name().unwrap().to_str().unwrap();
    let refused = resume_with(&prefix, &[]).unwrap_err();
    assert!(refused.contains(name) && refused.contains("ValidationPending"));
    assert!(!manifest.exists());
    resume_with(&prefix, &["--recover-generation", name]).unwrap();
    assert!(manifest.is_file());
    for (path, bytes) in files {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn fresh_start_preserves_invalid_or_nonregular_pointers() {
    let temp = tempfile::tempdir().unwrap();
    let configured = fixture_args(temp.path());
    let pointer = temp.path().join("run.latest.json");
    fs::write(&pointer, b"{").unwrap();
    assert!(prepare(configured.clone(), &[]).is_err());
    assert_eq!(fs::read(&pointer).unwrap(), b"{");
    fs::remove_file(&pointer).unwrap();
    fs::create_dir(&pointer).unwrap();
    assert!(prepare(configured, &[]).is_err());
    assert!(pointer.is_dir());
}

#[cfg(unix)]
#[test]
fn symbolic_recovery_pointer_keeps_its_target() {
    let temp = tempfile::tempdir().unwrap();
    let pointer = temp.path().join("run.latest.json");
    let protected = temp.path().join("protected");
    fs::write(&protected, b"unchanged").unwrap();
    std::os::unix::fs::symlink(&protected, &pointer).unwrap();
    assert!(prepare(fixture_args(temp.path()), &[]).is_err());
    assert_eq!(fs::read(&protected).unwrap(), b"unchanged");
    assert!(fs::symlink_metadata(pointer).unwrap().is_symlink());
}

#[test]
fn output_conflicts_are_refused_before_any_run_artifact() {
    let temp = tempfile::tempdir().unwrap();
    let normal = fixture_args(temp.path());
    let shared = temp.path().join("run.ckpt.json");
    fs::write(&shared, b"preserve weights").unwrap();
    let mut configured = normal.clone();
    configured.stats_path = shared.to_str().unwrap().to_owned();
    let first = prepare(configured, &[]).err().unwrap().to_string();
    assert!(first.contains("Stats") && first.contains("Weights"));
    let pointer = temp.path().join("run.latest.json");
    fs::write(&pointer, b"preserve pointer").unwrap();
    let mut configured = normal.clone();
    configured.stats_path = pointer.to_str().unwrap().to_owned();
    configured.weights_path = Some(shared.to_str().unwrap().to_owned());
    let second = prepare(configured, &[]).err().unwrap().to_string();
    assert!(second.contains("Stats") && second.contains("Latest"));
    assert_eq!(fs::read(shared).unwrap(), b"preserve weights");
    assert_eq!(fs::read(pointer).unwrap(), b"preserve pointer");
    assert!(!temp.path().join("run.run").exists());

    let mut configured = normal;
    configured.weights_path = Some(
        temp.path()
            .join("another.ckpt.json")
            .to_str()
            .unwrap()
            .to_owned(),
    );
    configured.stats_path = temp
        .path()
        .join("another.ckpt-iter42.json")
        .to_str()
        .unwrap()
        .to_owned();
    let dynamic = prepare(configured, &[]).err().unwrap().to_string();
    assert!(dynamic.contains("Stats") && dynamic.contains("Numbered"));
}

#[test]
fn alias_and_later_identity_replacement_cannot_change_existing_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let configured = fixture_args(temp.path());
    let original = temp.path().join("private-model.json");
    let output = PathBuf::from(&configured.stats_path);
    fs::write(&original, b"protected").unwrap();
    fs::hard_link(&original, &output).unwrap();
    let mut aliased = configured.clone();
    aliased.warm_start = Some(original.to_str().unwrap().to_owned());
    let error = prepare(aliased, &[]).err().unwrap().to_string();
    assert!(error.contains("Stats") && error.contains("WarmStart"));
    fs::remove_file(&output).unwrap();

    let (_, active) = prepare(configured.clone(), &[]).unwrap();
    let mut other = configured;
    other.weights_path = Some(
        temp.path()
            .join("second.ckpt.json")
            .to_str()
            .unwrap()
            .to_owned(),
    );
    assert!(prepare(other, &[]).is_err());
    fs::hard_link(&original, &output).unwrap();
    assert!(
        active
            .output_plan()
            .write(Role::Stats, &output, |scratch| {
                fs::write(scratch, b"forbidden")
            })
            .is_err()
    );
    assert_eq!(fs::read(original).unwrap(), b"protected");
}

#[test]
fn copied_run_uses_explicit_complete_destinations_while_original_is_locked() {
    let temp = tempfile::tempdir().unwrap();
    let mut configured = fixture_args(temp.path());
    let outside = temp.path().join("external-stats");
    fs::create_dir(&outside).unwrap();
    configured.stats_path = outside.join("original.json").to_str().unwrap().to_owned();
    configured.weights_path = Some(
        temp.path()
            .join("run.ckpt.json")
            .to_str()
            .unwrap()
            .to_owned(),
    );
    let (saved, original) = prepare(configured, &[]).unwrap();
    let snapshot = RunState {
        args: saved,
        identity: Some(original.identity.clone()),
        ..state(20)
    };
    let published = publish_state_stub(&original.root, &original.manifest, &snapshot);
    let copy_prefix = temp.path().join("copy");
    let root = temp.path().join("copy.run");
    fs::create_dir(&root).unwrap();
    let copied_generation = root.join(published.file_name().unwrap());
    fs::create_dir(&copied_generation).unwrap();
    for file in fs::read_dir(&published).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), copied_generation.join(file.file_name())).unwrap();
    }
    let pointer = temp.path().join("copy.latest.json");
    fs::copy(&original.manifest, &pointer).unwrap();
    assert!(
        resume_with(&copy_prefix, &[])
            .unwrap_err()
            .contains("--fork-stats")
    );
    let stats = outside.join("fork.json");
    let weights = temp.path().join("copy.ckpt.json");
    let shared = outside.join("original.json");
    let rejected = [
        "--fork-stats",
        shared.to_str().unwrap(),
        "--fork-weights",
        weights.to_str().unwrap(),
    ];
    assert!(resume_with(&copy_prefix, &rejected).is_err());
    let args = [
        "--fork-stats",
        stats.to_str().unwrap(),
        "--fork-weights",
        weights.to_str().unwrap(),
    ];
    let remapped = resume_with(&copy_prefix, &args).unwrap();
    assert_eq!(Path::new(&remapped.stats_path), stats);
    assert_eq!(
        Path::new(remapped.weights_path.as_deref().unwrap()),
        weights
    );
    assert_eq!(
        resume_with(&copy_prefix, &[]).unwrap().stats_path,
        remapped.stats_path
    );
    assert_eq!(
        fs::read(pointer).unwrap(),
        fs::read(&original.manifest).unwrap()
    );
    let raw = vec![
        "--resume".to_owned(),
        copy_prefix.to_str().unwrap().to_owned(),
    ];
    let crate::cli_args::Parsed::Run(parsed) = crate::cli_args::parse_args(&raw).unwrap() else {
        panic!("resume arguments");
    };
    let (continued, fork) = prepare(*parsed, &raw).unwrap();
    fork.output_plan()
        .write(Role::Stats, Path::new(&continued.stats_path), |scratch| {
            fs::write(scratch, b"copy telemetry")
        })
        .unwrap();
    assert!(!shared.exists());
    assert_eq!(fs::read(stats).unwrap(), b"copy telemetry");
}

#[test]
fn real_same_iteration_snapshot_restores_policy_optimizer_replay_rng_and_phase() {
    let temp = tempfile::tempdir().unwrap();
    let mut configured = fixture_args(temp.path());
    configured.tier = pleochroma_ai::model::ModelTier::Small;
    configured.device = crate::runner::DeviceChoice::Cpu;
    configured.workers = 1;
    configured.batch_size = 16;
    configured.mini_batch = Some(8);
    configured.label_every = Some(1);
    configured.validation_every = 1;
    configured.updates_per_round = Some(1);
    let (saved, mut session) = prepare(configured, &[]).unwrap();
    let mut runner = TrainingRunner::new(
        build_config(&saved),
        crate::dataset::DatasetSplit::fixture(),
    )
    .unwrap();
    runner.iterate(&mut || true).unwrap().unwrap();
    let mut records = RunRecords::default();
    records.logs.push((
        "time".to_owned(),
        "TRAIN".to_owned(),
        "before validation".to_owned(),
    ));
    session
        .save(
            &mut runner,
            &saved,
            &records,
            ResumePhase::ValidationPending,
        )
        .unwrap();
    let previous = storage::select(&session.root, &session.manifest, None)
        .unwrap()
        .directory;
    let policy = runner.checkpoint().network;
    records.logs.push((
        "time".to_owned(),
        "VAL".to_owned(),
        "validation completed".to_owned(),
    ));
    runner.validate(1).unwrap();
    session
        .save(&mut runner, &saved, &records, ResumePhase::Training)
        .unwrap();
    let latest = storage::select(&session.root, &session.manifest, None)
        .unwrap()
        .directory;
    let payload = latest.join("trainer-model.bpk");
    let mut bytes = fs::read(&payload).unwrap();
    bytes[0] ^= 1;
    fs::write(payload, bytes).unwrap();
    let prefix = session.prefix.clone();
    drop(session);

    let raw = vec!["--resume".to_owned(), prefix.to_str().unwrap().to_owned()];
    let crate::cli_args::Parsed::Run(parsed) = crate::cli_args::parse_args(&raw).unwrap() else {
        panic!("resume arguments");
    };
    let (restored_args, mut session) = prepare(*parsed, &raw).unwrap();
    assert_eq!(session.phase(), ResumePhase::ValidationPending);
    assert_eq!(session.restored.as_deref(), Some(previous.as_path()));
    assert_eq!(session.take_records().logs.len(), 1);
    let mut restored = TrainingRunner::new_for_recovery(
        build_config(&restored_args),
        crate::dataset::DatasetSplit::fixture(),
    )
    .unwrap();
    session.restore_runner(&mut restored).unwrap();
    assert_eq!(restored.checkpoint().network, policy);
    assert!(restored.stats().last_validation.is_none());
    let reserialized = tempfile::tempdir().unwrap();
    restored.save_recovery(reserialized.path()).unwrap();
    for name in ["trainer-optimizer.bpk", "replay.mpk"] {
        assert_eq!(
            fs::read(previous.join(name)).unwrap(),
            fs::read(reserialized.path().join(name)).unwrap()
        );
    }
    assert_eq!(snapshot_rng(&previous), snapshot_rng(reserialized.path()));
}

fn snapshot_rng(directory: &Path) -> pleochroma_ai::model::Prng {
    #[derive(Deserialize)]
    struct Random {
        rng: pleochroma_ai::model::Prng,
    }
    rmp_serde::from_read::<_, Random>(fs::File::open(directory.join("runner-state.mpk")).unwrap())
        .unwrap()
        .rng
}

/// P1-04: an unreadable pointer is refused, never taken for an absent one, and stays unchanged.
#[cfg(unix)]
#[test]
fn permission_denied_pointer_is_refused_and_preserved() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let configured = fixture_args(temp.path());
    let (saved, session) = prepare(configured.clone(), &[]).unwrap();
    let state = RunState {
        args: saved,
        identity: Some(session.identity.clone()),
        ..state(20)
    };
    publish_state_stub(&session.root, &session.manifest, &state);
    let prefix = session.prefix.clone();
    let manifest = session.manifest.clone();
    drop(session);
    let bytes = fs::read(&manifest).unwrap();
    fs::set_permissions(&manifest, fs::Permissions::from_mode(0o000)).unwrap();
    let fresh = prepare(configured, &[]);
    assert!(
        fresh.is_err(),
        "fresh start over an unreadable pointer must refuse"
    );
    let resumed = resume_with(&prefix, &[]);
    assert!(
        resumed.is_err(),
        "resume over an unreadable pointer must refuse: {resumed:?}"
    );
    assert_eq!(
        fs::symlink_metadata(&manifest)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0
    );
    fs::set_permissions(&manifest, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(fs::read(&manifest).unwrap(), bytes);
}

/// P1-04: a malformed generation name in the pointer is refused with its diagnostic and leaves
/// the pointer untouched.
#[test]
fn malformed_generation_name_is_refused() {
    for (generation, expected) in [
        ("generation-1-x", "invalid recovery generation name"),
        (
            "../generation-1-x",
            "recovery manifest contains an invalid file name",
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let configured = fixture_args(temp.path());
        let prefix = temp.path().join("run");
        fs::create_dir(temp.path().join("run.run")).unwrap();
        let manifest = temp.path().join("run.latest.json");
        let pointer = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "iteration": 1, "generation": generation, "previous": null, "files": {},
        }))
        .unwrap();
        fs::write(&manifest, &pointer).unwrap();
        let fresh = prepare(configured, &[]).err().unwrap().to_string();
        assert!(fresh.contains(expected), "{generation}: {fresh}");
        let resumed = resume_with(&prefix, &[]).unwrap_err();
        assert!(resumed.contains(expected), "{generation}: {resumed}");
        assert_eq!(fs::read(&manifest).unwrap(), pointer);
    }
}

/// P1-04: a legacy generation without independent evidence reports the exact missing evidence
/// and stays untouched.
#[test]
fn legacy_generation_without_inventory_reports_missing_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let configured = fixture_args(temp.path());
    let (saved, session) = prepare(configured, &[]).unwrap();
    let state = RunState {
        args: saved,
        identity: Some(session.identity.clone()),
        ..state(20)
    };
    let generation = publish_state_stub(&session.root, &session.manifest, &state);
    fs::remove_file(generation.join("inventory.json")).unwrap();
    fs::remove_file(&session.manifest).unwrap();
    let prefix = session.prefix.clone();
    let manifest = session.manifest.clone();
    drop(session);
    let snapshot = |directory: &Path| -> Vec<(String, Vec<u8>)> {
        let mut entries = fs::read_dir(directory)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().into_string().unwrap(),
                    fs::read(entry.path()).unwrap(),
                )
            })
            .collect::<Vec<_>>();
        entries.sort();
        entries
    };
    let before = snapshot(&generation);
    let name = generation.file_name().unwrap().to_str().unwrap();
    let evidence = "independent inventory is missing; the original external manifest or a backup is required for this legacy generation";
    let listed = resume_with(&prefix, &[]).unwrap_err();
    assert!(
        listed.contains(name) && listed.contains(evidence),
        "{listed}"
    );
    let explicit = resume_with(&prefix, &["--recover-generation", name]).unwrap_err();
    assert!(explicit.contains(evidence), "{explicit}");
    assert_eq!(snapshot(&generation), before);
    assert!(!manifest.exists());
}

/// P1-05: a fresh start refused over existing run data creates no output reservation state.
#[test]
fn refused_fresh_start_leaves_no_output_reservations() {
    let temp = tempfile::tempdir().unwrap();
    let configured = fixture_args(temp.path());
    fs::create_dir(temp.path().join("run.run")).unwrap();
    let pointer = serde_json::to_vec(&serde_json::json!({
        "schema": 1, "iteration": 1, "generation": "generation-00000001-legacy", "previous": null,
        "files": {},
    }))
    .unwrap();
    fs::write(temp.path().join("run.latest.json"), &pointer).unwrap();
    let refused = prepare(configured, &[]).err().unwrap().to_string();
    assert!(
        refused.contains("already has a recovery checkpoint"),
        "{refused}"
    );
    let registry = temp
        .path()
        .join(".pleochroma-trainer-output-reservations-v1");
    assert!(
        !registry.exists(),
        "a refused fresh start must not create output reservations"
    );
}
