//! Merges the lists of the settings that two windows can extend at the same time.

use crate::settings::model::tidied_recent_files;
use std::collections::BTreeSet;
use toml::Value;

/// The recent files: what this window used, then what the disk's writer used, then what is
/// older and still on both sides; never a file twice, at most the cap.
pub(super) fn merge_recent(before: &[String], after: &[String], now: &[String]) -> Vec<String> {
    let untouched = before
        .iter()
        .filter(|entry| after.contains(entry) && now.contains(entry));
    let merged: Vec<String> = touched(after, before)
        .iter()
        .chain(touched(now, before))
        .chain(untouched)
        .cloned()
        .collect();
    tidied_recent_files(&merged)
}

/// The entries in front of the longest tail of `list` that is a subsequence of `before`.
fn touched<'a>(list: &'a [String], before: &[String]) -> &'a [String] {
    let mut older = before.iter().rev();
    let tail = list
        .iter()
        .rev()
        .take_while(|entry| older.any(|old| old == *entry))
        .count();
    &list[..list.len() - tail]
}

/// The set on the disk, without what this window removed and with what it added.
pub(super) fn merge_set(
    before: &BTreeSet<String>,
    after: &BTreeSet<String>,
    now: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut merged: BTreeSet<String> = now
        .iter()
        .filter(|entry| !before.contains(*entry) || after.contains(*entry))
        .cloned()
        .collect();
    merged.extend(after.difference(before).cloned());
    merged
}

/// The texts of a list; anything else gives nothing.
pub(super) fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
