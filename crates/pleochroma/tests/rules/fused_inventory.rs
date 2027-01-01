//! The check of the one table of fused and plain arithmetic in the production code.
//!
//! Every production file under `src` that holds a `mul_add(` call has a row in
//! `arithmetic_rules.rs`: `Fused` with the exact number of sites, or `Plain` with none. A file
//! with a fused site and no row fails the test with the row to add, so a new fused site, or a
//! plain rewrite of a site that has a GPU twin, cannot pass unnoticed. The production files are
//! the module files `lib.rs` reaches without a `cfg` that requires `test`, and the production
//! part of a file is the file without its test-gated items (`production_part.rs`).

use super::{
    arithmetic_rules::{ARITHMETIC_RULES, Rule},
    production_part::{production_fused_sites, production_source_files},
};

/// Every production file with a fused site has one row in
/// [`ARITHMETIC_RULES`] with exactly its number of `mul_add(` calls, a plain row holds none, a
/// row names an existing file once, and every row says why. The test prints the rows to add.
#[test]
fn every_production_file_is_fused_or_plain_by_one_table() {
    let files = production_source_files(super::crate_dir());
    assert!(files.len() > 300, "the walk read {} files", files.len());

    let mut failures = Vec::new();
    let mut to_add = Vec::new();
    let (mut plain_rows, mut fused_rows, mut total_sites) = (0, 0, 0);
    for (index, (path, rule)) in ARITHMETIC_RULES.iter().enumerate() {
        if ARITHMETIC_RULES[..index]
            .iter()
            .any(|(other, _)| other == path)
        {
            failures.push(format!("{path}: two rows for one file"));
        }
        if index > 0 && ARITHMETIC_RULES[index - 1].0 >= *path {
            failures.push(format!("{path}: the rows are not sorted by path"));
        }
        let why = match rule {
            Rule::Fused { why, .. } | Rule::Plain { why } => *why,
        };
        if why.is_empty() {
            failures.push(format!("{path}: the row has no reason"));
        }
        let Some((_, text)) = files.iter().find(|(file, _)| file == path) else {
            failures.push(format!(
                "{path}: the row names a file the walk did not find"
            ));
            continue;
        };
        let counted = production_fused_sites(text);
        match rule {
            Rule::Fused { sites, .. } => {
                fused_rows += 1;
                total_sites += sites;
                if *sites != counted {
                    failures.push(format!(
                        "{path}: row says {sites} fused sites, found {counted}"
                    ));
                }
            }
            Rule::Plain { .. } => {
                plain_rows += 1;
                if counted != 0 {
                    failures.push(format!("{path}: a plain row, found {counted} fused sites"));
                }
            }
        }
    }
    for (path, text) in &files {
        let counted = production_fused_sites(text);
        if counted > 0 && !ARITHMETIC_RULES.iter().any(|(row, _)| row == path) {
            failures.push(format!(
                "add a row for {path}: fused (which twin?) or plain"
            ));
            to_add.push(format!("    (\"{path}\", fused({counted}, UNCLASSIFIED)),"));
        }
    }
    assert!(
        failures.is_empty(),
        "the arithmetic table is out of step:\n{}\nrows to paste into ARITHMETIC_RULES:\n{}",
        failures.join("\n"),
        to_add.join("\n")
    );
    // A table that matches nothing must not pass: the floors of today's table (109 rows: 100
    // fused with 358 sites, 9 plain).
    assert!(
        ARITHMETIC_RULES.len() >= 100,
        "{} rows",
        ARITHMETIC_RULES.len()
    );
    assert!(plain_rows >= 6, "{plain_rows} plain rows");
    assert!(fused_rows >= 90, "{fused_rows} fused rows");
    assert!(total_sites > 330, "{total_sites} counted sites");
}
