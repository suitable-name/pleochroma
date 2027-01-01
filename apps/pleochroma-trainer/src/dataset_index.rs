//! Derived metadata for one immutable corpus revision.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

use super::{DatasetCoverage, DatasetData, Design, coverage::validation_order};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntryMembership {
    #[default]
    Unassigned,
    Train,
    Validation,
    Test,
    SharedSmoke,
}

#[derive(Debug)]
pub(super) struct DatasetIndex {
    pub(super) family_by_entry: Arc<[i64]>,
    pub(super) family_count: usize,
    pub(super) membership: Vec<EntryMembership>,
    pub(super) shared_smoke_fixture: bool,
    pub(super) training_admission: Result<(), String>,
    pub(super) validation_order: Vec<usize>,
    pub(super) coverage: OnceLock<DatasetCoverage>,
}

impl DatasetIndex {
    pub(super) fn new(data: &DatasetData, groups: &BTreeMap<i64, Vec<usize>>) -> Self {
        let mut family_by_entry = vec![0; data.entries.len()];
        for (&family, members) in groups {
            for &entry in members {
                family_by_entry[entry] = family;
            }
        }
        Self::from_families(data, family_by_entry.into(), groups.len())
    }

    pub(super) fn from_families(
        data: &DatasetData,
        family_by_entry: Arc<[i64]>,
        family_count: usize,
    ) -> Self {
        let shared_smoke_fixture = data.shared_smoke_fixture
            && data.train == [0]
            && data.val == [0]
            && data.test == [0]
            && data.entries.len() == 1
            && data.entries[0].id == -1
            && data.entries[0].filename == "concave_fixture"
            && data.entries[0].design == Design::concave_fixture()
            && family_by_entry.as_ref() == [-1];

        let (membership, bounds) = index_membership(data, shared_smoke_fixture);
        let training_admission = bounds.and_then(|()| {
            validate_training_families(data, &family_by_entry, shared_smoke_fixture)
        });
        let validation_order = validation_order(data, &family_by_entry);
        Self {
            family_by_entry,
            family_count,
            membership,
            shared_smoke_fixture,
            training_admission,
            validation_order,
            coverage: OnceLock::new(),
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static MEMBERSHIP_WRITES: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

fn index_membership(
    data: &DatasetData,
    shared_smoke_fixture: bool,
) -> (Vec<EntryMembership>, Result<(), String>) {
    let mut bits = vec![0u8; data.entries.len()];
    let mut bounds = Ok(());
    for (name, indices, bit) in [
        ("training", &data.train, 1),
        ("validation", &data.val, 2),
        ("test", &data.test, 4),
    ] {
        for &entry in indices {
            if let Some(slot) = bits.get_mut(entry) {
                #[cfg(test)]
                MEMBERSHIP_WRITES.with(|writes| writes.set(writes.get() + 1));
                *slot |= bit;
            } else if bounds.is_ok() {
                bounds = Err(format!("{name} entry is outside the corpus"));
            }
        }
    }

    if bounds.is_ok()
        && data
            .by_record
            .iter()
            .flatten()
            .any(|&entry| entry >= bits.len())
    {
        bounds = Err("record entry is outside the corpus".to_owned());
    }
    let membership = bits
        .into_iter()
        .map(|bits| match bits {
            1 => EntryMembership::Train,
            2 => EntryMembership::Validation,
            4 => EntryMembership::Test,
            7 if shared_smoke_fixture => EntryMembership::SharedSmoke,
            _ => EntryMembership::Unassigned,
        })
        .collect();
    (membership, bounds)
}

fn validate_training_families(
    data: &DatasetData,
    family_by_entry: &[i64],
    shared_smoke_fixture: bool,
) -> Result<(), String> {
    if data.train.is_empty() {
        return Err("the corpus has no training entries".into());
    }
    if shared_smoke_fixture {
        return Ok(());
    }

    let train: BTreeSet<_> = data
        .train
        .iter()
        .map(|&entry| family_by_entry[entry])
        .collect();
    let mut validation = BTreeSet::new();
    for &entry in &data.val {
        let family = family_by_entry[entry];
        if train.contains(&family) {
            return Err(format!(
                "design family {family} overlaps training and validation"
            ));
        }
        validation.insert(family);
    }
    for &entry in &data.test {
        let family = family_by_entry[entry];
        if train.contains(&family) || validation.contains(&family) {
            return Err(format!(
                "design family {family} overlaps the test split and another split"
            ));
        }
    }
    Ok(())
}
