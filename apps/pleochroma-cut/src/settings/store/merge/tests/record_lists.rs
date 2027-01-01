//! The merge of the saved lightings and camera rigs.

use super::super::{HeldRecord, RecordList, Saved, base_after, merge_document};
use crate::settings::model::SettingsFile;
use pleochroma_cut_core::rough_plan::locate::{Projection, RigProfile};
use toml::{Table, Value};

fn lighting(id: &str, name: &str, exposure: f64) -> Value {
    let mut record = Table::new();
    record.insert("name".into(), Value::String(name.into()));
    record.insert("pleochroma_preset_id".into(), Value::String(id.into()));
    record.insert("exposure".into(), Value::Float(exposure));
    Value::Table(record)
}

fn rig(name: &str, stone_n: f64) -> Value {
    let mut record = Table::new();
    record.insert("name".into(), Value::String(name.into()));
    record.insert("stone_n".into(), Value::Float(stone_n));
    Value::Table(record)
}

fn with(mut record: Value, key: &str, value: impl Into<Value>) -> Value {
    record
        .as_table_mut()
        .expect("a record")
        .insert(key.into(), value.into());
    record
}

fn lists(key: &str, records: &[Value]) -> Value {
    let mut document = Table::new();
    document.insert(key.into(), Value::Array(records.to_vec()));
    Value::Table(document)
}

/// The merged records of `key` for base, local, current and raw.
fn merged(key: &str, documents: [&[Value]; 4]) -> (Vec<Value>, Saved) {
    let [base, local, current, raw] = documents.map(|records| lists(key, records));
    let (document, saved) = merge_document(&base, &local, &current, &raw).expect("merged");
    let records = document
        .get(key)
        .and_then(Value::as_array)
        .expect("the list")
        .clone();
    (records, saved)
}

fn name_of(record: &Value) -> &str {
    record.get("name").and_then(Value::as_str).unwrap_or_default()
}

fn names(records: &[Value]) -> Vec<&str> {
    records.iter().map(name_of).collect()
}

fn held(list: RecordList, before: Option<&str>, after: &str) -> HeldRecord {
    HeldRecord {
        list,
        before: before.map(str::to_owned),
        after: after.to_owned(),
    }
}

/// Base, local, current, and the raw list when it is not current.
struct Row {
    base: Vec<Value>,
    local: Vec<Value>,
    current: Vec<Value>,
    raw: Option<Vec<Value>>,
    expected: Vec<Value>,
    held: usize,
    kept: usize,
}

fn row(base: Vec<Value>, local: Vec<Value>, current: Vec<Value>, expected: Vec<Value>) -> Row {
    Row {
        base,
        local,
        current,
        raw: None,
        expected,
        held: 0,
        kept: 0,
    }
}

impl Row {
    fn raw(mut self, raw: Vec<Value>) -> Self {
        self.raw = Some(raw);
        self
    }

    const fn told(mut self, held: usize, kept: usize) -> Self {
        self.held = held;
        self.kept = kept;
        self
    }

    /// Merges the row with a record Z as the last one of every list; returns the records
    /// besides Z.
    fn merge(&self) -> (Vec<Value>, Saved) {
        let with_z = |records: &[Value], exposure: f64| {
            let mut records = records.to_vec();
            records.push(lighting("z", "Z", exposure));
            records
        };
        let raw = self.raw.as_ref().unwrap_or(&self.current);
        let (records, saved) = merged(
            "presets",
            [
                &with_z(&self.base, 1.0),
                &with_z(&self.local, 1.5),
                &with_z(&self.current, 1.0),
                &with_z(raw, 1.0),
            ],
        );
        let (z, others): (Vec<Value>, Vec<Value>) = records
            .into_iter()
            .partition(|record| name_of(record) == "Z");
        assert_eq!(z, [lighting("z", "Z", 1.5)]);
        (others, saved)
    }
}

fn a(exposure: f64) -> Value {
    lighting("a", "A", exposure)
}

fn b(exposure: f64) -> Value {
    lighting("b", "B", exposure)
}

/// The rows of records that one side changed, added or deleted.
fn rows_of_one_side() -> Vec<Row> {
    let n = || lighting("n1", "N", 1.0);
    let other_n = || lighting("n2", "N", 3.0);
    let m = || lighting("m", "M", 1.0);
    vec![
        row(vec![a(1.0)], vec![a(1.0)], vec![a(2.0)], vec![a(2.0)]),
        row(vec![a(1.0), b(1.0)], vec![a(1.0), b(2.0)], vec![b(1.0)], vec![b(2.0)]),
        row(
            vec![a(1.0)],
            vec![a(2.0)],
            vec![a(2.0)],
            vec![with(a(2.0), "future", 7)],
        )
        .raw(vec![with(a(2.0), "future", 7)]),
        row(vec![a(1.0)], vec![], vec![a(1.0)], vec![]),
        row(vec![a(1.0)], vec![], vec![a(2.0)], vec![a(2.0)]).told(0, 1),
        row(vec![a(1.0)], vec![a(2.0)], vec![], vec![a(2.0)]),
        row(vec![], vec![n()], vec![], vec![n()]),
        row(vec![a(1.0)], vec![a(2.0)], vec![a(1.0), m()], vec![a(2.0), m()]),
        row(vec![], vec![n()], vec![other_n()], vec![other_n()]).told(1, 0),
    ]
}

/// The rows of looks, names, order and entries the model cannot read.
fn rows_of_both_sides() -> Vec<Row> {
    let c = || lighting("c", "C", 1.0);
    let blue = |record| with(record, "backdrop", "Blue");
    let odd = || vec![a(1.0), Value::Integer(5), lighting("u", "U", 1.0)];
    vec![
        row(vec![a(1.0)], vec![a(2.0)], vec![a(1.0)], vec![blue(a(2.0))])
            .raw(vec![blue(a(1.0))]),
        row(
            vec![a(1.0)],
            vec![with(a(2.0), "lighting_rig", "R")],
            vec![with(with(a(3.0), "camera_roll", 0.5), "export_usable", true)],
            vec![with(
                with(with(a(2.0), "lighting_rig", "R"), "export_usable", true),
                "future",
                7,
            )],
        )
        .raw(vec![with(
            with(with(a(3.0), "camera_roll", 0.5), "export_usable", true),
            "future",
            7,
        )]),
        row(
            vec![a(1.0)],
            vec![lighting("a", "C", 1.0)],
            vec![a(1.0), c()],
            vec![a(1.0), c()],
        )
        .told(1, 0),
        row(
            vec![a(1.0), b(1.0)],
            vec![lighting("a", "C", 1.0), lighting("b", "A", 1.0)],
            vec![a(1.0), b(1.0), c()],
            vec![a(1.0), b(1.0), c()],
        )
        .told(2, 0),
        row(vec![a(1.0)], vec![a(2.0)], vec![a(3.0)], vec![blue(a(2.0))])
            .raw(vec![blue(a(3.0))]),
        row(vec![a(1.0)], vec![a(1.0)], vec![a(1.0)], odd()).raw(odd()),
        row(
            vec![a(1.0)],
            vec![a(1.0), lighting("u2", "U", 1.0)],
            vec![a(1.0)],
            odd(),
        )
        .raw(odd())
        .told(1, 0),
        row(
            vec![a(1.0), b(1.0), c()],
            vec![c(), a(1.0), b(1.0)],
            vec![b(1.0), a(1.0), c()],
            vec![c(), a(1.0), b(1.0)],
        ),
        row(
            vec![a(1.0)],
            vec![],
            vec![lighting("a", "B", 1.0)],
            vec![lighting("a", "B", 1.0)],
        )
        .told(0, 1),
    ]
}

#[test]
fn each_saved_lighting_is_merged_as_one_record() {
    let mut rows = rows_of_one_side();
    rows.extend(rows_of_both_sides());
    let outcomes: Vec<(Vec<Value>, Saved)> = rows.iter().map(Row::merge).collect();
    for (index, (row, (records, saved))) in rows.iter().zip(&outcomes).enumerate() {
        let number = index + 1;
        assert_eq!(*records, row.expected, "row {number}");
        assert_eq!(saved.held.len(), row.held, "row {number}");
        assert_eq!(saved.kept.len(), row.kept, "row {number}");
    }
    let sentence = "The saved lighting \"A\" was not deleted: another window of Pleochroma Cut \
                    has changed it. It is back at the next start";
    assert_eq!(outcomes[4].1.kept, [format!("{sentence}.")]);
    assert_eq!(outcomes[17].1.kept, [format!("{sentence} as \"B\".")]);
    assert_eq!(outcomes[8].1.held, [held(RecordList::Presets, None, "N")]);
    assert_eq!(outcomes[11].1.held, [held(RecordList::Presets, Some("A"), "C")]);
    assert_eq!(outcomes[15].1.held, [held(RecordList::Presets, None, "U")]);
}

/// The merged rigs for base, local, current and raw, each with a rig Z as its last one (with
/// another index in local).
fn rigs_with_z(documents: [&[Value]; 4]) -> (Vec<(String, f64)>, Saved) {
    let [base, local, current, raw] = documents;
    let with_z = |records: &[Value], stone_n: f64| {
        let mut records = records.to_vec();
        records.push(rig("Z", stone_n));
        records
    };
    let (records, saved) = merged(
        "rig_profiles",
        [
            &with_z(base, 2.0),
            &with_z(local, 2.1),
            &with_z(current, 2.0),
            &with_z(raw, 2.0),
        ],
    );
    (rigs(&records), saved)
}

fn rigs(records: &[Value]) -> Vec<(String, f64)> {
    records
        .iter()
        .map(|record| {
            let stone_n = record.get("stone_n").and_then(Value::as_float);
            (name_of(record).to_owned(), stone_n.unwrap_or_default())
        })
        .collect()
}

fn pairs(rigs: &[(&str, f64)]) -> Vec<(String, f64)> {
    rigs.iter()
        .map(|&(name, stone_n)| (name.to_owned(), stone_n))
        .collect()
}

#[test]
fn a_renamed_rig_is_merged_under_the_key_it_had() {
    let a = |stone_n| [rig("A", stone_n)];
    let rows = [
        (rig("B", 1.5), a(1.5)[0].clone(), vec![("B", 1.5), ("Z", 2.1)]),
        (a(1.5)[0].clone(), rig("B", 1.5), vec![("B", 1.5), ("Z", 2.1)]),
        (rig("B", 1.5), rig("A", 1.6), vec![("B", 1.6), ("Z", 2.1)]),
        (rig("A", 1.7), rig("B", 1.5), vec![("B", 1.7), ("Z", 2.1)]),
        (rig("B", 1.5), rig("C", 1.5), vec![("B", 1.5), ("Z", 2.1)]),
        (
            rig("B", 1.7),
            rig("A", 1.6),
            vec![("B", 1.7), ("Z", 2.1), ("A", 1.6)],
        ),
    ];
    for (index, (local, current, expected)) in rows.into_iter().enumerate() {
        let number = index + 1;
        let current = [current];
        let (merged, saved) = rigs_with_z([&a(1.5), &[local], &current, &current]);
        assert_eq!(merged, pairs(&expected), "row {number}");
        assert_eq!(saved.held, [], "row {number}");
        let kept: &[&str] = if number == 6 {
            &["The camera rig \"A\" was not deleted: another window of Pleochroma Cut has \
               changed it. It is back at the next start."]
        } else {
            &[]
        };
        assert_eq!(saved.kept, kept, "row {number}");
    }
}

#[test]
fn a_rig_survives_every_mix_of_rename_edit_and_delete() {
    let a = |stone_n| vec![rig("A", stone_n)];
    let b = || vec![rig("B", 1.5)];
    let n = |stone_n| vec![rig("N", stone_n)];
    // Base, local, current, the merged rigs, held and kept.
    let rows = [
        (a(1.5), b(), b(), vec![("B", 1.5), ("Z", 2.1)], 0, 0),
        (a(1.5), a(1.6), a(1.7), vec![("A", 1.6), ("Z", 2.1)], 0, 0),
        (a(1.5), vec![], a(1.6), vec![("Z", 2.1), ("A", 1.6)], 0, 1),
        (a(1.5), a(1.6), vec![], vec![("Z", 2.1), ("A", 1.6)], 0, 0),
        (a(1.5), vec![], b(), vec![("Z", 2.1), ("B", 1.5)], 0, 1),
        (a(1.5), b(), vec![], vec![("Z", 2.1), ("B", 1.5)], 0, 0),
        (a(1.5), vec![], vec![], vec![("Z", 2.1)], 0, 0),
        (vec![], n(1.5), n(1.6), vec![("N", 1.6), ("Z", 2.1)], 1, 0),
    ];
    let mut outcomes = Vec::new();
    for (index, (base, local, current, expected, held, kept)) in rows.into_iter().enumerate() {
        let number = index + 1;
        let (merged, saved) = rigs_with_z([&base, &local, &current, &current]);
        assert_eq!(merged, pairs(&expected), "row {number}");
        assert_eq!(saved.held.len(), held, "row {number}");
        assert_eq!(saved.kept.len(), kept, "row {number}");
        outcomes.push(saved);
    }
    let start = "The camera rig \"A\" was not deleted:";
    let third = &outcomes[2].kept[0];
    assert!(third.starts_with(start), "{third}");
    assert!(third.ends_with("It is back at the next start."), "{third}");
    let fifth = &outcomes[4].kept[0];
    assert!(fifth.starts_with(start), "{fifth}");
    assert!(
        fifth.ends_with("It is back at the next start as \"B\"."),
        "{fifth}"
    );
    assert_eq!(outcomes[7].held, [held(RecordList::Rigs, None, "N")]);
}

#[test]
fn a_rename_is_inferred_only_when_one_pair_fits() {
    let a = || rig("A", 1.5);
    let b = || rig("B", 1.5);
    let c = || rig("C", 1.5);
    let raw_a = || with(a(), "future", 7);
    let raw_b = || with(b(), "future", 8);
    // Base, local, raw, and each merged rig with its `future`.
    let rows = [
        (
            vec![a(), b()],
            vec![a(), c()],
            vec![raw_a(), raw_b()],
            vec![("A", Some(7)), ("C", Some(8))],
        ),
        (
            vec![a(), b()],
            vec![c()],
            vec![raw_a(), raw_b()],
            vec![("C", None)],
        ),
        (
            vec![a()],
            vec![c(), rig("D", 1.5)],
            vec![raw_a()],
            vec![("C", None), ("D", None)],
        ),
        (vec![a()], vec![rig("C", 1.7)], vec![raw_a()], vec![("C", None)]),
        (
            vec![a()],
            vec![with(c(), "extra", 1)],
            vec![raw_a()],
            vec![("C", None)],
        ),
    ];
    for (index, (base, local, raw, expected)) in rows.into_iter().enumerate() {
        let number = index + 1;
        let with_z = |records: &[Value], stone_n: f64| {
            let mut records = records.to_vec();
            records.push(rig("Z", stone_n));
            records
        };
        let (records, saved) = merged(
            "rig_profiles",
            [
                &with_z(&base, 2.0),
                &with_z(&local, 2.1),
                &with_z(&base, 2.0),
                &with_z(&raw, 2.0),
            ],
        );
        assert_eq!(records.last().map(name_of), Some("Z"), "row {number}");
        let found: Vec<(&str, Option<i64>)> = records[..records.len() - 1]
            .iter()
            .map(|record| {
                let future = record.get("future").and_then(Value::as_integer);
                (name_of(record), future)
            })
            .collect();
        assert_eq!(found, expected, "row {number}");
        assert_eq!(saved, Saved::default(), "row {number}");
    }
}

#[test]
fn unknown_keys_of_a_rig_survive_its_rename() {
    let rows = [
        (rig("B", 1.5), rig("A", 1.5), 1.5),
        (rig("B", 1.5), rig("B", 1.5), 1.5),
        (rig("A", 1.6), rig("B", 1.5), 1.6),
    ];
    for (index, (local, current, stone_n)) in rows.into_iter().enumerate() {
        let raw = with(current.clone(), "future", 7);
        let (records, _) = merged(
            "rig_profiles",
            [
                &[rig("A", 1.5), rig("Z", 2.0)],
                &[local, rig("Z", 2.1)],
                &[current, rig("Z", 2.0)],
                &[raw, rig("Z", 2.0)],
            ],
        );
        let expected = with(rig("B", stone_n), "future", 7);
        assert_eq!(records, [expected, rig("Z", 2.1)], "case {index}");
    }
}

/// A record list's key in the settings file and the records for an order of names.
type ListCheck<'a> = (&'a str, &'a dyn Fn(&str) -> Vec<Value>);

#[test]
fn the_later_order_wins_and_no_record_is_lost() {
    // Local, current and the merged order; the base is A, B, C.
    let rows: [[&str; 3]; 4] = [
        ["CAB", "BACD", "CABD"],
        ["ABC", "BAC", "BAC"],
        ["CAB", "ABC", "CAB"],
        ["ABCE", "ABCD", "ABCDE"],
    ];
    let place = |name: char| f64::from(u32::from(name));
    let rig_list = |order: &str| -> Vec<Value> {
        order
            .chars()
            .map(|name| rig(&name.to_string(), place(name)))
            .collect()
    };
    let lighting_list = |order: &str| -> Vec<Value> {
        order
            .chars()
            .map(|name| lighting(&name.to_lowercase().to_string(), &name.to_string(), 1.0))
            .collect()
    };
    let checks: [ListCheck<'_>; 2] =
        [("rig_profiles", &rig_list), ("presets", &lighting_list)];
    for (key, list) in checks {
        for [local, current, expected] in rows {
            let (records, saved) = merged(
                key,
                [&list("ABC"), &list(local), &list(current), &list(current)],
            );
            assert_eq!(
                names(&records).concat(),
                expected,
                "{key}: {local} / {current}"
            );
            assert_eq!(saved.held, [], "{key}: {local} / {current}");
        }
    }
}

#[test]
fn a_rig_that_cannot_be_read_keeps_its_place_in_the_file_and_its_name() {
    let unreadable = || with(rig("X", 0.0), "stone_n", "x");
    let a = [rig("A", 1.5)];
    let raw = [rig("A", 1.5), unreadable()];
    let (records, saved) = merged("rig_profiles", [&a, &[rig("A", 1.6)], &a, &raw]);
    assert_eq!(records, [rig("A", 1.6), unreadable()]);
    assert_eq!(saved, Saved::default());

    let taking = [rig("A", 1.5), rig("X", 1.7)];
    let (records, saved) = merged("rig_profiles", [&a, &taking, &a, &raw]);
    assert_eq!(records, [rig("A", 1.5), unreadable()]);
    assert_eq!(saved.held, [held(RecordList::Rigs, None, "X")]);
}

#[test]
fn the_base_advances_for_everything_but_a_held_record() {
    let views = || {
        RigProfile::side_layout(
            150.0,
            30.0,
            Projection::Pinhole { focal_px: 4000.0 },
            [4000, 3000],
        )
    };
    let rigs_named = |names: &[&str]| -> Vec<RigProfile> {
        names
            .iter()
            .map(|name| RigProfile::new(name, views(), 1.5))
            .collect()
    };
    let file = |exposure: f32, names: &[&str]| {
        let mut file = SettingsFile::default();
        file.settings.exposure = exposure;
        file.rig_profiles = rigs_named(names);
        file
    };
    let old = file(1.0, &["A"]);
    let local = file(2.5, &["Macro", "New"]);
    let rig_held = |before, after| vec![held(RecordList::Rigs, before, after)];
    let rows = [
        (Vec::new(), local.clone()),
        (rig_held(Some("A"), "Macro"), file(2.5, &["A", "New"])),
        (rig_held(None, "New"), file(2.5, &["Macro"])),
        (rig_held(Some("A"), "Nowhere"), local.clone()),
        (rig_held(Some("Lost"), "Macro"), file(2.5, &["New"])),
    ];
    for (index, (held, expected)) in rows.into_iter().enumerate() {
        assert_eq!(base_after(&old, &local, &held), expected, "row {}", index + 1);
    }

    let bench = |name: &str| {
        let mut file = SettingsFile::default();
        let mut preset = file.presets[0].clone();
        preset.name = name.into();
        preset.flags.built_in = false;
        file.presets.push(preset);
        file
    };
    let old = bench("Bench");
    let lighting_held = [held(RecordList::Presets, Some("Bench"), "Table")];
    assert_eq!(base_after(&old, &bench("Table"), &lighting_held), old);
}
