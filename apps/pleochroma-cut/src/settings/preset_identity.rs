//! Identities for persisted lighting presets.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::settings::model::built_in_presets;

pub(super) const PRESET_ID_KEY: &str = "pleochroma_preset_id";

/// Instances opening the same legacy file derive the same identity from its unique name.
pub(super) fn legacy_identity(name: &str) -> String {
    format!("legacy:{name}")
}

/// New presets get their own identity even when reusing a previously deleted name.
pub(super) fn new_identity() -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("preset:{}:{stamp}:{sequence}", std::process::id())
}

/// Whether a record called `name` that is marked as built-in (`marked`) is a lighting the
/// program ships. The mark of a file alone does not make one.
#[must_use]
pub(super) fn is_shipped(name: &str, marked: bool) -> bool {
    marked && built_in_presets().iter().any(|preset| preset.name == name)
}

#[cfg(test)]
mod tests {
    use super::is_shipped;
    use crate::settings::model::{SettingsFile, built_in_presets};

    #[test]
    fn the_name_decides_and_not_the_mark_alone() {
        for (name, marked, shipped) in [
            ("Grading tray", true, true),
            ("Grading tray", false, false),
            ("Shop", true, false),
            ("Shop", false, false),
            (" Grading tray", true, false),
        ] {
            assert_eq!(is_shipped(name, marked), shipped, "{name:?} {marked}");
        }

        let mut file = SettingsFile::default();
        let mut shop = built_in_presets().remove(0);
        shop.name = "Shop".to_owned();
        file.presets.push(shop);
        file.settle_built_in_marks();
        let marks: Vec<bool> = file.presets.iter().map(|p| p.flags.built_in).collect();
        assert_eq!(marks, [true, true, true, true, true, true, true, true, false]);
        let once = file.clone();
        file.settle_built_in_marks();
        assert_eq!(file, once);
    }
}
