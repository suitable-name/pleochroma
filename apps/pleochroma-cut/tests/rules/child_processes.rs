//! Shipped code starts a console program only through the helper that keeps Windows from
//! opening a console window for it.

use pleochroma_cut_test_support::app_source::production_sources;
use pleochroma_rules::{Breach, SourceText};

use super::hits;

const CONSOLE_START: &str = "console_start";
const HELPER: &str = "src/gui/child_process.rs";

/// The files that may make a command themselves, each with why no console window opens.
const ALLOWED: &[(&str, &str)] = &[
    (HELPER, "The helper itself."),
    (
        "src/gui/external_links.rs",
        "`rundll32`, `open` and `xdg-open` open no console window.",
    ),
    ("src/gui/radv_workaround.rs", "Starts this app again."),
    (
        "src/bridge/export_thread/path_cache_memory.rs",
        "`vm_stat` runs on macOS only, where no console window exists.",
    ),
];

fn starts(source: &SourceText) -> Vec<Breach> {
    hits(CONSOLE_START, source, &["Command::new("])
}

#[test]
fn every_console_program_starts_without_a_window() {
    for (text, count) in [
        ("fn a() { let c = Command::new(\"x\"); }", 1),
        ("fn a() { std::process::Command ::new( \"x\" ); }", 1),
        ("// Command::new(\"x\")\nfn a() {}\n", 0),
        ("const A: &str = \"Command::new(\";", 0),
        ("#[cfg(test)]\nmod tests { fn a() { Command::new(\"x\"); } }\n", 0),
    ] {
        let sample = SourceText::new("sample.rs", text)
            .expect("a Rust sample")
            .without_test_items(&[]);
        assert_eq!(starts(&sample).len(), count, "{text}");
    }

    let found: Vec<String> = production_sources()
        .iter()
        .filter(|source| !starts(source).is_empty())
        .map(|source| source.path().to_owned())
        .collect();
    let strays: Vec<&String> = found
        .iter()
        .filter(|path| !ALLOWED.iter().any(|(allowed, _)| allowed == path))
        .collect();
    assert_eq!(strays, [] as [&String; 0]);
    for (path, reason) in ALLOWED {
        assert!(
            found.iter().any(|file| file == path),
            "stale row {path}: {reason}"
        );
    }
}

#[test]
fn the_flag_against_the_window_stands_in_one_file() {
    let homes: Vec<String> = production_sources()
        .iter()
        .filter(|source| source.code().contains("CREATE_NO_WINDOW"))
        .map(|source| source.path().to_owned())
        .collect();
    assert_eq!(homes, [HELPER]);
}
