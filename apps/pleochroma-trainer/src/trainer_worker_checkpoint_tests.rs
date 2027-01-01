//! Real-file eligibility and replacement through the worker serving the model panel.

use pleochroma_ai::{env::OBS_LAYOUT_VERSION, model::Checkpoint};

use super::*;

const MODES: [TrainingMode; 2] = [TrainingMode::Optimizer, TrainingMode::Retarget];

fn exported(mode: TrainingMode, tier: ModelTier) -> Checkpoint {
    Checkpoint::new(
        mode,
        tier,
        OBS_LAYOUT_VERSION,
        24,
        19,
        812,
        tier.init_network(71),
    )
}

fn prepare(worker: &Harness, request: RunRequest, path: &Path) -> Result<(), String> {
    worker.send(TrainerCommand::PrepareWeights {
        request,
        path: path.into(),
    });
    worker.wait_for(|event| match event {
        WorkerEvent::WeightsPrepared {
            request: answered,
            result,
        } if request == answered => Some(result),
        _ => None,
    })
}

fn install(worker: &Harness, request: RunRequest) -> Result<PathBuf, String> {
    worker.send(TrainerCommand::ResolveWeights {
        request,
        load: true,
    });
    worker.wait_for(|event| match event {
        WorkerEvent::WeightsLoaded {
            request: answered,
            result,
        } if request == answered => Some(result),
        _ => None,
    })
}

#[test]
fn the_model_panel_worker_accepts_only_matching_checkpoint_modes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("candidate.json");
    for run_mode in MODES {
        let mut config = tiny_config();
        config.mode = run_mode;
        let worker = Harness::with_config(fixture_loader, None, [], Arc::default(), config);
        let mut generation = worker
            .snapshot(|state| state.mode == run_mode)
            .run_generation;
        for (index, checkpoint_mode) in MODES.into_iter().enumerate() {
            let checkpoint = exported(checkpoint_mode, ModelTier::Small);
            checkpoint.save(&path).unwrap();
            let request = RunRequest {
                id: index as u64 + 1,
                generation: Some(generation),
            };
            let prepared = prepare(&worker, request, &path);
            if run_mode == checkpoint_mode {
                prepared.unwrap();
                assert_eq!(install(&worker, request).unwrap(), path);
                let installed = worker.snapshot(|state| state.run_generation > generation);
                assert_eq!(installed.mode, run_mode);
                assert!(!installed.weights_dirty);
                assert_eq!(installed.iteration, 0);
                generation = installed.run_generation;
                assert_current_network(&worker, generation, &checkpoint, directory.path());
            } else {
                let reason = prepared.unwrap_err();
                assert!(reason.contains(&format!("expected {run_mode}")), "{reason}");
                assert!(
                    reason.contains(&format!("mode is {checkpoint_mode}")),
                    "{reason}"
                );
                assert!(install(&worker, request).is_err());
                assert_eq!(worker.snapshot(|_| true).run_generation, generation);
            }
        }
        worker.stop();
    }
}

fn assert_current_network(
    worker: &Harness,
    generation: u64,
    checkpoint: &Checkpoint,
    directory: &Path,
) {
    let request = RunRequest {
        id: 20,
        generation: Some(generation),
    };
    let path = directory.join("installed.json");
    worker.send(TrainerCommand::SaveWeights {
        request,
        path: path.clone(),
    });
    worker.wait_for(|event| match event {
        WorkerEvent::WeightsSaved(result) => Some(result.unwrap()),
        _ => None,
    });
    let installed = Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap();
    assert_eq!(installed.network, checkpoint.network);
}

#[test]
fn checkpoint_preview_rejects_unsupported_metadata_without_replacing_the_run() {
    let worker = Harness::start(fixture_loader);
    worker.snapshot(|_| true);
    worker.send(TrainerCommand::StepOnce);
    let initial = worker.snapshot(|state| state.iteration > 0);
    assert!(initial.weights_dirty);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("invalid.json");
    let checkpoint = exported(initial.mode, initial.tier);
    let mut invalid_schema = checkpoint.clone();
    invalid_schema.schema_version += 1;
    let mut invalid_layout = checkpoint.clone();
    invalid_layout.obs_layout_version += 1;
    let mut invalid_payload = checkpoint;
    invalid_payload.max_tiers = 0;
    for (index, (invalid, detail)) in [
        (invalid_schema, "unsupported checkpoint schema version"),
        (invalid_layout, "checkpoint observation layout version"),
        (
            exported(initial.mode, ModelTier::Medium),
            "checkpoint is for model tier",
        ),
        (invalid_payload, "checkpoint max_tiers must be"),
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
        let request = RunRequest {
            id: index as u64 + 1,
            generation: Some(initial.run_generation),
        };
        let error = prepare(&worker, request, &path).unwrap_err();
        assert!(error.contains(detail), "{error}");
        assert!(install(&worker, request).is_err());
        let current = worker.snapshot(|_| true);
        assert_eq!(current.run_generation, initial.run_generation);
        assert_eq!(current.iteration, initial.iteration);
        assert!(current.weights_dirty);
    }
    worker.stop();
}

#[test]
fn checkpoint_preview_cannot_be_replayed_after_cancellation_change_or_mode_switch() {
    let worker = Harness::start(fixture_loader);
    let initial = worker.snapshot(|_| true);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("candidate.json");
    let checkpoint = exported(initial.mode, initial.tier);
    checkpoint.save(&path).unwrap();

    let request = |id| RunRequest {
        id,
        generation: Some(initial.run_generation),
    };
    prepare(&worker, request(1), &path).unwrap();
    worker.send(TrainerCommand::ResolveWeights {
        request: request(1),
        load: false,
    });
    assert!(install(&worker, request(1)).is_err());

    prepare(&worker, request(2), &path).unwrap();
    let changed = exported(TrainingMode::Optimizer, initial.tier);
    changed.save(&path).unwrap();
    let error = install(&worker, request(2)).unwrap_err();
    assert!(
        error.contains("The checkpoint file") && error.contains("changed"),
        "{error}"
    );
    assert!(install(&worker, request(2)).is_err());
    assert_eq!(
        worker.snapshot(|_| true).run_generation,
        initial.run_generation
    );

    checkpoint.save(&path).unwrap();
    prepare(&worker, request(3), &path).unwrap();
    worker.send(TrainerCommand::SwitchMode(0));
    let switched = worker.snapshot(|s| s.run_generation > initial.run_generation);
    assert_eq!(switched.mode, TrainingMode::Optimizer);
    assert!(install(&worker, request(3)).is_err());
    assert_eq!(
        worker.snapshot(|_| true).run_generation,
        switched.run_generation
    );
    worker.stop();
}
