//! The evidence ledger of the worker's source board: manifest, mapping records and run records.
//! See `README.md`. A clean source audit is not a pass; only the run records can show one.

use std::path::{Path, PathBuf};

use pleochroma_rules::evidence::{
    Sources, files,
    inventory::{self, Hierarchy, Manifest},
    records::{self, Demands, Ledger},
    runs,
};

const PACKAGE: &str = env!("CARGO_MANIFEST_DIR");

fn here() -> PathBuf {
    Path::new(PACKAGE).join("tests/worker_evidence")
}

fn workspace() -> Sources {
    Sources::new(Path::new(PACKAGE).join("../.."))
}

fn read(name: &str) -> String {
    files::read(&here(), name)
}

fn rows(name: &str) -> String {
    files::rows(&here().join(name))
}

fn hierarchy() -> Hierarchy {
    inventory::hierarchy(&read("hierarchy.tsv")).expect("the source hierarchy")
}

fn manifest() -> (Manifest, Demands) {
    let manifest =
        inventory::manifest(&hierarchy(), &rows("inventory"), "WK-").expect("the source manifest");
    let demands = records::demands(&manifest, &read("demands.tsv")).expect("the demands");
    (manifest, demands)
}

/// The leaf counts of the manifest, by kind.
fn counts(leaves: &Hierarchy) -> [usize; 4] {
    let mut counts = [0; 4];
    for group in leaves.values() {
        let slot = if group.starts_with("T10") {
            continue;
        } else if group.ends_with("-L") {
            1
        } else if group.starts_with("T1.") {
            2
        } else if group == "T9" {
            3
        } else {
            0
        };
        counts[slot] += 1;
    }
    counts
}

fn ledger() -> Ledger {
    let (manifest, demands) = manifest();
    records::audit(&manifest, &demands, &rows("records"), &mut workspace())
        .unwrap_or_else(|problems| panic!("{}", problems.join("\n")))
}

#[test]
fn the_source_manifest_matches_the_hierarchy_of_the_board() {
    assert_eq!(counts(&hierarchy()), [425, 7, 21, 12]);
    let (manifest, _) = manifest();
    let findings: Vec<String> = (1..=425).map(|number| format!("WK-{number:03}")).collect();
    assert_eq!(
        inventory::missing_labels(&manifest, &findings),
        [] as [String; 0]
    );
}

#[test]
fn every_source_scenario_has_a_record_that_can_run() {
    let ledger = ledger();
    eprintln!(
        "{} scenarios reviewed by source, none of them shown to pass.\n\
         External: {:#?}\nSuperseded: {:#?}\nGaps: {:#?}",
        ledger.reviewed.len(),
        ledger.external,
        ledger.superseded,
        ledger.gaps,
    );
}

/// The worked example of `README.md` is held to the same checks as a record.
#[test]
fn the_worked_example_passes_the_audit() {
    let (manifest, demands) = manifest();
    let row = read("example.tsv");
    let first = row.split('\t').next().expect("a leaf id");
    let only: Manifest = manifest
        .into_iter()
        .filter(|((leaf, key), _)| leaf == first && row.split('\t').nth(1) == Some(key.as_str()))
        .collect();
    let ledger = records::audit(&only, &demands, &row, &mut workspace())
        .unwrap_or_else(|problems| panic!("{}", problems.join("\n")));
    assert_eq!(ledger.reviewed.len(), 1);
}

#[test]
#[ignore = "sign-off: needs the lead's run files in runs/ and reached.tsv"]
fn recorded_runs_establish_every_reviewed_scenario() {
    let files = files::folder(&here().join("runs"), "txt");
    let files: Vec<_> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let ledger = ledger();
    runs::join(
        &ledger.reviewed,
        &files,
        &read("reached.tsv"),
        &workspace(),
        &[runs::ENGINES],
    )
    .unwrap_or_else(|problems| panic!("{}", problems.join("\n")));
    assert_eq!(ledger.gaps, std::collections::BTreeSet::new());
}
