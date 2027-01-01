//! Prints the `coverage` rows of `reached.tsv` for one configuration of an evidence ledger.
//!
//! `cargo run -p pleochroma-rules --example reached_rows -- LEDGER PACKAGE TARGET FEATURES LCOV`
//!
//! `LEDGER` is the folder of the ledger (the one with `records/`), `LCOV` a report of exactly
//! that configuration that includes the test files. Rows go to standard output, assertions the
//! report does not show to standard error.

use std::{env, fs, path::Path, process::ExitCode};

use pleochroma_rules::evidence::{Sources, coverage, files};

const USAGE: &str = "usage: reached_rows LEDGER PACKAGE TARGET FEATURES LCOV";

fn run(arguments: &[String]) -> Result<coverage::Reached, String> {
    let [ledger, package, target, features, report] = arguments else {
        return Err(USAGE.to_owned());
    };
    let records = Path::new(ledger).join("records");
    if !records.is_dir() {
        return Err(format!("{} is no folder\n{USAGE}", records.display()));
    }
    let lcov = fs::read_to_string(report).map_err(|error| format!("{report}: {error}"))?;
    let mut sources = Sources::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    coverage::reached_rows(
        &files::rows(&records),
        (package, target, features),
        &lcov,
        &mut sources,
    )
    .map_err(|problems| problems.join("\n"))
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    match run(&arguments) {
        Ok(reached) => {
            for row in &reached.rows {
                println!("{row}");
            }
            for missing in &reached.missing {
                eprintln!("{missing}");
            }
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
