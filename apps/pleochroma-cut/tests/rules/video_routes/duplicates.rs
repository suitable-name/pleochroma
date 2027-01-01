//! Rules that a time and a lookup of the video harness are written once.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_cut_test_support::app_source::sources;

use super::film;
use crate::settle::body;

/// The files whose times are their own: the debug run mirrors the recorder's values, and the
/// design videos have their own intro and outro.
const OWN_TIMES: [&str; 2] = ["debug_driver.rs", "director/episode.rs"];

/// The names in `const <NAME>: Duration` that stand in more than one file of `files`, each a
/// path and its code.
fn doubles(files: &[(&str, &str)]) -> Vec<String> {
    let mut homes: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for &(path, code) in files {
        if OWN_TIMES.iter().any(|own| path.ends_with(own)) {
            continue;
        }
        for rest in code.split("const ").skip(1) {
            let Some((name, kind)) = rest.split_once(':') else {
                continue;
            };
            let kind = kind.trim_start();
            if kind.starts_with("Duration") || kind.starts_with("std::time::Duration") {
                homes.entry(name.trim()).or_default().insert(path);
            }
        }
    }
    homes
        .into_iter()
        .filter(|(_, found_in)| found_in.len() > 1)
        .map(|(name, _)| name.to_owned())
        .collect()
}

#[test]
fn no_time_constant_of_the_videos_is_defined_twice() {
    let files = sources("tests/tutorial_videos", "rs");
    let read: Vec<(&str, String)> = files
        .iter()
        .map(|file| (file.path(), file.code()))
        .collect();
    let asked: Vec<(&str, &str)> = read
        .iter()
        .map(|(path, code)| (*path, code.as_str()))
        .collect();
    assert_eq!(doubles(&asked), [] as [String; 0]);

    let one = "const A: Duration = Duration::ZERO;";
    for (second, expected) in [("b.rs", &["A"][..]), ("debug_driver.rs", &[])] {
        assert_eq!(doubles(&[("a.rs", one), (second, one)]), expected, "{second}");
    }
    assert_eq!(doubles(&[("a.rs", one)]), [] as [String; 0]);

    let holds: Vec<(&str, usize)> = asked
        .iter()
        .filter(|(path, _)| !path.ends_with("debug_driver.rs"))
        .map(|(path, code)| (*path, code.matches("from_millis(55)").count()))
        .filter(|&(_, count)| count > 0)
        .collect();
    assert_eq!(holds, [("tests/tutorial_videos/pacing.rs", 1)]);
}

#[test]
fn each_label_lookup_has_one_body() {
    let lookups = [film("targets.rs").code(), film("targets/label.rs").code()].concat();
    for form in [".starts_with(", "fn label_starting(", "fn label_below("] {
        assert_eq!(lookups.matches(form).count(), 1, "{form}");
    }

    let query = body(&film("targets.rs"), "fn run_query(").expect("the queries");
    assert_eq!(query.matches("label_starting(").count(), 1, "{query}");
    assert_eq!(query.matches("label_below(").count(), 2, "{query}");

    for file in sources("tests/tutorial_videos", "rs") {
        assert!(!file.code().contains("fn input_spot_in("), "{}", file.path());
    }
}
