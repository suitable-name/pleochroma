//! Tests that moved between modules and targets are reconciled
//! by identity, and the moves the tree records are still discovered where it says.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use pleochroma_rules::{
    ListedTest, TestTarget, listed_from_libtest, parse_test_changes, parse_test_inventory,
    reconcile_tests, test_paths,
};

/// The listing before a migration: one test each in a library, an integration, an example, a
/// bench and an explicit harness target, and one ignored test.
const BEFORE: &str = "\
p\tlib\tdefault\tmodel::round_trip\trun
p\ttest:io\tdefault\treads_a_file\trun
p\ttest:io\tdefault\treads_a_folder\tignored
p\texample:probe\tdefault\tprobe_parses\trun
p\tbench:hot\tdefault\thot_path\trun
p\ttest:harness\tui-harness\topens_the_window\trun
";

/// The same tests after the move, with `reads_a_file` renamed into a module.
const AFTER: &str = "\
p\tlib\tdefault\tmodel::round_trip\trun
p\ttest:io\tdefault\tfiles::reads_a_file\trun
p\ttest:io\tdefault\treads_a_folder\tignored
p\texample:probe\tdefault\tprobe_parses\trun
p\tbench:hot\tdefault\thot_path\trun
p\ttest:harness\tui-harness\topens_the_window\trun
";

const RENAME: &str =
    "rename\tp\ttest:io\tdefault\treads_a_file\tp\ttest:io\tdefault\tfiles::reads_a_file\n";

fn listed(text: &str) -> Vec<ListedTest> {
    parse_test_inventory(text).expect("a well-formed inventory")
}

fn problems(after: &str, changes: &str) -> Vec<String> {
    let changes = parse_test_changes(changes).expect("well-formed changes");
    reconcile_tests(&listed(BEFORE), &listed(after), &changes)
}

/// The documented rename and the preserved ignored test reconcile. Fails when
/// a reviewed rename is still reported.
#[test]
fn a_reviewed_move_reconciles() {
    assert_eq!(problems(AFTER, RENAME), [] as [String; 0]);
    assert_eq!(
        problems(AFTER, ""),
        ["missing: p test:io [default] reads_a_file"],
        "without the record the rename is a lost test"
    );
}

/// A removed test, a disabled target and a duplicate that keeps the total are
/// each named with their target. Fails when only totals are compared.
#[test]
fn a_lost_identity_is_named_even_when_the_total_is_unchanged() {
    let removed = AFTER.replace("p\tbench:hot\tdefault\thot_path\trun\n", "");
    assert_eq!(
        problems(&removed, RENAME),
        ["missing: p bench:hot [default] hot_path"]
    );

    let duplicated = AFTER.replace(
        "p\texample:probe\tdefault\tprobe_parses\trun\n",
        "p\tlib\tdefault\tmodel::round_trip\trun\n",
    );
    assert_eq!(listed(&duplicated).len(), listed(BEFORE).len());
    assert_eq!(
        problems(&duplicated, RENAME),
        [
            "listed twice after: p lib [default] model::round_trip",
            "missing: p example:probe [default] probe_parses",
        ]
    );
}

/// A test that now runs in another target, or whose feature target is no
/// longer invoked, is not the same test. Fails when an identity is only its path.
#[test]
fn a_wrong_target_or_feature_configuration_is_reported() {
    let moved = AFTER.replace("p\ttest:harness\tui-harness", "p\tlib\tdefault");
    assert_eq!(
        problems(&moved, RENAME),
        ["missing: p test:harness [ui-harness] opens_the_window \
          (listed as p lib [default] opens_the_window)"]
    );
    let disabled = AFTER.replace("p\ttest:harness\tui-harness\topens_the_window\trun\n", "");
    assert_eq!(
        problems(&disabled, RENAME),
        ["missing: p test:harness [ui-harness] opens_the_window"]
    );
}

/// An ignored test that starts to run or a running test that is ignored, a
/// retirement and a record that names nothing are each reported.
#[test]
fn a_changed_status_or_a_stale_record_is_reported() {
    let ignored = AFTER.replace("model::round_trip\trun", "model::round_trip\tignored");
    assert_eq!(
        problems(&ignored, RENAME),
        ["now ignored: p lib [default] model::round_trip"]
    );
    let running = AFTER.replace("reads_a_folder\tignored", "reads_a_folder\trun");
    assert_eq!(
        problems(&running, RENAME),
        ["no longer ignored: p test:io [default] reads_a_folder"]
    );

    let retire = format!("{RENAME}retire\tp\tbench:hot\tdefault\thot_path\tfolded into model\n");
    assert_eq!(
        problems(AFTER, &retire),
        ["retired but still listed: p bench:hot [default] hot_path"]
    );
    let gone = AFTER.replace("p\tbench:hot\tdefault\thot_path\trun\n", "");
    assert_eq!(problems(&gone, &retire), [] as [String; 0]);

    let stale = format!("{RENAME}retire\tp\tlib\tdefault\tnever_existed\tnone\n");
    assert_eq!(
        problems(AFTER, &stale),
        ["change names no earlier test: p lib [default] never_existed"]
    );
    parse_test_changes("retire\tp\tlib\tdefault\tx\t\n").expect_err("a reason is required");
    parse_test_inventory("p\tlib\tdefault\tx\tpassed\n").expect_err("an unknown status");
}

/// The libtest listing of a target gives the identities the reconciliation
/// compares, with the ignored ones marked.
#[test]
fn a_libtest_listing_reads_into_identities() {
    let all = "a::one: test\nb::two: test\nhot: benchmark\n\n2 tests, 1 benchmark\n";
    let found = listed_from_libtest("p", "lib", "default", all, "b::two: test\n\n1 test\n");
    let expected = listed(
        "p\tlib\tdefault\ta::one\trun\np\tlib\tdefault\tb::two\tignored\n\
         p\tlib\tdefault\thot\trun\n",
    );
    assert_eq!(found, expected);
}

/// The rows of `test_moves.tsv` as `(package folder, target, test path)`.
fn recorded_moves(table: &str) -> Vec<(&str, &str, &str)> {
    table
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(
            |line| match *line.split('\t').collect::<Vec<_>>().as_slice() {
                [package, target, path, origin] if !origin.is_empty() => (package, target, path),
                _ => panic!("not a move row: {line:?}"),
            },
        )
        .collect()
}

/// Every test the tree records as moved is compiled by the target the record
/// names. Fails when such a test is removed, renamed or left unwired.
#[test]
fn every_recorded_move_is_still_discovered_in_its_target() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let moves = recorded_moves(include_str!("test_moves.tsv"));
    let unique: BTreeSet<_> = moves.iter().collect();
    assert_eq!(unique.len(), moves.len(), "a row is listed twice");
    let mut discovered: BTreeMap<(&str, &str), BTreeSet<String>> = BTreeMap::new();
    let mut missing = Vec::new();
    for &(package, target, path) in &moves {
        let paths = discovered.entry((package, target)).or_insert_with(|| {
            let kind = if target == "lib" {
                TestTarget::Lib
            } else {
                TestTarget::Test(target.to_owned())
            };
            test_paths(&root.join(package), &kind)
        });
        if !paths.contains(path) {
            missing.push(format!("{package} {target} {path}"));
        }
    }
    assert!(
        missing.is_empty(),
        "recorded moves not discovered: {missing:#?}"
    );
    assert!(!moves.is_empty(), "the record was read");
}
