//! Reads the settings document and keeps every part of it that can be read.
//!
//! The whole text is read at once. Only when that fails, the three parts of the file are
//! rebuilt from what can be read, and each part that was dropped is named.

use super::{SettingsFile, defaults_for_existing_install, records::make_records_unique};
use crate::settings::model::{AppSettings, LightingPreset};
use pleochroma_cut_core::rough_plan::locate::RigProfile;
use toml::{Table, Value};

/// The coordinator's keys that say where it is and who it is. The other keys of
/// `connection` are preferences.
const CONNECTION: &str = "settings.remote.connection";
const COORDINATOR_IDENTITY: [&str; 6] = [
    CONNECTION,
    "settings.remote.connection.address",
    "settings.remote.connection.cert_dir",
    "settings.remote.addresses",
    "settings.remote.enroll_port",
    "settings.remote.fixed_name",
];
/// The entries of the old worker list whose loss would leave half an identity.
const OLD_LIST_IDENTITY: [&str; 4] = [
    "settings.remote_workers",
    "settings.remote_workers[0]",
    "settings.remote_workers[0].address",
    "settings.remote_workers[0].cert_dir",
];

/// A settings document that was read.
#[derive(Debug)]
pub(super) struct Reading {
    /// The values the program uses.
    pub file: SettingsFile,
    /// The document as the file holds it, with a name and id of its own for every record.
    pub table: Table,
    /// What could not be read, and why.
    pub unread: Vec<Unread>,
    /// The places of the records that got a new name or id.
    pub renamed: Vec<String>,
}

impl Reading {
    /// A reading that holds `file` and has no document behind it.
    pub(super) fn of(file: SettingsFile) -> Self {
        Self {
            file,
            table: Table::new(),
            unread: Vec::new(),
            renamed: Vec::new(),
        }
    }
}

/// One part of the document that could not be read.
#[derive(Debug)]
pub(super) struct Unread {
    /// Where it stands, such as `settings.backdrop` or `presets[2].name`.
    pub path: String,
    /// Why it was not read.
    pub reason: String,
}

/// Why a document cannot be used at all.
#[derive(Debug)]
pub(super) enum DocumentProblem {
    /// Empty, not text, or not TOML.
    Corrupt,
    /// One of the main parts has the wrong shape; the text says which.
    Incompatible(String),
}

/// Reads `bytes` as a settings document.
pub(super) fn read_document(bytes: &[u8]) -> Result<Reading, DocumentProblem> {
    // The program never writes an empty file, so one is damaged, although it is valid TOML.
    let mut table = std::str::from_utf8(bytes)
        .ok()
        .filter(|text| !text.trim().is_empty())
        .and_then(|text| toml::from_str::<Table>(text).ok())
        .ok_or(DocumentProblem::Corrupt)?;
    check_shape(&table)?;
    let renamed = make_records_unique(&mut table);
    let mut unread = Vec::new();
    let file = table
        .clone()
        .try_into::<SettingsFile>()
        .unwrap_or_else(|_| repaired(&table, &mut unread));
    Ok(Reading {
        file,
        table,
        unread,
        renamed,
    })
}

/// `settings` has to be a table, `presets` and `rig_profiles` lists; each may be missing.
fn check_shape(table: &Table) -> Result<(), DocumentProblem> {
    if table.get("settings").is_some_and(|value| !value.is_table()) {
        return Err(DocumentProblem::Incompatible(
            "`settings` is not a table".to_owned(),
        ));
    }
    for key in ["presets", "rig_profiles"] {
        if table.get(key).is_some_and(|value| !value.is_array()) {
            return Err(DocumentProblem::Incompatible(format!(
                "`{key}` is not a list"
            )));
        }
    }
    Ok(())
}

/// The file made of the parts of `table` that can be read.
fn repaired(table: &Table, unread: &mut Vec<Unread>) -> SettingsFile {
    let mut file = defaults_for_existing_install();
    if let Some(Value::Table(settings)) = table.get("settings") {
        let value = Value::Table(settings.clone());
        let reads = |candidate: &Value| candidate.clone().try_into::<AppSettings>().is_ok();
        let mut readable = match readable_part(&value, "settings", &reads, unread) {
            Some(Value::Table(readable)) => readable,
            _ => Table::new(),
        };
        drop_half_a_coordinator(&mut readable, unread);
        file.settings = settings_of(readable, unread);
    }
    if let Some(Value::Array(presets)) = table.get("presets") {
        file.presets = presets
            .iter()
            .enumerate()
            .filter_map(|(index, record)| {
                readable_preset(record, &format!("presets[{index}]"), unread)
            })
            .collect();
    }
    if let Some(Value::Array(rigs)) = table.get("rig_profiles") {
        file.rig_profiles = rigs
            .iter()
            .enumerate()
            .filter_map(|(index, record)| {
                let rig = record.clone().try_into::<RigProfile>();
                if rig.is_err() {
                    unread.push(does_not_fit(format!("rig_profiles[{index}]"), record));
                }
                rig.ok()
            })
            .collect();
    }
    file
}

/// The note of a value that does not fit its place.
fn does_not_fit(path: String, value: &Value) -> Unread {
    Unread {
        path,
        reason: format!("a value of the type {} does not fit", value.type_str()),
    }
}

/// The part of `value` that `reads` accepts, or `None` when nothing of it is left. What is
/// dropped is noted with its path.
fn readable_part(
    value: &Value,
    path: &str,
    reads: &dyn Fn(&Value) -> bool,
    unread: &mut Vec<Unread>,
) -> Option<Value> {
    if reads(value) {
        return Some(value.clone());
    }
    match value {
        Value::Table(table) if reads(&Value::Table(Table::new())) => {
            let mut readable = Table::new();
            for (key, inner) in table {
                let alone = |candidate: &Value| {
                    let mut one = Table::new();
                    one.insert(key.clone(), candidate.clone());
                    reads(&Value::Table(one))
                };
                if let Some(part) = readable_part(inner, &format!("{path}.{key}"), &alone, unread) {
                    readable.insert(key.clone(), part);
                }
            }
            Some(Value::Table(readable))
        }
        Value::Array(list) if reads(&Value::Array(Vec::new())) => {
            let mut readable = Vec::new();
            for (index, inner) in list.iter().enumerate() {
                let alone = |candidate: &Value| reads(&Value::Array(vec![candidate.clone()]));
                let place = format!("{path}[{index}]");
                if let Some(part) = readable_part(inner, &place, &alone, unread) {
                    readable.push(part);
                }
            }
            Some(Value::Array(readable))
        }
        _ => {
            unread.push(does_not_fit(path.to_owned(), value));
            None
        }
    }
}

/// The settings of a readable table. A table whose keys do not fit together gives the
/// defaults of an existing installation.
fn settings_of(table: Table, unread: &mut Vec<Unread>) -> AppSettings {
    table.try_into::<AppSettings>().unwrap_or_else(|_| {
        unread.push(Unread {
            path: "settings".to_owned(),
            reason: "the values do not fit together".to_owned(),
        });
        defaults_for_existing_install().settings
    })
}

/// Whether `path` continues `base` with a key or an index.
fn lies_below(path: &str, base: &str) -> bool {
    path.strip_prefix(base)
        .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

/// Leaves out the whole coordinator when its address or its certificates could not be read.
fn drop_half_a_coordinator(settings: &mut Table, unread: &mut Vec<Unread>) {
    let half = unread.iter().find(|note| {
        COORDINATOR_IDENTITY.iter().any(|&key| {
            note.path == key || (key != CONNECTION && lies_below(&note.path, key))
        })
    });
    if let Some(reason) = half.map(|note| note.reason.clone()) {
        settings.remove("remote");
        note_the_coordinator(unread, "settings.remote", reason);
    }
    if settings.contains_key("remote") {
        return;
    }
    let half = unread
        .iter()
        .find(|note| OLD_LIST_IDENTITY.contains(&note.path.as_str()));
    if let Some(reason) = half.map(|note| note.reason.clone()) {
        settings.remove("remote_workers");
        note_the_coordinator(unread, "settings.remote_workers", reason);
    }
}

/// Replaces the notes of `gone` and of what lies below it by one note for the coordinator.
fn note_the_coordinator(unread: &mut Vec<Unread>, gone: &str, reason: String) {
    unread.retain(|note| note.path != gone && !lies_below(&note.path, gone));
    if unread.iter().all(|note| note.path != "settings.remote") {
        unread.push(Unread {
            path: "settings.remote".to_owned(),
            reason,
        });
    }
}

/// A saved lighting with every key that can be read; a required key that is missing or odd
/// takes the value of the defaults. A record that is no table is left out.
fn readable_preset(
    record: &Value,
    path: &str,
    unread: &mut Vec<Unread>,
) -> Option<LightingPreset> {
    let Value::Table(record) = record else {
        unread.push(does_not_fit(path.to_owned(), record));
        return None;
    };
    let name = record.get("name").and_then(Value::as_str);
    if name.is_none() {
        unread.push(Unread {
            path: format!("{path}.name"),
            reason: "the key is missing or is not text".to_owned(),
        });
    }
    let defaults = AppSettings::default();
    let required = [
        ("light_yaw_deg", Value::Float(f64::from(defaults.light_yaw_deg))),
        (
            "light_pitch_deg",
            Value::Float(f64::from(defaults.light_pitch_deg)),
        ),
        ("exposure", Value::Float(f64::from(defaults.exposure))),
        ("lighting_rig", Value::String(defaults.lighting_rig)),
        (
            "camera_distance",
            Value::Float(f64::from(defaults.camera_distance)),
        ),
    ];
    let mut complete = Table::new();
    complete.insert(
        "name".to_owned(),
        Value::String(name.unwrap_or_default().to_owned()),
    );
    for (key, value) in required {
        if !record.contains_key(key) {
            unread.push(Unread {
                path: format!("{path}.{key}"),
                reason: "the key is missing".to_owned(),
            });
        }
        complete.insert(key.to_owned(), value);
    }
    for (key, value) in record.iter().filter(|(key, _)| key.as_str() != "name") {
        let mut attempt = complete.clone();
        attempt.insert(key.clone(), value.clone());
        if attempt.clone().try_into::<LightingPreset>().is_ok() {
            complete = attempt;
        } else {
            unread.push(does_not_fit(format!("{path}.{key}"), value));
        }
    }
    complete.try_into::<LightingPreset>().ok()
}

#[cfg(test)]
mod tests;
