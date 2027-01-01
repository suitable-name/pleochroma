//! Invoke the generated Slint callbacks against controllable worker channels on a headless window.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::TryRecvError,
};

use slint::platform::{
    Platform, WindowAdapter, set_platform,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};

use super::*;
use crate::{
    trainer_worker::{DatabaseDecision, DatabaseOutcome, QueuedCommand},
    ui_state::{DatasetInfo, DesignInfo, DesignSplit, WorkerEvent},
};

struct TestPlatform;

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

struct Harness {
    gui: Rc<Gui>,
    window: AppWindow,
    commands: Receiver<QueuedCommand>,
    events: Sender<WorkerEvent>,
    _liveness: Sender<()>,
    settings_directory: tempfile::TempDir,
}

impl Harness {
    fn new() -> Self {
        let window = AppWindow::new().expect("headless window");
        let (worker, commands, events, liveness) = WorkerHandle::test_channels();
        let settings_directory = tempfile::tempdir().expect("private settings directory");
        let settings_path = settings_directory.path().join("settings.json");
        let settings = SettingsStore::new(Settings::default(), Some(settings_path));
        let gui = Gui::attach(&window, settings, worker);
        let harness = Self {
            gui,
            window,
            commands,
            events,
            _liveness: liveness,
            settings_directory,
        };
        let c = harness.window.global::<TrainingController>();
        c.set_db_state(1);
        c.set_db_path("original.sqlite".into());
        harness
            .events
            .send(WorkerEvent::Metrics(Box::new(ProgressSnapshot {
                run_generation: 73,
                iteration: 4,
                weights_dirty: true,
                ..ProgressSnapshot::default()
            })))
            .unwrap();
        harness.gui.tick();
        harness
    }

    fn inject_path(&self, path: Option<&Path>) {
        let result = path.map_or(super::DialogResult::Cleared, |path| {
            super::DialogResult::Value(path.to_path_buf())
        });
        self.gui.dialog_result.replace(result);
    }

    fn assert_open_dirty(&self) {
        let c = self.window.global::<TrainingController>();
        assert_eq!(self.gui.phase.get(), ClosePhase::Open);
        assert!(c.get_weights_dirty());
        assert!(!c.get_file_pending());
        assert!(c.get_close_prompt());
    }
}

#[test]
fn slint_callbacks_keep_file_transactions_generation_bound_and_close_recoverable() {
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    close_cancel_and_enqueue_failure();
    close_worker_dies_while_choosing();
    close_acknowledgement_is_correlated_and_disconnect_recovers();
    close_success_and_death_after_acceptance();
    database_callback_cancel_and_stale_acknowledgement();
    control_acknowledgement_keeps_requested_and_running_states_separate();
}

#[test]
fn setup_callbacks_send_one_command_using_the_current_controller() {
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    let harness = Harness::new();
    let c = harness.window.global::<TrainingController>();
    c.set_is_universal_spectrum(true);
    c.set_is_corpus_mode(false);
    c.invoke_toggle_spectrum_mode();
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::ToggleSpectrumMode
    ));
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
    assert_eq!(
        harness.gui.settings.snapshot().universal_spectrum,
        Some(false)
    );

    c.invoke_toggle_corpus_mode();
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::ToggleCorpusMode
    ));
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
    assert_eq!(harness.gui.settings.snapshot().corpus_mode, Some(true));

    harness.gui.designs.replace(vec![
        DesignInfo {
            index: 4,
            title: "First".into(),
            filename: "first.asc".into(),
            split: DesignSplit::Train,
        },
        DesignInfo {
            index: 7,
            title: "Second".into(),
            filename: "second.asc".into(),
            split: DesignSplit::Validation,
        },
    ]);
    c.set_current_db_index(4);
    c.invoke_next_design();
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::SelectDbDesign(7)
    ));
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
}

#[test]
fn slint_checkpoint_callbacks_require_current_worker_approval() {
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    let harness = Harness::new();
    let c = harness.window.global::<TrainingController>();
    let path = harness.settings_directory.path().join("candidate.json");
    let prepare = || {
        harness.inject_path(Some(&path));
        c.invoke_load_weights();
        let TrainerCommand::PrepareWeights {
            request,
            path: selected,
        } = harness.commands.try_recv().unwrap().command
        else {
            panic!("expected PrepareWeights");
        };
        assert_eq!(request.generation, Some(73));
        assert_eq!(selected, path);
        assert!(c.get_file_pending());
        assert_eq!(c.get_checkpoint_selection().as_str(), "candidate.json");
        assert!(!c.get_checkpoint_confirmable());
        request
    };

    let first = prepare();
    c.invoke_resolve_checkpoint(true);
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
    c.invoke_resolve_checkpoint(false);
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::ResolveWeights { request, load: false } if request == first
    ));

    let second = prepare();
    let prepared = |request, result| {
        harness
            .events
            .send(WorkerEvent::WeightsPrepared { request, result })
            .unwrap();
        harness.gui.tick();
    };
    prepared(first, Ok(()));
    assert!(!c.get_checkpoint_confirmable());
    prepared(
        second,
        Err("checkpoint mode is optimizer, expected retarget".into()),
    );
    assert!(!c.get_file_pending() && c.get_weights_dirty());
    assert!(c.get_notice_is_error());
    assert!(c.get_notice().contains("expected retarget"));
    c.invoke_select_model_mode(0);
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::SwitchMode(0)
    ));

    let third = prepare();
    prepared(third, Ok(()));
    assert!(c.get_checkpoint_confirmable());
    c.invoke_resolve_checkpoint(true);
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::ResolveWeights { request, load: true } if request == third
    ));
    assert!(c.get_file_pending());
    assert!(!c.get_checkpoint_confirmable());
    harness
        .events
        .send(WorkerEvent::WeightsLoaded {
            request: third,
            result: Ok(path),
        })
        .unwrap();
    harness.gui.tick();
    assert!(!c.get_file_pending());
    assert!(!c.get_notice_is_error());
}

/// P1-09: selecting the identical canonical library is a pure no-op on the UI side: the
/// request clears without queueing any worker command.
#[test]
fn the_unchanged_database_short_circuit_sends_no_command() {
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    let harness = Harness::new();
    let request = harness.gui.file_request();
    harness.gui.database.set(Some(request));
    harness.gui.set_file_pending(true);
    harness
        .gui
        .request_database(request, PathBuf::from("original.sqlite"), true);
    assert!(harness.gui.database.get().is_none());
    let c = harness.window.global::<TrainingController>();
    assert!(!c.get_file_pending());
    assert!(!c.get_database_prompt());
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
}

/// P1-09 (subtask bd4e5315dca25e64): a worker death during a database prompt clears the
/// pending request and the prompt, and a late database choice sends nothing.
#[test]
fn worker_death_during_a_database_prompt_clears_the_request() {
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    let harness = Harness::new();
    let request = harness.gui.file_request();
    harness.gui.database.set(Some(request));
    harness.gui.set_file_pending(true);
    harness
        .events
        .send(WorkerEvent::Database {
            request,
            result: Ok(DatabaseOutcome::NeedsDecision),
        })
        .unwrap();
    harness.gui.tick();
    let c = harness.window.global::<TrainingController>();
    assert!(c.get_database_prompt());
    harness
        .events
        .send(WorkerEvent::Died("fault while choosing a library".into()))
        .unwrap();
    harness.gui.tick();
    assert!(harness.gui.database.get().is_none());
    assert!(!c.get_database_prompt());
    assert!(!c.get_file_pending());
    assert!(!c.get_worker_alive());
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
    harness.gui.request_database(
        request,
        harness.settings_directory.path().join("late.sqlite"),
        false,
    );
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
}

/// P1-09: a failed replacement names the cause and the retry action in the notice.
#[test]
fn a_failed_database_replacement_offers_a_retry_in_the_notice() {
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    let harness = Harness::new();
    let request = harness.gui.file_request();
    harness.gui.database.set(Some(request));
    harness.gui.set_file_pending(true);
    harness
        .events
        .send(WorkerEvent::Database {
            request,
            result: Err("disk full".into()),
        })
        .unwrap();
    harness.gui.tick();
    let c = harness.window.global::<TrainingController>();
    assert!(harness.gui.database.get().is_none());
    assert!(!c.get_file_pending());
    assert!(c.get_notice_is_error());
    assert_eq!(
        c.get_notice().as_str(),
        "Could not replace the library: disk full. Choose the library again to retry."
    );
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
}

/// GUI-01: pause waits for a loaded data set like start and step instead of queueing a
/// command the worker refuses.
#[test]
fn pause_requires_a_loaded_data_set_like_start_and_step() {
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    let harness = Harness::new();
    let c = harness.window.global::<TrainingController>();
    c.set_db_state(2);
    c.invoke_pause_training();
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
    assert!(c.get_notice_is_error());
    assert!(c.get_notice().contains("No data set is loaded"));
    c.set_db_state(1);
    c.invoke_pause_training();
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::Pause
    ));
    assert!(harness.gui.run_pending.get().is_some());
}

/// P1-06 (subtask d235911e66e1d855): an imported run's label states the holdout limitation of
/// its lineage.
#[test]
fn import_label_carries_the_holdout_limitation() {
    use crate::stats::HoldoutLineage;
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    let harness = Harness::new();
    let c = harness.window.global::<TrainingController>();
    let mut exposed = charts::test_run(Vec::new());
    exposed.holdout_lineage = HoldoutLineage::Exposed;
    harness
        .gui
        .finish_import(Path::new("run.json"), Ok(Arc::new(exposed)));
    let label = c.get_import_label();
    assert!(
        label.as_str().starts_with("Imported Run: run.json"),
        "{label}"
    );
    assert!(
        label.contains("Earlier training exposed these weights to a held-out family."),
        "{label}"
    );
    assert!(c.get_viewing_import());

    let unverified = charts::test_run(Vec::new());
    assert_eq!(unverified.holdout_lineage, HoldoutLineage::Unverified);
    harness
        .gui
        .finish_import(Path::new("run.json"), Ok(Arc::new(unverified)));
    let label = c.get_import_label();
    assert!(
        label.contains("Earlier exposure of these weights to held-out families is unverified."),
        "{label}"
    );
}

fn close_cancel_and_enqueue_failure() {
    let Harness {
        gui,
        window,
        commands,
        settings_directory,
        events: _events,
        _liveness,
    } = Harness::new();
    let c = window.global::<TrainingController>();
    c.set_close_prompt(true);
    gui.dialog_result.replace(super::DialogResult::Cleared);
    c.invoke_close_save();
    assert_eq!(gui.phase.get(), ClosePhase::Open);
    assert!(c.get_weights_dirty() && c.get_close_prompt());
    assert!(matches!(commands.try_recv(), Err(TryRecvError::Empty)));

    drop(commands);
    gui.dialog_result.replace(super::DialogResult::Value(
        settings_directory.path().join("weights.json"),
    ));
    c.invoke_close_save();
    assert_eq!(gui.phase.get(), ClosePhase::Open);
    assert!(c.get_close_prompt() && c.get_weights_dirty());
    assert!(c.get_notice_is_error());
    assert!(!c.get_file_pending());
    c.invoke_close_discard();
    assert_eq!(gui.phase.get(), ClosePhase::Stopping);
}

fn close_worker_dies_while_choosing() {
    let harness = Harness::new();
    let request = harness.gui.file_request();
    harness.gui.phase.set(ClosePhase::ChoosingFile(request));
    harness.gui.set_file_pending(true);
    harness
        .events
        .send(WorkerEvent::Died("fault while choosing a path".into()))
        .unwrap();
    harness.gui.tick();
    harness.assert_open_dirty();
    harness.gui.finish_close_dialog(
        request,
        Some(harness.settings_directory.path().join("late.json")),
    );
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
    assert!(
        !harness
            .window
            .global::<TrainingController>()
            .get_worker_alive()
    );
}

fn close_acknowledgement_is_correlated_and_disconnect_recovers() {
    let harness = Harness::new();
    let path = harness.settings_directory.path().join("weights.json");
    harness.inject_path(Some(&path));
    let c = harness.window.global::<TrainingController>();
    c.invoke_close_save();
    let queued = harness.commands.try_recv().expect("one close-save command");
    let TrainerCommand::SaveAndClose {
        request,
        path: target,
    } = queued.command
    else {
        panic!("expected correlated SaveAndClose");
    };
    assert_eq!(target, path);
    assert_eq!(request.generation, Some(73));
    assert_eq!(harness.gui.phase.get(), ClosePhase::SavingFirst(request));
    c.invoke_close_save();
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));

    harness
        .events
        .send(WorkerEvent::CloseSaved {
            request: RunRequest {
                id: request.id + 1,
                ..request
            },
            result: Ok("wrong.json".into()),
        })
        .unwrap();
    harness.gui.tick();
    assert_eq!(harness.gui.phase.get(), ClosePhase::SavingFirst(request));
    harness
        .events
        .send(WorkerEvent::CloseSaved {
            request,
            result: Err("disk write failed".into()),
        })
        .unwrap();
    harness.gui.tick();
    harness.assert_open_dirty();

    harness.inject_path(Some(&path));
    c.invoke_close_save();
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::SaveAndClose { .. }
    ));
    let Harness {
        gui,
        window,
        commands,
        events,
        ..
    } = harness;
    drop(events);
    gui.tick();
    let c = window.global::<TrainingController>();
    assert_eq!(gui.phase.get(), ClosePhase::Open);
    assert!(c.get_close_prompt() && c.get_weights_dirty());
    assert!(!c.get_worker_alive() && !c.get_file_pending());
    c.invoke_close_discard();
    assert!(matches!(
        commands.try_recv().unwrap().command,
        TrainerCommand::Shutdown
    ));
}

fn close_success_and_death_after_acceptance() {
    for completed in [false, true] {
        let harness = Harness::new();
        let path = harness.settings_directory.path().join("requested.json");
        harness.inject_path(Some(&path));
        let c = harness.window.global::<TrainingController>();
        c.invoke_close_save();
        let TrainerCommand::SaveAndClose { request, .. } =
            harness.commands.try_recv().unwrap().command
        else {
            panic!("expected close-save");
        };
        let event = if completed {
            WorkerEvent::CloseSaved {
                request,
                result: Ok(path.to_string_lossy().into_owned()),
            }
        } else {
            WorkerEvent::Died("fault after accepting the close save".into())
        };
        harness.events.send(event).unwrap();
        harness.gui.tick();
        if completed {
            assert_eq!(harness.gui.phase.get(), ClosePhase::Stopping);
            assert!(matches!(
                harness.commands.try_recv().unwrap().command,
                TrainerCommand::Shutdown
            ));
        } else {
            harness.assert_open_dirty();
            assert!(matches!(
                harness.commands.try_recv(),
                Err(TryRecvError::Empty)
            ));
        }
    }
}

fn database_callback_cancel_and_stale_acknowledgement() {
    let harness = Harness::new();
    let request = harness.gui.file_request();
    harness.gui.database.set(Some(request));
    harness.gui.set_file_pending(true);
    harness
        .events
        .send(WorkerEvent::Database {
            request,
            result: Ok(DatabaseOutcome::NeedsDecision),
        })
        .unwrap();
    harness.gui.tick();
    let c = harness.window.global::<TrainingController>();
    assert!(c.get_database_prompt());
    harness.inject_path(None);
    c.invoke_database_save();
    assert!(c.get_database_prompt());
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
    c.invoke_database_cancel();
    assert!(matches!(harness.commands.try_recv().unwrap().command,
        TrainerCommand::ResolveDatabase { request: current, decision: DatabaseDecision::Cancel }
            if current == request));
    harness
        .events
        .send(WorkerEvent::Database {
            request,
            result: Ok(DatabaseOutcome::Cancelled),
        })
        .unwrap();
    harness.gui.tick();
    let replacement = |request| WorkerEvent::Database {
        request,
        result: Ok(DatabaseOutcome::Replaced {
            info: DatasetInfo {
                db_path: "replacement.sqlite".into(),
                designs: Vec::new(),
                train: 1,
                val: 0,
                test: 0,
            },
            snapshot: Box::new(ProgressSnapshot {
                run_generation: 74,
                ..ProgressSnapshot::default()
            }),
            selected: None,
            device: "CPU".into(),
        }),
    };
    harness.events.send(replacement(request)).unwrap();
    harness.gui.tick();
    assert_eq!(c.get_db_path().as_str(), "original.sqlite");
    assert!(c.get_weights_dirty());
    assert!(
        !harness
            .settings_directory
            .path()
            .join("settings.json")
            .exists()
    );

    let request = harness.gui.file_request();
    harness.gui.database.set(Some(request));
    harness
        .gui
        .settings
        .replace_database("replacement.sqlite")
        .unwrap();
    harness.events.send(replacement(request)).unwrap();
    harness.gui.tick();
    assert_eq!(c.get_db_path().as_str(), "replacement.sqlite");
    assert!(!c.get_weights_dirty());
    let saved =
        std::fs::read_to_string(harness.settings_directory.path().join("settings.json")).unwrap();
    assert!(saved.contains("replacement.sqlite"));
}

fn control_acknowledgement_keeps_requested_and_running_states_separate() {
    let harness = Harness::new();
    let c = harness.window.global::<TrainingController>();
    c.invoke_start_training();
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::Start
    ));
    let first = harness.gui.run_pending.get().unwrap();
    assert!(c.get_run_pending());
    assert!(!c.get_is_training());
    c.invoke_pause_training();
    assert!(matches!(
        harness.commands.try_recv().unwrap().command,
        TrainerCommand::Pause
    ));
    let latest = harness.gui.run_pending.get().unwrap();
    assert_ne!(first, latest);
    harness
        .events
        .send(WorkerEvent::RunControlAcknowledged(first))
        .unwrap();
    harness.gui.tick();
    assert!(c.get_run_pending());
    harness
        .events
        .send(WorkerEvent::RunControlAcknowledged(latest))
        .unwrap();
    harness.gui.tick();
    assert!(!c.get_run_pending());
    assert!(!c.get_is_training());
}

struct ChartTestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for ChartTestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

struct ChartRenderer {
    adapter: Rc<MinimalSoftwareWindow>,
    pixels: Vec<slint::Rgb8Pixel>,
    draws: usize,
}

impl ChartRenderer {
    fn new() -> Self {
        let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        set_platform(Box::new(ChartTestPlatform(adapter.clone())))
            .expect("headless Slint platform");
        Self {
            adapter,
            pixels: Vec::new(),
            draws: 0,
        }
    }

    fn settle(&mut self, gui: &Gui) {
        for _ in 0..4 {
            slint::platform::update_timers_and_animations();
            gui.tick();
            self.draw();
        }
    }

    fn draw(&mut self) {
        let size = self.adapter.size();
        let stride = usize::try_from(size.width).unwrap();
        self.pixels.resize(
            stride * usize::try_from(size.height).unwrap(),
            slint::Rgb8Pixel::default(),
        );
        if self.adapter.draw_if_needed(|renderer| {
            renderer.render(&mut self.pixels, stride);
        }) {
            self.draws += 1;
        }
    }
}

fn feed_live_points(harness: &Harness) {
    use crate::stats::observations::LossAvailability;

    for iteration in 1..=96 {
        let mut point = charts::test_point(iteration);
        point.mean_step_reward = iteration as f32 * -0.5;
        harness
            .events
            .send(WorkerEvent::Point(Box::new(point)))
            .unwrap();
        harness
            .events
            .send(WorkerEvent::Update {
                rollout: iteration,
                loss: LossAvailability::Measured(0.0),
            })
            .unwrap();
        harness.gui.tick();
    }
}

#[test]
fn imported_paths_stay_idle_under_live_events_and_follow_the_rendered_viewport() {
    let mut renderer = ChartRenderer::new();
    let harness = Harness::new();
    harness.window.show().expect("show software window");
    harness
        .window
        .window()
        .set_size(LogicalSize::new(1440.0, 900.0));
    renderer.settle(&harness.gui);
    let count = 18_001;
    let tail = 1.234_567_9_f32;
    let mut points = Vec::with_capacity(count);
    for iteration in 1..=count {
        let mut point = charts::test_point(iteration);
        let x = iteration % 59;
        point.mean_step_reward = if iteration == count {
            tail
        } else {
            x as f32 / 59.0
        };
        point.train_cosine = (iteration % 13 != 0).then_some(x as f32 / 59.0);
        points.push(point);
    }
    let raw = Arc::new(charts::test_run(points));
    harness
        .gui
        .finish_import(Path::new("long.json"), Ok(raw.clone()));
    renderer.settle(&harness.gui);
    let c = harness.window.global::<TrainingController>();
    let original = c.get_reward_chart();
    assert!(original.has_data);
    assert_eq!(original.x_last.as_str(), count.to_string());
    assert_eq!(
        harness.gui.charts.borrow().import_renders,
        1,
        "compute only the visible reward chart"
    );
    assert_eq!(
        c.invoke_chart_tooltip(0, 1.0).as_str(),
        format!("Iteration {count} · {tail}")
    );
    let draws = renderer.draws;
    let original_path = original.commands.as_str().as_ptr();
    feed_live_points(&harness);
    renderer.settle(&harness.gui);
    assert_eq!(
        renderer.draws, draws,
        "unchanged import caused no frame redraws"
    );
    assert_eq!(harness.gui.charts.borrow().import_renders, 1);
    assert_eq!(
        c.get_reward_chart().commands.as_str().as_ptr(),
        original_path
    );
    {
        let charts = harness.gui.charts.borrow();
        let retained = charts.imported_run().expect("retained import");
        assert!(Arc::ptr_eq(retained, &raw));
        assert_eq!(Arc::strong_count(&raw), 2);
        assert_eq!(
            retained.metrics_history.as_ptr(),
            raw.metrics_history.as_ptr()
        );
    }
    check_rendered_chart_views(&harness, &mut renderer, count);
    c.invoke_return_to_live();
    renderer.settle(&harness.gui);
    assert_eq!(c.get_reward_chart().x_last.as_str(), "96");
    assert_eq!(c.get_reward_chart().latest.as_str(), "-48.00");
    assert!(harness.gui.charts.borrow().imported_run().is_none());
    assert_eq!(Arc::strong_count(&raw), 1);
}

fn check_rendered_chart_views(harness: &Harness, renderer: &mut ChartRenderer, count: usize) {
    let c = harness.window.global::<TrainingController>();
    c.set_chart_recent(true);
    renderer.settle(&harness.gui);
    let zoomed = c.get_reward_chart();
    assert_eq!(zoomed.x_first.as_str(), (count - 199).to_string());
    assert_eq!(harness.gui.charts.borrow().import_renders, 2);

    let width_before = harness.gui.chart_sizes.get()[0].width;
    harness
        .window
        .window()
        .set_size(LogicalSize::new(1700.0, 980.0));
    renderer.settle(&harness.gui);
    assert!(harness.gui.chart_sizes.get()[0].width > width_before);
    assert_eq!(harness.gui.charts.borrow().import_renders, 3);

    harness
        .window
        .window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1.25 });
    harness
        .window
        .window()
        .set_size(LogicalSize::new(1700.0, 980.0));
    renderer.settle(&harness.gui);
    assert_eq!(harness.gui.charts.borrow().import_renders, 4);

    let draws = renderer.draws;
    let before = c.get_reward_chart().commands;
    let magenta = slint::Rgb8Pixel::new(255, 0, 255);
    assert!(!renderer.pixels.contains(&magenta));
    harness
        .window
        .set_reward_chart_line(slint::Color::from_rgb_u8(255, 0, 255));
    renderer.settle(&harness.gui);
    assert!(renderer.draws > draws);
    let stride = usize::try_from(renderer.adapter.size().width).unwrap();
    let mut ink = renderer
        .pixels
        .iter()
        .enumerate()
        .filter_map(|(index, pixel)| (*pixel == magenta).then_some(index % stride));
    let first = ink
        .next()
        .expect("the themed plot has opaque stroke pixels");
    let (left, right) = ink.fold((first, first), |(left, right), x| {
        (left.min(x), right.max(x))
    });
    assert!(
        right - left > 120,
        "the rendered stroke spans the plot, beyond the latest-value label"
    );
    assert_eq!(c.get_reward_chart().commands, before);
    assert_eq!(harness.gui.charts.borrow().import_renders, 4);

    harness.window.set_chart_tab(2);
    c.set_chart_recent(false);
    renderer.settle(&harness.gui);
    assert_eq!(harness.gui.charts.borrow().import_renders, 4);
    harness.window.set_chart_tab(1);
    renderer.settle(&harness.gui);
    assert_eq!(harness.gui.charts.borrow().import_renders, 10);
    assert!(c.get_charts().row_data(1).expect("cosine row").has_data);
    assert_eq!(
        c.get_reward_chart().commands,
        before,
        "hidden reward still holds its prior geometry"
    );
    harness.window.set_chart_tab(0);
    renderer.settle(&harness.gui);
    assert_eq!(harness.gui.charts.borrow().import_renders, 11);
    assert_eq!(c.get_reward_chart().x_first.as_str(), "1");
}

#[test]
fn imported_export_keeps_source_precision_across_view_switch_and_reports_io_failure() {
    set_platform(Box::new(TestPlatform)).expect("headless Slint platform");
    let harness = Harness::new();
    let c = harness.window.global::<TrainingController>();
    let mut point = charts::test_point(400);
    point.mean_step_reward = 0.123_456_79;
    let expected = point.mean_step_reward.to_bits();
    let mut run = charts::test_run(vec![point]);
    run.best_score = Some(-12.25);
    run.val_score = Some(124.5);
    let raw = Arc::new(run);
    let source = Path::new("imported.json");
    harness.gui.finish_import(source, Ok(raw.clone()));
    assert_eq!(c.get_best_score(), -12.25);
    assert_eq!(c.get_val_score(), 124.5);
    let output = harness.settings_directory.path().join("exported.json");
    harness.inject_path(Some(&output));
    c.invoke_export_run();
    assert!(c.get_exporting_import());
    c.invoke_return_to_live();
    finish_export(&harness);
    let exported =
        TrainingRunStats::load_from_file(output.to_str().unwrap()).expect("exported run");
    assert_eq!(exported.metrics_history.len(), 1);
    assert_eq!(
        exported.metrics_history[0].mean_step_reward.to_bits(),
        expected
    );
    assert_eq!(exported.metrics_history[0].iteration, 400);
    assert_eq!(exported.best_score, Some(-12.25));
    assert_eq!(exported.val_score, Some(124.5));
    assert!(matches!(
        harness.commands.try_recv(),
        Err(TryRecvError::Empty)
    ));

    harness.gui.finish_import(source, Ok(raw));
    harness.inject_path(Some(
        &harness
            .settings_directory
            .path()
            .join("missing/failed.json"),
    ));
    c.invoke_export_run();
    finish_export(&harness);
    assert!(c.get_notice_is_error());
    assert!(c.get_notice().as_str().starts_with("Export failed:"));
}

fn finish_export(harness: &Harness) {
    let c = harness.window.global::<TrainingController>();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while c.get_exporting_import() && std::time::Instant::now() < deadline {
        harness.gui.tick();
        std::thread::yield_now();
    }
    assert!(!c.get_exporting_import(), "the export result was reaped");
}
