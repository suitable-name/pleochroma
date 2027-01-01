//! The Variants list as plain data: rows, labels, default names and compare-box entries.
//!
//! Every front end converts its stored variant summaries into [`VariantEntry`] and calls
//! these functions; the time comes in as Unix seconds and the rows, ages and labels come out
//! the same whatever store the entries were read from.

use pleochroma_cut_core::rough_plan::saved::naming::civil_from_unix_seconds;
use std::collections::BTreeMap;

const MINUTE_SECS: i64 = 60;
const HOUR_SECS: i64 = 3_600;
const DAY_SECS: i64 = 86_400;

/// A variant older than this many days shows its date instead of "N days ago".
const RELATIVE_DAYS: i64 = 30;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// What the first entry of the compare boxes is called.
pub const CURRENT_LABEL: &str = "Current Design";

/// The longest name, in characters.
pub const NAME_LIMIT: usize = 80;

/// The longest note, in characters.
pub const NOTE_LIMIT: usize = 400;

/// One stored variant as the list needs it: the fields every front end's summary has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantEntry {
    /// The variant's id in the store.
    pub variant_id: i64,
    /// The name the cutter gave it.
    pub name: String,
    /// The variant this one was made from; `None` when there is none.
    pub parent_variant_id: Option<i64>,
    /// When it was saved, in Unix seconds.
    pub created_at: i64,
    /// The note; `None` when there is none.
    pub note: Option<String>,
}

/// A variant the library has just stored: its id and the name it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedVariant {
    /// The variant's id in the store.
    pub id: i64,
    /// The name it was stored under.
    pub name: String,
}

/// One row of the list as the view shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantRow {
    /// The variant's id in the store.
    pub id: i64,
    /// The name the cutter gave it.
    pub name: String,
    /// The note; empty when there is none.
    pub note: String,
    /// "12 minutes ago", or a date for an old one.
    pub age: String,
    /// The exact local date and time, for the hover text.
    pub exact: String,
    /// "from: Variant 2"; empty when the variant has no parent.
    pub parent: String,
    /// New variants are saved as made from this one.
    pub opened_from: bool,
}

/// `entries` newest first (by time, then by id).
fn newest_first(entries: &[VariantEntry]) -> Vec<&VariantEntry> {
    let mut ordered: Vec<&VariantEntry> = entries.iter().collect();
    ordered.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then(b.variant_id.cmp(&a.variant_id))
    });
    ordered
}

/// The rows for `entries`, newest first. `branch` is the variant the open design came from;
/// `now_unix` is the current time in Unix seconds, and `wall` converts instants to the
/// local clock for display.
#[must_use]
pub fn build_rows(
    entries: &[VariantEntry],
    branch: Option<i64>,
    now_unix: i64,
    wall: &dyn Fn(i64) -> i64,
) -> Vec<VariantRow> {
    // The names by id, once: a long list looks each parent up in a map, not by a scan per row.
    let names: BTreeMap<i64, &str> = entries
        .iter()
        .map(|entry| (entry.variant_id, entry.name.as_str()))
        .collect();
    newest_first(entries)
        .into_iter()
        .map(|entry| VariantRow {
            id: entry.variant_id,
            name: entry.name.clone(),
            note: entry.note.clone().unwrap_or_default(),
            age: age_text(now_unix, entry.created_at, wall),
            exact: exact_text(wall(entry.created_at)),
            parent: parent_text(&names, entry.parent_variant_id),
            opened_from: branch == Some(entry.variant_id),
        })
        .collect()
}

/// "from: Variant 2" for a parent that is in `entries`, otherwise nothing.
fn parent_text(names: &BTreeMap<i64, &str>, parent: Option<i64>) -> String {
    parent
        .and_then(|id| names.get(&id))
        .map_or_else(String::new, |name| format!("from: {name}"))
}

/// "1 minute", "2 minutes".
fn counted(count: i64, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// How long ago `created` was, at `now` (both Unix seconds): "Just now", "5 minutes ago",
/// "3 hours ago", "2 days ago", and for a variant more than a month old its date.
///
/// Relative ages use elapsed time. Only an old variant's date needs conversion through
/// `wall`. A time in the future (the clock was set back) reads "Just now".
#[must_use]
pub fn age_text(now: i64, created: i64, wall: &dyn Fn(i64) -> i64) -> String {
    let elapsed = now.saturating_sub(created);
    if elapsed < MINUTE_SECS {
        "Just now".to_owned()
    } else if elapsed < HOUR_SECS {
        format!("{} ago", counted(elapsed / MINUTE_SECS, "minute"))
    } else if elapsed < DAY_SECS {
        format!("{} ago", counted(elapsed / HOUR_SECS, "hour"))
    } else if elapsed < RELATIVE_DAYS * DAY_SECS {
        format!("{} ago", counted(elapsed / DAY_SECS, "day"))
    } else {
        date_text(wall(created))
    }
}

/// "5 Oct 2026".
fn date_text(wall_seconds: i64) -> String {
    let (year, month, day, ..) = civil_from_unix_seconds(wall_seconds);
    let month_name = usize::try_from(month.saturating_sub(1))
        .ok()
        .and_then(|index| MONTHS.get(index))
        .copied()
        .unwrap_or("?");
    format!("{day} {month_name} {year}")
}

/// The displayed date and time from wall-clock seconds, such as `2026-10-05 14:20:31`.
#[must_use]
pub fn exact_text(wall_seconds: i64) -> String {
    let (year, month, day, hour, minute, second) = civil_from_unix_seconds(wall_seconds);
    format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// The number in a name written as "Variant 7".
fn numbered(name: &str) -> Option<u64> {
    name.strip_prefix("Variant ")?.trim().parse().ok()
}

/// The name a new variant is offered: "Variant N", with N one more than the number of
/// variants and than the highest "Variant N" there is, so it is never a name already used.
#[must_use]
pub fn default_name(entries: &[VariantEntry]) -> String {
    let highest = entries
        .iter()
        .filter_map(|entry| numbered(&entry.name))
        .max()
        .unwrap_or(0);
    let count = u64::try_from(entries.len()).unwrap_or(u64::MAX);
    // Bounded first-free search: `count + 1` consecutive numbers cannot all be taken by
    // `count` names, so the walk ends. Past the top of `u64` (a legal name
    // "Variant 18446744073709551615") the search restarts from 1 instead of looping.
    let first = highest.max(count).saturating_add(1);
    let above = (0..=count).filter_map(|offset| first.checked_add(offset));
    let restart = 1..=count.saturating_add(1);
    above
        .chain(restart)
        .map(|number| format!("Variant {number}"))
        .find(|candidate| {
            !entries
                .iter()
                .any(|entry| entry.name.eq_ignore_ascii_case(candidate))
        })
        .unwrap_or_else(|| format!("Variant {}", entries.len().saturating_add(1)))
}

/// `preferred` when no variant of `entries` has that name, else the next free "Variant N".
/// Works on the list the caller already has, so choosing a name never touches the store.
#[must_use]
pub fn name_not_taken(entries: &[VariantEntry], preferred: &str) -> String {
    if entries.iter().any(|entry| entry.name == preferred) {
        default_name(entries)
    } else {
        preferred.to_owned()
    }
}

/// One entry of the compare boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The design as it is now.
    Current,
    /// A saved variant, by id.
    Variant(i64),
}

/// The compare boxes' entries: the current design first, then the variants newest first,
/// with the labels to show (equal names are told apart by their local time from `wall`).
#[must_use]
pub fn build_choices(
    entries: &[VariantEntry],
    wall: &dyn Fn(i64) -> i64,
) -> (Vec<Choice>, Vec<String>) {
    let ordered = newest_first(entries);
    let mut choices = vec![Choice::Current];
    let mut labels = vec![CURRENT_LABEL.to_owned()];
    // Counted once: a long list with repeated names stays linear.
    let mut name_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for entry in &ordered {
        *name_counts.entry(entry.name.as_str()).or_default() += 1;
    }
    for entry in &ordered {
        choices.push(Choice::Variant(entry.variant_id));
        let clashes = entry.name == CURRENT_LABEL
            || name_counts.get(entry.name.as_str()).copied().unwrap_or(0) > 1;
        labels.push(if clashes {
            format!("{} (saved {})", entry.name, exact_text(wall(entry.created_at)))
        } else {
            entry.name.clone()
        });
    }
    make_unique(&mut labels, &choices);
    (choices, labels)
}

/// Adds the variant's id to any label that is still the same as another one (two variants
/// with one name saved in the same second).
fn make_unique(labels: &mut [String], choices: &[Choice]) {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for label in labels.iter() {
        *counts.entry(label.clone()).or_default() += 1;
    }
    for (label, choice) in labels.iter_mut().zip(choices) {
        let repeated = counts.get(label.as_str()).copied().unwrap_or(0) > 1;
        if let (true, Choice::Variant(id)) = (repeated, choice) {
            *label = format!("{label}, number {id}");
        }
    }
}

/// Where the two compare boxes stand after the entries changed.
///
/// Each keeps the design it was on if that is still there. The first falls back to the
/// current design and the second to the newest variant, and the two never name the same
/// entry unless there is only one.
#[must_use]
pub fn reselect(old: &[Choice], first: i32, second: i32, new: &[Choice]) -> (i32, i32) {
    let find = |index: i32| -> Option<i32> {
        let choice = old.get(usize::try_from(index).ok()?)?;
        let position = new.iter().position(|other| other == choice)?;
        i32::try_from(position).ok()
    };
    let other_than_current = i32::from(new.len() > 1);
    let first = find(first).unwrap_or(0);
    let second = find(second).unwrap_or(other_than_current);
    if second != first {
        return (first, second);
    }
    let instead = if first == 0 { other_than_current } else { 0 };
    (first, instead)
}

/// The two entries the boxes name, or the sentence that says why they cannot be compared.
///
/// # Errors
///
/// A plain sentence when a box names nothing or both name the same entry.
pub fn resolve_pair(
    choices: &[Choice],
    first: i32,
    second: i32,
) -> Result<(Choice, Choice), &'static str> {
    let pick = |index: i32| usize::try_from(index).ok().and_then(|i| choices.get(i));
    match (pick(first), pick(second)) {
        (Some(a), Some(b)) if a != b => Ok((*a, *b)),
        (Some(_), Some(_)) => Err("Choose two different designs to compare."),
        _ => Err("Choose the two designs to compare."),
    }
}

/// The name typed into the form, trimmed.
///
/// # Errors
///
/// A plain sentence when it is empty or too long.
pub fn clean_name(text: &str) -> Result<String, String> {
    let name = text.trim();
    if name.is_empty() {
        return Err("Give the variant a name.".to_owned());
    }
    if name.chars().count() > NAME_LIMIT {
        return Err(format!(
            "Use a shorter name ({NAME_LIMIT} characters at most)."
        ));
    }
    Ok(name.to_owned())
}

/// The note typed into the form, trimmed; `None` when it is empty.
///
/// # Errors
///
/// A plain sentence when it is too long.
pub fn clean_note(text: &str) -> Result<Option<String>, String> {
    let note = text.trim();
    if note.chars().count() > NOTE_LIMIT {
        return Err(format!(
            "Use a shorter note ({NOTE_LIMIT} characters at most)."
        ));
    }
    Ok((!note.is_empty()).then(|| note.to_owned()))
}
