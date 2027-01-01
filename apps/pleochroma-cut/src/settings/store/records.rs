//! Gives every saved lighting and camera rig of a settings document a name of its own, and
//! every lighting a key of its own, so that the merge of two sessions can tell them apart.
//!
//! The new names and keys depend only on the content of the document.

use super::merge::{preset_key, record_name};
use crate::settings::{
    model::built_in_presets,
    preset_identity::{PRESET_ID_KEY, legacy_identity},
};
use std::collections::BTreeSet;
use toml::{Table, Value};

/// The key and index of a changed record.
type Place = (usize, &'static str);

/// Changes the doubles in `presets` and `rig_profiles` of `document` and returns the changed
/// places, record by record. Entries that are no tables are skipped.
pub(super) fn make_records_unique(document: &mut Table) -> Vec<String> {
    let mut changed = Vec::new();
    if let Some(Value::Array(presets)) = document.get_mut("presets") {
        let shipped: Vec<String> = built_in_presets()
            .into_iter()
            .map(|preset| preset.name)
            .collect();
        let mut places = name_shipped(presets, &shipped);
        for (index, old_name) in unique_names(presets, "Recovered preset", &shipped) {
            places.push((index, "name"));
            if let Some(record) = presets[index].as_table_mut()
                && record.get("built_in").and_then(Value::as_bool) != Some(true)
                && !record.contains_key(PRESET_ID_KEY)
            {
                record.insert(
                    PRESET_ID_KEY.to_owned(),
                    Value::String(legacy_identity(&old_name)),
                );
            }
        }
        places.extend(unique_ids(presets, &shipped));
        record_places(&mut changed, "presets", places);
    }
    if let Some(Value::Array(rigs)) = document.get_mut("rig_profiles") {
        let places = unique_names(rigs, "Recovered rig", &[])
            .into_iter()
            .map(|(index, _)| (index, "name"))
            .collect();
        record_places(&mut changed, "rig_profiles", places);
    }
    changed
}

/// Appends `list[index].key` for every place, ordered by record.
fn record_places(changed: &mut Vec<String>, list: &str, mut places: Vec<Place>) {
    places.sort_by_key(|&(index, _)| index);
    changed.extend(
        places
            .into_iter()
            .map(|(index, key)| format!("{list}[{index}].{key}")),
    );
}

fn is_marked(record: &Value) -> bool {
    record.get("built_in").and_then(Value::as_bool) == Some(true)
}

/// The indices of the tables of `records`: the marked ones first, then the others, each in
/// file order.
fn marked_first(records: &[Value]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..records.len())
        .filter(|&index| records[index].is_table())
        .collect();
    order.sort_by_key(|&index| !is_marked(&records[index]));
    order
}

/// `base`, or `base (2)`, `base (3)` and so on: the first that is not in `taken`.
fn first_free(base: &str, taken: &BTreeSet<String>) -> String {
    let mut candidate = base.to_owned();
    let mut number = 2_u32;
    while taken.contains(&candidate) {
        candidate = format!("{base} ({number})");
        number += 1;
    }
    candidate
}

/// Gives the shipped name to the first marked record that has it with blanks around it, for
/// every shipped name that no marked record has exactly. Returns the renamed places.
fn name_shipped(records: &mut [Value], shipped: &[String]) -> Vec<Place> {
    let mut places = Vec::new();
    for name in shipped {
        let exact = records
            .iter()
            .any(|record| is_marked(record) && record_name(record) == Some(name.as_str()));
        if exact {
            continue;
        }
        let padded = records.iter().position(|record| {
            is_marked(record)
                && record_name(record).is_some_and(|found| found.trim() == name.as_str())
        });
        if let Some(index) = padded
            && let Some(record) = records[index].as_table_mut()
        {
            record.insert("name".to_owned(), Value::String(name.clone()));
            places.push((index, "name"));
        }
    }
    places
}

/// Gives out the names.
///
/// A name that is neither empty nor padded stays with the first record
/// that has it. An unmarked record never keeps a name of `reserved`. Returns the index and
/// the old name of every renamed record.
fn unique_names(
    records: &mut [Value],
    fallback: &str,
    reserved: &[String],
) -> Vec<(usize, String)> {
    let mut taken = BTreeSet::new();
    let mut waiting = Vec::new();
    for index in marked_first(records) {
        let record = &records[index];
        match record_name(record) {
            Some(name)
                if !name.is_empty()
                    && name == name.trim()
                    && (is_marked(record) || !reserved.iter().any(|shipped| shipped == name))
                    && !taken.contains(name) =>
            {
                taken.insert(name.to_owned());
            }
            _ => waiting.push(index),
        }
    }
    waiting.sort_unstable();
    taken.extend(reserved.iter().cloned());
    let mut renamed = Vec::new();
    for index in waiting {
        let old_name = record_name(&records[index]).unwrap_or_default().to_owned();
        let trimmed = old_name.trim();
        let base = if trimmed.is_empty() {
            fallback
        } else {
            trimmed
        };
        let name = first_free(base, &taken);
        taken.insert(name.clone());
        if let Some(record) = records[index].as_table_mut() {
            record.insert("name".to_owned(), Value::String(name));
            renamed.push((index, old_name));
        }
    }
    renamed
}

/// Gives every lighting a key of its own. The keys of the shipped lightings belong to the
/// marked record of that name. Returns the places where a new key was written.
fn unique_ids(records: &mut [Value], shipped: &[String]) -> Vec<Place> {
    let reserved: BTreeSet<String> = shipped.iter().map(|name| legacy_identity(name)).collect();
    let mut taken = BTreeSet::new();
    let mut lost = Vec::new();
    for index in marked_first(records) {
        let record = &records[index];
        let Some(name) = record_name(record) else {
            continue;
        };
        let key = preset_key(record, name).into_owned();
        let own = is_marked(record) && key == legacy_identity(name);
        if !taken.contains(&key) && (own || !reserved.contains(&key)) {
            taken.insert(key);
        } else {
            lost.push(index);
        }
    }
    // Every stored key is claimed by now, so a made-up one never takes one of them.
    lost.sort_unstable();
    taken.extend(reserved);
    let mut places = Vec::new();
    for index in lost {
        let Some(name) = record_name(&records[index]) else {
            continue;
        };
        let key = first_free(&legacy_identity(name), &taken);
        taken.insert(key.clone());
        if let Some(record) = records[index].as_table_mut() {
            record.insert(PRESET_ID_KEY.to_owned(), Value::String(key));
            places.push((index, PRESET_ID_KEY));
        }
    }
    places
}

#[cfg(test)]
mod tests;
