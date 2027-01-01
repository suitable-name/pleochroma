//! The reviewed source manifest. It is read from the source board and never from the records.

use std::collections::{BTreeMap, BTreeSet};

/// How a scenario of the source board can be established.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A test has to back it.
    Required,
    /// A later decision withdrew or replaced it.
    Superseded,
    /// The source leaf could not establish the behavior from code.
    Unconfirmed,
    /// Only an owner action can show it.
    Owner,
}

/// One distinct obligation of a source leaf.
#[derive(Clone, Debug)]
pub struct Scenario {
    /// The group of the leaf in the hierarchy.
    pub group: String,
    /// The finding the leaf reports.
    pub label: String,
    /// What can establish it.
    pub class: Class,
    /// The behavior, in words.
    pub title: String,
}

/// The scenarios keyed by source leaf id and scenario key.
pub type Manifest = BTreeMap<(String, String), Scenario>;

/// The group of every source leaf, read from the Subtasks lines of the source hierarchy.
pub type Hierarchy = BTreeMap<String, String>;

/// Whether `id` is a node id of a board: 16 lower-case hex digits.
#[must_use]
pub fn hex_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `group<TAB>id id ...`, one line for each group.
///
/// # Errors
///
/// Every malformed line, invalid id and repeated leaf.
pub fn hierarchy(text: &str) -> Result<Hierarchy, Vec<String>> {
    let mut leaves = Hierarchy::new();
    let mut problems = Vec::new();
    for line in text.lines() {
        let Some((group, ids)) = line.split_once('\t') else {
            problems.push(format!("malformed hierarchy line {line:?}"));
            continue;
        };
        for id in ids.split(' ') {
            if !hex_id(id) {
                problems.push(format!("invalid leaf id {id:?} in {group}"));
            } else if leaves.insert(id.to_owned(), group.to_owned()).is_some() {
                problems.push(format!("duplicate hierarchy leaf {id}"));
            }
        }
    }
    if problems.is_empty() {
        Ok(leaves)
    } else {
        Err(problems)
    }
}

fn class(name: &str) -> Option<Class> {
    match name {
        "required" => Some(Class::Required),
        "superseded" => Some(Class::Superseded),
        "unconfirmed" => Some(Class::Unconfirmed),
        "owner" => Some(Class::Owner),
        _ => None,
    }
}

fn scenario_key(key: &str) -> bool {
    key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Parses `leaf group label key class title` rows and reconciles them with the hierarchy.
///
/// A label that starts with `own_label` names one finding and may stand at one leaf only.
///
/// # Errors
///
/// Every malformed, unknown or repeated row and every leaf without a scenario.
pub fn manifest(leaves: &Hierarchy, text: &str, own_label: &str) -> Result<Manifest, Vec<String>> {
    let mut scenarios = Manifest::new();
    let mut problems = Vec::new();
    let mut labels: BTreeMap<&str, &str> = BTreeMap::new();
    let mut covered = BTreeSet::new();
    for line in text.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let [leaf, group, label, key, kind, title] = fields[..] else {
            problems.push(format!("expected six columns in inventory row {line:?}"));
            continue;
        };
        let id = format!("{leaf}/{key} ({label})");
        let Some(kind) = class(kind) else {
            problems.push(format!("unknown class {kind} for {id}"));
            continue;
        };
        if !scenario_key(key) || label.is_empty() || title.trim().is_empty() {
            problems.push(format!("empty or malformed inventory field for {id}"));
        }
        match leaves.get(leaf) {
            None => problems.push(format!("leaf outside the hierarchy: {id}")),
            Some(known) if known != group => {
                problems.push(format!("{id} belongs to {known}, not to {group}"));
            }
            Some(_) => {}
        }
        covered.insert(leaf);
        if label.starts_with(own_label) && *labels.entry(label).or_insert(leaf) != leaf {
            problems.push(format!("{label} names two leaves: {id}"));
        }
        let scenario = Scenario {
            group: group.to_owned(),
            label: label.to_owned(),
            class: kind,
            title: title.to_owned(),
        };
        if scenarios
            .insert((leaf.to_owned(), key.to_owned()), scenario)
            .is_some()
        {
            problems.push(format!("duplicate inventory scenario {id}"));
        }
    }
    for (leaf, group) in leaves {
        if !covered.contains(leaf.as_str()) {
            problems.push(format!("source leaf {leaf} of {group} has no scenario"));
        }
    }
    if problems.is_empty() {
        Ok(scenarios)
    } else {
        Err(problems)
    }
}

/// The labels of `expected` that no scenario carries.
#[must_use]
pub fn missing_labels(scenarios: &Manifest, expected: &[String]) -> Vec<String> {
    let present: BTreeSet<&str> = scenarios.values().map(|s| s.label.as_str()).collect();
    expected
        .iter()
        .filter(|label| !present.contains(label.as_str()))
        .cloned()
        .collect()
}
