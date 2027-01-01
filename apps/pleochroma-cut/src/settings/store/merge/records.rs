//! Merges the saved lightings and camera rigs of two sessions record by record.

use super::{Values, merge_value, preset_key, record_name, same};
use crate::settings::{
    model::{LightingPreset, SettingsFile},
    preset_identity::PRESET_ID_KEY,
};
use pleochroma_cut_core::rough_plan::locate::RigProfile;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};
use toml::{Table, Value};

/// The keys of a record that are merged one by one. All other keys are its look.
const IDENTITY_KEYS: [&str; 3] = ["name", "export_usable", PRESET_ID_KEY];

/// The built-in mark of a lighting. It is no part of the look: a record that this window
/// changed is written with this window's mark.
const MARK_KEY: &str = "built_in";

/// One of the two lists of records in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::settings) enum RecordList {
    Presets,
    Rigs,
}

impl RecordList {
    /// The key of the list in the document.
    pub(in crate::settings) const fn key(self) -> &'static str {
        match self {
            Self::Presets => "presets",
            Self::Rigs => "rig_profiles",
        }
    }

    /// What one record of the list is called.
    pub(in crate::settings) const fn noun(self) -> &'static str {
        match self {
            Self::Presets => "saved lighting",
            Self::Rigs => "camera rig",
        }
    }
}

/// A record that was not saved because another record has its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::settings) struct HeldRecord {
    pub list: RecordList,
    /// The record's name at the last save, when it was saved before.
    pub before: Option<String>,
    /// Its name in this window.
    pub after: String,
}

impl HeldRecord {
    /// What the cutter is told.
    pub(in crate::settings) fn sentence(&self) -> String {
        format!(
            "The {} \"{}\" is not saved: another window of Pleochroma Cut has stored another one \
             under this name. Give yours another name.",
            self.list.noun(),
            self.after,
        )
    }
}

/// What a save did not do as it was asked.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::settings) struct Saved {
    /// The records that are held back.
    pub held: Vec<HeldRecord>,
    /// The sentences about deletions that were not done.
    pub kept: Vec<String>,
}

/// The sentence for a deletion that was not done: `deleted` is the name the record had here,
/// `kept` the name it has now.
fn kept_sentence(list: RecordList, deleted: &str, kept: &str) -> String {
    let start = if deleted == kept {
        "It is back at the next start.".to_owned()
    } else {
        format!("It is back at the next start as \"{kept}\".")
    };
    format!(
        "The {} \"{deleted}\" was not deleted: another window of Pleochroma Cut has changed it. \
         {start}",
        list.noun(),
    )
}

/// What the next save compares with: `local`, but every held record as `old` has it.
pub(in crate::settings) fn base_after(
    old: &SettingsFile,
    local: &SettingsFile,
    held: &[HeldRecord],
) -> SettingsFile {
    let mut base = local.clone();
    for record in held {
        match record.list {
            RecordList::Presets => restore(&mut base.presets, &old.presets, record, preset_name),
            RecordList::Rigs => {
                restore(&mut base.rig_profiles, &old.rig_profiles, record, rig_name);
            }
        }
    }
    base
}

fn preset_name(preset: &LightingPreset) -> &str {
    &preset.name
}

fn rig_name(rig: &RigProfile) -> &str {
    &rig.name
}

/// Puts the record `old` has in the place of the held one, or takes the held one out.
fn restore<T: Clone>(list: &mut Vec<T>, old: &[T], held: &HeldRecord, name: fn(&T) -> &str) {
    let Some(index) = list.iter().position(|record| name(record) == held.after) else {
        return;
    };
    let previous = held
        .before
        .as_deref()
        .and_then(|before| old.iter().find(|record| name(record) == before));
    match previous {
        Some(previous) => list[index].clone_from(previous),
        None => {
            list.remove(index);
        }
    }
}

/// The records of one list by key, and the order of the keys.
pub(super) struct Named<'a> {
    order: Vec<Cow<'a, str>>,
    entries: BTreeMap<Cow<'a, str>, &'a Value>,
}

impl<'a> Named<'a> {
    /// The records of `value`, which `read_document` gave names and keys of their own.
    pub(super) fn parse(value: Option<&'a Value>, presets: bool) -> Self {
        let mut order = Vec::new();
        let mut entries = BTreeMap::new();
        for entry in value.and_then(Value::as_array).into_iter().flatten() {
            let Some(name) = record_name(entry) else {
                continue;
            };
            let key = record_key(entry, name, presets);
            entries.insert(key.clone(), entry);
            order.push(key);
        }
        Self { order, entries }
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        self.entries.get(key).copied()
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &str> + Clone {
        self.order.iter().map(AsRef::as_ref)
    }

    /// Only the records whose key `other` has.
    fn only(mut self, other: &Named<'_>) -> Self {
        self.order.retain(|key| other.get(key).is_some());
        self.entries.retain(|key, _| other.get(key).is_some());
        self
    }

    /// The records under the keys they had before the renames `(source, target)`.
    fn rekeyed(self, renames: &[(String, String)]) -> Self {
        Self {
            order: self
                .order
                .into_iter()
                .map(|key| key_before(key, renames))
                .collect(),
            entries: self
                .entries
                .into_iter()
                .map(|(key, record)| (key_before(key, renames), record))
                .collect(),
        }
    }
}

fn record_key<'a>(record: &'a Value, name: &'a str, presets: bool) -> Cow<'a, str> {
    if presets {
        preset_key(record, name)
    } else {
        Cow::Borrowed(name)
    }
}

fn key_before<'a>(key: Cow<'a, str>, renames: &[(String, String)]) -> Cow<'a, str> {
    let source = renames
        .iter()
        .find(|(_, target)| target.as_str() == key.as_ref())
        .map(|(source, _)| Cow::Owned(source.clone()));
    source.unwrap_or(key)
}

/// One record of the merged list.
struct Merged<'a> {
    record: Value,
    /// The record as the disk has it.
    disk: Option<&'a Value>,
    /// The record as it was at the last save.
    before: Option<&'a Value>,
}

enum Outcome {
    Write(Value),
    Gone,
    /// Deleted here and changed there.
    Kept(Value),
    /// Two new records under one key.
    Held,
}

/// Merges `list` of the four documents (base, local, current, raw) into `merged`.
pub(super) fn merge_list(
    list: RecordList,
    documents: [&Table; 4],
    merged: &mut Table,
    saved: &mut Saved,
) {
    let [before, after, now, raw] = documents.map(|document| document.get(list.key()));
    if same(before, after) || same(after, now) {
        return;
    }
    let values = Values {
        before,
        after,
        now,
        raw,
    };
    merged.insert(list.key().to_owned(), merge_records(values, list, saved));
}

fn merge_records(values: Values<'_>, list: RecordList, saved: &mut Saved) -> Value {
    let presets = list == RecordList::Presets;
    let [base, after, current, raw] = [values.before, values.after, values.now, values.raw]
        .map(|value| Named::parse(value, presets));
    // Entries without a name and records that could not be read take no part.
    let unread: Vec<&Value> = values
        .raw
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| {
            record_name(entry)
                .is_none_or(|name| current.get(&record_key(entry, name, presets)).is_none())
        })
        .collect();
    let raw = raw.only(&current);
    let (after, current, raw) = if presets {
        (after, current, raw)
    } else {
        // A rig has no id: a renamed one takes the key of the rig it was.
        let ours = owned_renames(&base, &after);
        let theirs = owned_renames(&base, &current);
        (
            after.rekeyed(&ours),
            current.rekeyed(&theirs),
            raw.rekeyed(&theirs),
        )
    };
    let mut records = merge_keys([&base, &after, &current, &raw], list, saved);
    hold_taken_names(&mut records, &unread, list, saved);
    Value::Array(
        records
            .into_iter()
            .map(|merged| merged.record)
            .chain(unread.into_iter().cloned())
            .collect(),
    )
}

fn name_of(record: Option<&Value>) -> &str {
    record.and_then(record_name).unwrap_or_default()
}

fn merge_keys<'a>(
    [base, after, current, raw]: [&Named<'a>; 4],
    list: RecordList,
    saved: &mut Saved,
) -> Vec<Merged<'a>> {
    let mut records = Vec::new();
    for key in merge_order(base, after, current) {
        let before = base.get(key);
        let local = after.get(key);
        let now = current.get(key);
        // Shipped lightings may be provided by the model rather than stored.
        let disk = raw.get(key).or(now);
        let values = Values {
            before,
            after: local,
            now,
            raw: disk,
        };
        match merge_record(values, list) {
            Outcome::Write(record) => records.push(Merged {
                record,
                disk,
                before,
            }),
            Outcome::Kept(record) => {
                saved.kept.push(kept_sentence(
                    list,
                    name_of(before),
                    name_of(Some(&record)),
                ));
                records.push(Merged {
                    record,
                    disk,
                    before,
                });
            }
            Outcome::Held => {
                saved.held.push(HeldRecord {
                    list,
                    before: None,
                    after: name_of(local).to_owned(),
                });
                if let Some(record) = disk {
                    records.push(Merged {
                        record: record.clone(),
                        disk,
                        before,
                    });
                }
            }
            Outcome::Gone => {}
        }
    }
    records
}

/// Holds back the records this window made or renamed whose name is taken.
fn hold_taken_names(
    records: &mut Vec<Merged<'_>>,
    unread: &[&Value],
    list: RecordList,
    saved: &mut Saved,
) {
    // Every round puts one more record back, so the loop ends.
    while let Some((index, name)) = taken_name(records, unread) {
        saved.held.push(HeldRecord {
            list,
            before: records[index]
                .before
                .and_then(record_name)
                .map(str::to_owned),
            after: name,
        });
        match records[index].disk {
            Some(disk) => records[index].record.clone_from(disk),
            None => {
                records.remove(index);
            }
        }
    }
}

/// The first record this window made or renamed whose name another record has too.
fn taken_name(records: &[Merged<'_>], unread: &[&Value]) -> Option<(usize, String)> {
    records.iter().enumerate().find_map(|(index, merged)| {
        let name = record_name(&merged.record)?;
        let ours = merged.disk.and_then(record_name) != Some(name);
        let taken = records
            .iter()
            .enumerate()
            .any(|(other, record)| other != index && record_name(&record.record) == Some(name))
            || unread.iter().any(|entry| record_name(entry) == Some(name));
        (ours && taken).then(|| (index, name.to_owned()))
    })
}

fn merge_record(values: Values<'_>, list: RecordList) -> Outcome {
    let Values {
        before,
        after,
        now,
        raw,
    } = values;
    if same(before, after) || same(after, now) {
        return raw.map_or(Outcome::Gone, |record| Outcome::Write(record.clone()));
    }
    let Some(after) = after else {
        return match raw {
            Some(record) if !same(now, before) => Outcome::Kept(record.clone()),
            _ => Outcome::Gone,
        };
    };
    let Some(now) = now else {
        return Outcome::Write(after.clone());
    };
    let Some(before) = before else {
        return Outcome::Held;
    };
    Outcome::Write(merge_fields(
        [before, after, now, raw.unwrap_or(now)],
        list,
    ))
}

/// A record that was changed on both sides: name, export mark and id one by one, the look
/// as a whole.
fn merge_fields([before, after, now, raw]: [&Value; 4], list: RecordList) -> Value {
    let (Some(base), Some(local), Some(current), Some(stored)) = (
        before.as_table(),
        after.as_table(),
        now.as_table(),
        raw.as_table(),
    ) else {
        return after.clone();
    };
    let field = |key: &str| Values {
        before: base.get(key),
        after: local.get(key),
        now: current.get(key),
        raw: stored.get(key),
    };
    let path = |key: &str| format!("{}.{key}", list.key());
    let mut record = stored.clone();
    for key in IDENTITY_KEYS {
        set(&mut record, key, merge_value(field(key), &path(key)));
    }
    if let Some(mark) = local.get(MARK_KEY) {
        record.insert(MARK_KEY.to_owned(), mark.clone());
    }
    let look: BTreeSet<&String> = base
        .keys()
        .chain(local.keys())
        .chain(current.keys())
        .filter(|key| !IDENTITY_KEYS.contains(&key.as_str()) && key.as_str() != MARK_KEY)
        .collect();
    let changed = |side: &Table| {
        look.iter()
            .any(|key| !same(base.get(key.as_str()), side.get(key.as_str())))
    };
    let both = changed(local) && changed(current);
    for key in &look {
        let key = key.as_str();
        let Values {
            before, after, now, ..
        } = field(key);
        if !both {
            set(&mut record, key, merge_value(field(key), &path(key)));
        } else if !(same(before, after) && same(before, now)) {
            set(&mut record, key, after.cloned());
        }
    }
    Value::Table(record)
}

fn set(record: &mut Table, key: &str, value: Option<Value>) {
    match value {
        Some(value) => {
            record.insert(key.to_owned(), value);
        }
        None => {
            record.remove(key);
        }
    }
}

fn owned_renames(base: &Named<'_>, changed: &Named<'_>) -> Vec<(String, String)> {
    record_renames(base, changed)
        .into_iter()
        .map(|(source, target)| (source.to_owned(), target.to_owned()))
        .collect()
}

/// A rename keeps all fields other than the name. Infer a rename only when exactly
/// one deleted name and one added name share that payload.
fn record_renames<'a>(base: &'a Named<'_>, changed: &'a Named<'_>) -> BTreeMap<&'a str, &'a str> {
    let removed = base.keys().filter(|name| changed.get(name).is_none());
    let added = changed.keys().filter(|name| base.get(name).is_none());
    let mut renames = BTreeMap::new();
    for source in removed.clone() {
        let old = base.get(source);
        let mut targets = added
            .clone()
            .filter(|name| same_record_payload(old, changed.get(name)));
        if let Some(target) = targets.next()
            && targets.next().is_none()
            && removed
                .clone()
                .filter(|name| same_record_payload(base.get(name), old))
                .count()
                == 1
        {
            renames.insert(source, target);
        }
    }
    renames
}

fn same_record_payload(left: Option<&Value>, right: Option<&Value>) -> bool {
    left.and_then(Value::as_table)
        .zip(right.and_then(Value::as_table))
        .is_some_and(|(left, right)| {
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(key, value)| key == "name" || same(Some(value), right.get(key)))
        })
}

/// The order of the merged list. This window's order wins when it changed it.
fn merge_order<'a>(
    base: &'a Named<'_>,
    local: &'a Named<'_>,
    current: &'a Named<'_>,
) -> Vec<&'a str> {
    let shared_order = |named: &'a Named<'_>| {
        named
            .keys()
            .filter(|name| {
                base.get(name).is_some() && local.get(name).is_some() && current.get(name).is_some()
            })
            .collect::<Vec<_>>()
    };
    let base_order = shared_order(base);
    let local_order = shared_order(local);
    let (first, second) = if local_order != base_order || base.order == current.order {
        (local, current)
    } else {
        (current, local)
    };
    first
        .keys()
        .chain(second.keys().filter(|name| first.get(name).is_none()))
        .collect()
}
