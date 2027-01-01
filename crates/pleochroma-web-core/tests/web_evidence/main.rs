//! The evidence ledger of the browser version: every requirement of the source board against a
//! test that can run. See `README.md`. A clean source audit is not a pass; only the run
//! records can show one.

mod defects;
mod signoff;

use std::path::{Path, PathBuf};

use pleochroma_rules::evidence::{
    Sources, files,
    inventory::{self, Hierarchy, Manifest},
    records::{self, Demands, Ledger},
};

const PACKAGE: &str = env!("CARGO_MANIFEST_DIR");

/// The two lessons of the render queue: a leaf and a scenario key that is the lesson's id.
const RENDER_JOB_LESSONS: [(&str, &str); 2] = [
    ("100d5d8478848d17", "output-render-jobs"),
    ("100d5d8478848d17", "output-render-jobs-queue"),
];

fn here() -> PathBuf {
    Path::new(PACKAGE).join("tests/web_evidence")
}

/// The workspace sources. The browser source tests skip when the web app or the desktop app
/// they mirror is not beside this crate; here both have to be, so their guards cannot fire.
fn workspace() -> Sources {
    let root = Path::new(PACKAGE).join("../..");
    assert!(
        root.join("apps/pleochroma-web/src").is_dir(),
        "the ledger needs the web app beside this crate"
    );
    assert!(
        root.join("apps/pleochroma-cut/ui").is_dir(),
        "the ledger needs the desktop app beside this crate"
    );
    let mut sources = Sources::new(root);
    sources.rule_out_skip("web_app");
    sources.rule_out_skip("desktop_app");
    sources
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

fn manifest() -> Manifest {
    inventory::manifest(&hierarchy(), &rows("inventory"), "WEB-").expect("the source manifest")
}

/// The part of the manifest whose scenarios `keep` selects.
fn part(keep: impl Fn(&str, &str) -> bool) -> Manifest {
    manifest()
        .into_iter()
        .filter(|((leaf, key), _)| keep(leaf, key))
        .collect()
}

/// The rows of `records` that stand for a scenario of `manifest`.
fn rows_of(manifest: &Manifest, records: &str) -> String {
    records
        .lines()
        .filter(|row| {
            let mut columns = row.split('\t');
            let leaf = columns.next().unwrap_or_default().to_owned();
            let key = columns.next().unwrap_or_default().to_owned();
            manifest.contains_key(&(leaf, key))
        })
        .flat_map(|row| [row, "\n"])
        .collect()
}

fn audit(manifest: &Manifest, records: &str, sources: &mut Sources) -> Result<Ledger, String> {
    records::audit(manifest, &Demands::new(), records, sources)
        .map_err(|problems| problems.join("\n"))
}

fn ledger() -> Ledger {
    audit(&manifest(), &rows("records"), &mut workspace()).unwrap_or_else(|why| panic!("{why}"))
}

/// The WEB requirements of the board, by number.
fn web_numbers() -> Vec<String> {
    [
        1..=35,
        40..=56,
        60..=78,
        80..=86,
        100..=112,
        120..=137,
        140..=156,
        160..=163,
        170..=174,
    ]
    .into_iter()
    .flatten()
    .chain([180])
    .map(|number| format!("WEB-{number}"))
    .collect()
}

#[test]
fn the_source_manifest_matches_the_hierarchy_of_the_board() {
    let leaves = hierarchy();
    let of = |task: &str| leaves.values().filter(|g| g.starts_with(task)).count();
    assert_eq!([of("W1."), of("W2.")], [26, 136]);
    assert_eq!(leaves.len(), 162);
    assert_eq!(
        inventory::missing_labels(&manifest(), &web_numbers()),
        [] as [String; 0]
    );
}

#[test]
fn every_source_scenario_has_a_record_that_can_run() {
    let ledger = ledger();
    eprintln!(
        "{} scenarios reviewed by source, none of them shown to pass.\n\
         External: {:#?}\nSuperseded: {:#?}",
        ledger.reviewed.len(),
        ledger.external,
        ledger.superseded,
    );
    assert_eq!(
        ledger.gaps,
        std::collections::BTreeSet::new(),
        "a requirement without sufficient evidence needs a test"
    );
    assert_eq!(
        records::replacements(&manifest(), &rows("records")),
        [] as [String; 0]
    );
}

/// The worked example of `README.md` is held to the same checks as a record.
#[test]
fn the_worked_example_passes_the_audit() {
    let row = read("example.tsv");
    let mut columns = row.split('\t');
    let (leaf, key) = (columns.next(), columns.next());
    let only = part(|l, k| Some(l) == leaf && Some(k) == key);
    let ledger = audit(&only, &row, &mut workspace()).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(ledger.reviewed.len(), 1);
}

#[test]
fn both_render_job_lessons_have_a_reviewed_record() {
    let lessons = part(|leaf, key| {
        RENDER_JOB_LESSONS
            .iter()
            .any(|&(of, id)| of == leaf && id == key)
    });
    assert_eq!(
        lessons.len(),
        RENDER_JOB_LESSONS.len(),
        "both are inventoried"
    );
    let records = rows_of(&lessons, &rows("records"));
    let ledger = audit(&lessons, &records, &mut workspace()).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(ledger.reviewed.len(), RENDER_JOB_LESSONS.len());
}

#[test]
#[ignore = "sign-off: needs the lead's run files in runs/, reached.tsv and revision.txt"]
fn recorded_runs_establish_every_reviewed_scenario() {
    let files = files::folder(&here().join("runs"), "txt");
    let files: Vec<_> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let ledger = ledger();
    eprintln!("Not shown by these runs: {:#?}", ledger.external);
    signoff::signed_off(
        &ledger.reviewed,
        &files,
        &read("reached.tsv"),
        &workspace(),
        read("revision.txt").trim(),
    )
    .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(ledger.gaps, std::collections::BTreeSet::new());
    assert_eq!(
        records::replacements(&manifest(), &rows("records")),
        [] as [String; 0]
    );
    assert_eq!(ledger.superseded.len(), 3);
}
