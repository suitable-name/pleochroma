//! The folder exports start in. It is named in this one place.

use std::path::{Path, PathBuf};

use crate::settings::SettingsPersister;

const EXPORTS: &str = "exports";

/// The folder exports start in: the one the cutter chose for pictures (`export_directory`),
/// else `exports` in the folder the program was started from. A full path. It may not exist,
/// and nothing here looks at the disk.
pub(in crate::gui) fn exports_folder() -> PathBuf {
    let chosen = SettingsPersister::installed_for_this_thread()
        .map_or_default(|settings| settings.snapshot().settings.export_directory);
    from_start(&chosen)
}

/// `exports` in the folder the program was started from, whatever the cutter chose. A full
/// path; it may not exist.
pub(in crate::gui) fn exports_beside_start() -> PathBuf {
    from_start("")
}

/// [`resolve`] against the folder the program was started from. When that one cannot be read
/// the result is made full as far as the system can.
fn from_start(chosen: &str) -> PathBuf {
    let started_in = std::env::current_dir().unwrap_or_default();
    let folder = resolve(chosen, &started_in);
    std::path::absolute(&folder).unwrap_or(folder)
}

/// The rule: a chosen full path, else `exports` in `started_in`.
fn resolve(chosen: &str, started_in: &Path) -> PathBuf {
    let chosen = Path::new(chosen.trim());
    if chosen.is_absolute() {
        chosen.to_path_buf()
    } else {
        started_in.join(EXPORTS)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn the_exports_folder_is_the_chosen_one_or_the_one_beside_the_start() {
        let start = tempfile::tempdir().expect("folder");
        let start = start.path();
        let pictures = start.join("pictures");
        let text = pictures.to_str().expect("UTF-8 path").to_owned();
        let beside = start.join(EXPORTS);
        for (chosen, expected) in [
            (text.as_str(), &pictures),
            ("", &beside),
            ("   ", &beside),
            ("relative/dir", &beside),
            (".", &beside),
        ] {
            let folder = resolve(chosen, start);
            assert_eq!(&folder, expected, "{chosen:?}");
            assert!(folder.is_absolute(), "{chosen:?}");
        }
    }

    #[test]
    fn the_chosen_folder_comes_from_the_settings() {
        let without = exports_folder();
        assert_eq!(without, exports_beside_start());
        assert!(without.is_absolute() && without.ends_with(EXPORTS));

        let folder = tempfile::tempdir().expect("folder");
        let (persister, _) =
            SettingsPersister::load(folder.path().join("settings.toml")).expect("a store");
        let persister = Arc::new(persister);
        let chosen = folder.path().join("pictures");
        let text = chosen.to_str().expect("UTF-8 path").to_owned();
        persister.update(|file| file.settings.export_directory = text);
        SettingsPersister::install_for_this_thread(&persister);

        assert_eq!(exports_folder(), chosen);
        assert!(exports_beside_start().ends_with(EXPORTS));
    }
}
