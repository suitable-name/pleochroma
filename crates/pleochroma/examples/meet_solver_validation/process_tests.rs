//! The validation tool run as a process, its two output streams read
//! separately.

use std::path::PathBuf;

use pleochroma::{
    geometry::meet_solver::SolveStrategy,
    observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus},
};
use pleochroma_example_support::child_process::{self, ChildRun};

use super::{
    print_report::print_report,
    run_main,
    types::{ConstraintKind, TierResult},
};

/// The scenario that prints the report of [`fixture_tiers`] instead of running the tool.
const PRINT_REPORT: &str = "print-report";

/// Three `DependencyOrder` and two `JointGroup` tiers that were measured, one least-squares
/// fallback and four failed tiers that were not.
fn fixture_tiers() -> Vec<TierResult> {
    let tier = |strategy, measured: bool| TierResult {
        strategy,
        rel_err: if measured {
            Observation::new(
                Some(0.2),
                ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
            )
        } else {
            Observation::new(
                None,
                ObservationCoverage::new(
                    ObservationStatus::Failed(ObservationReason::SolverFailed),
                    0,
                    1,
                ),
            )
        },
        kind: ConstraintKind::MeetExisting,
        named_resolved: None,
        used_named: false,
        fallback_cause: ' ',
    };
    [
        (SolveStrategy::DependencyOrder, true, 3),
        (SolveStrategy::JointGroup, true, 2),
        (SolveStrategy::LeastSquaresFallback, false, 1),
        (SolveStrategy::Failed, false, 4),
    ]
    .into_iter()
    .flat_map(|(strategy, measured, count)| {
        std::iter::repeat_with(move || tier(strategy, measured)).take(count)
    })
    .collect()
}

/// The program entry of the child process; does nothing in a normal test run.
#[test]
fn child_process_entry() {
    let Some(args) = child_process::scenario() else {
        return;
    };
    if args == PRINT_REPORT {
        print_report(1, 0, 0, &fixture_tiers(), &[], (0, 1, 0));
        std::process::exit(0);
    }
    std::process::exit(run_main(args.split('\n').map(str::to_owned)));
}

fn child(scenario: &str) -> ChildRun {
    child_process::run("process_tests::child_process_entry", scenario, None)
        .expect("the child starts")
}

/// Each strategy is printed with its own name and count, and the statuses of
/// the measured errors with their totals. Fails when a label is swapped or a status is counted
/// twice.
#[test]
fn the_report_names_every_strategy_and_status_with_its_count() {
    let run = child(PRINT_REPORT);
    assert_eq!(run.status, Some(0), "{}", run.stderr);
    for line in [
        "=== Strategy usage (10 meet-derived tiers, scale-reference tiers excluded) ===",
        "  DependencyOrder: 3 (30.0%)",
        "  JointGroup: 2 (20.0%)",
        "  LeastSquaresFallback: 1 (10.0%)",
        "  Failed: 4 (40.0%)",
        "-- exact (DependencyOrder+JointGroup): 5 (50.0%)",
        "-- fallback (LeastSquares+Failed):     5 (50.0%)",
        "  measured relative errors: 5/10",
        "    Failed(SolverFailed): 5",
        "    Measured: 5",
    ] {
        assert!(
            run.stdout.contains(line),
            "`{line}` is missing in\n{}",
            run.stdout
        );
    }
    assert_eq!(run.stderr, "");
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

/// Runs the tool on a catalogue built by `rows`.
fn validate(name: &str, rows: &str) -> ChildRun {
    let path: PathBuf = std::env::temp_dir().join(format!(
        "pleochroma_validation_process_{}_{name}.sqlite",
        std::process::id()
    ));
    std::fs::remove_file(&path).unwrap_or_default();
    {
        let conn = rusqlite::Connection::open(&path).expect("create the catalogue");
        conn.execute_batch(
            "CREATE TABLE attached_files (id INTEGER, detail_id INTEGER, name TEXT, content BLOB);
             CREATE TABLE diagram_details (id INTEGER, cw_ratio REAL, pw_ratio REAL,
                                           volume REAL, lw_ratio REAL, hw_ratio REAL);",
        )
        .expect("create the tables");
        conn.execute_batch(rows).expect("insert the rows");
    }
    let run = child(&format!("--db\n{}", path.display()));
    std::fs::remove_file(&path).expect("remove the catalogue");
    run
}

/// A clean catalogue reports no warning and counts the designs that do not
/// parse; one with rows that do not convert is refused with their count and the first error on
/// standard error.
#[test]
fn the_tool_counts_statuses_and_refuses_dropped_rows_with_the_first_error() {
    let good = blob(
        "g 96 0.0\ny 8 y\nI 1.54\n\
         a -42.0 0.9 12 36 60 84 n P1\n\
         a 90.0 1.0 12 36 60 84 n G1\n\
         a 35.0 0.7 12 36 60 84 n C1\n\
         a 0.0 0.5 96 n T1\n",
    );
    let unparsed = format!(
        "INSERT INTO attached_files VALUES (1, 1, 'a.asc', {good});
         INSERT INTO attached_files VALUES (2, 2, 'b.asc', {});
         INSERT INTO attached_files VALUES (3, 3, 'c.asc', {});",
        blob("g 96 0.0\ny 8 y\nI 1.54\n"),
        blob("invalid fixture"),
    );
    let clean = validate("clean", &unparsed);
    assert_eq!(clean.status, Some(0), "{}", clean.stderr);
    assert_eq!(clean.stderr, "");
    for line in [
        "3 unique designs after dedup by detail_id.",
        "attempted: 3, classified: 3",
        "invalid (parse failed): 2",
        "designs parsed OK:  1",
        "designs parse error: 2",
    ] {
        assert!(
            clean.stdout.contains(line),
            "`{line}` is missing in\n{}",
            clean.stdout
        );
    }

    let mixed = validate(
        "mixed",
        &format!(
            "{unparsed}
             INSERT INTO attached_files VALUES (4, 4, 'd.asc', 5);
             INSERT INTO attached_files VALUES (5, 'five', 'e.asc', {good});"
        ),
    );
    assert_eq!(mixed.status, Some(2), "{}", mixed.stdout);
    assert!(
        mixed.stderr.contains(
            "meet_solver_validation: catalogue validation refused: 2 attached .asc row(s) did not \
             convert; first error: Invalid column type Integer at index: 1, name: content"
        ),
        "{}",
        mixed.stderr
    );
    assert!(!mixed.stdout.contains("unique designs"), "{}", mixed.stdout);
}
