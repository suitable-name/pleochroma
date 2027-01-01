//! The start-up sequence of the process, as code that a test can run with fake steps.
//!
//! The global flags are taken out first. The version and licenses need no other startup work.
//! The RADV and update switches are read, and a headless run attaches to the parent console
//! before parsing the command. Help and headless usage errors start no log file, GPU
//! environment or update check. An invalid window switch starts the log for the error.
//!
//! The window and commands that can render prepare the GPU environment before file logging or
//! the update check can start a thread. Once the log is ready, startup reports the outcome and
//! configures the pipeline cache, starts the update check and runs the window or command.

use super::{
    Answer, Command, ConsoleStep, FailureSink, GlobalFlags, HelpTopic, LaunchMode, LogStream,
    ParentConsole, Plan, bare_command, launch_mode_for, licenses_text, plan, report_start_failure,
    run_after_attach, take_global_flags, version_line, wants_licenses, wants_version,
};
use std::path::Path;

/// How the window run ended, as far as the exit status and the failure report need it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowEnd {
    /// The window ran and closed, or another window of the same data folder took over.
    Closed,
    /// There is no display (the detail is the system's words).
    NoDisplay(String),
    /// The window could not start (the message).
    Failed(String),
}

/// The exit status of a window run, after its failure (if any) was reported.
///
/// It is 0 after a normal run, 2 when there is no display (with the hint), 1 for any other failure. A failed window
/// has no standard error to rely on, so it goes to the log and a message box.
pub fn window_exit_code(end: WindowEnd, sink: &dyn FailureSink) -> i32 {
    match end {
        WindowEnd::Closed => 0,
        WindowEnd::NoDisplay(detail) => {
            sink.stderr(&format!(
                "No display found. On servers run \"pleochroma-worker --headless serve …\"\n({detail})\n"
            ));
            2
        }
        WindowEnd::Failed(message) => {
            report_start_failure(true, &message, "", sink);
            1
        }
    }
}

/// The update check a command-line run started: it never waits.
pub trait UpdateCheck {
    /// The remembered notice of an earlier check, if a newer release is known.
    fn remembered_notice(&self) -> Option<&str>;
    /// The notice the check has an answer for without waiting.
    fn finish(self: Box<Self>) -> Option<String>;
}

/// The effects of a start, one method each, so a test can record their order.
pub trait StartSteps {
    /// Text for standard output (a version line, a help page).
    fn stdout(&self, text: &str);
    /// Takes the RADV switch out of `argv`; nothing is applied. An error is a bad value.
    ///
    /// # Errors
    ///
    /// The message of a bad flag value, or of a bad variable where the switch acts.
    fn take_radv_setting(&self, argv: &mut Vec<String>) -> Result<Option<bool>, String>;
    /// Takes `--no-update-check` out of `argv` and says whether the check may start.
    fn take_update_flag(&self, argv: &mut Vec<String>) -> bool;
    /// Whether the settings allow the update check.
    fn settings_allow_update_check(&self, globals: &GlobalFlags, window: bool) -> bool;
    /// Installs the log (the file only when `window` or `long` and a folder is known).
    fn install_tracing(&self, globals: &GlobalFlags, window: bool, long: bool, stream: LogStream);
    /// Logs what the console step did.
    fn log_console(&self, step: ConsoleStep);
    /// Starts the update check (the daily check; the window logs the notice when it is known, a
    /// command at its end).
    fn start_update_check(&self, wanted: bool, window: bool) -> Option<Box<dyn UpdateCheck>>;
    /// A warning on standard error (the deprecation of a command without `--headless`).
    fn warn(&self, text: &str);
    /// One info line of the log.
    fn log_info(&self, line: &str);
    /// Runs the window until it closes.
    fn run_window(&self, globals: &GlobalFlags) -> WindowEnd;
    /// Runs the command body; this is where the Ctrl-C handlers get installed.
    fn run_command(&self, command: Command, config: Option<&Path>, argv: &[String]);
}

/// The notice a long-running command (`serve`, `join`) logs at start.
///
/// It is the remembered record's line, so a service journal shows it. Such a command ends only by an error or a signal, so
/// the end-of-command notice never appears for it. A one-shot command prints at its end.
#[must_use]
pub fn start_notice(remembered: Option<&str>, runs_long: bool) -> Option<&str> {
    remembered.filter(|_| runs_long)
}

/// The command line after the switches were taken out, and what they said.
struct StartLine {
    globals: GlobalFlags,
    argv: Vec<String>,
    window: bool,
    radv: Option<bool>,
    update_wanted: bool,
}

/// Runs startup on the arguments after the program name and returns the exit status.
/// `gui` says whether this build has a window.
///
/// Calls `prepare_gpu` at most once, for a window or a valid command that can render. This
/// follows switch parsing and the console step, before reading settings, installing tracing
/// or starting the update check. Its returned callback runs once tracing is installed.
pub fn run_process<F: FnOnce()>(
    mut argv: Vec<String>,
    gui: bool,
    steps: &dyn StartSteps,
    sink: &dyn FailureSink,
    console: &dyn ParentConsole,
    prepare_gpu: impl FnOnce(Option<bool>) -> F,
) -> i32 {
    // `--headless`, `--minimized` and `--config` may stand anywhere: they are removed first,
    // so the parser (and the usage page of an error) sees the line as it always was.
    let globals = match take_global_flags(&mut argv) {
        Ok(globals) => globals,
        Err(message) => {
            report_start_failure(false, &message, HelpTopic::from_argv(&argv).usage(), sink);
            return 2;
        }
    };
    // `--version` and `--licenses` are answered before anything can reach standard output.
    if wants_version(&argv) {
        steps.stdout(&format!("{}\n", version_line()));
        return 0;
    }
    if wants_licenses(&argv) {
        steps.stdout(&licenses_text());
        return 0;
    }
    let window = launch_mode_for(gui, &globals, &argv) == LaunchMode::Gui;
    let radv = match steps.take_radv_setting(&mut argv) {
        Ok(radv) => radv,
        // A bad value matters only to a run that acts on the switch. A help page, the usage
        // error of a bad line and the like are answered by the plan below, which reads no RADV
        // setting at all.
        Err(_) if !window && answered_by_the_plan(&argv, steps) => None,
        Err(message) => {
            if window {
                steps.install_tracing(&globals, true, true, LogStream::Stdout);
            }
            report_start_failure(window, &message, HelpTopic::from_argv(&argv).usage(), sink);
            return 2;
        }
    };
    let update_wanted = steps.take_update_flag(&mut argv);
    let line = StartLine {
        globals,
        argv,
        window,
        radv,
        update_wanted,
    };
    // A headless run of the Windows-subsystem program attaches to the console of its parent
    // before any Ctrl-C handler exists; a window run does not attach.
    run_after_attach(window, console, |step| {
        start(line, step, gui, steps, sink, prepare_gpu)
    })
}

/// Whether [`plan`] answers `argv` (a help page or a usage error) instead of running a command.
/// `argv` has the global flags and the RADV switch out; the update switch is taken out of a copy.
fn answered_by_the_plan(argv: &[String], steps: &dyn StartSteps) -> bool {
    let mut line = argv.to_vec();
    let _ = steps.take_update_flag(&mut line);
    matches!(plan(&line), Plan::Answer(_))
}

/// Runs the window or the command: everything after the start-up switches.
fn start<F: FnOnce()>(
    line: StartLine,
    console: ConsoleStep,
    gui: bool,
    steps: &dyn StartSteps,
    sink: &dyn FailureSink,
    prepare_gpu: impl FnOnce(Option<bool>) -> F,
) -> i32 {
    let StartLine {
        globals,
        argv,
        window,
        radv,
        update_wanted,
    } = line;
    let command = if window {
        None
    } else {
        match plan(&argv) {
            Plan::Answer(Answer::Print(text)) => {
                steps.stdout(&text);
                return 0;
            }
            Plan::Answer(Answer::Refuse { message, usage }) => {
                report_start_failure(false, &message, usage, sink);
                return 2;
            }
            Plan::Run(command) => Some(command),
        }
    };
    let finish_gpu =
        (window || command.as_ref().is_some_and(Command::renders)).then(|| prepare_gpu(radv));
    let update_allowed = update_wanted && steps.settings_allow_update_check(&globals, window);
    let (long, stream) = command
        .as_ref()
        .map_or((true, LogStream::Stdout), |command| {
            (command.runs_long(), command.log_stream(false))
        });
    steps.install_tracing(&globals, window, long, stream);
    steps.log_console(console);
    if let Some(finish_gpu) = finish_gpu {
        finish_gpu();
    }
    let update_check = steps.start_update_check(update_allowed, window);
    let Some(command) = command else {
        return window_exit_code(steps.run_window(&globals), sink);
    };
    // A command without `--headless` still runs headless in this version, with a warning; a
    // later version exits with status 2 instead.
    if gui
        && !globals.headless
        && let Some(name) = bare_command(&argv)
    {
        steps.warn(&format!(
            "warning: \"{name}\" without --headless is deprecated; add --headless"
        ));
    }
    if let Some(notice) = start_notice(
        update_check
            .as_deref()
            .and_then(|check| check.remembered_notice()),
        long,
    ) {
        steps.log_info(notice);
    }
    steps.run_command(command, globals.config.as_deref(), &argv);
    // A long-running command logged the notice at start; it is not repeated at its end.
    if !long && let Some(line) = update_check.and_then(<dyn UpdateCheck>::finish) {
        steps.log_info(&line);
    }
    0
}
