//! The update check through the real start of the program (`cli::run_process`), with a state
//! file, a clock, a request and a report of the test's own.
//!
//! The request holds the end of a channel: receiving from it says whether the request ran or was
//! thrown away unused, without waiting for a time to pass.

use crate::{
    cli::{
        AttachOutcome, Command, ConsoleStep, FailureSink, GlobalFlags, LogStream, ParentConsole,
        StartSteps, UpdateCheck, UpdateSources, WindowEnd, run_process,
        settings_allow_update_check, start_update_check,
    },
    test_support::TempDir,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

/// How long a wait may last before the test fails instead of hanging.
const LIMIT: Duration = Duration::from_secs(60);
const NOW: u64 = 1_800_000_000;
const DAY: u64 = 24 * 60 * 60;

fn notice(version: &str) -> String {
    format!(
        "Pleochroma {version} is available (this is {}): \
         https://github.com/suitable-name/pleochroma/releases/tag/v{version}",
        env!("CARGO_PKG_VERSION")
    )
}

/// One start of the program.
struct Start {
    state: PathBuf,
    now: u64,
    asked: RefCell<Option<mpsc::Sender<()>>>,
    gate: RefCell<Option<mpsc::Receiver<()>>>,
    told: RefCell<Option<mpsc::Sender<String>>>,
    log: RefCell<Vec<String>>,
}

impl StartSteps for Start {
    fn stdout(&self, _text: &str) {}

    fn take_radv_setting(&self, _argv: &mut Vec<String>) -> Result<Option<bool>, String> {
        Ok(None)
    }

    fn take_update_flag(&self, argv: &mut Vec<String>) -> bool {
        pleochroma_update::take_update_check(argv, None)
    }

    fn settings_allow_update_check(&self, globals: &GlobalFlags, window: bool) -> bool {
        settings_allow_update_check(globals, window)
    }

    fn install_tracing(&self, _: &GlobalFlags, _: bool, _: bool, _: LogStream) {}

    fn log_console(&self, _step: ConsoleStep) {}

    fn start_update_check(&self, wanted: bool, window: bool) -> Option<Box<dyn UpdateCheck>> {
        let asked = self.asked.take().expect("one check per start");
        let gate = self.gate.take();
        let told = self.told.take().expect("one check per start");
        let sources = UpdateSources {
            state_path: Some(self.state.clone()),
            clock: || self.now,
            fetch: move |_: &str| {
                let _ = asked.send(());
                if let Some(gate) = gate {
                    let _ = gate.recv_timeout(LIMIT);
                }
                pleochroma_update::parse_release(r#"{"tag_name":"v999.0.0"}"#)
            },
            report: move |line| {
                let _ = told.send(line);
            },
        };
        start_update_check(wanted, window, sources)
    }

    fn warn(&self, _text: &str) {}

    fn log_info(&self, line: &str) {
        self.log.borrow_mut().push(line.to_owned());
    }

    fn run_window(&self, _globals: &GlobalFlags) -> WindowEnd {
        self.log.borrow_mut().push("window runs".to_owned());
        WindowEnd::Closed
    }

    fn run_command(&self, _command: Command, _config: Option<&Path>, _argv: &[String]) {}
}

struct Quiet;

impl FailureSink for Quiet {
    fn stderr(&self, text: &str) {
        panic!("unexpected failure: {text}");
    }
    fn log_error(&self, text: &str) {
        panic!("unexpected failure: {text}");
    }
    fn dialog(&self, text: &str) {
        panic!("unexpected failure: {text}");
    }
}

impl ParentConsole for Quiet {
    fn attach_to_parent(&self) -> AttachOutcome {
        AttachOutcome::Attached
    }
}

/// What a start left to look at.
struct Ran {
    asked: mpsc::Receiver<()>,
    told: mpsc::Receiver<String>,
    log: Vec<String>,
}

/// Runs the start of a build with a window on `line`; a `gate` holds its request.
fn run(state: &Path, now: u64, line: &[&str], gate: Option<mpsc::Receiver<()>>) -> Ran {
    let (asked, asked_rx) = mpsc::channel();
    let (told, told_rx) = mpsc::channel();
    let start = Start {
        state: state.to_path_buf(),
        now,
        asked: RefCell::new(Some(asked)),
        gate: RefCell::new(gate),
        told: RefCell::new(Some(told)),
        log: RefCell::default(),
    };
    let argv = line.iter().map(ToString::to_string).collect();
    let code = run_process(argv, true, &start, &Quiet, &Quiet, |_| || {});
    assert_eq!(code, 0, "{line:?}");
    // A check that was never started is dropped here, and with it both channel ends.
    let log = start.log.borrow().clone();
    drop(start);
    Ran {
        asked: asked_rx,
        told: told_rx,
        log,
    }
}

/// The request did not run: it was thrown away unused.
fn assert_not_asked(ran: &Ran) {
    assert_eq!(
        ran.asked.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}

/// Two window starts within a day make one request, the window runs while it is
/// unanswered, the fresh notice is told once and later starts, with a window or without, say the
/// remembered one; the next day asks again. Fails when the window gets no state file or a new
/// one per start, waits for the request, or does not report.
#[test]
fn window_starts_ask_once_a_day_and_report_once() {
    let dir = TempDir::new("window-daily");
    let config = dir.join("coordinator.toml");
    std::fs::write(&config, "update_check = true\n").unwrap();
    let state = dir.join("update-check.json");
    std::fs::write(&state, r#"{"last_seen_tag":"v998.0.0"}"#).unwrap();
    let window = ["--config", config.to_str().unwrap()];

    let (open, gate) = mpsc::channel();
    let first = run(&state, NOW, &window, Some(gate));
    assert_eq!(first.log, ["window runs"], "while the request is held");
    assert_eq!(first.asked.recv_timeout(LIMIT), Ok(()));
    assert_eq!(first.told.try_recv(), Err(mpsc::TryRecvError::Empty));

    let second = run(&state, NOW + 60, &window, None);
    assert_not_asked(&second);
    assert_eq!(second.told.try_recv(), Ok(notice("998.0.0")));
    assert_eq!(second.log, ["window runs"]);

    open.send(()).unwrap();
    assert_eq!(first.told.recv_timeout(LIMIT), Ok(notice("999.0.0")));
    assert_eq!(
        first.told.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "told once"
    );

    let third = run(&state, NOW + DAY - 1, &window, None);
    assert_not_asked(&third);
    assert_eq!(third.told.try_recv(), Ok(notice("999.0.0")));

    let config_text = config.to_str().unwrap();
    let command = [
        "--headless",
        "--config",
        config_text,
        "cert",
        "init",
        "--dir",
        "pki",
    ];
    let headless = run(&state, NOW + DAY - 1, &command, None);
    assert_not_asked(&headless);
    assert_eq!(
        headless.log,
        [notice("999.0.0")],
        "at the end of the command"
    );
    assert_eq!(
        headless.told.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    );

    let next_day = run(&state, NOW + DAY, &window, None);
    assert_eq!(next_day.asked.recv_timeout(LIMIT), Ok(()));
    assert_eq!(next_day.told.recv_timeout(LIMIT), Ok(notice("999.0.0")));
}

/// A start that another tool overtakes between its look at the record and its claim asks
/// nothing and leaves the other's claim as written. Fails when the start hands over one fixed
/// time: the newer claim then reads as a clock set back.
#[test]
fn a_start_overtaken_before_its_claim_asks_nothing() {
    let dir = TempDir::new("window-overtaken");
    let state = dir.join("update-check.json");
    std::fs::write(&state, r#"{"last_seen_tag":"v998.0.0"}"#).unwrap();
    let other = format!(
        r#"{{"last_attempt_unix":{},"attempt_id":4,"last_seen_tag":"v998.0.0"}}"#,
        NOW + 1
    );
    let reads = Cell::new(0);
    let (asked, asked_rx) = mpsc::channel();
    let sources = UpdateSources {
        state_path: Some(state.clone()),
        clock: || {
            if reads.replace(reads.get() + 1) == 0 {
                std::fs::write(&state, &other).unwrap();
                NOW
            } else {
                NOW + 1
            }
        },
        fetch: move |_: &str| {
            let _ = asked.send(());
            pleochroma_update::parse_release(r#"{"tag_name":"v999.0.0"}"#)
        },
        report: |_: String| {},
    };
    let check = start_update_check(true, false, sources).expect("a command keeps the check");
    assert_eq!(check.finish(), Some(notice("998.0.0")));
    assert_eq!(
        asked_rx.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert_eq!(std::fs::read_to_string(&state).unwrap(), other);
}

/// The setting turned off and the switch ask nothing and write nothing, also with
/// an empty state where a request would be due. Fails when the window's start skips the settings
/// or the switch.
#[test]
fn a_window_with_the_check_off_asks_nothing() {
    let dir = TempDir::new("window-off");
    // The keys of the settings file stand at its top level (the switch groups are written
    // flat); a key inside a table is not read.
    let off = dir.join("off.toml");
    std::fs::write(&off, "update_check = false\n").unwrap();
    let on = dir.join("on.toml");
    std::fs::write(&on, "update_check = true\n").unwrap();
    let state = dir.join("update-check.json");
    for line in [
        &["--config", off.to_str().unwrap()][..],
        &["--no-update-check", "--config", on.to_str().unwrap()],
    ] {
        let ran = run(&state, NOW, line, None);
        assert_not_asked(&ran);
        assert_eq!(ran.told.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert_eq!(ran.log, ["window runs"], "{line:?}");
        assert!(!state.exists(), "{line:?} wrote the record");
    }
    // Control: with the setting on the same empty state is due.
    let ran = run(&state, NOW, &["--config", on.to_str().unwrap()], None);
    assert_eq!(ran.asked.recv_timeout(LIMIT), Ok(()));
    assert_eq!(ran.told.recv_timeout(LIMIT), Ok(notice("999.0.0")));
}
