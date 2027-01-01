//! Which stream carries the log: one decision for every command.

use crate::cli::{Answer, Command, LogStream, Plan, command_word, plan};

fn argv(items: &[&str]) -> Vec<String> {
    items.iter().map(std::string::ToString::to_string).collect()
}

/// The command the start plan runs for `line`; the line must be one that runs.
fn command(line: &[&str]) -> Command {
    match plan(&argv(line)) {
        Plan::Run(command) => command,
        Plan::Answer(answer) => panic!("{line:?} is answered, not run: {answer:?}"),
    }
}

/// The lines of the one-shot commands that every build parses.
const ONE_SHOT: &[&[&str]] = &[
    &["cert", "init", "--dir", "pki"],
    &[
        "cert",
        "issue-server",
        "--dir",
        "pki",
        "--host",
        "box",
        "--ip",
        "10.0.0.2",
    ],
    &[
        "cert",
        "issue-client",
        "--dir",
        "pki",
        "--name",
        "laptop",
        "--out",
        "bundle",
        "--role",
        "worker",
    ],
    &[
        "cert",
        "issue-token",
        "--ca",
        "pki/ca.pem",
        "--admin-addr",
        "127.0.0.1:7879",
        "--name",
        "phone",
    ],
    &[
        "cert",
        "claim",
        "--token",
        "GV1-abc",
        "--addr",
        "127.0.0.1:7879",
        "--out",
        "bundle",
    ],
];
/// A command that prints a result and ends keeps standard output for that result: its log goes
/// to standard error.
#[test]
fn one_shot_commands_log_to_standard_error() {
    for line in ONE_SHOT {
        let parsed = command(line);
        assert_eq!(parsed.log_stream(false), LogStream::Stderr, "{line:?}");
        assert!(!parsed.runs_long(), "{line:?}");
    }
}

/// `render` is a one-shot command too (on a build that has it).
#[cfg(feature = "worker")]
#[test]
fn render_logs_to_standard_error() {
    let parsed = command(&[
        "render",
        "--scene",
        "s.json",
        "--out",
        "o.png",
        "--width",
        "64",
        "--height",
        "48",
        "--samples",
        "4",
    ]);
    assert_eq!(parsed.log_stream(false), LogStream::Stderr);
    assert!(!parsed.runs_long());
}

/// Help, the version, the licenses, the bare line and a typo are answered by the plan itself:
/// no log is installed for them, so no stream is chosen.
#[test]
fn lines_the_plan_answers_choose_no_stream() {
    for line in [
        &["--help"][..],
        &["--version"],
        &["--licenses"],
        &[],
        &["frobnicate"],
    ] {
        assert!(
            matches!(
                plan(&argv(line)),
                Plan::Answer(Answer::Print(_) | Answer::Refuse { .. })
            ),
            "{line:?}"
        );
    }
}

/// `serve` and `join` run for a long time and keep the log on standard output, as does the
/// window.
#[test]
fn long_running_commands_and_the_window_keep_the_log_on_standard_output() {
    let serve = command(&["serve", "--insecure-no-tls"]);
    assert_eq!(serve.log_stream(false), LogStream::Stdout);
    assert!(serve.runs_long());
    for line in ONE_SHOT {
        assert_eq!(
            command(line).log_stream(true),
            LogStream::Stdout,
            "{line:?}"
        );
    }
}

/// `join` keeps the log on standard output (on a build that has it).
#[cfg(feature = "worker")]
#[test]
fn join_logs_to_standard_output() {
    let join = command(&[
        "join",
        "--coordinator",
        "127.0.0.1:7880",
        "--token",
        "GW1-abc",
    ]);
    assert_eq!(join.log_stream(false), LogStream::Stdout);
    assert!(join.runs_long());
}

/// The binary asks `cli` whether a run writes a log file and keeps no reading of the
/// command word of its own.
#[test]
fn the_binary_takes_the_log_decision_from_cli_and_reads_no_command_word() {
    let main = include_str!("../../main.rs");
    assert!(main.contains("cli::wants_log_file(window, long)"));
    for copy in ["fn command_word", "fn early_word", "\"--radv-workaround\""] {
        assert!(!main.contains(copy), "main.rs holds {copy}");
    }
}

/// The command word skips only the start-up switches and the value of `--radv-workaround`.
#[test]
fn the_command_word_skips_the_start_up_switches() {
    assert_eq!(command_word(&argv(&[])), None);
    assert_eq!(command_word(&argv(&["--no-update-check"])), None);
    assert_eq!(
        command_word(&argv(&[
            "--no-update-check",
            "--radv-workaround",
            "on",
            "serve"
        ])),
        Some("serve")
    );
    assert_eq!(
        command_word(&argv(&["--radv-workaround=on", "cert"])),
        Some("cert")
    );
}
