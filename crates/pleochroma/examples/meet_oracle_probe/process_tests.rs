//! The probe run as a process, its two output streams read separately.

use std::path::PathBuf;

use pleochroma_example_support::child_process::{self, ChildRun};

use super::run_main;

/// The program entry of the child process; does nothing in a normal test run.
#[test]
fn child_process_entry() {
    if let Some(args) = child_process::scenario() {
        std::process::exit(run_main(args.split('\n').map(str::to_owned)));
    }
}

const SCHEDULE: &str = "g 96 0.0\ny 8 y\nI 1.54\n\
                        a -42.0 0.9 12 36 60 84 n P1\n\
                        a 90.0 1.0 12 36 60 84 n G1\n\
                        a 35.0 0.7 12 36 60 84 n C1\n\
                        a 0.0 0.5 96 n T1\n";

/// A header with no tier record, which the parser refuses.
const EMPTY_SCHEDULE: &str = "g 96 0.0\ny 8 y\nI 1.54\n";

/// Runs the probe on a catalogue built by `rows`.
fn probe(name: &str, rows: &str) -> ChildRun {
    let path: PathBuf = std::env::temp_dir().join(format!(
        "pleochroma_oracle_process_{}_{name}.sqlite",
        std::process::id()
    ));
    std::fs::remove_file(&path).unwrap_or_default();
    {
        let conn = rusqlite::Connection::open(&path).expect("create the catalogue");
        conn.execute_batch(
            "CREATE TABLE attached_files (id INTEGER, detail_id INTEGER, name TEXT, content BLOB);",
        )
        .expect("create the table");
        conn.execute_batch(rows).expect("insert the rows");
    }
    let scenario = format!("--db\n{}", path.display());
    let run = child_process::run("process_tests::child_process_entry", &scenario, None)
        .expect("the child starts");
    std::fs::remove_file(&path).expect("remove the catalogue");
    run
}

fn blob(text: &str) -> String {
    use std::fmt::Write as _;
    let mut hex = String::from("x'");
    for byte in text.bytes() {
        // Writing to a `String` cannot fail.
        let _ = write!(hex, "{byte:02x}");
    }
    hex.push('\'');
    hex
}

/// A clean catalogue prints no warning; one with two rows that do not convert
/// names their count and the first error on standard error, and counts the designs that do not
/// parse. Fails when the warning is not forwarded, counts another number or names a later error.
#[test]
fn dropped_rows_are_warned_about_and_statuses_are_counted() {
    let good = blob(SCHEDULE);
    let clean = probe(
        "clean",
        &format!("INSERT INTO attached_files VALUES (1, 1, 'a.asc', {good});"),
    );
    assert_eq!(clean.status, Some(0), "{}", clean.stderr);
    assert!(!clean.stderr.contains("WARNING"), "{}", clean.stderr);
    assert!(
        clean.stdout.contains("1 unique designs."),
        "{}",
        clean.stdout
    );
    assert!(
        clean
            .stdout
            .contains("parsed=1 parse_failed=0 skipped_too_big=0"),
        "{}",
        clean.stdout
    );

    // In the query's order the integer id comes before the text id, so the content column of
    // design 4 is the first error.
    let mixed = probe(
        "mixed",
        &format!(
            "INSERT INTO attached_files VALUES (1, 1, 'a.asc', {good});
             INSERT INTO attached_files VALUES (2, 2, 'b.asc', {});
             INSERT INTO attached_files VALUES (3, 3, 'c.asc', {});
             INSERT INTO attached_files VALUES (4, 4, 'd.asc', 5);
             INSERT INTO attached_files VALUES (5, 'five', 'e.asc', {good});",
            blob(EMPTY_SCHEDULE),
            blob("invalid fixture"),
        ),
    );
    assert_eq!(mixed.status, Some(0), "{}", mixed.stderr);
    assert!(
        mixed.stderr.contains(
            "WARNING: 2 row(s) of attached_files dropped because a column did not convert; the \
             first error: Invalid column type Integer at index: 1, name: content"
        ),
        "{}",
        mixed.stderr
    );
    assert!(!mixed.stdout.contains("WARNING"), "{}", mixed.stdout);
    assert!(
        mixed.stdout.contains("3 unique designs."),
        "{}",
        mixed.stdout
    );
    assert!(
        mixed
            .stdout
            .contains("parsed=1 parse_failed=2 skipped_too_big=0"),
        "{}",
        mixed.stdout
    );
}
