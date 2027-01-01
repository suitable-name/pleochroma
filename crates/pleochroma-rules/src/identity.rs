//! Reconciles two test inventories by identity, for a migration that moves tests.
//!
//! An identity is the package, the runnable target, the feature configuration and the full
//! libtest path. Suite totals are never compared: a test that is lost while another appears
//! twice keeps the total and is still reported.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// One test as a run lists it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TestId {
    /// The package name.
    pub package: String,
    /// The runnable target: `lib`, `bin:NAME`, `test:NAME`, `example:NAME` or `bench:NAME`.
    pub target: String,
    /// The features of the run, comma-separated; `default` for none.
    pub features: String,
    /// The full libtest path.
    pub path: String,
}

impl fmt::Display for TestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} [{}] {}",
            self.package, self.target, self.features, self.path
        )
    }
}

/// A listed test and whether libtest skips it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedTest {
    /// The identity.
    pub id: TestId,
    /// Whether the test is ignored.
    pub ignored: bool,
}

/// A reviewed difference between the two inventories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestChange {
    /// The test `from` is now `to`.
    Renamed {
        /// The identity before.
        from: TestId,
        /// The identity after.
        to: TestId,
    },
    /// The test was removed on purpose.
    Retired {
        /// The identity before.
        id: TestId,
        /// Why it was removed.
        reason: String,
    },
}

fn rows(text: &str) -> impl Iterator<Item = (usize, Vec<&str>)> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|(index, line)| (index + 1, line.split('\t').map(str::trim).collect()))
}

fn identity(fields: &[&str]) -> Option<TestId> {
    match fields {
        [package, target, features, path] if fields.iter().all(|field| !field.is_empty()) => {
            Some(TestId {
                package: (*package).to_owned(),
                target: (*target).to_owned(),
                features: (*features).to_owned(),
                path: (*path).to_owned(),
            })
        }
        _ => None,
    }
}

/// Reads an inventory: one test per line as `package target features path status`, separated by
/// tabs, with `run` or `ignored` as status. Lines that start with `#` are comments.
///
/// # Errors
///
/// Names the first line that does not have this shape.
pub fn parse_test_inventory(text: &str) -> Result<Vec<ListedTest>, String> {
    rows(text)
        .map(|(line, fields)| {
            let listed = fields.split_last().and_then(|(status, head)| {
                let ignored = match *status {
                    "run" => false,
                    "ignored" => true,
                    _ => return None,
                };
                Some(ListedTest {
                    id: identity(head)?,
                    ignored,
                })
            });
            listed.ok_or_else(|| format!("line {line} is not an inventory row"))
        })
        .collect()
}

/// Reads the reviewed changes: `rename`, the four fields before and the four after; or
/// `retire`, the four fields and the reason. Fields are separated by tabs.
///
/// # Errors
///
/// Names the first line that does not have this shape, also a retirement without a reason.
pub fn parse_test_changes(text: &str) -> Result<Vec<TestChange>, String> {
    rows(text)
        .map(|(line, fields)| {
            let change = match fields.as_slice() {
                ["rename", rest @ ..] if rest.len() == 8 => identity(&rest[..4])
                    .zip(identity(&rest[4..]))
                    .map(|(from, to)| TestChange::Renamed { from, to }),
                ["retire", rest @ .., reason] if rest.len() == 4 && !reason.is_empty() => {
                    identity(rest).map(|id| TestChange::Retired {
                        id,
                        reason: (*reason).to_owned(),
                    })
                }
                _ => None,
            };
            change.ok_or_else(|| format!("line {line} is not a reviewed change"))
        })
        .collect()
}

/// The tests of one target from the output of `-- --list` and of `-- --ignored --list`.
#[must_use]
pub fn listed_from_libtest(
    package: &str,
    target: &str,
    features: &str,
    all: &str,
    ignored: &str,
) -> Vec<ListedTest> {
    let names = |text: &str| -> Vec<String> {
        text.lines()
            .filter_map(|line| {
                let line = line.trim_end();
                line.strip_suffix(": test")
                    .or_else(|| line.strip_suffix(": benchmark"))
            })
            .map(str::to_owned)
            .collect()
    };
    let skipped: BTreeSet<String> = names(ignored).into_iter().collect();
    names(all)
        .into_iter()
        .map(|path| ListedTest {
            ignored: skipped.contains(&path),
            id: TestId {
                package: package.to_owned(),
                target: target.to_owned(),
                features: features.to_owned(),
                path,
            },
        })
        .collect()
}

/// The inventory by identity; a repeated identity is a problem.
fn indexed<'a>(
    name: &str,
    tests: &'a [ListedTest],
    problems: &mut Vec<String>,
) -> BTreeMap<&'a TestId, bool> {
    let mut map = BTreeMap::new();
    for test in tests {
        if map.insert(&test.id, test.ignored).is_some() {
            problems.push(format!("listed twice {name}: {}", test.id));
        }
    }
    map
}

/// Where the path of a lost identity is listed instead, for the message.
fn elsewhere(after: &BTreeMap<&TestId, bool>, id: &TestId) -> String {
    after
        .keys()
        .find(|other| other.package == id.package && other.path == id.path)
        .map_or_else(String::new, |other| format!(" (listed as {other})"))
}

/// Every difference between the inventories that no reviewed change explains.
///
/// New tests are fine. A lost identity, a status that changed between `run` and `ignored`, a
/// repeated identity, a retired test that is still listed and a change that names no test of
/// `before` are reported.
#[must_use]
pub fn reconcile_tests(
    before: &[ListedTest],
    after: &[ListedTest],
    changes: &[TestChange],
) -> Vec<String> {
    let mut problems = Vec::new();
    let old = indexed("before", before, &mut problems);
    let new = indexed("after", after, &mut problems);
    for change in changes {
        let (TestChange::Renamed { from: id, .. } | TestChange::Retired { id, .. }) = change;
        if !old.contains_key(id) {
            problems.push(format!("change names no earlier test: {id}"));
        }
    }
    for (&id, &ignored) in &old {
        let change = changes.iter().find(|change| match change {
            TestChange::Renamed { from: key, .. } | TestChange::Retired { id: key, .. } => {
                key == id
            }
        });
        let expected = match change {
            Some(TestChange::Retired { .. }) => {
                if new.contains_key(id) {
                    problems.push(format!("retired but still listed: {id}"));
                }
                continue;
            }
            Some(TestChange::Renamed { to, .. }) => to,
            None => id,
        };
        match new.get(expected) {
            None => problems.push(format!("missing: {expected}{}", elsewhere(&new, expected))),
            Some(&now) if now != ignored => {
                let state = if now {
                    "now ignored"
                } else {
                    "no longer ignored"
                };
                problems.push(format!("{state}: {expected}"));
            }
            Some(_) => {}
        }
    }
    problems
}
