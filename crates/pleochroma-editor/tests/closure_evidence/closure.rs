//! What the ledger still leaves open, counted per scenario and never per finding.

use std::collections::BTreeMap;

use super::records;

/// The open scenarios of the ledger by status. A row that is closed or lost changes a count.
const PINNED: [(&str, usize); 4] = [
    ("external", 206),
    ("fixture", 42),
    ("gap", 229),
    ("history", 4),
];

#[derive(Debug, Clone, Copy)]
struct Open<'a> {
    finding: &'a str,
    scenario: &'a str,
    status: &'a str,
}

/// The rows of `ledger` that nothing proves yet.
///
/// Each row is judged on its own, so a finding with one proven and one open scenario stays
/// open. A `history` row is closed only when `earlier`, a listing of the tests taken before
/// they moved, names its test.
fn open_scenarios<'a>(ledger: &'a str, earlier: Option<&str>) -> Vec<Open<'a>> {
    ledger
        .lines()
        .filter_map(|line| {
            let fields: Vec<&'a str> = line.split('\t').collect();
            let [finding, _, _, test, scenario, _, _, status] = fields[..] else {
                return None;
            };
            let borne_out = status == "history"
                && earlier.is_some_and(|list| list.lines().any(|name| name == test));
            (status != "reviewed" && !borne_out).then_some(Open {
                finding,
                scenario,
                status,
            })
        })
        .collect()
}

/// Fails unless `open` holds exactly the number of rows of each status that `pinned` states.
fn check_closure(open: &[Open<'_>], pinned: &[(&str, usize)]) -> Result<(), String> {
    let mut found = BTreeMap::new();
    for row in open {
        *found.entry(row.status).or_insert(0_usize) += 1;
    }
    let expected: BTreeMap<&str, usize> = pinned.iter().copied().collect();
    if found == expected {
        return Ok(());
    }
    Err(format!(
        "open scenarios are {found:?}, pinned are {expected:?}"
    ))
}

fn named<'a>(open: &[Open<'a>]) -> Vec<(&'a str, &'a str)> {
    open.iter()
        .map(|row| (row.finding, row.scenario))
        .collect()
}

#[test]
fn the_ledger_holds_exactly_the_pinned_open_scenarios() {
    let rows = records();
    check_closure(&open_scenarios(&rows, None), &PINNED).expect("open scenarios");
}

#[test]
fn one_covered_scenario_closes_neither_the_other_nor_an_unobserved_listing() {
    let covered = "one\tR\t-\tsrc/a.rs::first\tcovered\tvalue\tbreak\treviewed";
    let missing = "one\tR\t-\t-\tmissing\tvalue\tbreak\tgap";
    let moved = "two\tR\t-\tsrc/a.rs::moved\tmove\tsame names\tbreak\thistory";
    let ledger = format!("{covered}\n{missing}\n{moved}\n");
    let pinned = [("gap", 1), ("history", 1)];

    let open = open_scenarios(&ledger, None);
    assert_eq!(named(&open), [("one", "missing"), ("two", "move")]);
    check_closure(&open, &pinned).expect("both stay visible");

    let dropped = format!("{covered}\n{moved}\n");
    check_closure(&open_scenarios(&dropped, None), &pinned).unwrap_err();
    let claimed = ledger.replace("\thistory", "\treviewed");
    check_closure(&open_scenarios(&claimed, None), &pinned).unwrap_err();

    let other = open_scenarios(&ledger, Some("src/a.rs::first\n"));
    assert_eq!(named(&other), [("one", "missing"), ("two", "move")]);

    let restored = open_scenarios(&ledger, Some("src/a.rs::moved\n"));
    assert_eq!(named(&restored), [("one", "missing")]);
    check_closure(&restored, &[("gap", 1)]).expect("only its own scenario closes");
}
