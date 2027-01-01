//! Runs potentially blocking native probes with a deadline in another process.

use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

const CHILD_MODE: &str = "PLEOCHROMA_INTERNAL_WHITTED_PROBE";
const MARKER: &str = "PLEOCHROMA_WHITTED_PROGRESS ";
const POLL: Duration = Duration::from_millis(10);
const REAP_BOUND: Duration = Duration::from_secs(2);
const MAX_EVENTS: usize = 32;

pub(super) fn child_mode() -> Option<String> {
    std::env::var(CHILD_MODE).ok()
}

pub(super) fn report(progress: &str) {
    println!("{MARKER}{progress}");
    io::stdout().flush().expect("flush probe progress");
}

#[derive(Debug)]
pub(super) struct Observation {
    pub(super) status: ExitStatus,
    pub(super) timed_out: bool,
    pub(super) progress: Vec<String>,
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = reap_within(&mut self.0);
        }
    }
}

fn kill_and_reap(child: &mut Child) -> ExitStatus {
    if let Err(error) = child.kill() {
        return child
            .try_wait()
            .expect("poll probe after kill")
            .unwrap_or_else(|| panic!("kill stalled probe: {error}"));
    }
    reap_within(child)
        .expect("reap killed probe")
        .expect("killed probe did not exit")
}

fn reap_within(child: &mut Child) -> io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + REAP_BOUND;
    loop {
        let status = child.try_wait()?;
        if status.is_some() || Instant::now() >= deadline {
            return Ok(status);
        }
        thread::sleep(POLL);
    }
}

fn join_reader(reader: thread::JoinHandle<()>) {
    let deadline = Instant::now() + REAP_BOUND;
    while !reader.is_finished() {
        assert!(
            Instant::now() < deadline,
            "probe stdout stayed open after exit"
        );
        thread::sleep(POLL);
    }
    reader.join().expect("probe stdout reader");
}

pub(super) fn supervise(
    test: &str,
    mode: &str,
    startup_bound: Duration,
    progress_bound: Duration,
) -> Observation {
    let (_, test) = test.split_once("::").expect("crate-qualified probe name");
    let mut child = ChildGuard(
        Command::new(std::env::current_exe().expect("locate test executable"))
            .args([
                "--exact",
                test,
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_MODE, mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn isolated Whitted probe"),
    );
    let stdout = child.0.stdout.take().expect("pipe probe stdout");
    let (send, receive) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut count = 0;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some((_, progress)) = line.split_once(MARKER) {
                count += 1;
                if count <= MAX_EVENTS && send.send(progress.to_owned()).is_err() {
                    break;
                }
            } else {
                eprintln!("{line}");
            }
        }
    });

    let mut progress = Vec::new();
    let mut deadline = Instant::now() + startup_bound;
    let absolute_deadline = deadline + progress_bound * 3;
    let mut eof = false;
    loop {
        if eof && let Some(status) = child.0.try_wait().expect("poll probe") {
            join_reader(reader);
            return Observation {
                status,
                timed_out: false,
                progress,
            };
        }
        let remaining = deadline
            .min(absolute_deadline)
            .saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            let status = kill_and_reap(&mut child.0);
            join_reader(reader);
            progress.extend(receive.try_iter());
            return Observation {
                status,
                timed_out: true,
                progress,
            };
        }
        if eof {
            thread::sleep(POLL.min(remaining));
            continue;
        }
        match receive.recv_timeout(POLL.min(remaining)) {
            Ok(event) => {
                if mode == "cancel" && event == "ready" {
                    let mut stdin = child.0.stdin.take().expect("pipe probe stdin");
                    stdin.write_all(b"cancel\n").expect("cancel ready probe");
                }
                progress.push(event);
                deadline = Instant::now() + progress_bound;
            }
            Err(RecvTimeoutError::Disconnected) => eof = true,
            Err(RecvTimeoutError::Timeout) => (),
        }
    }
}

#[test]
#[ignore = "launched by the native probe supervisor"]
fn watchdog_fixture_child() {
    let Some(mode) = child_mode() else {
        return;
    };
    report("ready");
    match mode.as_str() {
        "complete" => report("completed"),
        "panic" => {
            // The deliberate panic must not symbolise a backtrace inside the 5 s window.
            crate::renderer::gpu_backend::callback_watchdog::silence_panic(
                "deliberate probe panic after ready",
            );
            panic!("deliberate probe panic after ready");
        }
        "process-prepare" => {
            check_process_prepare();
            report("completed");
        }
        "stall" | "cancel" => {
            let mut command = String::new();
            io::stdin()
                .read_line(&mut command)
                .expect("fixture command");
            assert_eq!(command.trim(), "cancel");
            report("cancelled");
        }
        _ => panic!("unknown fixture mode {mode}"),
    }
}

fn check_process_prepare() {
    use crate::diag::{
        Engine, PrepareStep, clear_prepare, prepare_override, prepare_progress, process_ms,
        set_prepare, set_prepare_override,
    };

    let first = process_ms();
    set_prepare(Engine::PathTraced, PrepareStep::BuildingShaders, 1, 2);
    let initial = prepare_progress();
    assert_eq!(initial.step, PrepareStep::BuildingShaders);
    assert_eq!((initial.done, initial.total), (1, 2));
    assert!((first..=process_ms()).contains(&initial.start_ms));

    set_prepare_override(Some((3, 18)));
    set_prepare(Engine::RayTraced, PrepareStep::Uploading, 7, 9);
    assert_eq!(prepare_override(), Some((3, 18)));
    assert_eq!(prepare_progress().engine, Engine::PathTraced);
    assert_eq!(prepare_progress().done, 3);
    set_prepare_override(None);
    assert_eq!(prepare_override(), None);
    assert_eq!(prepare_progress().engine, Engine::RayTraced);
    assert_eq!(prepare_progress().done, 7);
    clear_prepare(Engine::RayTraced);
    assert_eq!(prepare_progress().step, PrepareStep::Idle);
}

#[test]
fn watchdog_isolates_the_public_prepare_progress_integration() {
    let fixture = concat!(module_path!(), "::watchdog_fixture_child");
    let observed = supervise(
        fixture,
        "process-prepare",
        Duration::from_secs(5),
        Duration::from_secs(5),
    );
    assert!(
        !observed.timed_out && observed.status.success(),
        "{observed:?}"
    );
    assert_eq!(observed.progress, ["ready", "completed"]);
}

/// No wall-clock assert. That the stalled child is reaped is the watchdog's own state:
/// `supervise` returns only after `kill_and_reap` has collected the killed child, so the
/// observation (`timed_out`, a non-success exit status, the one `ready` event seen before the
/// stall) is the proof, and it does not depend on how busy the machine is.
#[test]
fn watchdog_reaps_a_stalled_child_after_observed_progress() {
    let fixture = concat!(module_path!(), "::watchdog_fixture_child");
    let observed = supervise(
        fixture,
        "stall",
        Duration::from_secs(5),
        Duration::from_millis(250),
    );
    assert!(observed.timed_out, "{observed:?}");
    assert!(!observed.status.success(), "{observed:?}");
    assert_eq!(observed.progress, ["ready"]);
}

#[test]
fn watchdog_keeps_completion_cancellation_and_panic_distinct() {
    let fixture = concat!(module_path!(), "::watchdog_fixture_child");
    for (mode, expected_progress, succeeds) in [
        ("complete", vec!["ready", "completed"], true),
        ("cancel", vec!["ready", "cancelled"], true),
        ("panic", vec!["ready"], false),
    ] {
        let observed = supervise(
            fixture,
            mode,
            Duration::from_secs(5),
            Duration::from_secs(5),
        );
        assert!(!observed.timed_out, "{observed:?}");
        assert_eq!(observed.status.success(), succeeds, "{observed:?}");
        assert_eq!(observed.progress, expected_progress, "{observed:?}");
    }
}
