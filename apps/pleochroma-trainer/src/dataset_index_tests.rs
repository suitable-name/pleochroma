use std::hint::black_box;

use super::*;
#[cfg(feature = "gui")]
use crate::ui_state::{DesignSplit, design_infos};

fn record(id: i64, angle: u32, title: &str) -> DbDesignRecord {
    let asc = format!(
        "GemCad 5.0\ng 4 0.0\ny 1 n\nI 1.62\n\
         a 90.000000 1.00000000 0 1 2 3 G Set girdle thickness\n\
         a -{angle}.000000 0.60000000 0 1 2 3 P Pavilion\n\
         a 0.000000 0.55000000 G Set stone size\n"
    );
    DbDesignRecord {
        id,
        title: title.into(),
        filename: format!("{title}.asc"),
        asc_bytes: asc.into_bytes(),
    }
}

fn transitive_records() -> Vec<DbDesignRecord> {
    let mut records: Vec<_> = [
        (1, 36, "a"),
        (1, 37, "b"),
        (80, 37, "c"),
        (4, 38, "d"),
        (4, 39, "e"),
        (90, 38, "f"),
        (8, 40, "g"),
        (5, 41, "h"),
    ]
    .into_iter()
    .map(|(id, angle, title)| record(id, angle, title))
    .collect();
    records.insert(
        1,
        DbDesignRecord {
            id: 100,
            title: "empty".to_owned(),
            filename: "empty.asc".to_owned(),
            asc_bytes: Vec::new(),
        },
    );
    records
}

fn reference_families(entries: &[DesignEntry]) -> Vec<i64> {
    let keys: Vec<_> = entries
        .iter()
        .map(|entry| normalized_geometry_key(&entry.design))
        .collect();
    let mut families = vec![None; entries.len()];
    for start in 0..entries.len() {
        if families[start].is_some() {
            continue;
        }
        let mut pending = vec![start];
        let mut members = vec![start];
        families[start] = Some(entries[start].id);
        while let Some(entry) = pending.pop() {
            for other in 0..entries.len() {
                if families[other].is_none()
                    && (entries[entry].id == entries[other].id || keys[entry] == keys[other])
                {
                    families[other] = Some(entries[other].id);
                    pending.push(other);
                    members.push(other);
                }
            }
        }
        let key = members
            .iter()
            .map(|&entry| entries[entry].id)
            .min()
            .unwrap();
        for entry in members {
            families[entry] = Some(key);
        }
    }
    families.into_iter().map(Option::unwrap).collect()
}

fn reference_cohort(split: &DatasetSplit, families: &[i64]) -> Vec<usize> {
    let mut strata = BTreeMap::<_, Vec<usize>>::new();
    for &entry in &split.val {
        let design = &split.entries[entry].design;
        let tier_band = match design.tiers.len() {
            0..=8 => "1-8",
            9..=16 => "9-16",
            17..=32 => "17-32",
            33..=64 => "33-64",
            _ => "65-128",
        };
        strata
            .entry((
                split.entries[entry].is_native(),
                tier_band,
                !design.concave_tiers.is_empty(),
                !design.tier_relations.is_empty(),
            ))
            .or_default()
            .push(entry);
    }
    let widest = strata.values().map(Vec::len).max().unwrap_or_default();
    let mut seen = BTreeSet::new();
    let (mut first, rest): (Vec<_>, Vec<_>) = (0..widest)
        .flat_map(|round| {
            strata
                .values()
                .filter_map(move |stratum| stratum.get(round).copied())
        })
        .partition(|&entry| seen.insert(families[entry]));
    first.extend(rest);
    first
}

fn reference_part(split: &DatasetSplit, record: usize) -> EntryMembership {
    split.by_record[record].map_or(EntryMembership::Unassigned, |entry| {
        match (
            split.train.contains(&entry),
            split.val.contains(&entry),
            split.test.contains(&entry),
        ) {
            (true, false, false) => EntryMembership::Train,
            (false, true, false) => EntryMembership::Validation,
            (false, false, true) => EntryMembership::Test,
            (true, true, true) if split.is_shared_smoke_fixture() => EntryMembership::SharedSmoke,
            _ => EntryMembership::Unassigned,
        }
    })
}

fn assert_reference_rows(records: &[DbDesignRecord], split: &DatasetSplit) {
    assert_eq!(records.len(), split.by_record.len());
    for (record, &entry) in split.by_record.iter().enumerate() {
        let part = entry.map_or(EntryMembership::Unassigned, |entry| {
            split.entry_membership(entry)
        });
        assert_eq!(part, reference_part(split, record));
    }

    #[cfg(feature = "gui")]
    for (index, row) in design_infos(records, split).iter().enumerate() {
        assert_eq!(row.index, index);
        assert_eq!(row.title, records[index].title);
        assert_eq!(row.filename, records[index].filename);
        let expected = match reference_part(split, index) {
            EntryMembership::Train => DesignSplit::Train,
            EntryMembership::Validation => DesignSplit::Validation,
            EntryMembership::Test => DesignSplit::Test,
            EntryMembership::SharedSmoke => DesignSplit::SharedSmoke,
            EntryMembership::Unassigned => DesignSplit::Skipped,
        };
        assert_eq!(row.split, expected);
    }
}

fn assert_reference_queries(split: &DatasetSplit, families: &[i64]) {
    assert_eq!(split.family_by_entry(), families);
    let count = families.iter().collect::<BTreeSet<_>>().len();
    assert_eq!(split.coverage().geometric_families, count);
    let all: Vec<_> = (0..families.len()).collect();
    assert_eq!(split.distinct_families(&all), count);
    assert_eq!(split.distinct_families(&[]), 0);
    let expected = reference_cohort(split, families);
    for limit in 0..=expected.len() + 1 {
        assert_eq!(
            split.validation_cohort(limit),
            expected[..limit.min(expected.len())]
        );
    }
}

#[test]
fn loaded_and_reordered_splits_match_reachability_and_source_rows() {
    let mut records = transitive_records();
    GROUPING_PASSES.set(0);
    let split = DatasetSplit::from_records(&records, 0, DEFAULT_MAX_TIERS_CAP).unwrap();
    assert_eq!(split.skipped.len(), 1);
    assert_eq!(split.family_by_entry(), [1, 1, 1, 4, 4, 4, 8, 5]);
    assert_eq!(split.train, [0, 1, 2]);
    assert_eq!(split.val, [3, 4, 5, 6]);
    assert_eq!(split.test, [7]);
    assert_eq!(split.validation_cohort(10), [3, 6, 4, 5]);
    assert_eq!(split.distinct_families(&[0, 1, 2, 2, 99]), 1);
    assert_reference_queries(&split, &reference_families(&split.entries));
    assert_reference_rows(&records, &split);
    assert_eq!(GROUPING_PASSES.get(), 1);

    let same = DatasetSplit::from_records(&records, 0, DEFAULT_MAX_TIERS_CAP).unwrap();
    assert_eq!(split.recovery_identity(), same.recovery_identity());
    assert_eq!(
        split.canonical_identity_fields().unwrap(),
        same.canonical_identity_fields().unwrap()
    );

    let salted = DatasetSplit::from_records(&records, 17, DEFAULT_MAX_TIERS_CAP).unwrap();
    assert_eq!(salted.train, [0, 1, 2, 6]);
    assert_eq!(salted.val, [3, 4, 5]);
    assert_eq!(salted.test, [7]);
    assert_ne!(split.recovery_identity(), salted.recovery_identity());

    let lone_family: Vec<_> = records
        .iter()
        .filter(|record| ["a", "b", "c"].contains(&record.title.as_str()))
        .cloned()
        .collect();
    let sparse = DatasetSplit::from_records(&lone_family, 0, DEFAULT_MAX_TIERS_CAP).unwrap();
    assert!(sparse.val.is_empty() && sparse.test.is_empty());
    assert_reference_queries(&sparse, &[1, 1, 1]);

    records.reverse();
    let reversed = DatasetSplit::from_records(&records, 0, DEFAULT_MAX_TIERS_CAP).unwrap();
    assert_reference_queries(&reversed, &reference_families(&reversed.entries));
    assert_reference_rows(&records, &reversed);
    assert_ne!(split.recovery_identity(), reversed.recovery_identity());
    let by_name = |split: &DatasetSplit| {
        split
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                (
                    entry.filename.clone(),
                    (
                        split.family_by_entry()[index],
                        split.entry_membership(index),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(by_name(&split), by_name(&reversed));
    assert_eq!(GROUPING_PASSES.get(), 5);
}

#[test]
fn fixture_revision_rebuilds_family_coverage_and_strata_atomically() {
    let records = transitive_records();
    let before = DatasetSplit::from_records(&records, 0, DEFAULT_MAX_TIERS_CAP).unwrap();
    let prior = before.coverage();
    GROUPING_PASSES.set(0);
    let revised = before.with_test_changes(|data| {
        let entries = data.entries_mut();
        entries[3].filename = "native.psdd".to_owned();
        entries[6].design.concave_tiers = Design::concave_fixture().concave_tiers;
        entries[7].id = entries[0].id;
    });
    let clone = revised.clone();
    assert!(Arc::ptr_eq(&clone.0, &revised.0));
    assert_eq!(revised.coverage().native, prior.native + 1);
    assert_eq!(
        revised.coverage().geometric_families,
        prior.geometric_families - 1
    );
    assert_eq!(before.coverage().native, prior.native);
    assert_eq!(
        before.coverage().geometric_families,
        prior.geometric_families
    );
    assert_reference_queries(&revised, &reference_families(&revised.entries));
    assert_eq!(revised.validation_cohort(10), [4, 6, 3, 5]);
    assert!(
        revised
            .validate_training_families()
            .unwrap_err()
            .contains("overlaps")
    );
    assert!(before.validate_training_families().is_ok());
    assert_eq!(GROUPING_PASSES.get(), 1);
}

#[test]
fn narrowing_shares_the_parsed_payload_and_family_mapping() {
    let split =
        DatasetSplit::from_records(&transitive_records(), 0, DEFAULT_MAX_TIERS_CAP).unwrap();
    GROUPING_PASSES.set(0);
    let narrowed = split.with_training_entries(&[2, 0]).unwrap();
    assert_eq!(narrowed.train, [2, 0]);
    assert_eq!(narrowed.entries.as_ptr(), split.entries.as_ptr());
    assert_eq!(
        narrowed.family_by_entry().as_ptr(),
        split.family_by_entry().as_ptr()
    );
    assert_eq!(narrowed.validation_cohort(10), split.validation_cohort(10));
    assert_eq!(narrowed.entry_membership(1), EntryMembership::Unassigned);
    assert_eq!(split.entry_membership(1), EntryMembership::Train);
    assert_eq!(GROUPING_PASSES.get(), 0);
}

#[test]
fn indexed_membership_rejects_bad_indices_and_accidental_shared_entries() {
    let smoke = DatasetSplit::fixture();
    assert_reference_rows(&[record(-1, 36, "fixture")], &smoke);
    assert!(smoke.is_training_entry(0));
    assert!(smoke.is_holdout_entry(0));
    assert!(smoke.validate_training_families().is_ok());
    let counterfeit = smoke.with_test_changes(|data| data.entries_mut()[0].id = 12);
    assert!(!counterfeit.is_shared_smoke_fixture());
    assert!(!counterfeit.is_training_entry(0));
    assert!(
        counterfeit
            .validate_training_families()
            .unwrap_err()
            .contains("overlaps")
    );
    let invalid = smoke.with_test_changes(|data| data.val = vec![data.entries.len()]);
    assert!(
        invalid
            .validate_training_families()
            .unwrap_err()
            .contains("outside the corpus")
    );
    let invalid = smoke.with_test_changes(|data| data.by_record.push(Some(data.entries.len())));
    assert!(
        invalid
            .validate_training_families()
            .unwrap_err()
            .contains("outside the corpus")
    );
}

fn scaling_data(size: u32) -> DatasetData {
    let template = DatasetSplit::fixture();
    let mut data = template.0.data.clone();
    data.shared_smoke_fixture = false;
    let mut entries = Vec::new();
    data.train.clear();
    data.val.clear();
    data.test.clear();
    for ordinal in 0..size {
        let family = ordinal / 2;
        let mut entry = template.entries[0].clone();
        entry.id = i64::from(family);
        let increment = f64::from(family) * 0.0005;
        entry.design.tiers[2].angle_deg += increment;
        let index = entries.len();
        match family % 3 {
            0 => data.train.push(index),
            1 => data.val.push(index),
            _ => data.test.push(index),
        }
        entries.push(entry);
    }
    data.by_record = (0..entries.len()).rev().map(Some).collect();
    data.entries = entries.into();
    data
}

#[test]
fn dataset_index_scaling_sweep() {
    for size in [256, 512, 1024, 2048, 4096] {
        let data = scaling_data(size);
        GROUPING_PASSES.set(0);
        index::MEMBERSHIP_WRITES.set(0);
        let split = DatasetSplit::from_data(data);
        assert_eq!(
            split.coverage().geometric_families,
            usize::try_from(size / 2).unwrap()
        );
        assert_eq!(GROUPING_PASSES.get(), 1);
        assert_eq!(index::MEMBERSHIP_WRITES.get(), split.entries.len());

        for _ in 0..4 {
            black_box(split.coverage());
            black_box(split.distinct_families(&split.val));
            black_box(split.validation_prefix(32));
            for entry in split.by_record.iter().flatten() {
                black_box(split.entry_membership(*entry));
            }
        }
        assert_eq!(GROUPING_PASSES.get(), 1);
        assert_eq!(index::MEMBERSHIP_WRITES.get(), split.entries.len());

        for _ in 0..4 {
            for _ in 0..3 {
                black_box(group_entries(&split.entries));
            }
            for record in 0..split.by_record.len() {
                black_box(reference_part(&split, record));
            }
        }
        assert_eq!(GROUPING_PASSES.get(), 13);
    }
}
