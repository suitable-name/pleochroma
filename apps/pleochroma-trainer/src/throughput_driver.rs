//! Production iterations and targeted projection cases; no checkpoints or recovery.

use serde_json::{Value, json};
use std::{
    error::Error,
    fmt, io,
    panic::{AssertUnwindSafe, catch_unwind},
    time::Instant,
};

use crate::{
    dataset::{self, DatasetSplit},
    runner::{self, DeviceChoice, IterationReport, RunnerStats, TrainingRunner},
    throughput_args::{Args, Scenario},
    throughput_output::{Heartbeat, Journal, Output},
};

#[path = "throughput_metadata.rs"]
mod metadata;

type Failure = Box<dyn Error + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProbeStop {
    SoftTimeout,
    HeartbeatLoggingFailed,
}

impl ProbeStop {
    const fn reason(self) -> &'static str {
        match self {
            Self::SoftTimeout => "soft_timeout",
            Self::HeartbeatLoggingFailed => "heartbeat_logging_failed",
        }
    }
}

impl fmt::Display for ProbeStop {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::SoftTimeout => "soft time budget exhausted between operations",
            Self::HeartbeatLoggingFailed => "heartbeat logging failed",
        })
    }
}

impl Error for ProbeStop {}

struct Session<'a> {
    args: &'a Args,
    journal: &'a Journal,
    heartbeat: &'a Heartbeat,
    started: Instant,
}

impl Session<'_> {
    fn stop_reason(&self) -> Option<ProbeStop> {
        if self.heartbeat.failed() {
            return Some(ProbeStop::HeartbeatLoggingFailed);
        }
        self.args
            .max_seconds
            .filter(|&limit| self.started.elapsed().as_secs() >= limit)
            .map(|_| ProbeStop::SoftTimeout)
    }

    fn check(&self) -> Result<(), Failure> {
        self.stop_reason().map_or(Ok(()), |stop| Err(stop.into()))
    }
}

fn guarded_iteration<T>(
    mut stop_reason: impl FnMut() -> Option<ProbeStop>,
    iterate: impl FnOnce(&mut dyn FnMut() -> bool) -> Result<Option<T>, Failure>,
) -> Result<T, Failure> {
    let mut stop = None;
    let report = iterate(&mut || {
        // The runner can drain outstanding work after this decision.
        if stop.is_none() {
            stop = stop_reason();
        }
        stop.is_none()
    })?;
    match (report, stop) {
        (Some(report), _) => Ok(report),
        (None, Some(stop)) => Err(stop.into()),
        (None, None) => Err("rollout cancelled without a probe stop request".into()),
    }
}

fn failure_summary(
    args: &Args,
    error: &(dyn Error + Send + Sync + 'static),
    heartbeat_error: Option<&str>,
) -> Value {
    let reason = match error.downcast_ref::<ProbeStop>() {
        Some(stop) => stop.reason(),
        None if heartbeat_error.is_some() => ProbeStop::HeartbeatLoggingFailed.reason(),
        None => "execution_failed",
    };
    let mut summary = json!({
        "status": "failed", "scenario": args.scenario, "error": error.to_string(),
        "failure_reason": reason,
    });
    if let Some(detail) = heartbeat_error {
        summary["heartbeat_error"] = json!(detail);
    }
    summary
}

pub fn run(args: &Args) -> Result<(), Failure> {
    let started = Instant::now();
    let output = Output::create(&args.output, &metadata::initial(args))?;
    run_started(args, output, started, run_inner, &mut io::stdout())
}

fn run_started(
    args: &Args,
    mut output: Output,
    started: Instant,
    execute: impl FnOnce(&Session<'_>) -> Result<Value, Failure>,
    completion: &mut impl io::Write,
) -> Result<(), Failure> {
    output.journal.timed_event(
        "run_start",
        || json!({"args": args, "output": output.directory}),
    )?;
    let mut heartbeat = match Heartbeat::start(output.journal.clone()) {
        Ok(heartbeat) => heartbeat,
        Err(error) => {
            let detail = error.to_string();
            record_failure(&mut output, args, &error, Some(&detail), started);
            return Err(error.into());
        }
    };
    let session = Session {
        args,
        journal: &output.journal,
        heartbeat: &heartbeat,
        started: Instant::now(),
    };
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<Value, Failure> {
        let summary = execute(&session)?;
        session.check()?;
        Ok(summary)
    }))
    .unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_else(|| "unknown panic".to_owned());
        Err(io::Error::other(format!("benchmark panicked: {message}")).into())
    });
    let heartbeat_result = heartbeat.finish();
    let heartbeat_error = heartbeat_result.as_ref().err().map(ToString::to_string);
    match result.and_then(|summary| heartbeat_result.map(|()| summary).map_err(Into::into)) {
        Ok(mut summary) => {
            let errors = summary["case_error_count"].as_u64().unwrap_or(0);
            summary["status"] = json!(if errors == 0 {
                "complete"
            } else {
                "partial_failure"
            });
            let event = if errors == 0 {
                "run_workload_complete"
            } else {
                "run_workload_partial_failure"
            };
            let summary_io = record_outcome(&mut output, event, summary, started)?;
            if errors == 0 {
                let completion_row = json!({
                    "event": "run_complete", "status": "complete",
                    "total_wall_secs": started.elapsed().as_secs_f64(),
                    "summary_io": summary_io,
                });
                writeln!(completion, "{completion_row}")?;
                completion.flush()?;
                Ok(())
            } else {
                Err(format!("{errors} cases failed; see the saved case reports").into())
            }
        }
        Err(error) => {
            record_failure(
                &mut output,
                args,
                error.as_ref(),
                heartbeat_error.as_deref(),
                started,
            );
            Err(error)
        }
    }
}

fn record_failure(
    output: &mut Output,
    args: &Args,
    error: &(dyn Error + Send + Sync + 'static),
    heartbeat_error: Option<&str>,
    started: Instant,
) {
    let summary = failure_summary(args, error, heartbeat_error);
    if let Err(logging) = record_outcome(output, "run_failed", summary, started) {
        eprintln!("also failed to finalize diagnostics: {logging}");
    }
}

fn record_outcome(
    output: &mut Output,
    event: &str,
    mut summary: Value,
    started: Instant,
) -> io::Result<crate::throughput_output::DiagnosticTiming> {
    // The heartbeat producer has joined. The journal precedes summary publication.
    let journal_result = output.journal.timed_event(event, || {
        let mut row = summary.clone();
        if event != "run_failed" {
            row["workload_status"] = row["status"].take();
            row["status"] = json!("pending_finalization");
        }
        row
    });
    if let Err(error) = &journal_result {
        summary["status"] = json!("failed");
        summary["diagnostic_error"] = json!(error.to_string());
    }
    summary["journal_io"] = json!(output.journal.timing());
    summary["pre_summary_wall_secs"] = json!(started.elapsed().as_secs_f64());
    let summary_result = output.finish(&summary);
    journal_result.and(summary_result)
}

fn run_inner(session: &Session<'_>) -> Result<Value, Failure> {
    if session.args.device == DeviceChoice::Cuda && !cfg!(feature = "cuda") {
        return Err("CUDA requested but this binary was built without --features cuda".into());
    }
    session
        .heartbeat
        .phase("read-only dataset loading and feature preparation", None);
    session.journal.event(
        "dataset_start",
        json!({"database": session.args.database, "design_dir": session.args.design_dir}),
    )?;
    let loading = Instant::now();
    let mut records = if session.args.database.as_os_str().is_empty() {
        Vec::new()
    } else {
        dataset::load_db_designs_from(&session.args.database)?
    };
    if let Some(directory) = &session.args.design_dir {
        records.extend(crate::cli_dataset::load_design_directory(directory)?);
    }
    let split = DatasetSplit::from_records(
        &records,
        dataset::DEFAULT_SPLIT_SEED,
        dataset::DEFAULT_MAX_TIERS_CAP,
    )?;
    session.journal.event("dataset_complete", json!({
        "wall_secs": loading.elapsed().as_secs_f64(), "corpus": metadata::corpus(&records, &split),
    }))?;
    session.check()?;
    match session.args.scenario {
        Scenario::Pipeline => pipeline(session, split),
        Scenario::Projection => projection(session, &split),
    }
}

fn select_pipeline_entries(args: &Args, split: &mut DatasetSplit) -> Result<(), Failure> {
    if let Some(indices) = &args.entries {
        *split = split.with_training_entries(indices)?;
    }
    if split.train.is_empty() {
        return Err("the dataset has no training entries".into());
    }
    Ok(())
}

fn pipeline(session: &Session<'_>, mut split: DatasetSplit) -> Result<Value, Failure> {
    select_pipeline_entries(session.args, &mut split)?;
    if session.args.validation_designs.is_some() && split.val.is_empty() {
        return Err(
            "deployment validation requested but this corpus has no validation entries".into(),
        );
    }
    session.journal.event("pipeline_corpus", json!({
        "representative_full_training_split": session.args.entries.is_none(),
        "train_indices": split.train,
        "selected_entries": session.args.entries.as_ref().map(|indices| indices.iter().map(|&i| metadata::entry(&split, i)).collect::<Vec<_>>()),
    }))?;
    session
        .heartbeat
        .phase("production trainer and environment initialization", None);
    let initialization = Instant::now();
    let mut runner = TrainingRunner::new(session.args.config(), split)?;
    let initialization_secs = initialization.elapsed().as_secs_f64();
    let progress = runner.progress();
    session
        .heartbeat
        .phase("production pipeline", Some(progress.clone()));
    session.journal.event(
        "backend_ready",
        json!({
            "backend": runner.device_label(), "initialization_wall_secs": initialization_secs,
            "build_provenance": crate::provenance::BuildProvenance::current(Some(runner.device_label())),
            "cpu_pool_threads": runner::cpu_pool_threads(), "snapshot": progress.snapshot(),
            "warnings": runner.take_warnings(),
        }),
    )?;
    session.check()?;
    let PipelineIterations {
        iterations,
        warmup,
        measured,
        warmup_sync_secs,
        warmup_drained_update,
        final_sync_secs,
    } = run_pipeline_iterations(session, &mut runner, &progress)?;
    let measured_adam_steps = runner
        .stats()
        .telemetry
        .updates
        .iter()
        .filter(|update| update.rollout >= session.args.warmup)
        .try_fold(0_u64, |sum, update| sum.checked_add(update.applied()))
        .ok_or("measured optimizer step count overflow")?;
    let mut validation = Value::Null;
    let mut validation_failures = 0;
    if let Some(count) = session.args.validation_designs {
        session.check()?;
        let entries = runner.validation_entries(count);
        session
            .heartbeat
            .phase("deployment validation", Some(progress.clone()));
        session
            .journal
            .event("validation_start", json!({"entries": entries}))?;
        let started = Instant::now();
        let report = runner.evaluate(
            &entries,
            runner::EvalFidelity::Fast,
            session.args.seed,
            runner::EvalPasses::default(),
        )?;
        validation_failures = report.failed;
        validation = json!({"wall_secs": started.elapsed().as_secs_f64(), "entries": entries, "report": report});
        session
            .journal
            .event("validation_complete", validation.clone())?;
    }
    Ok(json!({
        "deployment_validation": validation, "case_error_count": validation_failures,
        "scenario": "pipeline", "backend": runner.device_label(), "initialization_wall_secs": initialization_secs,
        "build_provenance": crate::provenance::BuildProvenance::current(Some(runner.device_label())),
        "warmup_sync_update_wall_secs": warmup_sync_secs, "final_sync_update_wall_secs": final_sync_secs,
        "warmup_drained_update": warmup_drained_update,
        "final_drained_update": update_diagnostics(runner.stats()),
        "measured_steps": measured.steps, "measured_window_wall_secs": measured.secs,
        "measured_steps_per_second": measured.rate(measured.steps),
        "measured_committed_adam_steps": measured_adam_steps,
        "warmup_window": warmup.report(), "measured_window": measured.report(),
        "iterations": iterations, "final_stats": runner.stats(), "final_snapshot": progress.snapshot(),
    }))
}

struct PipelineIterations {
    iterations: Vec<Value>,
    warmup: Window,
    measured: Window,
    warmup_sync_secs: f64,
    warmup_drained_update: Value,
    final_sync_secs: f64,
}

fn run_pipeline_iterations(
    session: &Session<'_>,
    runner: &mut TrainingRunner,
    progress: &runner::progress::TrainingProgress,
) -> Result<PipelineIterations, Failure> {
    let mut iterations = Vec::new();
    let mut warmup = Window::default();
    let mut measured = Window::default();
    let warmup_started = Instant::now();
    let mut measured_start = None;
    let mut warmup_sync_secs = 0.0;
    let mut warmup_drained_update = Value::Null;
    for index in 0..session.args.warmup + session.args.iterations {
        session.check()?;
        if index == session.args.warmup {
            warmup_sync_secs = synchronize(session, runner, "warmup_boundary_sync")?;
            warmup_drained_update = update_diagnostics(runner.stats());
            warmup.secs = warmup_started.elapsed().as_secs_f64();
            measured_start = Some(Instant::now());
        }
        let is_measured = index >= session.args.warmup;
        session.journal.event(
            "iteration_start",
            json!({"iteration": index + 1, "measured": is_measured, "snapshot": progress.snapshot()}),
        )?;
        session.heartbeat.phase(
            if is_measured {
                "measured iteration"
            } else {
                "warm-up iteration"
            },
            Some(progress.clone()),
        );
        let started = Instant::now();
        let report = guarded_iteration(
            || session.stop_reason(),
            |keep_going| runner.iterate(keep_going).map_err(Into::into),
        )?;
        let iterate_secs = started.elapsed().as_secs_f64();
        let explicit_sync_secs = if session.args.sync_every_iteration {
            synchronize(session, runner, "iteration_sync")?
        } else {
            0.0
        };
        let mut row = iteration(
            &report,
            index + 1,
            is_measured,
            iterate_secs,
            explicit_sync_secs,
            session.args.sync_every_iteration.then(|| runner.stats()),
        );
        if let Some(timing) = &runner.stats().telemetry.last_iteration {
            row["complete_iteration_timing"] = json!(timing);
            let window = if is_measured {
                &mut measured
            } else {
                &mut warmup
            };
            window.record(timing);
        }
        session.journal.event(
            "iteration_complete",
            json!({
                "metrics": row, "snapshot": progress.snapshot(), "warnings": runner.take_warnings(),
            }),
        )?;
        eprintln!(
            "probe: iteration {} complete: {:.3}s iterate + {:.3}s explicit sync",
            index + 1,
            iterate_secs,
            explicit_sync_secs
        );
        iterations.push(row);
    }
    let final_sync_secs = synchronize(session, runner, "final_sync")?;
    measured.secs = measured_start
        .ok_or("no measured iterations")?
        .elapsed()
        .as_secs_f64();
    Ok(PipelineIterations {
        iterations,
        warmup,
        measured,
        warmup_sync_secs,
        warmup_drained_update,
        final_sync_secs,
    })
}

#[derive(Default)]
struct Window {
    secs: f64,
    steps: usize,
    accepted: usize,
    evaluations: usize,
}

impl Window {
    const fn record(&mut self, timing: &crate::stats::observations::IterationTiming) {
        self.steps += timing.steps;
        self.accepted += timing.accepted;
        self.evaluations += timing.evaluations;
    }

    fn rate(&self, count: usize) -> Option<f64> {
        (self.secs > 0.0).then_some(count as f64 / self.secs)
    }

    fn report(&self) -> Value {
        json!({
            "wall_secs": self.secs, "steps": self.steps, "accepted": self.accepted,
            "evaluations": self.evaluations, "steps_per_second": self.rate(self.steps),
            "accepted_per_second": self.rate(self.accepted),
            "evaluations_per_second": self.rate(self.evaluations),
        })
    }
}

fn synchronize(
    session: &Session<'_>,
    runner: &mut TrainingRunner,
    kind: &str,
) -> Result<f64, Failure> {
    session.heartbeat.phase(kind, Some(runner.progress()));
    session.journal.event(
        "sync_start",
        json!({"kind": kind, "iteration": runner.stats().iteration}),
    )?;
    let started = Instant::now();
    runner.drain_update()?;
    let elapsed = started.elapsed().as_secs_f64();
    session.journal.event(
        "sync_complete",
        json!({"kind": kind, "wall_secs": elapsed, "snapshot": runner.progress().snapshot(),
            "installed_update": update_diagnostics(runner.stats())}),
    )?;
    Ok(elapsed)
}

fn iteration(
    report: &IterationReport,
    number: usize,
    measured: bool,
    iterate: f64,
    sync: f64,
    synchronized: Option<&RunnerStats>,
) -> Value {
    let mut row = json!({
        "iteration": number, "measured": measured, "iterate_wall_secs": iterate,
        "explicit_sync_update_wall_secs": sync, "steps": report.steps,
        "rollout_secs": report.rollout_secs, "label_secs": report.label_secs,
        "rollout_forward_ms": report.rollout_forward_ms, "reported_update_secs": report.update_secs,
        "reported_update_of_iteration_zero_based": report.update_of_iteration, "internal_update_wait_secs": report.update_wait_secs,
        "packing_ms": report.packing_ms, "training_host_ms": report.training_host_ms,
        "weight_export_ms": report.weight_export_ms, "evaluations": report.evaluations_this_round,
        "labels": report.labels_this_round, "accepted_frac": report.accepted_frac,
        "mean_step_reward": report.mean_step_reward, "oracle_gain_mean": report.oracle_gain_mean,
        "diagnostics": report.diagnostics, "imitation": report.imitation,
        "rollout_scheduling": report.rollout_scheduling,
        "update_attribution": "production_install_lag",
    });
    if let Some(stats) = synchronized {
        // `iterate` intentionally reports the previously installed update in imitation mode.
        // An explicit drain completes this rollout's own update after that report was built.
        row["production_reported_update"] = json!({
            "iteration_zero_based": report.update_of_iteration,
            "wall_secs": report.update_secs, "packing_ms": report.packing_ms,
            "training_host_ms": report.training_host_ms,
            "weight_export_ms": report.weight_export_ms, "imitation": report.imitation,
        });
        let update = update_diagnostics(stats);
        row["reported_update_secs"] = update["wall_secs"].clone();
        row["reported_update_of_iteration_zero_based"] = update["iteration_zero_based"].clone();
        row["packing_ms"] = update["packing_ms"].clone();
        row["training_host_ms"] = update["training_host_ms"].clone();
        row["weight_export_ms"] = update["weight_export_ms"].clone();
        row["imitation"] = update["imitation"].clone();
        row["update_attribution"] = json!("explicit_same_iteration");
    }
    row
}

fn update_diagnostics(stats: &RunnerStats) -> Value {
    let Some(iteration) = stats.update_of_iteration else {
        return Value::Null;
    };
    json!({
        "iteration_zero_based": iteration, "wall_secs": stats.update_secs,
        "weight_export_ms": stats.weight_export_secs * 1000.0,
        "packing_ms": stats.last_imitation.map_or(stats.last_train.packing_ms, |m| m.packing_ms),
        "training_host_ms": stats.last_imitation.map_or(stats.last_train.update_ms, |m| m.update_ms),
        "train": stats.last_train, "imitation": stats.last_imitation,
    })
}

fn projection(session: &Session<'_>, split: &DatasetSplit) -> Result<Value, Failure> {
    use pleochroma_ai::{env::ProjectionProbeConfig, gpu_geometry::GpuGeometry};
    let indices = session
        .args
        .entries
        .clone()
        .unwrap_or_else(|| split.train.iter().copied().take(3).collect());
    if indices.is_empty() {
        return Err("projection needs at least one corpus entry".into());
    }
    if let Some(index) = indices.iter().find(|&&index| index >= split.entries.len()) {
        return Err(format!(
            "entry index {index} is out of range ({} loaded entries)",
            split.entries.len()
        )
        .into());
    }
    session
        .heartbeat
        .phase("projection backend initialization", None);
    let initialization = Instant::now();
    let geometry = if session.args.device == DeviceChoice::Cuda {
        Some(GpuGeometry::new_cuda(0).map_err(io::Error::other)?)
    } else {
        None
    };
    let backend = if geometry.is_some() {
        pleochroma_ai::env::CUDA_ENVIRONMENT_MATH
    } else {
        runner::CPU_ENVIRONMENT_MATH
    };
    session.journal.event(
        "backend_ready",
        json!({
            "scenario": "projection", "backend": session.args.device,
            "build_provenance": crate::provenance::BuildProvenance::current(Some(backend)),
            "initialization_wall_secs": initialization.elapsed().as_secs_f64(),
            "geometry": geometry.as_ref().map(|geometry| geometry.diagnostics()),
        }),
    )?;
    let config = ProjectionProbeConfig {
        max_step_deg: session.args.max_step_deg,
        repeats: session.args.repeats,
        preservation_policy: pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
        ..ProjectionProbeConfig::default()
    };
    session.journal.event(
        "projection_config",
        json!({"config": config, "entries": indices}),
    )?;
    let mut cases = Vec::new();
    for index in indices {
        session.check()?;
        cases.push(projection_case(
            session,
            split,
            index,
            &config,
            geometry.clone(),
        )?);
    }
    let errors = cases
        .iter()
        .filter(|case| case["status"] == "failed")
        .count();
    Ok(
        json!({"scenario": "projection", "cases": cases, "case_error_count": errors,
        "build_provenance": crate::provenance::BuildProvenance::current(Some(backend)),
        "geometry": geometry.as_ref().map(|geometry| geometry.diagnostics())}),
    )
}

fn projection_case(
    session: &Session<'_>,
    split: &DatasetSplit,
    index: usize,
    config: &pleochroma_ai::env::ProjectionProbeConfig,
    geometry: Option<std::sync::Arc<pleochroma_ai::gpu_geometry::GpuGeometry>>,
) -> Result<Value, Failure> {
    use pleochroma_ai::env::{ProjectionProbeError, try_run_projection_probe_with_events};

    let started = Instant::now();
    let entry = metadata::entry(split, index);
    session
        .heartbeat
        .phase(&format!("projection entry {index}"), None);
    let mut diagnostic_io = session
        .journal
        .timed_event("case_start", || json!({"entry": entry}))?;
    let report = try_run_projection_probe_with_events(
        &split.entries[index].design,
        &[],
        config,
        geometry.clone(),
        |event| {
            session.heartbeat.phase(
                &format!(
                    "projection entry {index} action {} {} {}",
                    event.action_index, event.phase, event.state,
                ),
                None,
            );
            diagnostic_io += session.journal.timed_event(
                "projection_phase",
                || json!({"entry_index": index, "detail": event}),
            )?;
            Ok::<(), io::Error>(())
        },
    );
    let case = match report {
        Ok(report) => {
            let failures = projection_failures(&report);
            json!({"status": if failures.is_empty() { "complete" } else { "failed" },
                "entry": entry, "wall_secs": started.elapsed().as_secs_f64(),
                "diagnostic_io": diagnostic_io,
                "validation_failures": failures, "report": report})
        }
        Err(ProjectionProbeError::Probe(error)) => json!({"status": "failed", "entry": entry,
            "wall_secs": started.elapsed().as_secs_f64(), "diagnostic_io": diagnostic_io,
            "error": error}),
        Err(ProjectionProbeError::Observer(error)) => return Err(error.into()),
    };
    let outcome = if case["status"] == "failed" {
        "case_failed"
    } else {
        "case_complete"
    };
    session.journal.timed_event(outcome, || case.clone())?;
    if let Some(geometry) = geometry {
        geometry.check().map_err(io::Error::other)?;
    }
    Ok(case)
}

fn projection_failures(report: &pleochroma_ai::env::ProjectionProbeReport) -> Vec<String> {
    let mut failures = Vec::new();
    for (index, action) in report.actions.iter().enumerate() {
        for (route, attempt) in [
            ("cpu_reference", &action.cpu_reference),
            ("candidate_first", &action.candidate_first),
        ] {
            if attempt
                .as_ref()
                .is_some_and(|attempt| attempt.validation_passed == Some(false))
            {
                failures.push(format!(
                    "action {index} {route}: accepted result failed independent validation"
                ));
            }
        }
        for (repeat, attempt) in action.candidate_repeats.iter().enumerate() {
            if attempt.validation_passed == Some(false) {
                failures.push(format!(
                    "action {index} repeat {repeat}: accepted result failed independent validation"
                ));
            }
        }
        for (repeat, &matches) in action.repeat_matches_first.iter().enumerate() {
            if !matches {
                failures.push(format!(
                    "action {index} repeat {repeat}: outcome changed for the identical request"
                ));
            }
        }
        // CPU/CUDA acceptance or numeric differences are comparisons, not validation failures.
    }
    failures
}

#[cfg(test)]
#[path = "throughput_driver_timing_tests.rs"]
mod timing_tests;

#[cfg(test)]
#[path = "throughput_driver_synthetic_measurement.rs"]
mod synthetic_measurement;

#[cfg(test)]
#[path = "throughput_driver_tests.rs"]
mod tests;
