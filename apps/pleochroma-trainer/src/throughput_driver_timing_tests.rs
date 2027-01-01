use super::*;
use crate::throughput_output::DurableWrite;
use std::{
    io::Write,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

#[derive(Default)]
struct Captured {
    bytes: Vec<u8>,
    durable_len: usize,
}

type Capture = Arc<Mutex<Captured>>;

struct Sink {
    capture: Capture,
    write_delay: Duration,
    sync_delay: Duration,
    fail_sync_at: Option<usize>,
    syncs: usize,
}

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.write_delay.is_zero() {
            thread::sleep(self.write_delay);
        }
        self.capture.lock().unwrap().bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl DurableWrite for Sink {
    fn sync_data(&mut self) -> io::Result<()> {
        self.syncs += 1;
        if !self.sync_delay.is_zero() {
            thread::sleep(self.sync_delay);
        }
        if Some(self.syncs) == self.fail_sync_at {
            return Err(io::Error::other("injected diagnostic sync failure"));
        }
        let mut captured = self.capture.lock().unwrap();
        captured.durable_len = captured.bytes.len();
        drop(captured);
        Ok(())
    }
}

fn sink(
    write_delay: Duration,
    sync_delay: Duration,
    fail_sync_at: Option<usize>,
) -> (Sink, Capture) {
    let capture = Capture::default();
    (
        Sink {
            capture: Arc::clone(&capture),
            write_delay,
            sync_delay,
            fail_sync_at,
            syncs: 0,
        },
        capture,
    )
}

fn durable_rows(capture: &Capture) -> Vec<Value> {
    let captured = capture.lock().unwrap();
    std::str::from_utf8(&captured.bytes[..captured.durable_len])
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[derive(Default)]
struct SinkOptions {
    event_write_delay: Duration,
    fail_event_sync: Option<usize>,
    summary_sync_delay: Duration,
    fail_summary_sync: bool,
}

struct TestRun {
    result: Result<(), Failure>,
    rows: Vec<Value>,
    summary: Vec<Value>,
    completion: Vec<Value>,
}

fn run_with_test_sinks(
    options: &SinkOptions,
    execute: impl FnOnce(&Session<'_>) -> Result<Value, Failure>,
) -> TestRun {
    let input = ["--database", "unused.sqlite", "--output", "unused-output"].map(str::to_owned);
    let args = crate::throughput_args::parse(&input).unwrap().unwrap();
    let (events, captured_events) = sink(
        options.event_write_delay,
        Duration::ZERO,
        options.fail_event_sync,
    );
    let (summary, captured_summary) = sink(
        Duration::ZERO,
        options.summary_sync_delay,
        options.fail_summary_sync.then_some(1),
    );
    let output = Output::from_sinks(args.output.clone(), events, summary);
    let mut completion = Vec::new();
    let result = run_started(&args, output, Instant::now(), execute, &mut completion);
    TestRun {
        result,
        rows: durable_rows(&captured_events),
        summary: durable_rows(&captured_summary),
        completion: std::str::from_utf8(&completion)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect(),
    }
}

fn fixture_probe(session: &Session<'_>) -> Result<Value, Failure> {
    let config = pleochroma_ai::env::ProjectionProbeConfig {
        max_step_deg: 0.1,
        only_tiers: Some(std::collections::BTreeSet::from([2])),
        repeats: 0,
        ..Default::default()
    };
    let case = projection_case(session, &DatasetSplit::fixture(), 0, &config, None)?;
    Ok(json!({
        "case_error_count": usize::from(case["status"] == "failed"),
        "cases": [case],
    }))
}

fn seconds(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

#[test]
fn probe_records_soft_timeout_from_boundary_and_cancelled_rollout() {
    for cancel_rollout in [false, true] {
        let run = run_with_test_sinks(&SinkOptions::default(), |parent| {
            let mut args = parent.args.clone();
            args.max_seconds = Some(1);
            let session = Session {
                args: &args,
                journal: parent.journal,
                heartbeat: parent.heartbeat,
                started: Instant::now().checked_sub(Duration::from_secs(2)).unwrap(),
            };
            if cancel_rollout {
                let mut config = args.config();
                config.device = DeviceChoice::Cpu;
                config.workers = 1;
                config.rollout_size = 4;
                config.imitation.mini_batch_size = 4;
                config.imitation.updates_per_round = 1;
                let mut runner = TrainingRunner::new(config, DatasetSplit::fixture())?;
                guarded_iteration(
                    || session.stop_reason(),
                    |keep_going| runner.iterate(keep_going).map_err(Into::into),
                )?;
            } else {
                session.check()?;
            }
            Ok(json!({"case_error_count": 0}))
        });
        let error = run.result.unwrap_err();
        assert_eq!(
            error.downcast_ref::<ProbeStop>(),
            Some(&ProbeStop::SoftTimeout)
        );
        assert_eq!(run.summary[0]["status"], "failed");
        assert_eq!(run.summary[0]["failure_reason"], "soft_timeout");
        assert_eq!(run.rows.last().unwrap()["event"], "run_failed");
        assert_eq!(
            run.rows.last().unwrap()["data"]["failure_reason"],
            "soft_timeout"
        );
        assert_eq!(run.completion, [] as [Value; 0]);
    }
}

#[test]
fn probe_preserves_the_stop_observed_before_rollout_drain() {
    let run = run_with_test_sinks(&SinkOptions::default(), |_| {
        let mut reasons = [ProbeStop::HeartbeatLoggingFailed, ProbeStop::SoftTimeout].into_iter();
        guarded_iteration::<()>(
            || reasons.next(),
            |keep_going| {
                assert!(!keep_going());
                assert!(!keep_going());
                Ok(None)
            },
        )?;
        Ok(json!({"case_error_count": 0}))
    });
    let error = run.result.unwrap_err();
    assert_eq!(
        error.downcast_ref::<ProbeStop>(),
        Some(&ProbeStop::HeartbeatLoggingFailed)
    );
    assert_eq!(run.summary[0]["failure_reason"], "heartbeat_logging_failed");
    assert_eq!(
        run.rows.last().unwrap()["data"]["failure_reason"],
        "heartbeat_logging_failed"
    );
    assert_eq!(run.completion, [] as [Value; 0]);
}

#[test]
fn probe_keeps_a_heartbeat_join_error_distinct_from_an_earlier_deadline() {
    let input = ["--database", "unused.sqlite", "--output", "unused-output"].map(str::to_owned);
    let args = crate::throughput_args::parse(&input).unwrap().unwrap();
    let error = io::Error::other("heartbeat journal flush failed");
    let summary = failure_summary(&args, &error, Some("heartbeat journal flush failed"));
    assert_eq!(summary["failure_reason"], "heartbeat_logging_failed");
    assert_eq!(summary["heartbeat_error"], "heartbeat journal flush failed");
    let summary = failure_summary(
        &args,
        &ProbeStop::SoftTimeout,
        Some("heartbeat journal flush failed"),
    );
    assert_eq!(summary["failure_reason"], "soft_timeout");
    assert_eq!(summary["heartbeat_error"], "heartbeat journal flush failed");
}

#[test]
fn slow_durable_projection_writes_leave_operation_timing_isolated() {
    let fast = run_with_test_sinks(&SinkOptions::default(), fixture_probe);
    fast.result.unwrap();
    let delay = Duration::from_millis(25);
    let slow_run = run_with_test_sinks(
        &SinkOptions {
            event_write_delay: delay,
            ..Default::default()
        },
        fixture_probe,
    );
    slow_run.result.unwrap();
    assert_eq!(slow_run.summary.len(), 1);
    assert_eq!(slow_run.completion.len(), 1);
    let slow = &slow_run.summary[0];
    let rows = &slow_run.rows;
    let fast_case = &fast.summary[0]["cases"][0];
    let slow_case = &slow["cases"][0];
    let phase_records = rows
        .iter()
        .filter(|row| row["event"] == "projection_phase")
        .count();
    assert!(phase_records >= 16);
    assert_eq!(slow_case["diagnostic_io"]["records"], phase_records + 1);
    let added_phase_delay = delay.as_secs_f64() * phase_records as f64;
    let active_delta = (seconds(&slow_case["report"]["active_wall_ms"])
        - seconds(&fast_case["report"]["active_wall_ms"]))
    .abs()
        / 1000.0;
    assert!(active_delta < added_phase_delay / 2.0);
    assert!(seconds(&slow_case["report"]["observer_wall_ms"]) / 1000.0 >= added_phase_delay);
    assert!(seconds(&slow_case["diagnostic_io"]["write_wall_secs"]) >= added_phase_delay);
    assert!(seconds(&slow_case["wall_secs"]) >= added_phase_delay);
    assert_eq!(slow["journal_io"]["records"], rows.len());
    let total_delay = delay.as_secs_f64() * rows.len() as f64;
    assert!(seconds(&slow["journal_io"]["write_wall_secs"]) >= total_delay);
    assert!(seconds(&slow["pre_summary_wall_secs"]) >= total_delay);
    assert!(seconds(&slow_run.completion[0]["total_wall_secs"]) >= total_delay);
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row["sequence"], index);
    }
    let case_row = rows
        .iter()
        .find(|row| row["event"] == "case_complete")
        .unwrap();
    assert_eq!(&case_row["data"], slow_case);
    assert_eq!(rows.last().unwrap()["event"], "run_workload_complete");
    assert_eq!(rows.last().unwrap()["data"]["cases"], slow["cases"]);
}

#[test]
fn a_phase_sync_failure_preserves_the_durable_prefix() {
    let run = run_with_test_sinks(
        &SinkOptions {
            fail_event_sync: Some(3),
            ..Default::default()
        },
        fixture_probe,
    );
    assert_eq!(
        run.result.unwrap_err().to_string(),
        "injected diagnostic sync failure",
    );
    assert_eq!(run.rows.len(), 2);
    assert_eq!(run.rows[1]["event"], "case_start");
    assert_eq!(run.summary[0]["status"], "failed");
    assert_eq!(run.summary[0]["journal_io"]["records"], 2);
    assert_eq!(run.completion, [] as [Value; 0]);
}

#[test]
fn final_journal_or_summary_sync_failure_fails_the_run() {
    let execute = |_: &Session<'_>| Ok(json!({"case_error_count": 0}));
    let run = run_with_test_sinks(
        &SinkOptions {
            fail_event_sync: Some(2),
            ..Default::default()
        },
        execute,
    );
    assert_eq!(
        run.result.unwrap_err().to_string(),
        "injected diagnostic sync failure"
    );
    assert_eq!(run.rows.len(), 1);
    assert_eq!(run.summary[0]["status"], "failed");
    assert_eq!(run.summary[0]["journal_io"]["records"], 1);
    assert_eq!(run.completion, [] as [Value; 0]);

    let run = run_with_test_sinks(
        &SinkOptions {
            fail_summary_sync: true,
            ..Default::default()
        },
        execute,
    );
    assert_eq!(
        run.result.unwrap_err().to_string(),
        "injected diagnostic sync failure"
    );
    let last = run.rows.last().unwrap();
    assert_eq!(last["event"], "run_workload_complete");
    assert_eq!(last["data"]["status"], "pending_finalization");
    assert_eq!(last["data"]["workload_status"], "complete");
    assert_eq!(run.summary, [] as [Value; 0]);
    assert_eq!(run.completion, [] as [Value; 0]);
}

#[test]
fn final_completion_includes_the_durable_summary_sync() {
    let delay = Duration::from_millis(100);
    let run = run_with_test_sinks(
        &SinkOptions {
            summary_sync_delay: delay,
            ..Default::default()
        },
        |_| Ok(json!({"case_error_count": 0})),
    );
    run.result.unwrap();
    assert_eq!(run.summary.len(), 1);
    assert_eq!(run.completion.len(), 1);
    let done = &run.completion[0];
    assert_eq!(done["event"], "run_complete");
    assert_eq!(done["status"], "complete");
    assert_eq!(done["summary_io"]["records"], 1);
    let sync_secs = seconds(&done["summary_io"]["sync_wall_secs"]);
    let pre_summary_secs = seconds(&run.summary[0]["pre_summary_wall_secs"]);
    let total_secs = seconds(&done["total_wall_secs"]);
    assert!(sync_secs >= delay.as_secs_f64());
    assert!(total_secs >= pre_summary_secs + sync_secs);
}
