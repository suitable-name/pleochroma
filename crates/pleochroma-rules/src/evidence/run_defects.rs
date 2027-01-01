//! Single defects of the run records of the known-good fixture.

use super::{
    fixture::{
        A, B, CODE, CODE_FILE, CONTROL, CONTROL_TEST, INVENTORY, SPLIT, SPLIT_TEST, audit, changed,
        records, sources,
    },
    runs::{ENGINES, join},
};

const HEADER: &str = "# package=fixture-worker\n# target=lib\n# features=default\n";
const SUMMARY: &str = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;";

fn listing() -> String {
    format!("{HEADER}# kind=list\n{SPLIT_TEST}: test\n{CONTROL_TEST}: test\n")
}

fn results() -> String {
    format!(
        "{HEADER}# kind=run\n# flags=--show-output\nrunning 2 tests\n\
         test {SPLIT_TEST} ... ok\ntest {CONTROL_TEST} ... ok\n{SUMMARY}\n"
    )
}

/// The 1-based line of `text` in the fixture source.
fn line_of(text: &str) -> usize {
    1 + CODE
        .lines()
        .position(|line| line.contains(text))
        .expect("a fixture line")
}

fn reached() -> String {
    let code = CODE_FILE;
    let split = format!("{A}\tboth-engines-trace\tfixture-worker\tlib\tdefault");
    let control = format!("{B}\tcpu-only-has-no-gpu-samples\tfixture-worker\tlib\tdefault");
    let (gpu, other) = (line_of("served.gpu > 0"), line_of("serve().gpu"));
    format!(
        "{split}\tcoverage\t{code}:{gpu} hits=1\n\
         {split}\tengines\trequest=8 welcome=gpu gpu=16 cpu=16\n\
         {control}\tcoverage\t{code}:{other} hits=1\n"
    )
}

/// The failures of the join, one string.
fn joined(files: &[String], reached_rows: &str, code: &str) -> Result<usize, String> {
    let mut reader = sources();
    let ledger = audit(&INVENTORY, &records(), &mut reader).expect("clean fixture");
    reader.replace(CODE_FILE, code);
    let files: Vec<_> = files.iter().map(|text| ("run", text.as_str())).collect();
    join(&ledger.reviewed, &files, reached_rows, &reader, &[ENGINES])
        .map(|outcomes| {
            outcomes
                .iter()
                .filter(|o| {
                    [&o.discovered, &o.selected, &o.executed, &o.reached]
                        .iter()
                        .all(|stage| stage.is_some())
                })
                .count()
        })
        .map_err(|problems| problems.join("\n"))
}

fn refused(files: &[String], reached_rows: &str, parts: &[&str]) {
    let why = joined(files, reached_rows, CODE).expect_err(parts[0]);
    for part in parts {
        assert!(why.contains(part), "{part} is not in: {why}");
    }
}

/// The control of every run defect.
#[test]
fn complete_run_records_show_all_four_stages() {
    assert_eq!(joined(&[listing(), results()], &reached(), CODE), Ok(2));
}

/// Ignored, filtered, skipped, zero-match and unlisted runs name the id.
#[test]
fn a_test_that_did_not_run_is_named() {
    let ok = format!("test {SPLIT_TEST} ... ok\n");
    let section = format!("{SUMMARY}\n");
    let skip = format!("---- {SPLIT_TEST} stdout ----\nSKIPPED: no adapter\n\n{SUMMARY}\n");
    let empty = format!("{HEADER}# kind=run\n# flags=--show-output\nrunning 0 tests\n{SUMMARY}\n");
    let fewer = changed(
        &changed(&results(), &ok, ""),
        "0 filtered out",
        "1 filtered out",
    );
    for (run, why) in [
        (
            changed(&results(), &ok, &format!("test {SPLIT_TEST} ... ignored\n")),
            "ignored",
        ),
        (
            changed(&results(), &ok, &format!("test {SPLIT_TEST} ... FAILED\n")),
            "did not pass",
        ),
        (changed(&results(), &ok, ""), "not selected"),
        (fewer, "filtered out"),
        (changed(&results(), &section, &skip), "skipped"),
        (
            changed(&results(), "# flags=--show-output\n", ""),
            "hides test output",
        ),
    ] {
        refused(&[listing(), run], &reached(), &[SPLIT, why]);
    }
    refused(
        &[listing(), empty],
        &reached(),
        &[SPLIT, CONTROL, "zero-match"],
    );
    let unlisted = changed(&listing(), &format!("{SPLIT_TEST}: test\n"), "");
    refused(
        &[unlisted, results()],
        &reached(),
        &[SPLIT, "not discovered"],
    );
    refused(&[], &reached(), &[SPLIT, "no run record"]);
}

/// The same test names under another package, target or feature set are not this scenario's
/// run, and neither are its reached rows. The control is the clean fixture.
#[test]
fn a_run_of_another_package_or_feature_set_does_not_count() {
    for (from, to) in [
        ("# package=fixture-worker", "# package=other-worker"),
        ("# target=lib", "# target=bin:fixture-worker"),
        ("# features=default", "# features=none"),
    ] {
        let runs = [listing(), results()].map(|text| changed(&text, from, to));
        refused(&runs, &reached(), &[SPLIT, CONTROL, "no run record"]);
    }
    let elsewhere = reached().replace("\tlib\tdefault\t", "\tlib\tnone\t");
    refused(
        &[listing(), results()],
        &elsewhere,
        &[SPLIT, CONTROL, "no reached-assertion evidence"],
    );
}

/// The lines of `text` that `keep` accepts, each with its line end.
fn rows_where(text: &str, keep: impl Fn(&str) -> bool) -> String {
    text.split_inclusive('\n').filter(|row| keep(row)).collect()
}

/// A passing name shows nothing about an early return or a lost assertion.
#[test]
fn a_pass_without_the_reached_assertion_is_named() {
    let runs = [listing(), results()];
    let good = reached();
    let gpu = line_of("served.gpu > 0");
    let hit = format!(":{gpu} hits=1");
    let never = changed(&good, &hit, &format!(":{gpu} hits=0"));
    refused(&runs, &never, &[SPLIT, "early return"]);

    let none = rows_where(&good, |row| !row.starts_with(A));
    refused(&runs, &none, &[SPLIT, "no reached-assertion evidence"]);

    let removed = changed(CODE, "assert!(served.gpu > 0);", "let _ = served;");
    let why = joined(&runs, &good, &removed).expect_err("removed assertion");
    assert!(
        why.contains(SPLIT) && why.contains("removed assertion"),
        "{why}"
    );
}

/// A GPU welcome with every sample on the CPU is refused.
#[test]
fn a_cpu_only_request_behind_a_gpu_welcome_is_refused() {
    let runs = [listing(), results()];
    let cpu_only = changed(&reached(), "gpu=16 cpu=16", "gpu=0 cpu=32");
    refused(&runs, &cpu_only, &[SPLIT, "not a hybrid request"]);

    let without = rows_where(&reached(), |row| !row.contains("\tengines\t"));
    refused(&runs, &without, &[SPLIT, "no engines evidence"]);
}
