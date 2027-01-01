//! CLI run lifecycle and durable save boundaries.
//!
//! Recovery continues the original total iteration count. A checkpoint records whether its
//! validation or final evaluation is still pending, so restarting cannot skip that work.
//!
//! A first SIGINT or SIGTERM (Ctrl-C) stops the run at the next iteration boundary: the
//! iteration in progress finishes, its state is committed through the ordinary save path and
//! the CLI exits with [`STOPPED_EXIT_STATUS`]. The rollout is deliberately not cancelled: a
//! cancelled rollout keeps the episode progress and replay labels it collected and refreshes
//! the rollout weights early, so a run resumed from it would depend on when the signal arrived
//! instead of on the iteration index alone. A validation or test evaluation due at that
//! boundary stays pending and runs first on `--resume`. A second signal exits at once; the
//! last committed recovery stays valid.

use std::{
    error::Error,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    cli_args::{CliArgs, build_config},
    cli_console::Console,
    cli_entry::{
        best_record, evaluate_test_split, evaluation_snapshot, load_split,
        periodic_checkpoint_path, print_eval_groups, save_eval_artifact, training_checkpoint_name,
        validation_checkpoint_path, warning_lines, with_heartbeat,
    },
    cli_live_progress::{LiveProgressObserver, ProgressStatusGuard},
    cli_report::{completed_metrics, print_banner, print_progress, print_summary},
    cli_resume::{OutputPlan, RecoverySession, ResumePhase, Role},
    cli_run_reporting::{self, RunRecords},
    runner::{self, TrainingRunner},
    stats::rfc3339_utc_now,
};

/// Exit status of a run a signal stopped (128 + SIGINT, as shells report an interrupt), both
/// after the clean stop and on the second signal.
pub const STOPPED_EXIT_STATUS: u8 = 130;

/// How often the stop notice thread looks at the request flag.
const STOP_POLL: Duration = Duration::from_millis(200);

const STOP_NOTICE: &str = "Stop requested: the iteration in progress finishes and is committed, then the run stops (continue with --resume). Press Ctrl-C again to exit at once from the last committed recovery.";

/// How a run ended without an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    Completed,
    /// A signal stopped it at a committed boundary; `--resume` continues it.
    Stopped,
}

/// The first SIGINT/SIGTERM requests a stop at the next committed boundary; the second exits
/// at once with [`STOPPED_EXIT_STATUS`].
pub struct StopRequest {
    requested: Arc<AtomicBool>,
    notice: Option<(mpsc::Sender<()>, thread::JoinHandle<()>)>,
}

impl StopRequest {
    fn install(console: &Console) -> Self {
        let requested = Arc::new(AtomicBool::new(false));
        for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
            // Registered first, so it acts only once the flag below is already set, that is on
            // the second signal.
            let installed = signal_hook::flag::register_conditional_shutdown(
                signal,
                i32::from(STOPPED_EXIT_STATUS),
                Arc::clone(&requested),
            )
            .and_then(|shutdown| {
                signal_hook::flag::register(signal, Arc::clone(&requested)).inspect_err(|_| {
                    // Without the flag the conditional exit would swallow every signal.
                    let _ = signal_hook::low_level::unregister(shutdown);
                })
            });
            if let Err(error) = installed {
                console.warning(&format!(
                    "warning: no clean stop on signal {signal} ({error}); it ends the run at once, which resumes from the last committed recovery"
                ));
            }
        }
        let notice = Self::start_notice(&requested, console);
        Self { requested, notice }
    }

    /// Announces the request as soon as it arrives, also during a long rollout or validation.
    fn start_notice(
        requested: &Arc<AtomicBool>,
        console: &Console,
    ) -> Option<(mpsc::Sender<()>, thread::JoinHandle<()>)> {
        let (stop, stopped) = mpsc::channel();
        let requested = Arc::clone(requested);
        let console = console.clone();
        thread::Builder::new()
            .name("trainer-stop-notice".into())
            .spawn(move || {
                while stopped.recv_timeout(STOP_POLL) == Err(mpsc::RecvTimeoutError::Timeout) {
                    if requested.load(Ordering::SeqCst) {
                        console.warning(STOP_NOTICE);
                        return;
                    }
                }
            })
            .ok()
            .map(|handle| (stop, handle))
    }

    pub(super) fn is_requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }

    /// A request driven by a test-owned flag, without installing signal handlers.
    #[cfg(test)]
    pub(super) const fn stop_request_for_test(requested: Arc<AtomicBool>) -> Self {
        Self {
            requested,
            notice: None,
        }
    }
}

impl Drop for StopRequest {
    fn drop(&mut self) {
        if let Some((stop, handle)) = self.notice.take() {
            let _ = stop.send(());
            let _ = handle.join();
        }
    }
}

pub fn run(args: &CliArgs, recovery: &mut RecoverySession) -> Result<RunOutcome, Box<dyn Error>> {
    let segment_started = Instant::now();
    if recovery.phase() == ResumePhase::Complete {
        println!("This run is already complete; no training or evaluation was repeated.");
        return Ok(RunOutcome::Completed);
    }
    for note in args.ignored_flag_notes() {
        eprintln!("note: {note}");
    }
    let split = with_heartbeat("dataset loading and feature preparation (CPU)", || {
        recovery.verify_inputs()?;
        load_split(args, recovery.database_path(), recovery.output_plan())
    })?;
    let counts = (split.train.len(), split.val.len(), split.test.len());
    let max_tiers = split.max_tiers;
    let mut runner = with_heartbeat("trainer initialization", || {
        if recovery.is_resumed() {
            TrainingRunner::new_for_recovery(build_config(args), split)
        } else {
            TrainingRunner::new(build_config(args), split)
        }
    })?;
    let console = Console::new();
    println!("Training backend: {}", runner.device_label());
    println!("Recovery target: {}", recovery.prefix().display());
    let (progress_observer, mut progress_status) =
        start_progress(&runner, args, &console, recovery.output_plan())?;
    let mut records = recovery.take_records();
    records.start_clock(segment_started);
    let result = execute_training(
        &mut runner,
        args,
        &mut records,
        recovery,
        &console,
        counts,
        max_tiers,
    );
    match &result {
        Ok(RunOutcome::Completed) => progress_status.complete(),
        Ok(RunOutcome::Stopped) => progress_status.stopped(),
        Err(_) => {}
    }
    drop(progress_status);
    let result = verify_terminal_progress(result, progress_observer.finish());
    match &result {
        Ok(RunOutcome::Completed) => {
            let elapsed_wall_secs = records.elapsed_wall_secs();
            console.message("Import the telemetry in the GUI with 'Import Run'.");
            print_summary(
                &runner,
                args,
                elapsed_wall_secs,
                records.skips.total,
                &records.history,
            );
        }
        Ok(RunOutcome::Stopped) => report_stop(&runner, args, recovery, &console),
        Err(_) => runner.progress().finish("failed"),
    }
    result
}

fn verify_terminal_progress(
    result: Result<RunOutcome, Box<dyn Error>>,
    progress: std::io::Result<()>,
) -> Result<RunOutcome, Box<dyn Error>> {
    match (result, progress) {
        (result, Ok(())) => result,
        (Err(error), Err(progress)) => Err(format!("{error}; additionally, {progress}").into()),
        (Ok(RunOutcome::Stopped), Err(error)) => Err(format!("stop was committed; {error}").into()),
        (Ok(RunOutcome::Completed), Err(error)) => Err(error.into()),
    }
}

fn execute_training(
    runner: &mut TrainingRunner,
    args: &CliArgs,
    records: &mut RunRecords,
    recovery: &mut RecoverySession,
    console: &Console,
    counts: (usize, usize, usize),
    max_tiers: usize,
) -> Result<RunOutcome, Box<dyn Error>> {
    let progress = runner.progress();
    restore_or_warm_start(runner, args, recovery, console)?;
    for line in warning_lines(runner, &mut records.skips) {
        console.warning(&format!("warning: {line}"));
    }
    console.message_block(|| print_banner(runner, args, counts, max_tiers));
    if !recovery.is_resumed() {
        progress.phase("save initial recovery checkpoint", 0);
        recovery.save(runner, args, records, ResumePhase::Training)?;
    }
    let stop = StopRequest::install(console);
    progress.begin(runner.stats().iteration, 0);
    progress.phase("starting training", 0);
    if recovery.phase() == ResumePhase::ValidationPending {
        console.message("Completing saved pending validation before the next rollout.");
        cli_run_reporting::complete_validation(runner, args, records, recovery, console)?;
    }
    match train_remaining(runner, args, records, recovery, console, &stop)? {
        RunOutcome::Completed => finish_run(runner, args, records, recovery, console, &stop),
        RunOutcome::Stopped => Ok(RunOutcome::Stopped),
    }
}

/// Restores the full state of a resumed run, or the weights a new run warm-starts from.
fn restore_or_warm_start(
    runner: &mut TrainingRunner,
    args: &CliArgs,
    recovery: &RecoverySession,
    console: &Console,
) -> Result<(), Box<dyn Error>> {
    if recovery.is_resumed() {
        console.message(&format!(
            "Restoring saved episodes and optimizer state; pending phase: {:?}",
            recovery.phase()
        ));
        // Without --relabel a changed environment backend refuses the restore.
        runner.set_allow_environment_relabel(args.relabel);
        recovery.restore_runner(runner)?;
        console.message(&format!(
            "Restored full training state at iteration {}/{}",
            runner.stats().iteration,
            args.iterations
        ));
    } else if let Some(path) = &args.warm_start {
        runner.warm_start_checkpoint(Path::new(path))?;
        console.message(&format!(
            "Warm-started weights from {path}; this is a new run with fresh training state."
        ));
    }
    if let Some(reason) = runner.holdout_exclusion_reason() {
        console.warning(reason);
    }
    Ok(())
}

fn report_stop(
    runner: &TrainingRunner,
    args: &CliArgs,
    recovery: &RecoverySession,
    console: &Console,
) {
    let pending = match recovery.phase() {
        ResumePhase::ValidationPending => "; its pending validation runs first",
        ResumePhase::FinalEvaluationPending => "; its pending test evaluation runs first",
        ResumePhase::Training | ResumePhase::Complete => "",
    };
    console.message(&format!(
        "\nStopped by signal at iteration {}/{}; recovery committed. Continue with --resume {}{pending}.",
        runner.stats().iteration,
        args.iterations,
        recovery.prefix().display()
    ));
}

fn start_progress(
    runner: &TrainingRunner,
    args: &CliArgs,
    console: &Console,
    outputs: &std::sync::Arc<OutputPlan>,
) -> std::io::Result<(LiveProgressObserver, ProgressStatusGuard)> {
    let progress = runner.progress();
    progress.begin(runner.stats().iteration, 0);
    progress.phase("preparing training state", 0);
    let path = live_progress_path(args);
    console.message(&format!("Live progress: {}", path.display()));
    let observer = LiveProgressObserver::start(
        progress.clone(),
        path,
        console.clone(),
        args.iterations,
        std::sync::Arc::clone(outputs),
    )?;
    Ok((observer, ProgressStatusGuard::new(progress)))
}

fn train_remaining(
    runner: &mut TrainingRunner,
    args: &CliArgs,
    records: &mut RunRecords,
    recovery: &mut RecoverySession,
    console: &Console,
    stop: &StopRequest,
) -> Result<RunOutcome, Box<dyn Error>> {
    // The restored, the initial and every saved state are committed; a stop then saves nothing.
    let mut committed = true;
    loop {
        // Before the end check: a stop during the last iteration keeps its validation pending.
        if stop.is_requested() {
            if !committed {
                save_progress(
                    runner,
                    args,
                    records,
                    recovery,
                    ResumePhase::Training,
                    console,
                )?;
            }
            return Ok(RunOutcome::Stopped);
        }
        if runner.stats().iteration >= args.iterations {
            return Ok(RunOutcome::Completed);
        }
        let iteration_start = Instant::now();
        // Never cancelled, see the module docs; a stop waits for the iteration boundary.
        let report = runner
            .iterate(&mut || true)?
            .ok_or("the rollout ended early")?;
        let iter = runner.stats().iteration;
        records.training_seconds += iteration_start.elapsed().as_secs_f32();
        for line in warning_lines(runner, &mut records.skips) {
            console.warning(&format!("warning: {line}"));
            records
                .logs
                .push((rfc3339_utc_now(), "WARN".to_owned(), line));
        }
        if let Some(best) = &report.new_best_improvement {
            records.logs.push(best_record(iter, best));
        }
        let point = runner.metric_point(0.0);
        print_progress(console, runner, &point, iter, args.iterations);
        records.history.push(point);
        committed = cli_run_reporting::after_iteration(
            runner, args, records, recovery, iter, console, stop,
        )?;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FinalStage {
    Drain,
    Weights,
    PendingTest,
    Test,
    Telemetry,
    Commit,
}

fn finalize<E>(
    test: bool,
    stopped: impl Fn() -> bool,
    mut work: impl FnMut(FinalStage) -> Result<(), E>,
) -> Result<RunOutcome, E> {
    let stages = [
        FinalStage::Drain,
        FinalStage::Weights,
        FinalStage::PendingTest,
        FinalStage::Test,
        FinalStage::Telemetry,
        FinalStage::Commit,
    ];
    for stage in stages {
        if stopped() {
            return Ok(RunOutcome::Stopped);
        }
        if test || !matches!(stage, FinalStage::PendingTest | FinalStage::Test) {
            work(stage)?;
        }
    }
    Ok(RunOutcome::Completed)
}

fn finish_run(
    runner: &mut TrainingRunner,
    args: &CliArgs,
    records: &mut RunRecords,
    recovery: &mut RecoverySession,
    console: &Console,
    stop: &StopRequest,
) -> Result<RunOutcome, Box<dyn Error>> {
    finalize(
        args.eval_test,
        || stop.is_requested(),
        |stage| match stage {
            FinalStage::Drain => {
                runner.drain_update()?;
                record_final_update(runner, records, console);
                Ok(())
            }
            FinalStage::Weights => save_final_weights(runner, args, recovery, console),
            FinalStage::PendingTest => {
                recovery.save(runner, args, records, ResumePhase::FinalEvaluationPending)
            }
            FinalStage::Test => save_final_test(runner, args, records, recovery, console),
            FinalStage::Telemetry => {
                runner.progress().phase("save final telemetry", 0);
                save_telemetry(runner, args, records, recovery.output_plan())?;
                console.message(&format!("Telemetry written to {}", args.stats_path));
                Ok(())
            }
            FinalStage::Commit => recovery.save(runner, args, records, ResumePhase::Complete),
        },
    )
}

fn save_final_weights(
    runner: &mut TrainingRunner,
    args: &CliArgs,
    recovery: &RecoverySession,
    console: &Console,
) -> Result<(), Box<dyn Error>> {
    let start = crate::stats::observations::Phase::Save.start();
    runner.progress().phase("save final weights", 0);
    let path = args
        .weights_path
        .clone()
        .unwrap_or_else(|| training_checkpoint_name(args, runner.stats().iteration));
    let result = recovery
        .output_plan()
        .save_checkpoint(Role::Weights, Path::new(&path), runner);
    runner.observe_external(crate::stats::observations::Phase::Save, start);
    result?;
    console.message(&format!("Checkpoint written to {path}"));
    Ok(())
}

fn save_final_test(
    runner: &mut TrainingRunner,
    args: &CliArgs,
    records: &mut RunRecords,
    recovery: &RecoverySession,
    console: &Console,
) -> Result<(), Box<dyn Error>> {
    runner.progress().phase("final test evaluation", 0);
    let started = crate::stats::observations::Phase::Validation.start();
    let result = evaluate_test_split(runner, args, console);
    runner.observe_external(crate::stats::observations::Phase::Validation, started);
    let report = result?;
    print_eval_groups(&report, console);
    runner.progress().phase("save final test report", 0);
    record_final_test(
        runner.stats().iteration,
        &report,
        args,
        records,
        recovery.output_plan(),
    )
}

/// Retains the final test evaluation evidence, then certifies the complete cohort: an
/// incomplete cohort fails only after the available evidence was saved.
fn record_final_test(
    iteration: usize,
    report: &runner::EvalReport,
    args: &CliArgs,
    records: &mut RunRecords,
    outputs: &OutputPlan,
) -> Result<(), Box<dyn Error>> {
    let complete = report.failed == 0 && report.designs > 0 && report.mean_deployed_score.is_some();
    records
        .evaluations
        .push(evaluation_snapshot(iteration, "test", report));
    save_eval_artifact(args, &records.evaluations, outputs)?;
    if complete {
        Ok(())
    } else {
        Err(format!(
            "final test did not certify the complete cohort: {}",
            report
                .first_failure
                .as_deref()
                .unwrap_or("no complete deployment score")
        )
        .into())
    }
}

/// Every iteration's point shows the update installed during that iteration (an imitation
/// update trains during the next rollout). The final synchronization installs one more update,
/// which no later point can show; it is logged once (an `UPDATE` record) instead of replacing
/// the last point's figures, so every update appears exactly once in the telemetry.
fn record_final_update(runner: &TrainingRunner, records: &mut RunRecords, console: &Console) {
    let point = runner.metric_point(0.0);
    let reported = records
        .history
        .last()
        .and_then(|last| last.update_of_iteration);
    let Some(rollout) = point.update_of_iteration else {
        return;
    };
    if Some(rollout) == reported || Some(rollout) == records.last_drain_logged {
        return;
    }
    let lines = completed_metrics(&point, runner.config().algo == runner::Algorithm::Imitation);
    if let Some(line) = lines.first() {
        records.last_drain_logged = Some(rollout);
        records
            .logs
            .push((rfc3339_utc_now(), "UPDATE".to_owned(), line.clone()));
        console.metrics(lines);
    }
}

/// Commits a synchronized iteration boundary: telemetry, a numbered checkpoint and the
/// recovery bundle. The recorded points keep the update figures their iterations reported; the
/// update this synchronization installs belongs to the next iteration's point.
pub fn save_progress(
    runner: &mut TrainingRunner,
    args: &CliArgs,
    records: &RunRecords,
    recovery: &mut RecoverySession,
    phase: ResumePhase,
    console: &Console,
) -> Result<(), Box<dyn Error>> {
    let started = Instant::now();
    runner.sync_update()?;
    runner.progress().phase("save telemetry and checkpoint", 0);
    save_telemetry(runner, args, records, recovery.output_plan())?;
    let iter = runner.stats().iteration;
    let path = periodic_checkpoint_path(args, iter);
    recovery
        .output_plan()
        .save_checkpoint(Role::Numbered, Path::new(&path), runner)?;
    runner.observe_external(crate::stats::observations::Phase::Save, started);
    recovery.save(runner, args, records, phase)?;
    console.message(&format!(
        "\nSaved iteration {iter}: {} and {path}; latest recovery committed",
        args.stats_path
    ));
    Ok(())
}

pub fn save_telemetry(
    runner: &TrainingRunner,
    args: &CliArgs,
    records: &RunRecords,
    outputs: &OutputPlan,
) -> Result<(), Box<dyn Error>> {
    let mut stats = runner.export_stats(&records.history, &records.logs);
    if let Some(telemetry) = &mut stats.telemetry {
        telemetry.training_wall_secs = records.elapsed_wall_secs();
    }
    outputs.write(Role::Stats, Path::new(&args.stats_path), |scratch| {
        stats.save_to_path(scratch)
    })?;
    save_eval_artifact(args, &records.evaluations, outputs)?;
    Ok(())
}

/// Saves the weights of a new best validation score of the current validation identity. Every
/// identity has its own file ([`RunRecords::best_validation_tag`]), so a changed cohort,
/// physics or backend never overwrites another identity's best.
pub fn save_best_validation(
    runner: &TrainingRunner,
    args: &CliArgs,
    records: &mut RunRecords,
    console: &Console,
    outputs: &OutputPlan,
) -> Result<(), Box<dyn Error>> {
    let Some(validation) = runner.stats().last_validation.as_ref() else {
        return Ok(());
    };
    let Some(score) = validation
        .mean_deployed_score
        .filter(|score| score.is_finite())
    else {
        return Ok(());
    };
    if runner.holdout_exclusion_reason().is_some()
        || validation.designs == 0
        || validation.failed > 0
        || records
            .best_validation_score
            .is_some_and(|best| score >= best)
    {
        return Ok(());
    }
    let path = validation_checkpoint_path(args, records.best_validation_tag().as_deref());
    outputs.save_checkpoint(Role::Best, Path::new(&path), runner)?;
    records.best_validation_score = Some(score);
    console.message(&format!(
        "Validation checkpoint at iteration {} (deployed Full score {score:.3}): {path}",
        runner.stats().iteration
    ));
    Ok(())
}

fn live_progress_path(args: &CliArgs) -> std::path::PathBuf {
    let mut path = std::ffi::OsString::from(&args.stats_path);
    path.push(".progress.json");
    path.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_terminal_progress_prevents_success_and_preserves_a_prior_error() {
        let terminal_error = || Err(std::io::Error::other("terminal failure"));
        let failed = verify_terminal_progress(Ok(RunOutcome::Completed), terminal_error());
        assert_eq!(failed.unwrap_err().to_string(), "terminal failure");
        let failed = verify_terminal_progress(Err("weight write failure".into()), terminal_error());
        let message = failed.unwrap_err().to_string();
        assert!(message.contains("weight write failure") && message.contains("terminal failure"));
        let failed = verify_terminal_progress(Ok(RunOutcome::Stopped), terminal_error());
        assert!(
            failed
                .unwrap_err()
                .to_string()
                .contains("stop was committed")
        );
    }

    #[test]
    fn every_finalization_failure_retains_the_failing_stage() {
        for failure in [
            FinalStage::Drain,
            FinalStage::Weights,
            FinalStage::PendingTest,
            FinalStage::Test,
            FinalStage::Telemetry,
            FinalStage::Commit,
        ] {
            let mut observed = Vec::new();
            let result = finalize(
                true,
                || false,
                |stage| {
                    observed.push(stage);
                    if stage == failure { Err(stage) } else { Ok(()) }
                },
            );
            assert_eq!(result, Err(failure));
            assert_eq!(observed.last(), Some(&failure));
        }
    }

    #[test]
    fn late_stop_prevents_completion_and_optional_test_remains_optional() {
        let stop = std::cell::Cell::new(false);
        let mut observed = Vec::new();
        let result = finalize(
            true,
            || stop.get(),
            |stage| {
                observed.push(stage);
                if stage == FinalStage::Test {
                    stop.set(true);
                }
                Ok::<(), FinalStage>(())
            },
        );
        assert_eq!(result, Ok(RunOutcome::Stopped));
        assert_eq!(observed.last(), Some(&FinalStage::Test));
        assert!(!observed.contains(&FinalStage::Commit));

        observed.clear();
        let complete = finalize(
            false,
            || false,
            |stage| {
                observed.push(stage);
                Ok::<(), FinalStage>(())
            },
        );
        assert_eq!(complete, Ok(RunOutcome::Completed));
        assert_eq!(
            observed,
            [
                FinalStage::Drain,
                FinalStage::Weights,
                FinalStage::Telemetry,
                FinalStage::Commit
            ]
        );
    }

    #[test]
    fn the_first_signal_requests_a_stop_without_ending_the_process() {
        let stop = StopRequest::install(&Console::new());
        assert!(!stop.is_requested());
        signal_hook::low_level::raise(signal_hook::consts::SIGINT).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !stop.is_requested() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(stop.is_requested());
    }

    fn fixture_cli(directory: &Path, extra: &[&str]) -> (CliArgs, RecoverySession) {
        let mut raw: Vec<String> = [
            "--fixture",
            "--device",
            "cpu",
            "--tier",
            "s",
            "--workers",
            "1",
            "--batch-size",
            "16",
            "--mini-batch",
            "8",
            "--epochs",
            "1",
            "--updates-per-round",
            "1",
            "--label-every",
            "2",
            "--validation-every",
            "1",
            "--validation-designs",
            "1",
            "--iterations",
            "1",
            "--seed",
            "42",
        ]
        .map(str::to_owned)
        .to_vec();
        raw.push("--save-stats".to_owned());
        raw.push(
            directory
                .join("telemetry.json")
                .to_string_lossy()
                .into_owned(),
        );
        raw.push("--save-weights".to_owned());
        raw.push(
            directory
                .join("weights.ckpt.json")
                .to_string_lossy()
                .into_owned(),
        );
        raw.extend(extra.iter().map(|flag| (*flag).to_owned()));
        let crate::cli_args::Parsed::Run(parsed) =
            crate::cli_args::parse_args(&raw).expect("fixture arguments")
        else {
            panic!("run arguments");
        };
        crate::cli_resume::prepare(*parsed, &raw).expect("fresh recovery session")
    }

    fn read_evaluations(args: &CliArgs) -> Vec<serde_json::Value> {
        serde_json::from_slice(
            &std::fs::read(crate::cli_entry::evaluation_path(Path::new(
                &args.stats_path,
            )))
            .expect("evaluations artifact"),
        )
        .expect("evaluations JSON")
    }

    /// MET-03: an incomplete final test cohort fails after the available evidence was retained.
    #[test]
    fn incomplete_final_test_cohorts_fail_after_retaining_their_evidence() {
        let temporary = tempfile::tempdir().unwrap();
        let (args, recovery) = fixture_cli(temporary.path(), &[]);
        let outputs = recovery.output_plan();
        let mut records = RunRecords::default();
        let report = runner::EvalReport {
            designs: 2,
            failed: 1,
            first_failure: Some("design 'broken': environment could not be built".into()),
            ..runner::EvalReport::default()
        };
        let error = record_final_test(2, &report, &args, &mut records, outputs)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("final test did not certify the complete cohort"),
            "{error}"
        );
        assert!(error.contains("design 'broken'"), "{error}");
        let saved = read_evaluations(&args);
        assert_eq!(
            saved.len(),
            1,
            "the failed cohort's evidence was saved before the refusal"
        );
        assert_eq!(saved[0]["kind"], "test");
        assert_eq!(saved[0]["iteration"], 2);
        assert!(
            saved[0]["mean_deployed_score"].is_null(),
            "a failed cohort has no deployed mean"
        );
        assert_eq!(records.evaluations.len(), 1);

        let report = runner::EvalReport {
            designs: 0,
            ..runner::EvalReport::default()
        };
        let error = record_final_test(3, &report, &args, &mut records, outputs)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("final test did not certify the complete cohort"),
            "{error}"
        );
        assert!(error.contains("no complete deployment score"), "{error}");
        assert_eq!(read_evaluations(&args).len(), 2);

        let report = runner::EvalReport {
            designs: 2,
            mean_deployed_score: Some(41.5),
            ..runner::EvalReport::default()
        };
        record_final_test(4, &report, &args, &mut records, outputs)
            .expect("a complete cohort certifies");
        assert_eq!(records.evaluations.len(), 3);
        assert_eq!(read_evaluations(&args).len(), 3);
    }

    /// MET-03: a failure at the real final weights write ends the run without completion and
    /// leaves the last committed recovery as the boundary rather than a Complete manifest.
    #[test]
    fn a_final_weights_write_failure_prevents_completion_and_preserves_the_recovery_boundary() {
        let temporary = tempfile::tempdir().unwrap();
        let (args, mut recovery) = fixture_cli(temporary.path(), &[]);
        let weights =
            std::path::PathBuf::from(args.weights_path.as_deref().expect("weights destination"));
        // Replacing the reserved weights destination after reservation makes the real final
        // weights write fail after the training loop completed.
        std::fs::write(&weights, b"conflicting file").unwrap();
        let error = run(&args, &mut recovery)
            .expect_err("the failed final weights write must fail the run")
            .to_string();
        assert!(
            error.contains("Weights destination identity changed"),
            "{error}"
        );
        assert_eq!(
            recovery.phase(),
            ResumePhase::Training,
            "the commit stage did not run"
        );
        let progress: serde_json::Value = serde_json::from_slice(
            &std::fs::read(format!("{}.progress.json", args.stats_path)).expect("progress sidecar"),
        )
        .expect("progress JSON");
        assert_eq!(progress["status"], "failed");
        let prefix = recovery.prefix().to_path_buf();
        drop(recovery);
        let resume_raw: Vec<String> =
            vec!["--resume".to_owned(), prefix.to_string_lossy().into_owned()];
        let crate::cli_args::Parsed::Run(parsed) =
            crate::cli_args::parse_args(&resume_raw).expect("resume arguments")
        else {
            panic!("run arguments");
        };
        let (restored, session) = crate::cli_resume::prepare(*parsed, &resume_raw)
            .expect("the committed boundary resumes");
        assert!(session.is_resumed());
        assert_ne!(
            session.phase(),
            ResumePhase::Complete,
            "a failed run never publishes Complete"
        );
        assert_eq!(session.phase(), ResumePhase::Training);
        assert_eq!(restored.iterations, 1);
    }

    /// MET-03: a clean stop requested after the loop returns before finalization and leaves the
    /// last committed recovery boundary intact and resumable.
    #[test]
    fn a_stop_requested_after_the_loop_preserves_the_last_recovery_boundary() {
        let temporary = tempfile::tempdir().unwrap();
        let (args, mut recovery) = fixture_cli(temporary.path(), &[]);
        let split =
            crate::cli_entry::load_split(&args, recovery.database_path(), recovery.output_plan())
                .expect("fixture split");
        let mut runner = TrainingRunner::new(build_config(&args), split).expect("fixture runner");
        let console = Console::new();
        let mut records = recovery.take_records();
        records.start_clock(Instant::now());
        let running = StopRequest {
            requested: Arc::new(AtomicBool::new(false)),
            notice: None,
        };
        let outcome = train_remaining(
            &mut runner,
            &args,
            &mut records,
            &mut recovery,
            &console,
            &running,
        )
        .expect("training loop");
        assert_eq!(outcome, RunOutcome::Completed);
        assert_eq!(runner.stats().iteration, args.iterations);
        let committed = recovery.phase();
        assert_ne!(committed, ResumePhase::Complete);

        let stopped = StopRequest {
            requested: Arc::new(AtomicBool::new(true)),
            notice: None,
        };
        let outcome = train_remaining(
            &mut runner,
            &args,
            &mut records,
            &mut recovery,
            &console,
            &stopped,
        )
        .expect("stop at the boundary");
        assert_eq!(outcome, RunOutcome::Stopped);
        assert_eq!(
            recovery.phase(),
            committed,
            "the stop did not replace the committed phase"
        );
        assert_ne!(recovery.phase(), ResumePhase::Complete);

        let prefix = recovery.prefix().to_path_buf();
        drop(recovery);
        let resume_raw: Vec<String> =
            vec!["--resume".to_owned(), prefix.to_string_lossy().into_owned()];
        let crate::cli_args::Parsed::Run(parsed) =
            crate::cli_args::parse_args(&resume_raw).expect("resume arguments")
        else {
            panic!("run arguments");
        };
        let (restored, session) = crate::cli_resume::prepare(*parsed, &resume_raw)
            .expect("the late stop preserved a resumable recovery");
        assert!(session.is_resumed());
        assert_ne!(session.phase(), ResumePhase::Complete);
        assert_eq!(restored.iterations, 1);
    }

    /// MET-03: a failure at the real final telemetry write names the stats destination and
    /// never reaches the commit stage, so no recovery manifest is published.
    #[test]
    fn a_final_telemetry_write_failure_names_the_stats_destination_and_never_commits() {
        let temporary = tempfile::tempdir().unwrap();
        let (args, mut recovery) = fixture_cli(temporary.path(), &[]);
        let split =
            crate::cli_entry::load_split(&args, recovery.database_path(), recovery.output_plan())
                .expect("fixture split");
        let mut runner = TrainingRunner::new(build_config(&args), split).expect("fixture runner");
        let console = Console::new();
        let mut records = recovery.take_records();
        records.start_clock(Instant::now());
        // Replacing the reserved stats destination after reservation makes the final telemetry
        // write fail at the real output check, after the weights stage succeeded.
        std::fs::write(&args.stats_path, b"conflicting file").unwrap();
        let stop = StopRequest {
            requested: Arc::new(AtomicBool::new(false)),
            notice: None,
        };
        let error = finish_run(
            &mut runner,
            &args,
            &mut records,
            &mut recovery,
            &console,
            &stop,
        )
        .expect_err("the failed telemetry write must fail finalization")
        .to_string();
        assert!(
            error.contains("Stats destination identity changed"),
            "{error}"
        );
        assert!(
            error.contains(&args.stats_path),
            "the error names the stats destination: {error}"
        );
        assert_eq!(
            recovery.phase(),
            ResumePhase::Training,
            "the commit stage did not run"
        );
        let weights =
            std::path::PathBuf::from(args.weights_path.as_deref().expect("weights destination"));
        assert!(
            std::fs::metadata(&weights).is_ok_and(|meta| meta.len() > 0),
            "the weights stage ran before telemetry"
        );
        let mut manifest = recovery.prefix().to_path_buf().into_os_string();
        manifest.push(".latest.json");
        assert!(
            !std::path::PathBuf::from(manifest).exists(),
            "no recovery manifest was committed"
        );
    }
}
