//! End-to-end test of the worker protocol.
//!
//! It runs the real worker loop on the built-in fixture data set (one CPU environment, a tiny
//! rollout), driven through the command channel and observed through the event channel.

use std::{
    cell::Cell,
    path::Path,
    sync::mpsc::{Sender, channel},
    time::Duration,
};

#[path = "trainer_worker_checkpoint_tests.rs"]
mod checkpoint_tests;

use super::{commands::Loaded, runner::DeviceChoice, *};
use crate::{
    dataset::{DatasetSplit, DbDesignRecord},
    sampling::CorpusScope,
    ui_state::{DatasetInfo, DesignSplit, design_infos},
};

/// How long a single event may take; generous, an iteration is well under a second.
const WAIT: Duration = Duration::from_secs(300);

fn fixture_loader(path: Option<PathBuf>) -> Result<Loaded, String> {
    let mut split = DatasetSplit::fixture();
    match path
        .as_deref()
        .and_then(Path::file_name)
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("invalid.sqlite") => return Err("invalid fixture database".into()),
        Some("broken.sqlite") => split = split.with_test_changes(|data| data.train.clear()),
        _ => {}
    }
    let record = DbDesignRecord {
        id: -1,
        title: "Concave fixture (smoke test)".to_owned(),
        filename: "concave_fixture".to_owned(),
        asc_bytes: Vec::new(),
    };
    let info = DatasetInfo {
        db_path: path.map_or_else(
            || "fixture".to_owned(),
            |path| commands::absolute_text(&path),
        ),
        designs: design_infos(&[record], &split),
        train: split.train.len(),
        val: split.val.len(),
        test: split.test.len(),
    };
    Ok(Loaded { info, split })
}

fn missing_loader(_: Option<PathBuf>) -> Result<Loaded, String> {
    Err("no database here".to_owned())
}

/// One CPU environment, eight steps per update, no validation pass.
fn tiny_config() -> RunConfig {
    let mut config = RunConfig::new(TrainingMode::Retarget, ModelTier::Small);
    config.device = DeviceChoice::Cpu;
    config.workers = 1;
    config.rollout_size = 8;
    config.label_every = 1;
    config.imitation.mini_batch_size = 8;
    config.validation_every = 100_000;
    config.universal_spectrum = false;
    config.fixed_target = "Sapphire".to_owned();
    config
}

struct Harness {
    commands: Sender<QueuedCommand>,
    events: Receiver<WorkerEvent>,
    signal: Arc<WorkerSignal>,
    serial: Cell<u64>,
    thread: thread::JoinHandle<Result<(), String>>,
}

impl Harness {
    fn start(loader: DatasetLoader) -> Self {
        Self::with_queue(loader, None, [])
    }

    fn with_queue(
        loader: DatasetLoader,
        startup: Option<PathBuf>,
        commands_first: impl IntoIterator<Item = TrainerCommand>,
    ) -> Self {
        Self::with_signal(loader, startup, commands_first, Arc::default())
    }

    fn with_signal(
        loader: DatasetLoader,
        startup: Option<PathBuf>,
        commands_first: impl IntoIterator<Item = TrainerCommand>,
        signal: Arc<WorkerSignal>,
    ) -> Self {
        Self::with_config(loader, startup, commands_first, signal, tiny_config())
    }

    fn with_config(
        loader: DatasetLoader,
        startup: Option<PathBuf>,
        commands_first: impl IntoIterator<Item = TrainerCommand>,
        signal: Arc<WorkerSignal>,
        config: RunConfig,
    ) -> Self {
        let (commands, cmd_rx) = channel();
        let (event_tx, events) = channel();
        let mut serial = 0;
        for command in commands_first {
            serial += 1;
            assert!(signal.enqueue(&commands, command, serial));
        }
        let flag = Arc::clone(&signal);
        let thread =
            thread::spawn(move || run_worker(&cmd_rx, &event_tx, &flag, startup, loader, &config));
        Self {
            commands,
            events,
            signal,
            serial: Cell::new(serial),
            thread,
        }
    }

    fn send(&self, command: TrainerCommand) {
        self.serial.set(self.serial.get() + 1);
        assert!(
            self.signal
                .enqueue(&self.commands, command, self.serial.get())
        );
    }

    fn database(&self, request: RunRequest) -> Result<DatabaseOutcome, String> {
        self.wait_for(|event| match event {
            WorkerEvent::Database {
                request: answered,
                result,
            } if request == answered => Some(result),
            _ => None,
        })
    }

    fn close_save(&self, request: RunRequest, path: PathBuf) -> Result<String, String> {
        self.send(TrainerCommand::SaveAndClose { request, path });
        self.wait_for(|event| match event {
            WorkerEvent::CloseSaved {
                request: answered,
                result,
            } if request == answered => Some(result),
            _ => None,
        })
    }

    /// The first following event `pick` accepts; earlier ones are skipped.
    fn wait_for<T>(&self, mut pick: impl FnMut(WorkerEvent) -> Option<T>) -> T {
        loop {
            match self.events.recv_timeout(WAIT) {
                Ok(WorkerEvent::Died(reason)) => panic!("the worker died: {reason}"),
                Ok(event) => {
                    if let Some(found) = pick(event) {
                        return found;
                    }
                }
                Err(e) => panic!("no matching event arrived: {e:?}"),
            }
        }
    }

    /// The first following snapshot that satisfies `accept`.
    fn snapshot(&self, mut accept: impl FnMut(&ProgressSnapshot) -> bool) -> ProgressSnapshot {
        self.wait_for(|event| match event {
            WorkerEvent::Metrics(s) if accept(&s) => Some(*s),
            _ => None,
        })
    }

    /// Waits for the log line with this message.
    fn log_line(&self, text: &str) {
        self.wait_for(|event| match event {
            WorkerEvent::Log { message, .. } if message.contains(text) => Some(()),
            _ => None,
        });
    }

    /// Pauses and returns the snapshot that answers the pause.
    fn pause(&self) -> ProgressSnapshot {
        self.send(TrainerCommand::Pause);
        self.log_line("Training paused");
        self.snapshot(|_| true)
    }

    fn stop(self) {
        self.send(TrainerCommand::Shutdown);
        self.thread
            .join()
            .expect("the worker thread does not panic")
            .expect("the worker ends cleanly");
    }
}

fn isolated_loader(path: Option<PathBuf>) -> Result<Loaded, String> {
    let split = crate::runner::slot_tests::isolated_split();
    let records: Vec<_> = split
        .by_record
        .iter()
        .flatten()
        .map(|&entry| {
            let design = split.entries.get(entry).ok_or("missing fixture design")?;
            Ok(DbDesignRecord {
                id: design.id,
                title: design.title.clone(),
                filename: design.filename.clone(),
                asc_bytes: Vec::new(),
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Loaded {
        info: DatasetInfo {
            db_path: path.map_or_else(
                || "isolated".to_owned(),
                |path| commands::absolute_text(&path),
            ),
            designs: design_infos(&records, &split),
            train: split.train.len(),
            val: split.val.len(),
            test: split.test.len(),
        },
        split,
    })
}

#[test]
fn single_stone_startup_and_database_reload_keep_holdouts_in_the_inspector() {
    let mut config = tiny_config();
    config.mode = TrainingMode::Optimizer;
    config.corpus_mode = false;
    let worker = Harness::with_config(isolated_loader, None, [], Arc::default(), config);
    let first = worker.snapshot(|_| true);
    assert_eq!(first.corpus_scope, CorpusScope::Focus);
    assert_eq!(first.training_focus_title, "Design 0");
    assert_eq!(first.display_design_title, first.training_focus_title);
    for (record, expected) in [(0, DesignSplit::Validation), (1, DesignSplit::Test)] {
        worker.send(TrainerCommand::SelectDbDesign(record));
        worker.wait_for(|event| match event {
            WorkerEvent::DesignSelected { index, split, .. } if index == record => {
                assert_eq!(split, expected);
                Some(())
            }
            _ => None,
        });
        let inspected = worker.snapshot(|_| true);
        assert_eq!(inspected.training_focus_title, first.training_focus_title);
        assert_eq!(inspected.display_design_title, first.display_design_title);
        assert!(!inspected.weights_dirty);
    }

    worker.send(TrainerCommand::ToggleCorpusMode);
    worker.snapshot(|snapshot| snapshot.corpus_scope == CorpusScope::All);
    worker.send(TrainerCommand::SelectDbDesign(0));
    worker.wait_for(|event| match event {
        WorkerEvent::DesignSelected {
            split: DesignSplit::Validation,
            ..
        } => Some(()),
        _ => None,
    });
    worker.send(TrainerCommand::ToggleCorpusMode);
    let focused = worker.snapshot(|snapshot| snapshot.corpus_scope == CorpusScope::Focus);
    assert_eq!(focused.training_focus_title, first.training_focus_title);
    assert_eq!(focused.display_design_title, first.display_design_title);
    let request = RunRequest {
        id: 17,
        generation: Some(focused.run_generation),
    };
    worker.send(TrainerCommand::PrepareDatabase {
        request,
        path: "replacement.sqlite".into(),
    });
    let outcome = worker.database(request).unwrap();
    let DatabaseOutcome::Replaced {
        selected, snapshot, ..
    } = outcome
    else {
        panic!("clean runs replace the data set immediately");
    };
    assert_eq!(selected, Some(2));
    assert_eq!(snapshot.training_focus_title, first.training_focus_title);
    assert_eq!(snapshot.corpus_scope, CorpusScope::Focus);
    worker.stop();
}

#[test]
fn the_worker_loop_speaks_the_protocol() {
    let worker = Harness::start(fixture_loader);

    // Start-up: the data set, the first design, the first snapshot, the backend.
    let info = worker.wait_for(|e| match e {
        WorkerEvent::Dataset(result) => Some(result.expect("the fixture loads")),
        _ => None,
    });
    assert_eq!((info.train, info.val, info.test), (1, 1, 1));
    assert_eq!(info.designs.len(), 1);
    worker.wait_for(|e| match e {
        WorkerEvent::DesignSelected {
            index: 0,
            tier_count,
            split: DesignSplit::SharedSmoke,
            ..
        } if tier_count > 0 => Some(()),
        _ => None,
    });
    let first = worker.snapshot(|_| true);
    assert_eq!(first.iteration, 0);
    assert!(!first.running && !first.weights_dirty);
    assert!(first.run_generation > 0);

    // Start: metrics and a point arrive, the weights are dirty.
    worker.send(TrainerCommand::Start);
    let trained = worker.snapshot(|s| s.running && s.iteration >= 1);
    assert!(trained.weights_dirty);
    let point = worker.wait_for(|e| match e {
        WorkerEvent::Point(point) => Some(point),
        _ => None,
    });
    assert!(point.iteration >= 1);

    // Pause stops it; a single step runs exactly one iteration.
    let paused = worker.pause();
    assert!(!paused.running);
    worker.send(TrainerCommand::StepOnce);
    let stepped = worker.snapshot(|s| s.iteration > paused.iteration);
    assert_eq!(stepped.iteration, paused.iteration + 1);
    assert!(!stepped.running);
    assert_eq!(worker.pause().iteration, stepped.iteration);

    // Reset starts the statistics over: the generation moves, the weights stay dirty.
    worker.send(TrainerCommand::Reset);
    let reset = worker.snapshot(|s| s.run_generation > stepped.run_generation);
    assert_eq!(reset.iteration, 0);
    assert!(reset.weights_dirty);

    // Saving answers with the absolute path and clears the dirty flag.
    let dir =
        std::env::temp_dir().join(format!("pleochroma-trainer-worker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("weights.json");
    let request = RunRequest {
        id: 11,
        generation: Some(reset.run_generation),
    };
    worker.send(TrainerCommand::SaveWeights {
        request,
        path: target.clone(),
    });
    worker.wait_for(|e| match e {
        WorkerEvent::Busy(Some(text)) if text.contains("Saving") => Some(()),
        _ => None,
    });
    let saved = worker.wait_for(|e| match e {
        WorkerEvent::WeightsSaved(result) => Some(result.expect("the checkpoint is written")),
        _ => None,
    });
    assert!(Path::new(&saved).is_absolute(), "{saved}");
    assert!(saved.ends_with("weights.json"), "{saved}");
    assert!(target.is_file());
    assert!(!worker.snapshot(|_| true).weights_dirty);
    worker.wait_for(|e| matches!(e, WorkerEvent::Busy(None)).then_some(()));

    // A path that cannot be written is reported, not hidden.
    worker.send(TrainerCommand::SaveWeights {
        request,
        path: dir.join("missing").join("w.json"),
    });
    let refused = worker.wait_for(|e| match e {
        WorkerEvent::WeightsSaved(result) => Some(result),
        _ => None,
    });
    assert!(refused.is_err());

    // The telemetry export answers the same way.
    let export = dir.join("run.json");
    worker.send(TrainerCommand::ExportStats(export.clone()));
    let exported = worker.wait_for(|e| match e {
        WorkerEvent::StatsExported(result) => Some(result.expect("the stats are written")),
        _ => None,
    });
    assert!(Path::new(&exported).is_absolute() && export.is_file());

    // A new data set replaces the run: new generation, clean weights.
    worker.send(TrainerCommand::PrepareDatabase {
        request,
        path: dir.join("another.sqlite"),
    });
    let Ok(DatabaseOutcome::Replaced {
        snapshot: reloaded, ..
    }) = worker.database(request)
    else {
        panic!("replacement was not acknowledged");
    };
    assert!(reloaded.run_generation > reset.run_generation);
    assert!(!reloaded.weights_dirty);
    assert_eq!(reloaded.iteration, 0);

    std::fs::remove_dir_all(&dir).ok();
    worker.stop();
}

#[test]
fn a_worker_without_a_data_set_waits_and_refuses_politely() {
    let worker = Harness::start(missing_loader);
    let reason = worker.wait_for(|e| match e {
        WorkerEvent::Dataset(result) => Some(result.expect_err("the load fails")),
        _ => None,
    });
    assert!(reason.contains("no database here"), "{reason}");

    // A start does nothing but log one error.
    worker.send(TrainerCommand::Start);
    worker.wait_for(|e| match e {
        WorkerEvent::Log { level, message } if level == "ERROR" && message.contains("data set") => {
            Some(())
        }
        _ => None,
    });
    assert!(!worker.signal.is_shutdown());

    // File commands are answered with a failure instead of hanging the UI.
    let request = RunRequest {
        id: 1,
        generation: None,
    };
    worker.send(TrainerCommand::SaveWeights {
        request,
        path: PathBuf::from("w.json"),
    });
    worker.wait_for(|e| match e {
        WorkerEvent::WeightsSaved(Err(_)) => Some(()),
        _ => None,
    });

    // Another failing load is reported again and the worker stays alive.
    worker.send(TrainerCommand::PrepareDatabase {
        request,
        path: PathBuf::from("other.sqlite"),
    });
    assert!(worker.database(request).is_err());
    worker.stop();
}

#[test]
fn queued_pause_invalidates_stale_start_and_step_before_admission() {
    let worker = Harness::with_queue(
        fixture_loader,
        None,
        [
            TrainerCommand::Start,
            TrainerCommand::StepOnce,
            TrainerCommand::Pause,
        ],
    );
    worker.log_line("Training paused");
    let paused = worker.snapshot(|_| true);
    assert_eq!(paused.total_steps, 0);
    assert_eq!(paused.iteration, 0);
    assert!(!paused.running && !paused.weights_dirty);

    worker.send(TrainerCommand::StepOnce);
    let stepped = worker.snapshot(|state| state.iteration != 0);
    assert_eq!(stepped.iteration, 1);
    assert_eq!(stepped.total_steps, tiny_config().rollout_size);
    assert_eq!(worker.pause().iteration, 1);
    worker.stop();
}

#[test]
fn dirty_database_failures_and_delayed_decisions_preserve_the_old_run() {
    let directory = tempfile::tempdir().expect("private fixture directory");
    let original = directory.path().join("original.sqlite");
    let incoming = directory.path().join("incoming.sqlite");
    std::fs::write(&original, b"original").unwrap();
    std::fs::write(&incoming, b"incoming").unwrap();
    let worker = Harness::with_queue(fixture_loader, Some(original.clone()), []);
    let initial = worker.wait_for(|event| match event {
        WorkerEvent::Dataset(Ok(info)) => Some(info),
        _ => None,
    });
    assert_eq!(initial.db_path, commands::absolute_text(&original));
    worker.send(TrainerCommand::Start);
    let trained = worker.snapshot(|state| state.running && state.iteration > 0);
    let expect_id = |id| RunRequest {
        id,
        generation: Some(trained.run_generation),
    };

    let alias = directory.path().join(".").join("original.sqlite");
    let request = expect_id(1);
    worker.send(TrainerCommand::PrepareDatabase {
        request,
        path: alias,
    });
    assert!(matches!(
        worker.database(request),
        Ok(DatabaseOutcome::Unchanged)
    ));
    let unchanged = worker.snapshot(|state| state.run_generation == trained.run_generation);
    assert!(unchanged.weights_dirty);
    assert_eq!(unchanged.total_steps % tiny_config().rollout_size, 0);

    let request = expect_id(2);
    prepare_dirty(&worker, request, incoming.clone());
    let stale = RunRequest { id: 1, ..request };
    worker.send(TrainerCommand::ResolveDatabase {
        request: stale,
        decision: DatabaseDecision::Discard,
    });
    assert!(worker.database(stale).is_err());
    worker.send(TrainerCommand::ResolveDatabase {
        request,
        decision: DatabaseDecision::Cancel,
    });
    assert!(matches!(
        worker.database(request),
        Ok(DatabaseOutcome::Cancelled)
    ));
    let paused = preserved_database_run(&worker, &trained);

    for (id, name) in [(3, "invalid.sqlite"), (4, "broken.sqlite")] {
        let request = expect_id(id);
        prepare_dirty(&worker, request, directory.path().join(name));
        worker.send(TrainerCommand::ResolveDatabase {
            request,
            decision: DatabaseDecision::Discard,
        });
        assert!(worker.database(request).is_err());
        assert_eq!(
            preserved_database_run(&worker, &trained).total_steps,
            paused.total_steps
        );
    }

    let unwritable = directory.path().join("plain-file");
    std::fs::write(&unwritable, b"cannot create child").unwrap();
    for (id, target) in [
        (5, incoming.clone()),
        (6, original.clone()),
        (7, unwritable.join("child.json")),
    ] {
        let request = expect_id(id);
        prepare_dirty(&worker, request, incoming.clone());
        worker.send(TrainerCommand::ResolveDatabase {
            request,
            decision: DatabaseDecision::Save(target),
        });
        assert!(worker.database(request).is_err());
        preserved_database_run(&worker, &trained);
    }
    assert_eq!(std::fs::read(&original).unwrap(), b"original");
    assert_eq!(std::fs::read(&incoming).unwrap(), b"incoming");

    let request = expect_id(8);
    let save = directory.path().join("weights.json");
    prepare_dirty(&worker, request, incoming.clone());
    worker.send(TrainerCommand::ResolveDatabase {
        request,
        decision: DatabaseDecision::Save(save.clone()),
    });
    let outcome = worker.database(request).expect("replacement succeeds");
    let DatabaseOutcome::Replaced { info, snapshot, .. } = outcome else {
        panic!("replacement was not acknowledged");
    };
    assert_eq!(info.db_path, commands::absolute_text(&incoming));
    assert!(save.is_file());
    assert!(snapshot.run_generation > trained.run_generation);
    assert!(!snapshot.running && !snapshot.weights_dirty);
    assert_eq!(snapshot.iteration, 0);
    worker.send(TrainerCommand::ResolveDatabase {
        request,
        decision: DatabaseDecision::Discard,
    });
    assert!(worker.database(request).is_err());
    worker.stop();
}

fn prepare_dirty(worker: &Harness, request: RunRequest, path: PathBuf) {
    worker.send(TrainerCommand::PrepareDatabase { request, path });
    assert!(matches!(
        worker.database(request),
        Ok(DatabaseOutcome::NeedsDecision)
    ));
}

fn preserved_database_run(worker: &Harness, before: &ProgressSnapshot) -> ProgressSnapshot {
    let after = worker.snapshot(|state| !state.running);
    assert_eq!(after.run_generation, before.run_generation);
    assert_eq!(after.display_design_title, before.display_design_title);
    assert!(after.weights_dirty);
    assert!(after.iteration >= before.iteration);
    assert!(after.total_steps >= before.total_steps);
    after
}

#[test]
fn save_and_close_is_quiescent_correlated_and_retryable() {
    let directory = tempfile::tempdir().expect("private fixture directory");
    let worker = Harness::start(fixture_loader);
    let initial = worker.snapshot(|_| true);
    worker.send(TrainerCommand::Start);
    worker.snapshot(|state| state.weights_dirty && state.running);
    let request = RunRequest {
        id: 5,
        generation: Some(initial.run_generation),
    };

    let unwritable = directory.path().join("plain-file");
    std::fs::write(&unwritable, b"cannot create child").unwrap();
    assert!(
        worker
            .close_save(request, unwritable.join("weights.json"))
            .is_err()
    );
    let paused = worker.snapshot(|state| !state.running);
    assert!(paused.weights_dirty);
    let target = directory.path().join("saved.json");
    let stale = RunRequest {
        id: 6,
        generation: Some(0),
    };
    assert!(worker.close_save(stale, target.clone()).is_err());
    assert!(!target.exists());

    let request = RunRequest { id: 7, ..request };
    assert_eq!(
        worker.close_save(request, target.clone()).unwrap(),
        commands::absolute_text(&target)
    );
    let saved = worker.snapshot(|state| !state.weights_dirty);
    assert_eq!(saved.iteration, paused.iteration);
    assert!(target.is_file());

    worker.send(TrainerCommand::Start);
    let still_paused = worker.snapshot(|_| true);
    assert!(!still_paused.running && !still_paused.weights_dirty);
    assert_eq!(still_paused.iteration, saved.iteration);
    worker.stop();
}

#[test]
fn settings_write_failure_keeps_the_old_library_and_dirty_generation() {
    use crate::gui::settings::{Settings, SettingsStore};

    let directory = tempfile::tempdir().expect("private fixture directory");
    let original = directory.path().join("original.sqlite");
    let incoming = directory.path().join("new.sqlite");
    let settings_path = directory.path().join("broken-parent");
    std::fs::write(&settings_path, b"cannot create child").unwrap();
    let settings = Settings {
        db_path: Some(commands::absolute_text(&original)),
        ..Settings::default()
    };
    let store = SettingsStore::new(settings.clone(), Some(settings_path.join("settings.json")));
    let worker = Harness::with_signal(
        fixture_loader,
        Some(original),
        [],
        Arc::new(WorkerSignal::with_settings(store.clone())),
    );
    worker.send(TrainerCommand::Start);
    let trained = worker.snapshot(|state| state.weights_dirty && state.running);
    let request = RunRequest {
        id: 22,
        generation: Some(trained.run_generation),
    };
    prepare_dirty(&worker, request, incoming);
    let checkpoint = directory.path().join("saved.json");
    worker.send(TrainerCommand::ResolveDatabase {
        request,
        decision: DatabaseDecision::Save(checkpoint.clone()),
    });
    let error = worker
        .database(request)
        .expect_err("settings persistence must veto the switch");
    assert!(error.contains("remember the new library"));
    assert!(
        checkpoint.is_file(),
        "the requested save completed before publication"
    );
    assert_eq!(store.snapshot(), settings);
    preserved_database_run(&worker, &trained);

    std::fs::remove_file(settings_path).unwrap();
    let request = RunRequest { id: 23, ..request };
    let incoming = directory.path().join("retry.sqlite");
    prepare_dirty(&worker, request, incoming.clone());
    worker.send(TrainerCommand::ResolveDatabase {
        request,
        decision: DatabaseDecision::Discard,
    });
    let Ok(DatabaseOutcome::Replaced { info, snapshot, .. }) = worker.database(request) else {
        panic!("retry did not publish");
    };
    assert_eq!(info.db_path, commands::absolute_text(&incoming));
    assert_eq!(store.snapshot().db_path, Some(info.db_path));
    assert!(!snapshot.weights_dirty);
    worker.stop();
}

/// P1-09: a same-path browse must neither interrupt the running rollout nor acknowledge a
/// queued single step without running it.
#[test]
fn a_same_path_browse_is_a_no_op_and_does_not_drop_a_queued_step() {
    let directory = tempfile::tempdir().expect("private fixture directory");
    let original = directory.path().join("original.sqlite");
    std::fs::write(&original, b"original").unwrap();
    let worker = Harness::with_queue(fixture_loader, Some(original), []);
    worker.wait_for(|event| match event {
        WorkerEvent::Dataset(Ok(_)) => Some(()),
        _ => None,
    });
    worker.send(TrainerCommand::Start);
    let trained = worker.snapshot(|state| state.running && state.iteration >= 1);
    let request = RunRequest {
        id: 1,
        generation: Some(trained.run_generation),
    };
    worker.send(TrainerCommand::StepOnce);
    let step_serial = worker.serial.get();
    let alias = directory.path().join(".").join("original.sqlite");
    worker.send(TrainerCommand::PrepareDatabase {
        request,
        path: alias,
    });

    let mut snapshots = vec![(trained.iteration, trained.total_steps)];
    let mut latest_iteration = trained.iteration;
    let mut last_point = None;
    let mut acknowledged_at = None;
    let mut acknowledged = false;
    let mut unchanged = false;
    while !(acknowledged && unchanged) {
        let event = worker
            .events
            .recv_timeout(WAIT)
            .expect("the step and the browse are answered");
        match event {
            WorkerEvent::Died(reason) => panic!("the worker died: {reason}"),
            WorkerEvent::Metrics(snapshot) => {
                let entry = (snapshot.iteration, snapshot.total_steps);
                if snapshots.last() != Some(&entry) {
                    snapshots.push(entry);
                }
                latest_iteration = snapshot.iteration;
            }
            WorkerEvent::Point(point) => last_point = Some(point.iteration),
            WorkerEvent::RunControlAcknowledged(serial) if serial == step_serial => {
                acknowledged = true;
                acknowledged_at = Some(latest_iteration);
            }
            WorkerEvent::Database {
                request: answered,
                result,
            } if answered == request => {
                assert!(
                    matches!(result, Ok(DatabaseOutcome::Unchanged)),
                    "{result:?}"
                );
                unchanged = true;
            }
            _ => {}
        }
    }
    let settled = worker.snapshot(|_| true);
    assert_eq!(acknowledged_at, Some(settled.iteration));
    assert_eq!(
        last_point,
        Some(settled.iteration),
        "the queued single step ran to completion"
    );
    assert!(
        settled.iteration > trained.iteration,
        "the browse must not drop the queued step"
    );
    assert!(!settled.running);
    for window in snapshots.windows(2) {
        let (before, after) = (window[0], window[1]);
        if after.0 == before.0 {
            assert_eq!(
                after.1, before.1,
                "a same-path browse must not drain partial rollout steps"
            );
        } else {
            assert_eq!(after.0, before.0 + 1);
            assert_eq!(after.1, before.1 + tiny_config().rollout_size);
        }
    }
    worker.stop();
}

/// GUI-01: pausing while an update is in flight drains it and reports the dirty weights.
#[test]
fn pause_during_training_publishes_the_drained_update() {
    let worker = Harness::start(fixture_loader);
    worker.snapshot(|_| true);
    worker.send(TrainerCommand::Start);
    worker.snapshot(|state| state.weights_dirty && state.running);
    worker.send(TrainerCommand::Pause);
    worker.log_line("Training paused");
    let paused = worker.snapshot(|_| true);
    assert!(!paused.running);
    assert!(paused.weights_dirty);
    worker.stop();
}

/// GUI-01: a pause pending at a validation boundary skips the optional validation pass.
#[test]
fn a_pending_pause_skips_the_next_validation_boundary() {
    let mut config = tiny_config();
    config.validation_every = 2;
    let worker = Harness::with_config(fixture_loader, None, [], Arc::default(), config);
    worker.wait_for(|event| match event {
        WorkerEvent::Dataset(Ok(_)) => Some(()),
        _ => None,
    });
    worker.send(TrainerCommand::Start);
    let mut iteration = 0;
    let mut saw_validation = false;
    while !(saw_validation && iteration >= 2) {
        match worker
            .events
            .recv_timeout(WAIT)
            .expect("validation progress")
        {
            WorkerEvent::Died(reason) => panic!("the worker died: {reason}"),
            WorkerEvent::Log { level, .. } if level == "VAL" => saw_validation = true,
            WorkerEvent::Metrics(snapshot) => iteration = snapshot.iteration,
            _ => {}
        }
    }
    pause_hooks::arm_validation();
    pause_hooks::wait_until_validation_reached();
    while worker.events.try_recv().is_ok() {}
    worker.send(TrainerCommand::Pause);
    pause_hooks::release_validation();
    loop {
        match worker
            .events
            .recv_timeout(WAIT)
            .expect("the pause acknowledgement")
        {
            WorkerEvent::Died(reason) => panic!("the worker died: {reason}"),
            WorkerEvent::Busy(Some(text)) => {
                assert!(
                    !text.contains("Validating"),
                    "validation started while a pause was pending"
                );
            }
            WorkerEvent::Log { level, message } => {
                assert!(
                    level != "VAL",
                    "validation ran while a pause was pending: {message}"
                );
                if message.contains("Training paused") {
                    break;
                }
            }
            _ => {}
        }
    }
    let paused = worker.snapshot(|_| true);
    assert!(!paused.running);
    assert!(paused.iteration >= 2 && paused.iteration.is_multiple_of(2));
    worker.stop();
}

/// GUI-01: pausing mid-rollout drains the partial rollout; resuming runs exactly one more
/// iteration of `rollout_size` steps without duplicating steps.
#[test]
fn pause_mid_rollout_resumes_without_duplicating_steps() {
    let worker = Harness::start(fixture_loader);
    worker.snapshot(|_| true);
    worker.send(TrainerCommand::Start);
    worker.snapshot(|state| state.running && state.iteration >= 1);
    pause_hooks::arm_rollout();
    pause_hooks::wait_until_rollout_reached();
    while worker.events.try_recv().is_ok() {}
    worker.send(TrainerCommand::Pause);
    pause_hooks::release_rollout();
    worker.log_line("Training paused");
    let paused = worker.snapshot(|_| true);
    assert!(!paused.running);
    worker.send(TrainerCommand::Start);
    let resumed = worker.snapshot(|state| state.iteration > paused.iteration);
    assert_eq!(resumed.iteration, paused.iteration + 1);
    assert_eq!(
        resumed.total_steps,
        paused.total_steps + tiny_config().rollout_size
    );
    worker.send(TrainerCommand::Pause);
    worker.log_line("Training paused");
    worker.stop();
}

/// GUI-03: a replacement runner owns a fresh scope token, and a GUI-style shutdown enqueue
/// flips that live token.
#[test]
fn replacement_runner_carries_a_fresh_scope_token_that_shutdown_flips() {
    let directory = tempfile::tempdir().expect("private fixture directory");
    let original = directory.path().join("original.sqlite");
    let incoming = directory.path().join("incoming.sqlite");
    std::fs::write(&original, b"original").unwrap();
    std::fs::write(&incoming, b"incoming").unwrap();
    let config = tiny_config();
    let signal = WorkerSignal::default();
    let (events, received) = channel();
    let mut worker = commands::open_worker(
        Some(original),
        &events,
        &signal,
        fixture_loader,
        &config,
        None,
    )
    .expect("fixture worker");
    let first = Arc::clone(worker.runner.cancellation_token());
    assert!(!first.load(Ordering::SeqCst));
    let request = RunRequest {
        id: 1,
        generation: Some(worker.run_generation),
    };
    worker.prepare_database(request, incoming, 0);
    let outcome = received
        .try_iter()
        .find_map(|event| match event {
            WorkerEvent::Database {
                request: answered,
                result,
            } if answered == request => Some(result),
            _ => None,
        })
        .expect("replacement reply");
    assert!(
        matches!(outcome, Ok(DatabaseOutcome::Replaced { .. })),
        "{outcome:?}"
    );
    let second = Arc::clone(worker.runner.cancellation_token());
    assert!(!Arc::ptr_eq(&first, &second));
    assert!(!second.load(Ordering::SeqCst));
    let (sender, _queued) = channel::<QueuedCommand>();
    assert!(signal.enqueue(&sender, TrainerCommand::Shutdown, 2));
    assert!(second.load(Ordering::SeqCst));
}
