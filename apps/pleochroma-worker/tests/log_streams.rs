//! Which stream carries the log of the real program: a one-shot command keeps standard
//! output for its result and logs to standard error; `serve` keeps its log on standard output.

use pleochroma_worker::test_support::TempDir;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Output, Stdio},
};

/// The program under test, started in `dir` with the update check and the log filter fixed.
fn worker(dir: &TempDir, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pleochroma-worker"));
    command
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .env("PLEOCHROMA_NO_UPDATE_CHECK", "1")
        .args(["--headless", "--no-update-check"])
        .args(args);
    command
}

fn run(dir: &TempDir, args: &[&str]) -> Output {
    worker(dir, args)
        .stdin(Stdio::null())
        .output()
        .expect("the program starts")
}

/// Stops the child when the test ends, also when an assertion fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `cert init` reports through the log: with the log on standard error, standard output stays
/// empty (a script reading the result of a one-shot command gets nothing else).
#[test]
fn a_one_shot_command_keeps_standard_output_for_its_result() {
    let dir = TempDir::new("log-streams-cert");
    let pki = dir.join("pki");
    let output = run(
        &dir,
        &["cert", "init", "--dir", pki.to_str().expect("utf-8 path")],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(pki.join("ca.pem").is_file());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.is_empty(), "stdout holds log lines: {stdout}");
    assert!(stderr.contains("cert init: wrote"), "stderr: {stderr}");
}

/// A refused one-shot line also keeps standard output clean: the message and the usage are on
/// standard error.
#[test]
fn a_failed_one_shot_command_writes_nothing_to_standard_output() {
    let dir = TempDir::new("log-streams-fail");
    let output = run(&dir, &["cert", "init"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(!output.stderr.is_empty(), "{output:?}");
}

/// A help page is exactly the page on standard output, with nothing on standard error
/// and nothing created: not a log line before it, not a logs folder for `serve --help --config`.
#[test]
fn a_help_page_is_exactly_the_page_and_creates_no_log_folder() {
    use pleochroma_worker::cli::HelpTopic;
    let dir = TempDir::new("log-streams-help");
    let config = dir.join("c.toml");
    let config = config.to_str().expect("utf-8 path");
    for (line, page) in [
        (vec!["--help"], HelpTopic::Root),
        (vec!["serve", "--help"], HelpTopic::Serve),
        (
            vec!["serve", "--help", "--config", config],
            HelpTopic::Serve,
        ),
        (vec!["join", "--help", "--config", config], HelpTopic::Join),
    ] {
        let output = run(&dir, &line);
        assert!(output.status.success(), "{line:?}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            page.usage(),
            "{line:?}"
        );
        assert!(output.stderr.is_empty(), "{line:?}: {output:?}");
        let left: Vec<_> = std::fs::read_dir(dir.path()).expect("the folder").collect();
        assert!(left.is_empty(), "{line:?} created {left:?}");
    }
}

/// A typo is refused on standard error with status 2, standard output stays empty, and
/// no folder or file is created (also with `--config` naming a settings file).
#[test]
fn a_typo_is_refused_on_standard_error_and_creates_no_log_folder() {
    let dir = TempDir::new("log-streams-typo");
    let config = dir.join("c.toml");
    let config = config.to_str().expect("utf-8 path");
    for line in [
        vec!["serve", "--bogus"],
        vec!["serve", "--bogus", "--config", config],
        vec!["frobnicate"],
    ] {
        let output = run(&dir, &line);
        assert_eq!(output.status.code(), Some(2), "{line:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{line:?}: {output:?}");
        assert!(!output.stderr.is_empty(), "{line:?}: {output:?}");
        let left: Vec<_> = std::fs::read_dir(dir.path()).expect("the folder").collect();
        assert!(left.is_empty(), "{line:?} created {left:?}");
    }
}

/// `serve` runs for a long time and keeps its log on standard output: the first line of its
/// standard output is a log line.
#[test]
fn serve_keeps_its_log_on_standard_output() {
    let dir = TempDir::new("log-streams-serve");
    let child = worker(
        &dir,
        &[
            "serve",
            "--insecure-no-tls",
            "--no-library",
            "--bind",
            "127.0.0.1:0",
        ],
    )
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .expect("the program starts");
    let mut running = Running(child);
    let stdout = running.0.stdout.take().expect("piped standard output");
    let mut first = String::new();
    BufReader::new(stdout)
        .read_line(&mut first)
        .expect("a line of standard output");
    assert!(
        first.contains("INFO") || first.contains("WARN"),
        "the first line of stdout is not a log line: {first:?}"
    );
}
