//! Corpus-wide validation harness for `pleochroma::geometry::meet_solver`.
//!
//! Reads every real `.asc` file from `facet_diagrams.sqlite` (one per design, deduplicated
//! by `detail_id`, keeping the first row). It blanks only the *masts*; angles, indices, gear
//! and meet text stay. [`meet_solver::solve_meet_points`] then re-derives the masts, and the
//! result is compared with the file's recorded masts, which serve as ground truth.
//!
//! # Why this lives in `examples/`
//!
//! It needs a real catalogue of thousands of designs, and `facet_diagrams.sqlite` is the
//! user's own library, not shipped with the repository. A `#[test]` cannot depend on data
//! that may be absent. The solver's verify acceptance tolerance is judged against this
//! harness's full-corpus runs (see `geometry::meet_solver::verify`), so the harness is what
//! re-checks it.
//!
//! The solver's unit tests cover synthetic cases. This harness covers whether the solver
//! reproduces real recorded masts.
//!
//! Run from the workspace root (or pass `--db <path>`); the catalogue is opened read-only and a
//! missing file ends the run with a message:
//! ```text
//! cargo run --profile probe -p pleochroma --example meet_solver_validation
//! ```
//!
//! Reports A (recorded-mast anchors) and B (printed-ratio anchors) always run, at about
//! 45 s each on the full corpus. Append `verified` to also run Reports C and D, which
//! add the externally verified repair search scored against the printed `Vol/W^3`, `L/W`,
//! `C/W`, `P/W` and `H/W` figures. Each design runs up to ~120 pipelines, so the full
//! corpus takes about 25-35 minutes:
//! ```text
//! cargo run --profile probe -p pleochroma --example meet_solver_validation -- verified
//! ```
//!
//! # Parallelism
//!
//! Each design's solve is independent. All rows are read on the main thread first (the
//! sqlite read is cheap; the candidate-vertex enumeration is the cost), then
//! `std::thread::scope` workers take rows in interleaved order, which balances load when
//! per-design cost varies by orders of magnitude. Plain `std::thread` is used rather than
//! `rayon`, because `pleochroma` is kept near-dependency-free. Results are re-slotted by
//! original row index, so the reported statistics do not depend on thread scheduling.

use std::collections::HashSet;

mod coverage;
mod print_report;
#[cfg(test)]
mod process_tests;
mod run_and_report;
mod scoring;
mod solve_ratio_anchored;
mod solve_real_mast;
mod types;
mod verified_extras;

use pleochroma_example_support::meet_solver_db::{find_db_path, load_asc_rows, open_read_only};
use run_and_report::run_and_report;
use solve_ratio_anchored::{solve_one_ratio_anchored, solve_one_ratio_anchored_verified};
use solve_real_mast::{solve_one, solve_one_verified};
use types::AscRow;
use verified_extras::{count_ratio_coverage_for_designs_without_asc, print_verified_extras};

/// The command line: whether to run Reports C and D, and the catalogue path when given.
struct Options {
    verified: bool,
    db_path: Option<String>,
}

/// Parses `[verified | --verified] [--db <path>]`; any other argument is an error.
fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        verified: false,
        db_path: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "verified" | "--verified" => options.verified = true,
            "--db" => options.db_path = Some(args.next().ok_or("--db needs a path")?),
            other => {
                return Err(format!(
                    "unknown argument `{other}` (usage: [verified] [--db <path>])"
                ));
            }
        }
    }
    Ok(options)
}

fn main() {
    std::process::exit(run_main(std::env::args().skip(1)));
}

/// [`run`] with its error written to standard error; returns the exit status.
fn run_main(args: impl IntoIterator<Item = String>) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("meet_solver_validation: {message}");
            2
        }
    }
}

/// Reads every `.asc` row of the catalogue, keeps the first row of each `detail_id` and prints
/// the loaded, deduplicated and printed-ratio counts.
fn load_unique_rows(conn: &rusqlite::Connection) -> Result<Vec<AscRow>, String> {
    let loaded = load_asc_rows(conn);
    if loaded.dropped > 0 {
        return Err(format!(
            "catalogue validation refused: {} attached .asc row(s) did not convert; first error: {}",
            loaded.dropped,
            loaded.first_error.as_deref().unwrap_or("?")
        ));
    }
    if loaded.rows.is_empty() {
        return Err("catalogue validation requires at least one .asc attachment".into());
    }
    let rows = loaded.rows;
    println!(
        "Loaded {} attached .asc rows from the database.",
        rows.len()
    );

    // Dedup by detail_id, keeping the first row per design. Sequential, so the processing
    // order is fixed across runs.
    let mut seen_designs: HashSet<i64> = HashSet::new();
    let unique_rows: Vec<AscRow> = rows
        .into_iter()
        .filter(|row| seen_designs.insert(row.detail_id))
        .collect();
    println!(
        "{} unique designs after dedup by detail_id.",
        unique_rows.len()
    );

    let with_crown_ratio = unique_rows.iter().filter(|r| r.cw_ratio.is_some()).count();
    let with_pavilion_ratio = unique_rows.iter().filter(|r| r.pw_ratio.is_some()).count();
    let with_both = unique_rows
        .iter()
        .filter(|r| r.cw_ratio.is_some() && r.pw_ratio.is_some())
        .count();
    println!(
        "  of those, {with_crown_ratio} have a printed cw_ratio, {with_pavilion_ratio} a printed pw_ratio, {with_both} both."
    );
    Ok(unique_rows)
}

/// Runs the tool on the command line `args` (without the program name).
///
/// # Errors
///
/// The message of an unknown argument, a missing catalogue or a catalogue that cannot be opened.
fn run(args: impl IntoIterator<Item = String>) -> Result<(), String> {
    let options = parse_args(args)?;
    let db_path = find_db_path(options.db_path.as_deref())?;
    println!("Using database: {db_path}");
    let conn = open_read_only(&db_path)?;
    let unique_rows = load_unique_rows(&conn)?;
    let no_asc_ratio_coverage = count_ratio_coverage_for_designs_without_asc(&conn);
    println!(
        "  designs in diagram_details with NO attached .asc at all: {} total, {} with cw_ratio, \
         {} with pw_ratio, {} with both (the population Item 1 exists to serve).",
        no_asc_ratio_coverage.0,
        no_asc_ratio_coverage.1,
        no_asc_ratio_coverage.2,
        no_asc_ratio_coverage.3
    );

    run_and_report(
        "REPORT A -- baseline: bootstrapped from each file's own tier-0 REAL mast \
         (harness-only crutch; not available without an .asc file)",
        &unique_rows,
        solve_one,
        |d| d.anchoring.no_scale_reference,
    );
    run_and_report(
        "REPORT B -- production path: anchored from printed C/W, P/W proportions \
         (falls back to tier-0 real mast only when a block's ratio is missing)",
        &unique_rows,
        solve_one_ratio_anchored,
        |d| d.parse_ok && !d.anchoring.fully_ratio_anchored,
    );

    // Reports C and D are opt-in (`verified` argument), see the module doc.
    if options.verified {
        run_verified_reports(&unique_rows);
    }
    Ok(())
}

/// Reports C and D: the externally verified repair search, with its accounting.
fn run_verified_reports(unique_rows: &[AscRow]) {
    let results = run_and_report(
        "REPORT C -- externally verified: Report A anchoring plus the printed-proportion \
         repair search (solve_meet_points_verified; pass `verified` to run this)",
        unique_rows,
        solve_one_verified,
        |d| d.anchoring.no_scale_reference,
    );
    print_verified_extras(&results);

    let results_d = run_and_report(
        "REPORT D -- production path, calibrated + verified: printed-ratio anchors marked \
         adjustable and calibrated against the printed figures, then the repair search \
         (solve_meet_points_verified with adjustable anchors; pass `verified` to run this)",
        unique_rows,
        solve_one_ratio_anchored_verified,
        |d| d.parse_ok && !d.anchoring.fully_ratio_anchored,
    );
    print_verified_extras(&results_d);
}

#[cfg(test)]
mod tests {
    use super::{
        AscRow, coverage, load_unique_rows, parse_args, print_report, run, run_and_report, scoring,
        solve_one, types,
    };

    fn args(list: &[&str]) -> impl Iterator<Item = String> {
        list.iter()
            .map(|arg| (*arg).to_string())
            .collect::<Vec<_>>()
            .into_iter()
    }

    /// `--verified` is accepted like `verified`, and any argument the tool does not know
    /// is an error instead of a silent run of Reports A and B only.
    #[test]
    fn unknown_arguments_are_rejected_and_both_verified_spellings_work() {
        assert!(parse_args(args(&["verified"])).expect("verified").verified);
        assert!(
            parse_args(args(&["--verified"]))
                .expect("--verified")
                .verified
        );
        assert!(!parse_args(args(&[])).expect("no arguments").verified);
        let db = parse_args(args(&["--db", "x.sqlite"])).expect("--db");
        assert_eq!(db.db_path.as_deref(), Some("x.sqlite"));
        assert!(parse_args(args(&["--verifed"])).is_err());
        assert!(parse_args(args(&["--db"])).is_err());
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_string()).collect()
    }

    /// A scratch catalogue file that is removed when it goes out of scope.
    struct ScratchFile(std::path::PathBuf);

    impl ScratchFile {
        fn path(&self) -> String {
            self.0.to_str().expect("a UTF-8 temp path").to_string()
        }
    }

    impl Drop for ScratchFile {
        fn drop(&mut self) {
            std::fs::remove_file(&self.0).unwrap_or_default();
        }
    }

    fn scratch_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("pleochroma_lk2_14_{}_{name}", std::process::id()))
    }

    /// A catalogue with the two tables the tool reads and one small 8-fold design.
    fn scratch_catalogue(name: &str) -> ScratchFile {
        let file = ScratchFile(scratch_path(name));
        std::fs::remove_file(&file.0).unwrap_or_default();
        let conn = rusqlite::Connection::open(&file.0).expect("create the scratch catalogue");
        conn.execute_batch(
            "CREATE TABLE attached_files (id INTEGER, detail_id INTEGER, name TEXT, content BLOB);
             CREATE TABLE diagram_details (id INTEGER, cw_ratio REAL, pw_ratio REAL,
                                           volume REAL, lw_ratio REAL, hw_ratio REAL);
             INSERT INTO diagram_details VALUES (7, 0.35, 0.45, 0.2, 1.0, 0.8);",
        )
        .expect("create the tables");
        let schedule = "g 96 0.0\ny 8 y\nI 1.54\n\
                        a -42.0 0.9 12 36 60 84 n P1\n\
                        a 90.0 1.0 12 36 60 84 n G1\n\
                        a 35.0 0.7 12 36 60 84 n C1\n\
                        a 0.0 0.5 96 n T1\n";
        conn.execute(
            "INSERT INTO attached_files VALUES (1, 7, 'small.asc', ?1)",
            [schedule.as_bytes()],
        )
        .expect("insert the design");
        file
    }

    fn miniature_solve(row: &AscRow) -> types::DesignResult {
        use pleochroma::geometry::meet_solver::{SolveError, SolveStrategy, SolvedTier};
        use types::ConstraintKind::{MeetExisting, ScaleReference};

        if row.detail_id == 0 {
            return solve_one(row);
        }
        assert_ne!(row.detail_id, 1, "injected solve panic");

        let schedule = pleochroma_formats::asc::parse_asc(
            std::str::from_utf8(&row.content).expect("fixture text"),
        )
        .expect("fixture parses");
        let (strategy, mast) = match row.detail_id {
            2 => (SolveStrategy::Failed, 2.0),
            3 => (SolveStrategy::DependencyOrder, f64::NAN),
            5 => (SolveStrategy::LeastSquaresFallback, 2.0),
            _ => (SolveStrategy::DependencyOrder, 2.0),
        };
        let mut result = types::DesignResult {
            parse_ok: true,
            solve_error: (row.detail_id == 8).then_some(SolveError::Cancelled),
            ..types::DesignResult::default()
        };
        let tier = |strategy, mast| SolvedTier {
            strategy,
            mast,
            detail: String::new(),
        };
        let solved = [
            tier(SolveStrategy::ScaleReference, 1.0),
            tier(strategy, mast),
        ];
        scoring::score_solved_tiers(
            &schedule,
            (
                if row.detail_id == 8 {
                    &solved[..0]
                } else {
                    &solved[..]
                },
                &[],
            ),
            &[ScaleReference, MeetExisting],
            &[None, None],
            |index| index == 0 || row.detail_id == 7,
            &mut result,
        );
        result
    }

    #[test]
    fn miniature_catalogue_accounts_for_every_validation_exit() {
        let catalogue = scratch_catalogue("miniature.sqlite");
        let db = rusqlite::Connection::open(&catalogue.0).unwrap();
        db.execute("DELETE FROM attached_files", []).unwrap();
        for detail in 0..9 {
            let text = match detail {
                0 => "invalid fixture",
                4 => "g 96 0.0\ny 8 y\nI 1.54\na 80.0 1.0 0\na 60.0 0.0 0\n",
                _ => "g 96 0.0\ny 8 y\nI 1.54\na 80.0 1.0 0\na 60.0 2.0 0\n",
            };
            db.execute(
                "INSERT INTO attached_files VALUES (?1, ?1, 'fixture.asc', ?2)",
                rusqlite::params![detail, text.as_bytes()],
            )
            .unwrap();
        }
        let rows = load_unique_rows(&db).expect("one row in each of nine outcomes");
        let results = run_and_report("miniature", &rows, miniature_solve, |_| false);
        assert_eq!(results.len(), rows.len());
        let report = coverage::design_coverage_report(&results);
        for expected in [
            "attempted: 9, classified: 9",
            "invalid: 4, cancelled: 1, no requested tiers: 1, unavailable: 1, estimated: 1, fully solved: 1",
            "invalid (parse failed): 1",
            "invalid (solver panicked): 1",
            "invalid (SolverFailed): 1",
            "invalid (NonFinite): 1",
            "unavailable (MissingReference): 1",
            "estimated (FitFallback): 1",
            "cancelled (CallerStopped): 1",
        ] {
            assert!(report.contains(expected), "{report}");
        }
        let complete: Vec<_> = results
            .iter()
            .filter(|result| coverage::is_fully_solved(result))
            .collect();
        assert_eq!(complete.len(), 1);
        assert_eq!(
            complete[0].worst_err.measured_value().map(f64::to_bits),
            Some(0.0_f64.to_bits())
        );
        assert_eq!(
            print_report::median(&[f64::NAN, f64::INFINITY]),
            "unavailable"
        );

        db.execute("DELETE FROM attached_files WHERE detail_id = 6", [])
            .unwrap();
        let rows = load_unique_rows(&db).unwrap();
        let results = run_and_report(
            "miniature without exact fixture",
            &rows,
            miniature_solve,
            |_| false,
        );
        let report = coverage::design_coverage_report(&results);
        assert!(report.contains("attempted: 8, classified: 8"), "{report}");
        assert!(report.contains("fully solved: 0"), "{report}");

        db.execute("DELETE FROM attached_files", []).unwrap();
        let error = load_unique_rows(&db)
            .err()
            .expect("removing all fixtures must fail validation");
        assert!(error.contains("requires at least one .asc"), "{error}");
    }

    /// An argument error ends the run before any catalogue is opened, so a misspelt
    /// `--verified` is no silent run of Reports A and B and no file is created.
    #[test]
    fn the_tool_refuses_an_unknown_argument_before_it_opens_a_catalogue() {
        let message = run(strings(&["--verifed"])).expect_err("a misspelt option is refused");
        assert!(
            message.contains("unknown argument `--verifed`"),
            "{message}"
        );
        assert!(message.contains("usage"), "{message}");
        let message = run(strings(&["--db"])).expect_err("--db without a path is refused");
        assert!(message.contains("--db needs a path"), "{message}");
        let missing = scratch_path("missing.sqlite");
        let text = missing.to_str().expect("a UTF-8 temp path").to_string();
        let message = run(vec!["--db".to_string(), text, "bogus".to_string()])
            .expect_err("the argument error comes first");
        assert!(message.contains("bogus"), "{message}");
        assert!(!missing.exists(), "no catalogue file may be created");
    }

    /// The tool runs Reports A and B on a catalogue, Reports C and D with either
    /// spelling of `verified`, and names a missing catalogue.
    #[test]
    fn the_tool_runs_all_four_reports_on_a_scratch_catalogue() {
        let catalogue = scratch_catalogue("catalogue.sqlite");
        let path = catalogue.path();
        assert_eq!(run(vec!["--db".to_string(), path.clone()]), Ok(()));
        assert_eq!(
            run(vec![
                "verified".to_string(),
                "--db".to_string(),
                path.clone()
            ]),
            Ok(())
        );
        assert_eq!(
            run(vec!["--verified".to_string(), "--db".to_string(), path]),
            Ok(())
        );
        let missing = scratch_path("absent.sqlite");
        let text = missing.to_str().expect("a UTF-8 temp path").to_string();
        let message = run(vec!["--db".to_string(), text.clone()])
            .expect_err("a missing catalogue is an error");
        assert!(message.contains(&text), "{message}");
    }
}
