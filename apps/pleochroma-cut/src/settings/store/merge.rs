//! Applies the session's changes to the latest document while retaining unknown keys.

use super::{
    SettingsFile, confirmed_absent, prepare_settings,
    publication::{Destination, claim, publish},
    reading::read_document,
};
use crate::settings::{
    model::{RemoteEndpoint, normalization::Corrections},
    preset_identity::{PRESET_ID_KEY, is_shipped, legacy_identity},
};
use std::{borrow::Cow, collections::BTreeSet, fmt, fs, io, path::Path};
use toml::{Table, Value};

mod lists;
mod records;

pub(in crate::settings) use records::{HeldRecord, RecordList, Saved, base_after};

/// The values that make sense only as a whole.
const WHOLE: [&str; 3] = [
    "settings.custom_quality",
    "settings.render_body_color_variant",
    "settings.remote",
];
/// The list of recently used files, which both windows extend.
const RECENT_FILES: &str = "settings.recent_native_files";
/// The sets both windows add to and remove from.
const SETS: [&str; 2] = [
    "settings.suppressed_confirmations",
    "settings.tutorials_completed",
];

/// Why a save did not do all it was asked. A commit can be retried after an I/O failure; the
/// writer retains the pending changes. `Conflict` is the coordinator only, `NotSaved` names the
/// records that are held back; everything else was saved.
#[derive(Debug)]
pub enum SettingsWriteError {
    Conflict,
    NotSaved(Vec<String>),
    RecoveryRequired,
    Io(io::Error),
    WriterBusy,
    WriterDisconnected,
    WriterTimedOut,
}

impl fmt::Display for SettingsWriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict => formatter.write_str(
                "The remote coordinator was changed meanwhile, by another window of \
                 Pleochroma Cut or by another step in this one. This window uses the stored \
                 one now. Look at it, and save again if you still want your change.",
            ),
            Self::NotSaved(sentences) => formatter.write_str(&sentences.join(" ")),
            Self::RecoveryRequired => {
                formatter.write_str("Back up the original settings before saving these changes.")
            }
            Self::Io(error) => fmt::Display::fmt(error, formatter),
            Self::WriterBusy => {
                formatter.write_str("The settings writer is busy. Try again after it finishes.")
            }
            Self::WriterDisconnected => formatter.write_str("The settings writer is unavailable."),
            Self::WriterTimedOut => {
                formatter.write_str("The settings writer has not finished saving.")
            }
        }
    }
}

impl std::error::Error for SettingsWriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for SettingsWriteError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// What a save of the coordinator meets in the file.
#[derive(Debug)]
pub(in crate::settings) enum RemoteSave {
    /// The save ran, as [`commit`] answers it.
    Stored(Option<Saved>),
    /// The file holds this coordinator, which this window does not know. Nothing was written.
    Elsewhere(Option<RemoteEndpoint>),
}

/// Commits a dirty snapshot. `None` when there was nothing to save and the file was not
/// looked at, else what was not done as asked.
pub(in crate::settings) fn commit(
    path: &Path,
    base: &SettingsFile,
    local: &SettingsFile,
    writable: bool,
) -> Result<Option<Saved>, SettingsWriteError> {
    match commit_guarded(path, base, local, writable, false)? {
        RemoteSave::Stored(saved) => Ok(saved),
        RemoteSave::Elsewhere(_) => Err(SettingsWriteError::Conflict),
    }
}

/// Treat the endpoint as one value when saving an explicit replacement or removal.
/// A concurrent writer's address must never be merged with another worker's credentials.
pub(in crate::settings) fn commit_remote(
    path: &Path,
    base: &SettingsFile,
    local: &SettingsFile,
    writable: bool,
) -> Result<RemoteSave, SettingsWriteError> {
    commit_guarded(path, base, local, writable, true)
}

fn commit_guarded(
    path: &Path,
    base: &SettingsFile,
    local: &SettingsFile,
    writable: bool,
    guard_remote: bool,
) -> Result<RemoteSave, SettingsWriteError> {
    if !guard_remote && base == local {
        return Ok(RemoteSave::Stored(None));
    }
    let base = model_value(base)?;
    let local = model_value(local)?;
    if !guard_remote && same(Some(&base), Some(&local)) {
        return Ok(RemoteSave::Stored(None));
    }
    if !writable {
        return Err(SettingsWriteError::RecoveryRequired);
    }

    let _claim = claim(path)?;
    let revision = read_revision(path)?;
    let (merged, saved, destination) = match revision.as_deref() {
        Some(bytes) => {
            let (table, current_file, _) = read_current(bytes)?;
            let raw = Value::Table(table);
            let current = model_value(&current_file)?;
            if guard_remote && is_elsewhere(remote_of(&base), remote_of(&local), remote_of(&current))
            {
                return Ok(RemoteSave::Elsewhere(current_file.settings.remote));
            }
            let (merged, saved) = merge_document(&base, &local, &current, &raw)?;
            if same(Some(&merged), Some(&raw)) {
                return Ok(RemoteSave::Stored(Some(saved)));
            }
            (merged, saved, Destination::Replace)
        }
        None => (local, Saved::default(), Destination::Absent),
    };
    let encoded = encode(&merged)?;
    publish(path, encoded.as_bytes(), destination, || {
        check_revision(path, revision.as_deref())
    })?;
    Ok(RemoteSave::Stored(Some(saved)))
}

/// The document in `bytes`, the settings the program uses of it, and what it changed to get
/// them.
fn read_current(bytes: &[u8]) -> Result<(Table, SettingsFile, Corrections), SettingsWriteError> {
    let reading = read_document(bytes).map_err(|_| SettingsWriteError::RecoveryRequired)?;
    let mut file = reading.file;
    let corrections = prepare_settings(&mut file);
    Ok((reading.table, file, corrections))
}

/// Writes the adjusted values of the file at `path` into it, and nothing else: a key the
/// program does not know and a value it could not read stay as they are.
pub(in crate::settings) fn accept_corrections(
    path: &Path,
    writable: bool,
) -> Result<(), SettingsWriteError> {
    if !writable {
        return Err(SettingsWriteError::RecoveryRequired);
    }
    let _claim = claim(path)?;
    let Some(revision) = read_revision(path)? else {
        return Ok(());
    };
    let (_, file, corrections) = read_current(&revision)?;
    let normalized = model_value(&file)?;
    // The document as the file has it, so a record is found under the name it has there.
    let stored = std::str::from_utf8(&revision)
        .ok()
        .and_then(|text| toml::from_str::<Table>(text).ok())
        .ok_or(SettingsWriteError::RecoveryRequired)?;
    let mut accepted = stored.clone();
    for place in corrections.adjusted() {
        accept_value(&mut accepted, &normalized, place);
    }
    if same_table(&stored, &accepted) {
        return Ok(());
    }
    let encoded = encode(&Value::Table(accepted))?;
    publish(path, encoded.as_bytes(), Destination::Replace, || {
        check_revision(path, Some(&revision))
    })
}

/// Copies the value at `place`, such as `settings.exposure` or `presets[2].exposure`, from
/// `normalized` into `stored`. A record is found by its name, not by its number; without
/// exactly one record of that name nothing changes.
fn accept_value(stored: &mut Table, normalized: &Value, place: &str) {
    let Some((list, rest)) = place.split_once('[') else {
        copy_field(stored, normalized, place);
        return;
    };
    let Some((index, field)) = rest.split_once("].") else {
        return;
    };
    let record = index
        .parse::<usize>()
        .ok()
        .and_then(|index| normalized.get(list)?.get(index));
    let Some((record, name)) = record.and_then(|record| Some((record, record_name(record)?)))
    else {
        return;
    };
    let Some(Value::Array(records)) = stored.get_mut(list) else {
        return;
    };
    let mut named = records
        .iter_mut()
        .filter(|entry| record_name(entry) == Some(name));
    if let (Some(Value::Table(found)), None) = (named.next(), named.next()) {
        copy_field(found, record, field);
    }
}

/// Writes the value of the dotted `field` of `source` into `table`; a value `source` does not
/// have removes the key. A field whose table `table` does not have is left alone.
fn copy_field(table: &mut Table, source: &Value, field: &str) {
    if let Some((head, rest)) = field.split_once('.') {
        if let (Some(Value::Table(inner)), Some(value)) = (table.get_mut(head), source.get(head)) {
            copy_field(inner, value, rest);
        }
        return;
    }
    match source.get(field) {
        Some(value) => {
            table.insert(field.to_owned(), value.clone());
        }
        None => {
            table.remove(field);
        }
    }
}

/// Whether the file still holds what was read from it.
pub(super) fn check_revision(path: &Path, revision: Option<&[u8]>) -> Result<(), SettingsWriteError> {
    if read_revision(path)?.as_deref() == revision {
        Ok(())
    } else {
        Err(document_conflict())
    }
}

/// The text of the merged document, checked to read again.
fn encode(merged: &Value) -> io::Result<String> {
    let encoded = toml::to_string_pretty(merged).map_err(invalid_data)?;
    read_document(encoded.as_bytes())
        .map_err(|_| invalid_data("The merged settings could not be read."))?;
    Ok(encoded)
}

fn remote_of(document: &Value) -> Option<&Value> {
    document
        .get("settings")
        .and_then(|settings| settings.get("remote"))
}

/// Whether the file holds a coordinator this window does not know, while it changes or
/// removes its own.
fn is_elsewhere(base: Option<&Value>, local: Option<&Value>, current: Option<&Value>) -> bool {
    if same(base, current) || same(local, current) {
        return false;
    }
    !same_coordinator(base, current) && (local.is_none() || same_coordinator(base, local))
}

/// Two stored coordinators are one: the same certificate folder; without a folder, the same
/// address.
fn same_coordinator(a: Option<&Value>, b: Option<&Value>) -> bool {
    fn text<'a>(endpoint: &'a Value, key: &str) -> &'a str {
        endpoint
            .get("connection")
            .and_then(|connection| connection.get(key))
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let (folder_a, folder_b) = (text(a, "cert_dir"), text(b, "cert_dir"));
            if folder_a.is_empty() && folder_b.is_empty() {
                text(a, "address") == text(b, "address")
            } else {
                folder_a == folder_b
            }
        }
        _ => false,
    }
}

/// Somebody without the writer's claim changed the file between reading and writing.
fn document_conflict() -> SettingsWriteError {
    SettingsWriteError::Io(io::Error::other(
        "The settings file changed while it was being saved.",
    ))
}

fn read_revision(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound && confirmed_absent(path) => Ok(None),
        Err(error) => Err(error),
    }
}

fn model_value(settings: &SettingsFile) -> io::Result<Value> {
    Value::try_from(settings).map_err(invalid_data)
}

fn invalid_data(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

/// The table `value` holds; a settings document that is not a table is an invalid-data error
/// naming `what`, which the writer reports and retries instead of panicking.
fn document_table<'a>(value: &'a Value, what: &str) -> io::Result<&'a Table> {
    value
        .as_table()
        .ok_or_else(|| invalid_data(format!("{what} are not a table.")))
}

fn merge_document(
    base: &Value,
    local: &Value,
    current: &Value,
    raw: &Value,
) -> Result<(Value, Saved), SettingsWriteError> {
    let documents = [
        document_table(base, "The base settings")?,
        document_table(local, "The local settings")?,
        document_table(current, "The current settings")?,
        document_table(raw, "The settings file")?,
    ];
    let [base_table, local_table, current_table, stored_table] = documents;
    let mut merged = merge_table(base_table, local_table, current_table, stored_table, "");
    let mut saved = Saved::default();
    for list in [RecordList::Presets, RecordList::Rigs] {
        records::merge_list(list, documents, &mut merged, &mut saved);
    }
    let key = "remote";
    let remote_changed = !same(
        base.get("settings").and_then(|settings| settings.get(key)),
        local.get("settings").and_then(|settings| settings.get(key)),
    );
    let raw_table = document_table(raw, "The settings file")?;
    let effective = if remote_changed { local } else { current };
    let remote = effective
        .get("settings")
        .and_then(|settings| settings.get(key));
    // The old worker list stays while it is the only record of a coordinator.
    let folded = remote_changed || (remote.is_some() && !same_table(&merged, raw_table));
    if folded
        && let Some(settings) = merged.get_mut("settings").and_then(Value::as_table_mut)
        && settings.remove("remote_workers").is_some()
        && let Some(remote) = remote
    {
        settings.entry(key).or_insert_with(|| remote.clone());
    }
    Ok((Value::Table(merged), saved))
}

fn merge_table(base: &Table, local: &Table, current: &Table, raw: &Table, path: &str) -> Table {
    let mut merged = raw.clone();
    for key in BTreeSet::from_iter(base.keys().chain(local.keys())) {
        // The record lists are merged record by record.
        if path.is_empty() && matches!(key.as_str(), "presets" | "rig_profiles") {
            continue;
        }
        let before = base.get(key);
        let after = local.get(key);
        let now = current.get(key);
        if same(before, after) || same(after, now) {
            continue;
        }
        let field = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let source = raw.get(key);
        let changes = Values {
            before,
            after,
            now,
            raw: source,
        };
        match merge_value(changes, &field) {
            Some(value) => {
                merged.insert(key.clone(), value);
            }
            None => {
                merged.remove(key);
            }
        }
    }
    merged
}

#[derive(Clone, Copy)]
struct Values<'a> {
    before: Option<&'a Value>,
    after: Option<&'a Value>,
    now: Option<&'a Value>,
    raw: Option<&'a Value>,
}

/// One value of both sides. Every key is merged on its own, and this window's change wins.
fn merge_value(values: Values<'_>, path: &str) -> Option<Value> {
    let Values {
        before,
        after,
        now,
        raw,
    } = values;
    if same(before, after) || same(after, now) {
        return raw.cloned();
    }
    let tables = match (before, after, now) {
        (Some(Value::Table(base)), Some(Value::Table(local)), Some(Value::Table(current))) => {
            Some((base, local, current))
        }
        _ => None,
    };
    let by_field = |(base, local, current): (&Table, &Table, &Table)| {
        let raw_table = raw.and_then(Value::as_table).unwrap_or(current);
        Value::Table(merge_table(base, local, current, raw_table, path))
    };
    if same(before, now) {
        return tables.map(by_field).or_else(|| after.cloned());
    }
    if path == RECENT_FILES {
        let merged = lists::merge_recent(
            &lists::strings(before),
            &lists::strings(after),
            &lists::strings(now),
        );
        return Some(Value::Array(merged.into_iter().map(Value::String).collect()));
    }
    if SETS.contains(&path) {
        let set = |value| BTreeSet::from_iter(lists::strings(value));
        let merged = lists::merge_set(&set(before), &set(after), &set(now));
        return Some(Value::Array(merged.into_iter().map(Value::String).collect()));
    }
    if WHOLE.contains(&path) {
        return after.cloned();
    }
    tables.map(by_field).or_else(|| after.cloned())
}

pub(super) fn preset_key<'a>(record: &'a Value, name: &str) -> Cow<'a, str> {
    let marked = record.get("built_in").and_then(Value::as_bool) == Some(true);
    if !is_shipped(name, marked)
        && let Some(identity) = record.get(PRESET_ID_KEY).and_then(Value::as_str)
    {
        return Cow::Borrowed(identity);
    }
    Cow::Owned(legacy_identity(name))
}

pub(super) fn record_name(value: &Value) -> Option<&str> {
    value.get("name")?.as_str()
}

fn same(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (Some(Value::Float(left)), Some(Value::Float(right))) => left.to_bits() == right.to_bits(),
        (Some(Value::Array(left)), Some(Value::Array(right))) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| same(Some(left), Some(right)))
        }
        (Some(Value::Table(left)), Some(Value::Table(right))) => same_table(left, right),
        _ => left == right,
    }
}

fn same_table(left: &Table, right: &Table) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .all(|(key, value)| same(Some(value), right.get(key)))
}

#[cfg(test)]
mod tests;
