//! Tests of the claim and the completion on the shared state file: starts in processes of their
//! own, a process that dies while it claims, and answers that come back after a later start.
//!
//! The child processes are this test binary running [`child_start`]; they are stopped and let go
//! through their standard input, so no test waits for a time to pass.

use super::{
    tests::{TempDir, release},
    *,
};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
};

/// The variable that makes [`child_start`] act, and names its state file.
const CHILD_STATE: &str = "PLEOCHROMA_UPDATE_TEST_STATE";
/// The clock of the child.
const CHILD_NOW: &str = "PLEOCHROMA_UPDATE_TEST_NOW";
/// Set when the child stops while it claims and again in its request, until told to go on.
const CHILD_HOLD: &str = "PLEOCHROMA_UPDATE_TEST_HOLD";
/// How long a child may stay silent before the test fails instead of hanging.
const SILENCE_LIMIT: Duration = Duration::from_secs(60);
const NOW: u64 = 1_800_000_000;

fn temp_dir(name: &str) -> TempDir {
    TempDir(std::env::temp_dir().join(format!(
        "pleochroma-update-claim-{name}-{}",
        std::process::id()
    )))
}

fn notice_of(version: &str) -> String {
    format!(
        "Pleochroma {version} is available (this is 0.7.2): {RELEASE_PAGE_PREFIX}tag/v{version}"
    )
}

/// A line from the child to the test, marked with `@`.
fn say(line: &str) {
    let mut out = std::io::stdout();
    writeln!(out, "@{line}").unwrap();
    out.flush().unwrap();
}

fn wait_for_go() {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
}

/// One tool start in a process of its own: the production claim, a request that answers 0.8.0.
/// Does nothing unless a test of this file started it.
#[test]
#[ignore = "child process of the claim tests"]
fn child_start() {
    let Some(path) = std::env::var_os(CHILD_STATE).map(PathBuf::from) else {
        return;
    };
    let now: u64 = std::env::var(CHILD_NOW).unwrap().parse().unwrap();
    let hold = std::env::var_os(CHILD_HOLD).is_some();
    let check = start_claiming(
        "t",
        "0.7.2",
        Some(&path),
        move || now,
        move || {
            if hold {
                say("claiming");
                wait_for_go();
            }
        },
        move |_| {
            say("fetching");
            if hold {
                wait_for_go();
            }
            Ok(release("0.8.0"))
        },
    );
    say(&format!(
        "cached={}",
        check.remembered_notice().unwrap_or("none")
    ));
    match check.receiver {
        None => say("no request"),
        Some(receiver) => {
            let answer = receiver.recv().unwrap();
            say(&format!("answer={}", answer.as_deref().unwrap_or("none")));
        }
    }
}

/// A running [`child_start`]; killed when dropped, so a failing test leaves no process behind.
struct Tool {
    process: Child,
    input: ChildStdin,
    lines: mpsc::Receiver<String>,
    seen: Vec<String>,
}

impl Tool {
    fn spawn(path: &Path, now: u64, hold: bool) -> Self {
        let mut command = Command::new(std::env::current_exe().expect("the test binary"));
        command
            .args(["--exact", "tests_claim::child_start", "--ignored"])
            .args(["--nocapture", "--test-threads=1"])
            .env(CHILD_STATE, path)
            .env(CHILD_NOW, now.to_string())
            .env_remove(CHILD_HOLD)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if hold {
            command.env(CHILD_HOLD, "1");
        }
        let mut process = command.spawn().expect("the child starts");
        let input = process.stdin.take().expect("piped input");
        let output = process.stdout.take().expect("piped output");
        let (sender, lines) = mpsc::channel();
        std::thread::Builder::new()
            .name("child-lines".to_owned())
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    // The test harness prints in front of the first marked line.
                    if let Some((_, said)) = line.split_once('@') {
                        let _ = sender.send(said.to_owned());
                    }
                }
            })
            .expect("the reader thread starts");
        Self {
            process,
            input,
            lines,
            seen: Vec::new(),
        }
    }

    /// Waits until the child said `wanted`.
    fn expect(&mut self, wanted: &str) {
        while !self.seen.iter().any(|line| line == wanted) {
            let line = self
                .lines
                .recv_timeout(SILENCE_LIMIT)
                .unwrap_or_else(|error| panic!("no {wanted:?} ({error}) after {:?}", self.seen));
            self.seen.push(line);
        }
    }

    fn go(&mut self) {
        writeln!(self.input).expect("the child reads");
    }

    /// Everything the child said until it ended successfully.
    fn finish(mut self) -> Vec<String> {
        loop {
            match self.lines.recv_timeout(SILENCE_LIMIT) {
                Ok(line) => self.seen.push(line),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    panic!("the child does not end: {:?}", self.seen)
                }
            }
        }
        assert!(self.process.wait().expect("the child ends").success());
        std::mem::take(&mut self.seen)
    }
}

impl Drop for Tool {
    fn drop(&mut self) {
        // Already ended after `finish`; the error of killing it again means nothing.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// two processes that start together on one state file make one request. The
/// first is stopped between reading a due record and writing its start; the second returns with
/// the remembered notice and asks nothing, also while the first request is unanswered. Another
/// state file is not held up. Fails without the lock (the second reads the same due record and
/// asks too) and with a lock the second waits for (it never ends).
#[test]
fn tools_starting_together_make_one_request() {
    let dir = temp_dir("together");
    let path = dir.0.join("update-check.json");
    let elsewhere = dir.0.join("elsewhere").join("update-check.json");
    let due = CliCheckState {
        last_check_unix: NOW - CHECK_INTERVAL_SECS,
        last_seen_tag: Some("v0.7.3".to_owned()),
        ..CliCheckState::default()
    };
    due.save(&path).unwrap();
    due.save(&elsewhere).unwrap();
    let remembered = format!("cached={}", notice_of("0.7.3"));
    let only_the_record = [remembered.clone(), "no request".to_owned()];

    let mut first = Tool::spawn(&path, NOW, true);
    first.expect("claiming");
    assert_eq!(CliCheckState::load(&path), due, "nothing is written yet");
    assert_eq!(Tool::spawn(&path, NOW, false).finish(), only_the_record);

    let apart = Tool::spawn(&elsewhere, NOW, false).finish();
    assert!(apart.contains(&"fetching".to_owned()), "{apart:?}");
    assert!(apart.contains(&format!("answer={}", notice_of("0.8.0"))));

    first.go();
    first.expect("fetching");
    first.expect(&remembered);
    let claimed = CliCheckState {
        last_attempt_unix: NOW,
        attempt_id: 1,
        ..due
    };
    assert_eq!(
        CliCheckState::load(&path),
        claimed,
        "on disk before the request"
    );
    assert_eq!(Tool::spawn(&path, NOW + 1, false).finish(), only_the_record);

    first.go();
    first.expect(&format!("answer={}", notice_of("0.8.0")));
    first.finish();
    assert_eq!(
        CliCheckState::load(&path),
        CliCheckState {
            last_check_unix: NOW,
            last_seen_tag: Some("v0.8.0".to_owned()),
            ..claimed
        }
    );
    assert_eq!(
        Tool::spawn(&path, NOW + 2, false).finish(),
        [
            format!("cached={}", notice_of("0.8.0")),
            "no request".to_owned()
        ]
    );
}

/// a process killed while it holds the lock locks nobody out. Fails when the
/// claim is guarded by something that outlives its process, such as a marker file.
#[test]
fn a_tool_that_dies_while_claiming_locks_nobody_out() {
    let dir = temp_dir("killed");
    let path = dir.0.join("update-check.json");
    let mut holder = Tool::spawn(&path, NOW, true);
    holder.expect("claiming");
    drop(holder);

    let next = start_cli_check_with("t", "0.7.2", Some(&path), NOW, |_| Ok(release("0.8.0")));
    let answer = next.receiver.expect("due and free").recv();
    assert_eq!(answer, Ok(Some(notice_of("0.8.0"))));
    assert_eq!(CliCheckState::load(&path).attempt_id, 1);
}

/// A lock that was let go is free although a second handle of its open file still lives, as
/// in a child process that another thread is just starting. Fails when only closing the file
/// releases the lock: the next start then finds it held and asks nothing.
#[test]
fn a_released_lock_is_free_while_a_second_handle_of_it_lives() {
    let dir = temp_dir("second-handle");
    let path = dir.0.join("update-check.json");
    let lock = super::state::open_lock(&path).unwrap();
    lock.0.lock().unwrap();
    let second = lock.0.try_clone().unwrap();
    drop(lock);
    let next = super::state::open_lock(&path).unwrap();
    assert!(next.0.try_lock().is_ok(), "the released lock is still held");
    drop(second);
}

/// A request that answers `answer` when the gate is opened.
fn held(
    answer: Result<Release, CheckError>,
) -> (
    mpsc::Sender<()>,
    impl FnOnce(&str) -> Result<Release, CheckError> + Send + 'static,
) {
    let (gate, gate_rx) = mpsc::channel::<()>();
    (gate, move |_: &str| {
        let _ = gate_rx.recv();
        answer
    })
}

/// Starts a check at `now` whose request answers when the returned gate is opened.
fn start_held(
    path: &Path,
    now: u64,
    answer: Result<Release, CheckError>,
) -> (mpsc::Sender<()>, mpsc::Receiver<Option<String>>) {
    let (gate, fetch) = held(answer);
    let check = start_cli_check_with("t", "0.7.2", Some(path), now, fetch);
    (gate, check.receiver.expect("a request is due"))
}

/// Opens the gate and returns the answer, which is sent after the record was dealt with.
fn release_and_receive(
    gate: &mpsc::Sender<()>,
    receiver: &mpsc::Receiver<Option<String>>,
) -> Option<String> {
    gate.send(()).unwrap();
    receiver.recv().expect("an answer")
}

/// the first request comes back after the retry an hour later has completed. It
/// changes neither the time, the attempt nor the tag, its own caller is told what the retry saw,
/// and the next day's request is due by the retry's time. Fails when the completion assigns the
/// old time or the old tag, or counts a failed late request.
#[test]
fn a_late_answer_cannot_undo_a_completed_retry() {
    let late_answers = [
        Ok(release("0.8.0")),
        Err(CheckError::Network("late".to_owned())),
    ];
    for (index, late) in late_answers.into_iter().enumerate() {
        let dir = temp_dir(&format!("late-{index}"));
        let path = dir.0.join("update-check.json");
        let retry = NOW + ATTEMPT_RETRY_SECS;
        let (first_gate, first) = start_held(&path, NOW, late);
        let (second_gate, second) = start_held(&path, retry, Ok(release("0.9.0")));
        assert_eq!(
            release_and_receive(&second_gate, &second),
            Some(notice_of("0.9.0"))
        );
        let completed = CliCheckState {
            last_check_unix: retry,
            last_attempt_unix: retry,
            attempt_id: 2,
            last_seen_tag: Some("v0.9.0".to_owned()),
        };
        assert_eq!(CliCheckState::load(&path), completed);

        assert_eq!(
            release_and_receive(&first_gate, &first),
            Some(notice_of("0.9.0"))
        );
        assert_eq!(CliCheckState::load(&path), completed);

        let calls = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&calls);
        let quiet = start_cli_check_with(
            "t",
            "0.7.2",
            Some(&path),
            retry + CHECK_INTERVAL_SECS - 1,
            move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                Err(CheckError::Network("not expected".to_owned()))
            },
        );
        assert!(quiet.receiver.is_none());
        assert_eq!(quiet.finish(), Some(notice_of("0.9.0")));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}

/// the first request is obsolete from the moment the retry starts, also while the
/// retry is unanswered. Fails when only a completed retry rejects it.
#[test]
fn an_answer_is_obsolete_as_soon_as_a_retry_started() {
    let dir = temp_dir("overtaken");
    let path = dir.0.join("update-check.json");
    let retry = NOW + ATTEMPT_RETRY_SECS;
    let (first_gate, first) = start_held(&path, NOW, Ok(release("0.8.0")));
    let (second_gate, second) = start_held(&path, retry, Ok(release("0.9.0")));
    let claimed = CliCheckState {
        last_attempt_unix: retry,
        attempt_id: 2,
        ..CliCheckState::default()
    };
    assert_eq!(release_and_receive(&first_gate, &first), None);
    assert_eq!(CliCheckState::load(&path), claimed);
    assert_eq!(
        release_and_receive(&second_gate, &second),
        Some(notice_of("0.9.0"))
    );
    assert_eq!(CliCheckState::load(&path).last_check_unix, retry);
}

/// a clock set back still counts as due and its answer is recorded with the
/// earlier time; two starts at the same second are told apart by their number. Fails when the
/// completion compares the time of the start only.
#[test]
fn a_clock_set_back_keeps_its_behavior_and_equal_times_are_told_apart() {
    let dir = temp_dir("clock");
    let path = dir.0.join("update-check.json");
    let back = NOW - ATTEMPT_RETRY_SECS;
    let (first_gate, first) = start_held(&path, NOW, Ok(release("0.8.0")));
    let (second_gate, second) = start_held(&path, back, Ok(release("0.8.1")));
    let (third_gate, third) = start_held(&path, NOW, Ok(release("0.9.0")));
    let claimed = CliCheckState {
        last_attempt_unix: NOW,
        attempt_id: 3,
        ..CliCheckState::default()
    };
    assert_eq!(release_and_receive(&first_gate, &first), None);
    assert_eq!(CliCheckState::load(&path), claimed);
    assert_eq!(release_and_receive(&second_gate, &second), None);
    assert_eq!(CliCheckState::load(&path), claimed);
    assert_eq!(
        release_and_receive(&third_gate, &third),
        Some(notice_of("0.9.0"))
    );

    let (gate, earlier) = start_held(&path, back - CHECK_INTERVAL_SECS, Ok(release("0.9.1")));
    assert_eq!(
        release_and_receive(&gate, &earlier),
        Some(notice_of("0.9.1"))
    );
    let record = CliCheckState::load(&path);
    assert_eq!(record.last_check_unix, back - CHECK_INTERVAL_SECS);
    assert_eq!(record.last_seen_tag.as_deref(), Some("v0.9.1"));
}

/// a state file written before attempts were numbered is read, claimed and
/// completed. Fails when the number is required in the file.
#[test]
fn a_record_without_attempt_numbers_is_claimed_and_completed() {
    let dir = temp_dir("older");
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("update-check.json");
    std::fs::write(
        &path,
        r#"{"last_check_unix":5,"last_attempt_unix":7,"last_seen_tag":"v0.7.3"}"#,
    )
    .unwrap();
    let check = start_cli_check_with("t", "0.7.2", Some(&path), NOW, |_| Ok(release("0.8.0")));
    assert_eq!(check.remembered_notice(), Some(notice_of("0.7.3").as_str()));
    let answer = check.receiver.expect("due").recv();
    assert_eq!(answer, Ok(Some(notice_of("0.8.0"))));
    assert_eq!(
        CliCheckState::load(&path),
        CliCheckState {
            last_check_unix: NOW,
            last_attempt_unix: NOW,
            attempt_id: 1,
            last_seen_tag: Some("v0.8.0".to_owned()),
        }
    );
}

/// A clock all callers of a test share; it moves only when the test sets it.
fn shared_clock(time: &Arc<AtomicU64>) -> impl Fn() -> u64 + Send + 'static + use<> {
    let time = Arc::clone(time);
    move || time.load(Ordering::SeqCst)
}

/// A request that counts itself and answers 0.9.0 when the gate is opened.
fn counted_held(
    calls: &Arc<AtomicU32>,
) -> (
    mpsc::Sender<()>,
    impl FnOnce(&str) -> Result<Release, CheckError> + Send + 'static + use<>,
) {
    let (gate, fetch) = held(Ok(release("0.9.0")));
    let calls = Arc::clone(calls);
    (gate, move |agent: &str| {
        calls.fetch_add(1, Ordering::SeqCst);
        fetch(agent)
    })
}

/// A caller that looks at a due record, stalls over a tick and claims only after another has
/// claimed, whose request is still unanswered, asks nothing: one request, the other's attempt
/// stays as written and its answer is published. Fails when the time of the first look also
/// decides the claim: it reads the newer claim as a clock set back and asks again.
#[test]
fn a_caller_overtaken_between_its_look_and_its_claim_asks_nothing() {
    let dir = temp_dir("overtaken-look");
    let path = dir.0.join("update-check.json");
    CliCheckState {
        last_check_unix: NOW - 3 * CHECK_INTERVAL_SECS,
        last_seen_tag: Some("v0.7.3".to_owned()),
        ..CliCheckState::default()
    }
    .save(&path)
    .unwrap();
    let time = Arc::new(AtomicU64::new(NOW));
    let calls = Arc::new(AtomicU32::new(0));
    let (looked, looked_rx) = mpsc::channel();
    let (resume, resume_rx) = mpsc::channel::<()>();
    let (_first_gate, first_fetch) = counted_held(&calls);
    let (second_gate, second_fetch) = counted_held(&calls);

    let (first, second) = std::thread::scope(|scope| {
        let now = shared_clock(&time);
        let reads = AtomicU32::new(0);
        let stalling = move || {
            let seen = now();
            if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                looked.send(()).unwrap();
                resume_rx.recv_timeout(SILENCE_LIMIT).unwrap();
            }
            seen
        };
        let path = &path;
        let first = scope.spawn(move || {
            start_cli_check_clocked("t", "0.7.2", Some(path), stalling, first_fetch)
        });
        looked_rx.recv_timeout(SILENCE_LIMIT).unwrap();
        time.store(NOW + 1, Ordering::SeqCst);
        let second = start_cli_check_clocked(
            "t",
            "0.7.2",
            Some(path),
            shared_clock(&time),
            second_fetch,
        );
        resume.send(()).unwrap();
        (first.join().expect("the first caller ends"), second)
    });

    assert!(first.receiver.is_none(), "the first caller asks nothing");
    assert_eq!(first.finish(), Some(notice_of("0.7.3")));
    let record = CliCheckState::load(&path);
    assert_eq!((record.attempt_id, record.last_attempt_unix), (1, NOW + 1));
    let answer = second.receiver.expect("the second caller asks");
    assert_eq!(
        release_and_receive(&second_gate, &answer),
        Some(notice_of("0.9.0"))
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let record = CliCheckState::load(&path);
    assert_eq!(record.last_check_unix, NOW + 1);
    assert_eq!(record.last_seen_tag.as_deref(), Some("v0.9.0"));
}

/// With a live clock the retry starts exactly at the retry interval and a clock truly set back
/// still counts as due. Another record is not held up, a held lock is not waited for, and
/// without a record the clock is not even read. Fails when the second look at the clock masks a
/// backward change or waits for the lock.
#[test]
fn a_live_clock_keeps_retry_rollback_and_busy_lock_behavior() {
    let dir = temp_dir("live-clock");
    let path = dir.0.join("update-check.json");
    let time = Arc::new(AtomicU64::new(NOW));
    let calls = Arc::new(AtomicU32::new(0));
    let start = |path: &Path| {
        let (gate, fetch) = counted_held(&calls);
        let clock = shared_clock(&time);
        let check = start_cli_check_clocked("t", "0.7.2", Some(path), clock, fetch);
        (gate, check)
    };

    let (_first_gate, first) = start(&path);
    assert!(first.receiver.is_some());
    time.store(NOW + ATTEMPT_RETRY_SECS - 1, Ordering::SeqCst);
    assert!(start(&path).1.receiver.is_none(), "before the interval");
    // The gates are kept, so that no request comes back while the clock is moved.
    let apart = dir.0.join("elsewhere").join("update-check.json");
    let (_apart_gate, other) = start(&apart);
    assert!(other.receiver.is_some(), "another record");
    time.store(NOW + ATTEMPT_RETRY_SECS, Ordering::SeqCst);
    let (_retry_gate, retry) = start(&path);
    assert!(retry.receiver.is_some(), "at the interval");
    time.store(NOW - ATTEMPT_RETRY_SECS, Ordering::SeqCst);
    let (_back_gate, back) = start(&path);
    assert!(back.receiver.is_some(), "set back");
    assert_eq!(CliCheckState::load(&path).attempt_id, 3);

    let lock = std::fs::File::options()
        .write(true)
        .open(path.with_extension("lock"))
        .unwrap();
    lock.lock().unwrap();
    time.store(NOW + 2 * CHECK_INTERVAL_SECS, Ordering::SeqCst);
    assert!(start(&path).1.receiver.is_none(), "the lock is held");
    drop(lock);
    assert_eq!(CliCheckState::load(&path).attempt_id, 3);

    let unrecorded = start_cli_check_clocked(
        "t",
        "0.7.2",
        None,
        || panic!("the clock is not read"),
        |_| Ok(release("0.9.0")),
    );
    assert!(unrecorded.receiver.is_none());
}

/// a record that cannot be locked or written gives no request, because a start
/// that is not on record would be repeated by every tool. Fails when the request runs anyway.
#[test]
fn a_start_that_cannot_be_recorded_asks_nothing() {
    let dir = temp_dir("unwritable");
    std::fs::create_dir_all(&dir.0).unwrap();
    // A file where the folder of the record should be.
    let blocker = dir.0.join("not-a-folder");
    std::fs::write(&blocker, "x").unwrap();
    let check = start_cli_check_with(
        "t",
        "0.7.2",
        Some(&blocker.join("update-check.json")),
        NOW,
        |_| Ok(release("0.8.0")),
    );
    assert!(check.receiver.is_none());
}
