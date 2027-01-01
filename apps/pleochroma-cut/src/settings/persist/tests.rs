use super::failure_tests::try_backup;
use super::*;
use crate::settings::model::Existing;
use std::{sync::atomic::Ordering, thread};

mod merge;
mod presets;
mod recovery;
mod writes;

pub(super) fn preset_document(duplicate: bool) -> toml::Value {
    let mut file = SettingsFile::default();
    let mut preset = file.presets[0].clone();
    preset.name = "Bench".into();
    preset.flags.built_in = false;
    file.presets = if duplicate {
        vec![preset.clone(), preset]
    } else {
        vec![preset]
    };
    let mut doc = toml::Value::try_from(&file).unwrap();
    doc["presets"][0]
        .as_table_mut()
        .unwrap()
        .insert("future".into(), toml::Value::Integer(99));
    doc
}

