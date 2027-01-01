//! The tests from before the modules moved, reconciled with the tests of today.
//!
//! `test_history/old_tests.tsv` is the frozen record: `@package<TAB>file` starts a block and
//! each following line is the name of one test of that file. A test is kept while a test of the
//! same name is compiled by a target of the same package. Two tables hold the rest:
//! `test_changes.tsv` says where the others went (`moved` into another member folder) or why they
//! were removed (`removed`), per file or folder with the number of tests the row covers, and
//! `explained.tsv` has a line for every other gone test: `replaced` with the tests that hold its
//! promise today, one of which has to exist, or `removed` with the reason.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use pleochroma_rules::{test_names, workspace_members};

/// The FNV-1a hash of the frozen record, with LF line ends.
const RECORD_FNV: u64 = 0x8cae_e3b8_d969_2395;

/// The test names of every member folder.
type Names = BTreeMap<String, BTreeSet<String>>;

/// A test of the record or of the explained list.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Test<'a> {
    package: &'a str,
    file: &'a str,
    name: &'a str,
}

/// A row of `test_changes.tsv`; `folder` is set for a move.
struct Change<'a> {
    package: &'a str,
    prefix: &'a str,
    folder: Option<&'a str>,
    count: usize,
}

/// The lines of a table that are no comment and not empty.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// The tests of the record.
fn recorded<'a>(record: &'a str, problems: &mut Vec<String>) -> BTreeSet<Test<'a>> {
    let mut out = BTreeSet::new();
    let mut block = None;
    for line in lines(record) {
        if let Some(header) = line.strip_prefix('@') {
            block = header.split_once('\t');
        } else if let Some((package, file)) = block {
            out.insert(Test {
                package,
                file,
                name: line,
            });
        } else {
            problems.push(format!("a test before its file: {line}"));
        }
    }
    out
}

/// The rows of the table of changes.
fn changes<'a>(text: &'a str, problems: &mut Vec<String>) -> Vec<Change<'a>> {
    let mut out = Vec::new();
    for line in lines(text) {
        let fields: Vec<&str> = line.split('\t').collect();
        let (package, prefix, folder, count) = match *fields.as_slice() {
            ["moved", package, prefix, folder, count] => (package, prefix, Some(folder), count),
            ["removed", package, prefix, count, why] if !why.is_empty() => {
                (package, prefix, None, count)
            }
            _ => {
                problems.push(format!("not a change row: {line:?}"));
                continue;
            }
        };
        match count.parse() {
            Ok(count) => out.push(Change {
                package,
                prefix,
                folder,
                count,
            }),
            Err(_) => problems.push(format!("not a number of tests: {line:?}")),
        }
    }
    out
}

/// Whether `change` explains the gone test `test`: it covers its file and, for a move, the
/// target folder has a test of that name.
fn explains(change: &Change, test: Test, names: &Names) -> bool {
    let covered = test.file == change.prefix
        || (change.prefix.ends_with('/') && test.file.starts_with(change.prefix));
    covered
        && change.package == test.package
        && change.folder.is_none_or(|folder| {
            names
                .get(folder)
                .is_some_and(|there| there.contains(test.name))
        })
}

/// Whether `why` names a test that some member has today.
fn names_a_test(why: &str, names: &Names) -> bool {
    why.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .filter(|word| word.contains('_'))
        .any(|word| names.values().any(|there| there.contains(word)))
}

/// The tests of the explained list. A line that is no entry, a replacement that names no test
/// of today and a removal without a reason are problems.
fn explained<'a>(text: &'a str, names: &Names, problems: &mut Vec<String>) -> BTreeSet<Test<'a>> {
    let mut out = BTreeSet::new();
    for line in lines(text) {
        let fields: Vec<&str> = line.split('\t').collect();
        let &[package, file, name, verdict, why] = fields.as_slice() else {
            problems.push(format!("not a list entry: {line:?}"));
            continue;
        };
        let holds = match verdict {
            "replaced" => names_a_test(why, names),
            "removed" => !why.is_empty(),
            _ => false,
        };
        if !holds {
            problems.push(format!("{package} {file} {name}: {verdict} does not hold: {why}"));
        }
        out.insert(Test {
            package,
            file,
            name,
        });
    }
    out
}

/// Every earlier test that is gone without a row or a list entry, every row whose number does
/// not hold and every list entry that is not gone or whose reason does not hold.
///
/// A move is preferred to a removal, and a longer prefix to a shorter one.
fn reconcile_history(record: &str, table: &str, list: &str, names: &Names) -> Vec<String> {
    let mut problems = Vec::new();
    let old = recorded(record, &mut problems);
    if old.is_empty() {
        problems.push("the record of earlier tests is empty".to_owned());
        return problems;
    }
    let rows = changes(table, &mut problems);
    let listed = explained(list, names, &mut problems);
    let mut counted = vec![Vec::new(); rows.len()];
    let mut unexplained = BTreeSet::new();
    for &test in &old {
        let home = names
            .iter()
            .find(|(folder, _)| folder.rsplit('/').next() == Some(test.package));
        if home.is_some_and(|(_, there)| there.contains(test.name)) {
            continue;
        }
        let row = rows
            .iter()
            .enumerate()
            .filter(|(_, change)| explains(change, test, names))
            .max_by_key(|(_, change)| (change.folder.is_some(), change.prefix.len()));
        match row {
            Some((index, _)) => counted[index].push(test.name),
            None => {
                unexplained.insert(test);
            }
        }
    }
    for (change, found) in rows.iter().zip(counted) {
        if change.count != found.len() {
            problems.push(format!(
                "row {} {}: says {}, explains {}: {}",
                change.package,
                change.prefix,
                change.count,
                found.len(),
                found.join(" ")
            ));
        }
    }
    for test in unexplained.difference(&listed) {
        problems.push(format!("lost: {} {} {}", test.package, test.file, test.name));
    }
    for test in listed.difference(&unexplained) {
        problems.push(format!(
            "listed as gone but not lost: {} {} {}",
            test.package, test.file, test.name
        ));
    }
    problems
}

/// The 64-bit FNV-1a hash of `bytes`.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A table of `test_history/`, with LF line ends.
fn history_table(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/test_history")
        .join(name);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
        .replace("\r\n", "\n")
}

/// Every test of the record still has its name in its package, a row or a list entry. Fails
/// when an earlier test disappears, a moved test leaves its target or the record changes.
#[test]
fn every_earlier_test_is_kept_or_has_a_row() {
    let record = history_table("old_tests.tsv");
    assert_eq!(
        fnv1a(record.as_bytes()),
        RECORD_FNV,
        "the frozen record changed"
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let names: Names = workspace_members(&root)
        .expect("the member list")
        .into_iter()
        .map(|member| {
            let tests = test_names(&root.join(&member));
            (member, tests)
        })
        .collect();
    let differences = reconcile_history(
        &record,
        &history_table("test_changes.tsv"),
        &history_table("explained.tsv"),
        &names,
    );
    assert_eq!(differences, [] as [String; 0]);
}

/// The record of the fixture: the tests of three files of package `p`.
const RECORD: &str =
    "@p\tsrc/a.rs\nkept\nmoved\ndropped\n@p\tsrc/c.rs\nplain\n@p\tsrc/old/b.rs\nunknown\n";

const ROWS: &str = "moved\tp\tsrc/a.rs\tcrates/q\t1\nremoved\tp\tsrc/a.rs\t1\tfolded into q\n";

const LIST: &str = "p\tsrc/old/b.rs\tunknown\tremoved\tthe view is gone\n";

fn fixture_names(home: &[&str], other: &[&str]) -> Names {
    let set = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    };
    Names::from([
        ("crates/p".to_owned(), set(home)),
        ("crates/q".to_owned(), set(other)),
    ])
}

/// An entry holds while one of the tests it names exists in some member, or while a removal has
/// a reason. Fails when a successor may vanish unseen.
#[test]
fn a_listed_reason_has_to_hold() {
    let entry = |rest: &str| format!("p\tsrc/old/b.rs\tunknown\t{rest}\n");
    let names = fixture_names(&["kept", "plain"], &["moved", "the_new_one"]);
    let problems = |list: &str| reconcile_history(RECORD, ROWS, list, &names);
    for good in [
        entry("replaced\tthe_new_one (src/b.rs)"),
        entry("replaced\tan_older_one and the_new_one"),
        entry("removed\tthe view is gone"),
    ] {
        assert_eq!(problems(&good), [] as [String; 0], "{good}");
    }
    for bad in [
        entry("replaced\tan_older_one (src/b.rs)"),
        entry("replaced\t"),
        entry("removed\t"),
        entry("forgotten\tthe_new_one"),
    ] {
        let found = problems(&bad);
        assert!(
            matches!(found.as_slice(), [one] if one.contains("does not hold")),
            "{bad}: {found:?}"
        );
    }
    let short = problems("p\tsrc/old/b.rs\tunknown\n");
    assert!(short.iter().any(|one| one.starts_with("not a list entry")), "{short:?}");
    assert!(short.contains(&"lost: p src/old/b.rs unknown".to_owned()), "{short:?}");
}

/// A kept, a moved, a removed and a listed test reconcile. A test replaced by an unrelated one
/// with the same total, also in a removed file, a move whose target lacks it, a list entry that
/// is back and a missing record are each named. Fails when only totals are compared.
#[test]
fn a_lost_test_is_named_even_when_the_total_is_unchanged() {
    let good = fixture_names(&["kept", "plain"], &["moved"]);
    assert_eq!(
        reconcile_history(RECORD, ROWS, LIST, &good),
        [] as [String; 0]
    );
    let replaced = fixture_names(&["kept", "unrelated"], &["moved"]);
    assert_eq!(
        reconcile_history(RECORD, ROWS, LIST, &replaced),
        ["lost: p src/c.rs plain"]
    );
    let beside_a_removal = fixture_names(&["unrelated", "plain"], &["moved"]);
    assert_eq!(
        reconcile_history(RECORD, ROWS, LIST, &beside_a_removal),
        ["row p src/a.rs: says 1, explains 2: dropped kept"]
    );
    let elsewhere = fixture_names(&["kept", "plain"], &[]);
    assert_eq!(
        reconcile_history(RECORD, ROWS, LIST, &elsewhere),
        [
            "row p src/a.rs: says 1, explains 0: ",
            "row p src/a.rs: says 1, explains 2: dropped moved",
        ]
    );
    let returned = fixture_names(&["kept", "plain", "unknown"], &["moved"]);
    assert_eq!(
        reconcile_history(RECORD, ROWS, LIST, &returned),
        ["listed as gone but not lost: p src/old/b.rs unknown"]
    );
    assert_eq!(
        reconcile_history(RECORD, ROWS, "", &good),
        ["lost: p src/old/b.rs unknown"]
    );
    assert_eq!(
        reconcile_history("", ROWS, LIST, &good),
        ["the record of earlier tests is empty"]
    );
}
