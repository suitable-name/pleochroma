//! The value of a flag: a word that starts with `--` is the next flag, never a value.

use crate::cli::{Command, flag_table, parse, take_global_flags};

fn argv(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

/// `serve --pin-interactive-worker --render` must not take `--render` as the label and
/// start the coordinator without its own lane, with no error.
#[test]
fn a_missing_value_does_not_swallow_the_next_flag() {
    let lines: &[&[&str]] = &[
        &["serve", "--pin-interactive-worker", "--render"],
        &["serve", "--db", "--no-library"],
        &["serve", "--bind", "--allow-remote"],
        &["join", "127.0.0.1:7880", "--token", "--only-cpu"],
        &["join", "--cert-dir", "--slots", "2"],
        &["cert", "init", "--dir", "--help-me"],
        &[
            "cert",
            "issue-server",
            "--dir",
            "pki",
            "--host",
            "--ip",
            "10.0.0.2",
        ],
        &[
            "cert",
            "issue-client",
            "--dir",
            "pki",
            "--name",
            "--out",
            "bundle",
        ],
        &["cert", "issue-token", "--ca", "--no-qr"],
        &["render", "--scene", "--out", "o.png"],
    ];
    for line in lines {
        let err = parse(&argv(line)).unwrap_err();
        assert!(err.contains("needs a value"), "{line:?}: {err}");
        assert!(err.contains("--"), "{line:?}: {err}");
    }
}

/// The rule holds for every flag of the table that takes a value, not only for the
/// lines above.
#[test]
fn every_valued_flag_of_the_table_refuses_a_following_flag() {
    let mut checked = 0;
    for command in flag_table()
        .iter()
        .filter(|command| !command.name.is_empty())
    {
        for flag in command.flags.iter().filter(|flag| flag.takes_value) {
            let mut line: Vec<&str> = command.name.split(' ').collect();
            line.extend([flag.name, "--only-cpu"]);
            let err = parse(&argv(&line)).unwrap_err();
            assert!(err.contains("needs a value"), "{line:?}: {err}");
            checked += 1;
        }
    }
    assert!(checked >= 40, "only {checked} flags were checked");
    let mut line = argv(&["serve", "--config", "--insecure-no-tls"]);
    let err = take_global_flags(&mut line).unwrap_err();
    assert!(err.contains("--config needs a file path"), "{err}");
}

/// The error names the flag that lacks its value and the flag it found instead.
#[test]
fn the_error_names_the_flag_and_what_stood_in_its_place() {
    let err = parse(&argv(&["serve", "--db", "--no-library"])).unwrap_err();
    assert!(err.contains("--db needs a value"), "{err}");
    assert!(err.contains("--no-library"), "{err}");
}

/// The end of the line is still "requires a value".
#[test]
fn a_flag_at_the_end_of_the_line_still_requires_a_value() {
    let err = parse(&argv(&["serve", "--db"])).unwrap_err();
    assert!(err.contains("--db requires a value"), "{err}");
}

/// Only `--` words are refused. A single dash is a legitimate value (`--token -` reads
/// standard input), a negative number reaches its own parser, and a normal value is untouched.
#[test]
fn a_single_dash_and_ordinary_values_are_still_values() {
    let Ok(Command::Serve(serve)) = parse(&argv(&["serve", "--db", "-", "--insecure-no-tls"]))
    else {
        panic!("a single dash is a value");
    };
    assert_eq!(serve.db(), Some(std::path::Path::new("-")));
    let err = parse(&argv(&["serve", "--threads", "-3"])).unwrap_err();
    assert!(err.contains("non-negative integer"), "{err}");
}
