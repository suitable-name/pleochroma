//! The start-up order of the process, run through
//! `cli::run_process` with steps that record what happens. The same function is what `main`
//! calls with the real steps, so these are the real order and the real failure reports.

use crate::{
    cli::{
        AttachOutcome, ConsoleStep, FailureSink, GlobalFlags, HelpTopic, LogStream, ParentConsole,
        StartSteps, UpdateCheck, WindowEnd, run_process, start_notice,
    },
    radv_workaround,
};
use std::{cell::RefCell, ffi::OsString, path::Path, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;

const NOTICE: &str = "Pleochroma 0.7.3 is available (this is 0.7.2): https://example.test";

/// Everything one fake start can be told, and the shared record of what happened.
struct Rec {
    log: Log,
    radv_env: Option<&'static str>,
    remembered: Option<&'static str>,
    window_end: WindowEnd,
}

impl Rec {
    fn new() -> Self {
        Self {
            log: Log::default(),
            radv_env: None,
            remembered: None,
            window_end: WindowEnd::Closed,
        }
    }

    fn push(&self, line: String) {
        self.log.borrow_mut().push(line);
    }
}

struct FakeCheck {
    log: Log,
    remembered: Option<&'static str>,
}

impl UpdateCheck for FakeCheck {
    fn remembered_notice(&self) -> Option<&str> {
        self.remembered
    }

    fn finish(self: Box<Self>) -> Option<String> {
        self.log.borrow_mut().push("check finish".to_owned());
        self.remembered.map(str::to_owned)
    }
}

impl StartSteps for Rec {
    fn stdout(&self, text: &str) {
        self.push(format!("stdout: {text}"));
    }

    fn take_radv_setting(&self, argv: &mut Vec<String>) -> Result<Option<bool>, String> {
        let env = self.radv_env.map(OsString::from);
        // `acts` is true: the platform question is not what this test is about.
        radv_workaround::take_setting_for(argv, env.as_deref(), true)
    }

    fn take_update_flag(&self, argv: &mut Vec<String>) -> bool {
        pleochroma_update::take_update_check(argv, None)
    }

    fn settings_allow_update_check(&self, _globals: &GlobalFlags, window: bool) -> bool {
        self.push(format!("settings window={window}"));
        true
    }

    fn install_tracing(&self, _globals: &GlobalFlags, window: bool, long: bool, stream: LogStream) {
        self.push(format!(
            "tracing window={window} long={long} stream={stream:?}"
        ));
    }

    fn log_console(&self, step: ConsoleStep) {
        self.push(format!("console {step:?}"));
    }

    fn start_update_check(&self, wanted: bool, window: bool) -> Option<Box<dyn UpdateCheck>> {
        self.push(format!("update_check wanted={wanted} window={window}"));
        wanted.then(|| {
            Box::new(FakeCheck {
                log: Rc::clone(&self.log),
                remembered: self.remembered,
            }) as Box<dyn UpdateCheck>
        })
    }

    fn warn(&self, text: &str) {
        self.push(format!("warn: {text}"));
    }

    fn log_info(&self, line: &str) {
        self.push(format!("info: {line}"));
    }

    fn run_window(&self, _globals: &GlobalFlags) -> WindowEnd {
        self.push("run_window".to_owned());
        self.window_end.clone()
    }

    fn run_command(&self, _command: crate::cli::Command, _config: Option<&Path>, _argv: &[String]) {
        // The Ctrl-C handler of `serve` is installed in here.
        self.push("run_command".to_owned());
    }
}

/// The failure sink writes into the same record, so the order across steps shows.
struct Sink(Log);

impl FailureSink for Sink {
    fn stderr(&self, text: &str) {
        self.0.borrow_mut().push(format!("sink stderr: {text}"));
    }
    fn log_error(&self, text: &str) {
        self.0.borrow_mut().push(format!("sink log: {text}"));
    }
    fn dialog(&self, text: &str) {
        self.0.borrow_mut().push(format!("sink dialog: {text}"));
    }
}

/// A console that records its attach into the same record.
struct Console(Log);

impl ParentConsole for Console {
    fn attach_to_parent(&self) -> AttachOutcome {
        self.0.borrow_mut().push("attach".to_owned());
        AttachOutcome::Attached
    }
}

/// Runs the start on `line` and returns the exit status and the record.
fn go(rec: &Rec, gui: bool, line: &[&str]) -> (i32, Vec<String>) {
    let argv = line.iter().map(ToString::to_string).collect();
    let code = run_process(
        argv,
        gui,
        rec,
        &Sink(Rc::clone(&rec.log)),
        &Console(Rc::clone(&rec.log)),
        |radv| {
            rec.push(format!("gpu radv={radv:?}"));
            || rec.push("gpu status".to_owned())
        },
    );
    (code, rec.log.borrow().clone())
}

fn position(log: &[String], what: &str) -> usize {
    log.iter()
        .position(|line| line.starts_with(what))
        .unwrap_or_else(|| panic!("no {what:?} in {log:#?}"))
}

fn has(log: &[String], what: &str) -> bool {
    log.iter().any(|line| line.starts_with(what))
}

/// Help, a typo, the version and the licenses are answered before the log, the GPU
/// environment, the update check and the command start. `serve --help --config x` names a
/// config file but is no command that runs, so no log (and so no folder) is asked for.
#[test]
fn help_a_typo_the_version_and_the_licenses_start_nothing() {
    for line in [
        &["--help"][..],
        &["serve", "--help", "--config", "c.toml"],
        &["--headless", "serve", "--help"],
        &["serve", "--bogus", "--config", "c.toml"],
        &["frobnicate"],
        &["--version"],
        &["--licenses"],
    ] {
        let rec = Rec::new();
        let (_, log) = go(&rec, false, line);
        for started in [
            "settings",
            "tracing",
            "gpu",
            "update_check",
            "run_command",
            "warn",
            "info",
        ] {
            assert!(!has(&log, started), "{line:?} started {started}: {log:#?}");
        }
    }
}

/// A help page goes to standard output as exactly the page; a typo goes to standard
/// error with the page of the command it names, status 2.
#[test]
fn a_help_page_is_exactly_the_page_and_a_typo_is_refused_with_status_2() {
    let (code, log) = go(
        &Rec::new(),
        false,
        &["serve", "--help", "--config", "c.toml"],
    );
    assert_eq!(code, 0);
    assert_eq!(
        *log.last().expect("an answer"),
        format!("stdout: {}", HelpTopic::Serve.usage())
    );
    assert_eq!(log.len(), 2, "attach, then the page: {log:#?}");

    let (code, log) = go(&Rec::new(), false, &["serve", "--bogus"]);
    assert_eq!(code, 2);
    let failure = log.last().expect("a refusal");
    assert!(failure.starts_with("sink stderr: error: "), "{failure}");
    assert!(failure.contains("--bogus"), "{failure}");
    assert!(failure.ends_with(HelpTopic::Serve.usage()), "{failure}");
    assert!(
        !has(&log, "stdout"),
        "a refusal prints nothing on standard output"
    );
}

/// A configured headless renderer prepares the GPU before file logging or the update check
/// can start a thread, then reports its status through the installed subscriber.
#[test]
fn serve_prepares_the_gpu_before_file_logging_and_the_update_check() {
    let mut rec = Rec::new();
    rec.radv_env = Some("on");
    let (code, log) = go(
        &rec,
        false,
        &[
            "--headless",
            "--config",
            "worker.toml",
            "serve",
            "--insecure-no-tls",
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(
        log,
        [
            "attach",
            "gpu radv=Some(true)",
            "settings window=false",
            "tracing window=false long=true stream=Stdout",
            "console Attached",
            "gpu status",
            "update_check wanted=true window=false",
            "run_command",
        ]
    );
}

/// An explicit off switch still reports the outcome and selects a pipeline cache before a
/// one-shot renderer runs. Its log keeps standard output free for the result.
#[cfg(feature = "worker")]
#[test]
fn render_with_radv_off_reports_gpu_status_after_stderr_logging_is_ready() {
    let (code, log) = go(
        &Rec::new(),
        false,
        &[
            "--headless",
            "--radv-workaround=off",
            "render",
            "--scene",
            "s.json",
            "--out",
            "o.png",
            "--width",
            "8",
            "--height",
            "8",
            "--samples",
            "1",
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(
        log,
        [
            "attach",
            "gpu radv=Some(false)",
            "settings window=false",
            "tracing window=false long=false stream=Stderr",
            "console Attached",
            "gpu status",
            "update_check wanted=true window=false",
            "run_command",
            "check finish",
        ]
    );
}

/// The console attach comes before the command body (where `serve` installs the
/// Ctrl-C handler), on the Windows path through the fake console; a window run never attaches.
#[test]
fn the_console_is_attached_before_the_ctrl_c_handler_is_installed() {
    let (_, log) = go(
        &Rec::new(),
        false,
        &["--headless", "serve", "--insecure-no-tls"],
    );
    assert!(
        position(&log, "attach") < position(&log, "run_command"),
        "{log:#?}"
    );
    let (_, log) = go(&Rec::new(), true, &[]);
    assert!(!has(&log, "attach"), "{log:#?}");
}

/// A command that cannot render never sets up the GPU environment; a one-shot command logs to
/// standard error and asks for no log file.
#[test]
fn cert_init_has_no_gpu_environment_and_logs_to_standard_error() {
    let (code, log) = go(
        &Rec::new(),
        false,
        &[
            "--headless",
            "--radv-workaround=on",
            "cert",
            "init",
            "--dir",
            "pki",
        ],
    );
    assert_eq!(code, 0);
    assert!(!has(&log, "gpu"), "{log:#?}");
    assert!(
        log.contains(&"tracing window=false long=false stream=Stderr".to_owned()),
        "{log:#?}"
    );
}

/// Window startup prepares the GPU before file logging and the update check, then reports
/// its status through the installed subscriber. It never attaches to a console.
#[test]
fn a_window_prepares_the_gpu_before_file_logging_and_the_update_check() {
    let (code, log) = go(&Rec::new(), true, &[]);
    assert_eq!(code, 0);
    assert_eq!(
        log,
        [
            "gpu radv=None",
            "settings window=true",
            "tracing window=true long=true stream=Stdout",
            "console Skipped",
            "gpu status",
            "update_check wanted=true window=true",
            "run_window",
        ]
    );
}

/// An invalid switch stops GPU startup. The window installs its log so the error goes to
/// both the log and a message box, without starting the update check or opening the window.
#[test]
fn an_invalid_radv_switch_in_a_window_run_only_starts_logging_and_reports_the_error() {
    for (line, radv_env, setting) in [
        (&[][..], Some("sometimes"), "PLEOCHROMA_RADV_WORKAROUND"),
        (&["--radv-workaround=bad"][..], None, "--radv-workaround"),
    ] {
        let mut rec = Rec::new();
        rec.radv_env = radv_env;
        let (code, log) = go(&rec, true, line);
        assert_eq!(code, 2);
        assert_eq!(log.len(), 3, "{log:#?}");
        assert!(log[0].starts_with("tracing window=true"), "{log:#?}");
        assert!(log[1].starts_with("sink log: ") && log[1].contains(setting));
        assert_eq!(log[2], log[1].replace("sink log: ", "sink dialog: "));
    }
}

/// The same bad variable on a command line is standard error with the usage page, no
/// log, no box.
#[test]
fn a_bad_radv_variable_on_a_command_line_stays_on_standard_error() {
    let mut rec = Rec::new();
    rec.radv_env = Some("sometimes");
    let (code, log) = go(&rec, false, &["--headless", "serve"]);
    assert_eq!(code, 2);
    assert_eq!(log.len(), 1, "{log:#?}");
    assert!(log[0].starts_with("sink stderr: error: "), "{log:#?}");
    assert!(log[0].ends_with(HelpTopic::Serve.usage()), "{log:#?}");
}

/// A bad `PLEOCHROMA_RADV_WORKAROUND` does not stop a help page: the page is printed and the
/// status is 0, with nothing else started.
#[test]
fn a_bad_radv_variable_does_not_stop_the_help_page() {
    for line in [
        &["--help"][..],
        &["serve", "--help"],
        &["--no-update-check", "cert", "init", "--help"],
    ] {
        let mut rec = Rec::new();
        rec.radv_env = Some("sometimes");
        let (code, log) = go(&rec, false, line);
        assert_eq!(code, 0, "{line:?}: {log:#?}");
        assert_eq!(log.len(), 2, "attach, then the page: {log:#?}");
        assert!(log[1].starts_with("stdout: "), "{line:?}: {log:#?}");
        assert!(!has(&log, "sink"), "{line:?}: {log:#?}");
    }
}

/// A usage error of the line is reported as that usage error, not as the bad variable.
#[test]
fn a_bad_radv_variable_does_not_hide_a_usage_error() {
    let mut rec = Rec::new();
    rec.radv_env = Some("sometimes");
    let (code, log) = go(&rec, false, &["serve", "--bogus"]);
    assert_eq!(code, 2);
    let failure = log.last().expect("a refusal");
    assert!(failure.starts_with("sink stderr: error: "), "{log:#?}");
    assert!(failure.contains("--bogus"), "{log:#?}");
    assert!(!failure.contains("PLEOCHROMA_RADV_WORKAROUND"), "{log:#?}");
}

/// How a window run ends decides the status and where a failure goes: a failure that
/// cannot be shown by a window goes to the log and a message box, no display to standard error.
#[test]
fn a_window_that_fails_reaches_the_log_and_the_dialog_not_standard_error() {
    let mut rec = Rec::new();
    rec.window_end = WindowEnd::Failed("no usable graphics".to_owned());
    let (code, log) = go(&rec, true, &[]);
    assert_eq!(code, 1);
    assert_eq!(log[log.len() - 2], "sink log: no usable graphics");
    assert_eq!(log[log.len() - 1], "sink dialog: no usable graphics");
    assert!(!has(&log, "sink stderr"), "{log:#?}");

    let mut rec = Rec::new();
    rec.window_end = WindowEnd::NoDisplay("no X".to_owned());
    let (code, log) = go(&rec, true, &[]);
    assert_eq!(code, 2);
    let hint = log.last().expect("a hint");
    assert!(hint.starts_with("sink stderr: No display found"), "{hint}");
    assert!(hint.contains("(no X)"), "{hint}");
}

/// A bad global flag ends the run with the usage page and status 2, before anything starts.
#[test]
fn a_global_flag_without_its_value_is_refused_before_anything_starts() {
    let (code, log) = go(&Rec::new(), false, &["serve", "--config"]);
    assert_eq!(code, 2);
    assert_eq!(log.len(), 1, "{log:#?}");
    assert!(
        log[0].starts_with("sink stderr: error: --config needs a file path"),
        "{log:#?}"
    );
}

/// `serve` logs the remembered notice at start, before the command body; it is not
/// repeated at the end (the command ends only by a signal).
#[test]
fn serve_logs_the_remembered_notice_before_the_command_body() {
    let mut rec = Rec::new();
    rec.remembered = Some(NOTICE);
    let (_, log) = go(&rec, false, &["--headless", "serve", "--insecure-no-tls"]);
    let info = format!("info: {NOTICE}");
    assert_eq!(
        log.iter().filter(|line| **line == info).count(),
        1,
        "{log:#?}"
    );
    assert!(
        position(&log, "info") < position(&log, "run_command"),
        "{log:#?}"
    );
    assert!(!has(&log, "check finish"), "{log:#?}");
}

/// A one-shot command prints its notice at the end, after the command body.
#[test]
fn a_one_shot_command_logs_the_notice_after_the_command_body() {
    let mut rec = Rec::new();
    rec.remembered = Some(NOTICE);
    let (_, log) = go(&rec, false, &["--headless", "cert", "init", "--dir", "pki"]);
    assert!(
        position(&log, "run_command") < position(&log, "info"),
        "{log:#?}"
    );
    assert_eq!(
        log.iter().filter(|line| line.starts_with("info")).count(),
        1
    );
}

/// `--no-update-check` stops the check from being asked for at all.
#[test]
fn no_update_check_switch_skips_the_check() {
    let (_, log) = go(
        &Rec::new(),
        false,
        &["--no-update-check", "--headless", "serve"],
    );
    assert!(
        log.contains(&"update_check wanted=false window=false".to_owned()),
        "{log:#?}"
    );
}

/// A command given without `--headless` in a build with a window still runs, with the
/// deprecation warning before the body; with `--headless` there is none.
#[test]
fn a_bare_command_in_a_window_build_warns_before_it_runs() {
    let (_, log) = go(&Rec::new(), true, &["serve", "--insecure-no-tls"]);
    assert!(position(&log, "warn: warning: \"serve\"") < position(&log, "run_command"));
    let (_, log) = go(
        &Rec::new(),
        true,
        &["--headless", "serve", "--insecure-no-tls"],
    );
    assert!(!has(&log, "warn"), "{log:#?}");
    let (_, log) = go(&Rec::new(), false, &["serve", "--insecure-no-tls"]);
    assert!(
        !has(&log, "warn"),
        "a build without a window never warns: {log:#?}"
    );
}

/// The arguments of one-shot and long-running lines the two tests below run.
#[cfg(feature = "worker")]
const JOIN_LINE: &[&str] = &["--headless", "join", "127.0.0.1:7880"];

/// The GPU environment step runs for `render`, `serve`, `join` and the window, and for
/// no other command. Fails when one of them drops out of `Command::renders`.
#[cfg(feature = "worker")]
#[test]
fn only_the_commands_that_render_and_the_window_prepare_the_gpu() {
    let render: &[&str] = &[
        "--headless",
        "render",
        "--scene",
        "s.json",
        "--out",
        "o.png",
        "--width",
        "8",
        "--height",
        "8",
        "--samples",
        "1",
    ];
    for line in [render, &["--headless", "serve"], JOIN_LINE] {
        let (_, log) = go(&Rec::new(), false, line);
        assert!(has(&log, "gpu radv="), "{line:?}: {log:#?}");
    }
    let (_, log) = go(&Rec::new(), true, &[]);
    assert!(has(&log, "gpu radv="), "the window: {log:#?}");
    for line in [
        &["--headless", "cert", "init", "--dir", "pki"][..],
        &[
            "--headless",
            "cert",
            "claim",
            "--token",
            "GV1-abc",
            "--addr",
            "127.0.0.1:7879",
            "--out",
            "bundle",
        ],
    ] {
        let (_, log) = go(&Rec::new(), false, line);
        assert!(!has(&log, "gpu"), "{line:?}: {log:#?}");
    }
}

/// `serve` and `join` keep the log on standard output and log the
/// remembered notice before the command body runs.
#[cfg(feature = "worker")]
#[test]
fn serve_and_join_log_to_standard_output_and_log_the_notice_before_they_run() {
    for line in [&["--headless", "serve"][..], JOIN_LINE] {
        let mut rec = Rec::new();
        rec.remembered = Some(NOTICE);
        let (_, log) = go(&rec, false, line);
        assert!(
            log.contains(&"tracing window=false long=true stream=Stdout".to_owned()),
            "{line:?}: {log:#?}"
        );
        assert!(
            position(&log, "info: ") < position(&log, "run_command"),
            "{line:?}: {log:#?}"
        );
    }
}

#[test]
fn serve_and_join_log_the_remembered_notice_at_start() {
    assert_eq!(start_notice(Some(NOTICE), true), Some(NOTICE));
}

#[test]
fn a_one_shot_command_prints_its_notice_at_the_end_not_at_start() {
    assert_eq!(start_notice(Some(NOTICE), false), None);
}

#[test]
fn no_remembered_notice_logs_nothing_at_start() {
    assert_eq!(start_notice(None, true), None);
}
