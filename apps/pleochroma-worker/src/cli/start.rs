//! What the process does after the command line is read, decided before anything starts.
//!
//! [`plan`] reads the command line before anything starts. A help page, the version, the
//! licenses and a usage error are [`Plan::Answer`]s that need nothing else: no log lines on
//! standard output before the page, no GPU driver step, no log folder or file, no update
//! request. Only a command to run is [`Plan::Run`], and [`Command::renders`] and
//! [`Command::runs_long`] say which start-up steps that command wants.
//!
//! The helpers that the binary calls are here too, where tests reach them: the settings
//! location of a command line, whether a run writes a log file, the bare command of the
//! deprecation warning, and the report of a start failure.

use super::{Command, GlobalFlags, HelpTopic, LogStream, licenses_text, parse, version_line};
use std::path::{Path, PathBuf};

/// What to say instead of running anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Text for standard output, exit status 0: a help page, the version, the licenses.
    Print(String),
    /// A usage error: the message, then the usage page, on standard error, exit status 2.
    Refuse {
        /// What is wrong with the line.
        message: String,
        /// The page of the command the line names.
        usage: &'static str,
    },
}

/// What the process does with a command line.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Answer and end: no log, no GPU environment, no update check.
    Answer(Answer),
    /// Run this command, with the start-up steps it wants.
    Run(Command),
}

/// Reads `argv` (the global flags and the start-up switches already taken out) and says what
/// to do. Pure: it starts nothing and touches no file.
#[must_use]
pub fn plan(argv: &[String]) -> Plan {
    match parse(argv) {
        Ok(Command::Help(topic)) => Plan::Answer(Answer::Print(topic.usage().to_owned())),
        Ok(Command::Version) => Plan::Answer(Answer::Print(format!("{}\n", version_line()))),
        Ok(Command::Licenses) => Plan::Answer(Answer::Print(licenses_text())),
        Ok(command) => Plan::Run(command),
        Err(message) => Plan::Answer(Answer::Refuse {
            message,
            usage: HelpTopic::from_argv(argv).usage(),
        }),
    }
}

impl Command {
    /// Whether the command keeps running until it is stopped (`serve`, `join`) rather than
    /// printing a result and ending. The log file and the log stream follow it.
    #[must_use]
    pub const fn runs_long(&self) -> bool {
        matches!(self, Self::Serve(_) | Self::Join(_))
    }

    /// Whether the command can render, so the GPU environment (the RADV workaround and the
    /// pipeline cache folder) must be set up before it starts: `render`, `serve` and `join`.
    /// `cert ...`, help, the version and the licenses never touch the GPU.
    #[must_use]
    pub const fn renders(&self) -> bool {
        matches!(self, Self::Render(_) | Self::Serve(_) | Self::Join(_))
    }

    /// Where the log of this command goes: standard output for the window and for a command
    /// that keeps running, standard error for a one-shot command, whose standard output is its
    /// result.
    #[must_use]
    pub const fn log_stream(&self, window: bool) -> LogStream {
        if window || self.runs_long() {
            LogStream::Stdout
        } else {
            LogStream::Stderr
        }
    }
}

/// Whether a run writes a log file: the window, and a command that keeps running. A one-shot
/// command and a help page create no folder and no file.
#[must_use]
pub const fn wants_log_file(window: bool, long: bool) -> bool {
    window || long
}

/// The settings file and the data folder of a command line: the `--config` file, and the folder
/// it is in (the working folder for a bare file name). `None` without `--config`.
#[must_use]
pub fn settings_beside(config: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let file = config?;
    let beside = file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    Some((file.to_path_buf(), beside))
}

/// The settings file this run reads, with its data folder when the settings choose none.
///
/// That folder is the window's per-user folder (or the one `--config` names), or for a command
/// line the folder of the `--config` file. `None` when there is no such file to look at.
#[must_use]
pub fn settings_location(globals: &GlobalFlags, window: bool) -> Option<(PathBuf, PathBuf)> {
    #[cfg(feature = "gui")]
    {
        if window {
            let folder = crate::gui::local::CoordinatorFolder::locate(globals.config.as_deref())?;
            return Some((
                folder.settings_file().to_path_buf(),
                folder.data_dir().to_path_buf(),
            ));
        }
    }
    #[cfg(not(feature = "gui"))]
    let _ = window;
    settings_beside(globals.config.as_deref())
}

/// The command of a command line that names one without asking for help.
///
/// The first word is `serve`, `join`, `render` or `cert`, and neither `-h` nor `--help` stands anywhere. A build
/// with a window warns when this command was given without `--headless`.
#[must_use]
pub fn bare_command(argv: &[String]) -> Option<&str> {
    let first = argv.first()?.as_str();
    let is_command = matches!(first, "serve" | "join" | "render" | "cert");
    let asks_for_help = argv.iter().any(|a| a == "-h" || a == "--help");
    (is_command && !asks_for_help).then_some(first)
}

/// Where a start failure can be shown.
pub trait FailureSink {
    /// Standard error (headless runs only).
    fn stderr(&self, text: &str);
    /// The log, as an error.
    fn log_error(&self, text: &str);
    /// A native message box.
    fn dialog(&self, text: &str);
}

/// Reports a failure that ends the run before it has started.
///
/// A window run (`window` true) may have no standard error at all (a Windows-subsystem program
/// started by a double-click or detached by the console twin, all three streams on `NUL`): it
/// logs the error and shows a message box. A headless run has a terminal: it prints the
/// message and the usage page on standard error and nothing else.
pub fn report_start_failure(window: bool, message: &str, usage: &str, sink: &dyn FailureSink) {
    if window {
        sink.log_error(message);
        sink.dialog(message);
    } else {
        sink.stderr(&format!("error: {message}\n\n{usage}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    /// Doc wording, closer item 4: the module doc states the rule of the plan (the line is read
    /// first, an answer needs nothing else) and tells no history of the start-up order.
    #[test]
    fn the_docs_state_current_behaviour_without_history_words() {
        let doc: String = include_str!("start.rs")
            .lines()
            .take_while(|line| line.starts_with("//!"))
            .map(|line| line.trim_start_matches("//!"))
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(doc.contains("[`plan`] reads the command line"), "{doc}");
        assert!(doc.contains("[`Plan::Answer`]"), "{doc}");
        for history in ["used to", "afterwards, so", "paid for"] {
            assert!(
                !doc.contains(history),
                "the module doc says `{history}`: {doc}"
            );
        }
    }

    /// These lines are answered by the plan itself. The plan is a pure function of the
    /// line, so nothing can have started (log, GPU environment, update check) when it answers.
    #[test]
    fn help_the_version_the_licenses_and_a_typo_are_answered_before_any_start_up_step() {
        for line in [
            &["--help"][..],
            &["serve", "--help"],
            &["cert", "init", "--help"],
            &["--version"],
            &["--licenses"],
        ] {
            assert!(
                matches!(plan(&argv(line)), Plan::Answer(Answer::Print(_))),
                "{line:?}"
            );
        }
        for line in [&["serve", "--bogus"][..], &["frobnicate"], &["cert"]] {
            assert!(
                matches!(plan(&argv(line)), Plan::Answer(Answer::Refuse { .. })),
                "{line:?}"
            );
        }
    }

    /// The help page the plan prints is the page of the command, and a usage error
    /// carries the page of the command it names.
    #[test]
    fn the_answers_carry_the_page_of_the_command_named() {
        assert_eq!(
            plan(&argv(&["serve", "--help"])),
            Plan::Answer(Answer::Print(HelpTopic::Serve.usage().to_owned()))
        );
        let Plan::Answer(Answer::Refuse { message, usage }) = plan(&argv(&["render", "--nope"]))
        else {
            panic!("a typo is refused");
        };
        assert!(message.contains("--nope"), "{message}");
        assert_eq!(usage, HelpTopic::Render.usage());
        assert_eq!(
            plan(&argv(&["--version"])),
            Plan::Answer(Answer::Print(format!("{}\n", version_line())))
        );
    }

    /// Only the commands that can render get the GPU environment step.
    #[test]
    fn only_render_serve_and_join_set_up_the_gpu_environment() {
        let Plan::Run(init) = plan(&argv(&["cert", "init", "--dir", "pki"])) else {
            panic!("cert init runs");
        };
        assert!(!init.renders());
        assert!(!init.runs_long());
        let Plan::Run(serve) = plan(&argv(&["serve", "--insecure-no-tls"])) else {
            panic!("serve runs");
        };
        assert!(serve.renders());
        assert!(serve.runs_long());
    }

    #[cfg(feature = "worker")]
    #[test]
    fn render_sets_up_the_gpu_environment_and_logs_to_standard_error() {
        let Plan::Run(render) = plan(&argv(&[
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
        ])) else {
            panic!("render runs on a build with the worker feature");
        };
        assert!(render.renders());
        assert!(!render.runs_long());
    }

    /// `serve --help --config x` and `serve --bogus --config x` have the command word
    /// `serve`, but neither is a command that runs, so neither writes a log file. The decision
    /// follows the parsed command, not the first word.
    #[test]
    fn a_help_page_or_a_usage_error_of_serve_writes_no_log_file() {
        for line in [
            &["serve", "--help"][..],
            &["serve", "--bogus"],
            &["join", "--help"],
        ] {
            let long = match plan(&argv(line)) {
                Plan::Run(command) => command.runs_long(),
                Plan::Answer(_) => false,
            };
            assert!(!wants_log_file(false, long), "{line:?}");
        }
        let Plan::Run(serve) = plan(&argv(&["serve", "--insecure-no-tls"])) else {
            panic!("serve runs");
        };
        assert!(wants_log_file(false, serve.runs_long()));
        assert!(
            wants_log_file(true, false),
            "the window always logs to a file"
        );
        assert!(!wants_log_file(false, false));
    }

    /// The log stream follows the parsed command: a one-shot command keeps standard output.
    #[test]
    fn the_log_stream_follows_the_parsed_command() {
        let Plan::Run(serve) = plan(&argv(&["serve", "--insecure-no-tls"])) else {
            panic!("serve runs");
        };
        let Plan::Run(init) = plan(&argv(&["cert", "init", "--dir", "pki"])) else {
            panic!("cert init runs");
        };
        assert_eq!(serve.log_stream(false), LogStream::Stdout);
        assert_eq!(init.log_stream(false), LogStream::Stderr);
        assert_eq!(init.log_stream(true), LogStream::Stdout);
    }

    /// The settings location of a command line is the `--config` file and its folder.
    #[test]
    fn the_settings_of_a_command_line_are_the_config_file_and_its_folder() {
        assert_eq!(settings_beside(None), None);
        assert_eq!(
            settings_beside(Some(Path::new("/etc/p/coordinator.toml"))),
            Some((
                PathBuf::from("/etc/p/coordinator.toml"),
                PathBuf::from("/etc/p")
            ))
        );
        assert_eq!(
            settings_beside(Some(Path::new("coordinator.toml"))),
            Some((PathBuf::from("coordinator.toml"), PathBuf::from(".")))
        );
    }

    /// The command of the deprecation warning is the first word when it is a command
    /// and nothing asks for help.
    #[test]
    fn a_bare_command_is_a_command_without_a_help_request() {
        assert_eq!(
            bare_command(&argv(&["serve", "--insecure-no-tls"])),
            Some("serve")
        );
        assert_eq!(bare_command(&argv(&["cert", "init"])), Some("cert"));
        assert_eq!(bare_command(&argv(&["serve", "--help"])), None);
        assert_eq!(bare_command(&argv(&["--version"])), None);
        assert_eq!(bare_command(&argv(&[])), None);
    }

    #[derive(Default)]
    struct FakeSink {
        calls: RefCell<Vec<String>>,
    }

    impl FailureSink for FakeSink {
        fn stderr(&self, text: &str) {
            self.calls.borrow_mut().push(format!("stderr: {text}"));
        }
        fn log_error(&self, text: &str) {
            self.calls.borrow_mut().push(format!("log: {text}"));
        }
        fn dialog(&self, text: &str) {
            self.calls.borrow_mut().push(format!("dialog: {text}"));
        }
    }

    /// A window that fails to start has no standard error to rely on: the failure goes
    /// to the log and to a message box, and not to standard error.
    #[test]
    fn a_window_that_fails_to_start_logs_the_error_and_shows_a_message_box() {
        let sink = FakeSink::default();
        report_start_failure(true, "no usable graphics", "USAGE", &sink);
        assert_eq!(
            *sink.calls.borrow(),
            ["log: no usable graphics", "dialog: no usable graphics"]
        );
    }

    /// A headless run keeps standard error: the message and the usage page, no box.
    #[test]
    fn a_headless_failure_stays_on_standard_error() {
        let sink = FakeSink::default();
        report_start_failure(false, "bad flag", "USAGE", &sink);
        assert_eq!(*sink.calls.borrow(), ["stderr: error: bad flag\n\nUSAGE"]);
    }
}
