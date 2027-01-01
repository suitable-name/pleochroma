//! Reading and writing the settings file.

use super::{CoordinatorSettings, LoadOutcome};
use crate::blocks::atomic_write::write_atomic;
use std::path::{Path, PathBuf};

/// The first line of every file this module writes.
const FILE_HEADER: &str = "# Pleochroma coordinator settings. The window edits this file; a hand edit is kept\n# as long as it stays valid. A file that is not valid is kept under the name\n# coordinator.toml.broken-<date> and replaced.\n";

impl CoordinatorSettings {
    /// Reads the settings file at `path`.
    ///
    /// A missing file gives the defaults and no notice. A file that is empty, is not TOML or is
    /// not text is renamed to `<name>.broken-<YYYYMMDD-HHMMSS>` (UTC), the defaults are used,
    /// and the outcome's notice says so (this program never writes an empty file, so an empty
    /// one is a file that lost its content). A file that is TOML but holds a key with a wrong
    /// type or a value out of range keeps all its other keys: the default is used for that key
    /// only, the notice names it, and the file is left as it is (the next save keeps a copy of
    /// it first). A file that cannot be read at all (a locked file, a failing disk) is not
    /// renamed: the defaults are used for this run and the notice says the file was left as it
    /// is. Nothing is written back: the defaults reach the disk with the next change.
    #[must_use]
    pub fn load(path: &Path) -> LoadOutcome {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return LoadOutcome {
                    settings: Self::default(),
                    notice: None,
                };
            }
            // A read error says nothing about the content: keep the file where it is.
            Err(e) if e.kind() != std::io::ErrorKind::InvalidData => {
                return Self::unreadable(path, &e);
            }
            // Not UTF-8: the content is what is wrong.
            Err(_) => return Self::broken(path),
        };
        match Self::parse_keys(&text) {
            Some((settings, skipped)) if skipped.is_empty() => LoadOutcome {
                settings,
                notice: None,
            },
            Some((settings, skipped)) => {
                let notice = format!(
                    "Settings: {} could not be used, so the default is used for {}. The file was left as it is.",
                    skipped.join(", "),
                    if skipped.len() == 1 { "it" } else { "them" }
                );
                tracing::warn!("{notice}");
                LoadOutcome {
                    settings,
                    notice: Some(notice),
                }
            }
            None => Self::broken(path),
        }
    }

    /// The settings in the file at `path`, read without any side effect: `None` when the file is
    /// missing, unreadable, empty or not TOML (nothing is renamed and nothing is logged). A key
    /// that cannot be used has its default, as in [`load`](Self::load).
    ///
    /// For the few things needed before the real [`load`](Self::load), such as where the log folder
    /// is.
    #[must_use]
    pub fn peek(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        Self::parse_keys(&text).map(|(settings, _)| settings)
    }

    /// The settings of `text`, and the keys that could not be used. `None` when the text is
    /// empty or is not TOML at all.
    ///
    /// Each key is tried on top of the keys taken so far: it is taken when the result still
    /// deserializes and validates, and skipped (its default stays) when it does not.
    fn parse_keys(text: &str) -> Option<(Self, Vec<String>)> {
        if text.trim().is_empty() {
            return None;
        }
        let table = toml::from_str::<toml::Table>(text).ok()?;
        let mut taken = toml::Table::new();
        let mut settings = Self::default();
        let mut skipped = Vec::new();
        for (key, value) in table {
            let mut trial = taken.clone();
            trial.insert(key.clone(), value);
            match toml::Value::Table(trial.clone()).try_into::<Self>() {
                Ok(candidate) if candidate.validate().is_ok() => {
                    taken = trial;
                    settings = candidate;
                }
                _ => skipped.push(key),
            }
        }
        Some((settings, skipped))
    }

    /// Whether the text is settings without a single key that cannot be used.
    fn is_clean(text: &str) -> bool {
        Self::parse_keys(text).is_some_and(|(_, skipped)| skipped.is_empty())
    }

    /// Answers with the defaults for this run and leaves a file that could not be read alone.
    fn unreadable(path: &Path, error: &std::io::Error) -> LoadOutcome {
        let notice = format!(
            "Settings could not be read ({error}) and the defaults are used for this run; the file {} was left as it is.",
            path.display()
        );
        tracing::warn!("{notice}");
        LoadOutcome {
            settings: Self::default(),
            notice: Some(notice),
        }
    }

    /// Keeps the invalid file under a new name and answers with the defaults.
    fn broken(path: &Path) -> LoadOutcome {
        let kept = broken_name(path);
        let notice = if std::fs::rename(path, &kept).is_ok() {
            format!(
                "Settings could not be read and were reset; the old file was kept as {}.",
                kept.display()
            )
        } else {
            format!(
                "Settings could not be read and were reset for this run; the file {} was left as it is.",
                path.display()
            )
        };
        tracing::warn!("{notice}");
        LoadOutcome {
            settings: Self::default(),
            notice: Some(notice),
        }
    }

    /// Writes the settings to `path` atomically: a temporary file next to it that is synced,
    /// then a rename, then (on Unix) a sync of the folder, so a crash right after the save cannot
    /// leave an empty or half-written file.
    ///
    /// A file that is there but is not valid (one [`load`](Self::load) left in place because it
    /// could not be read, or one edited by hand since) is first copied to
    /// `<name>.broken-<YYYYMMDD-HHMMSS>`, so the defaults never replace content nobody kept.
    ///
    /// # Errors
    ///
    /// A message in plain words when the folder or the file cannot be written, or when the
    /// file that is there cannot be copied aside (it is then not overwritten).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let body =
            toml::to_string_pretty(self).map_err(|e| format!("Could not write settings: {e}"))?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create the settings folder: {e}"))?;
        }
        Self::keep_unusable_file(path)?;
        write_atomic(path, format!("{FILE_HEADER}{body}").as_bytes())
            .map_err(|e| format!("Could not save settings: {e}"))
    }

    /// Copies a file at `path` that is not valid settings to its `.broken-` name before a save
    /// replaces it. Nothing to do when there is no file or it is valid.
    fn keep_unusable_file(path: &Path) -> Result<(), String> {
        if !path.is_file() {
            return Ok(());
        }
        // A file that cannot be read now is kept too: it is copied as bytes below or not at all.
        if std::fs::read_to_string(path).is_ok_and(|text| Self::is_clean(&text)) {
            return Ok(());
        }
        let kept = broken_name(path);
        std::fs::copy(path, &kept).map(|_| ()).map_err(|e| {
            format!(
                "The settings file could not be read, and a copy of it could not be made first ({e}), so it was not replaced."
            )
        })?;
        tracing::warn!(
            "The settings file is not valid; the old file was kept as {}.",
            kept.display()
        );
        Ok(())
    }
}

/// The new name of an unreadable settings file: `<name>.broken-<YYYYMMDD-HHMMSS>` (UTC), with
/// `-2`, `-3` ... added when that name is taken.
fn broken_name(path: &Path) -> PathBuf {
    let stamp = crate::settings::utc_stamp();
    let file = path.file_name().map_or_else(
        || "coordinator.toml".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut candidate = path.with_file_name(format!("{file}.broken-{stamp}"));
    let mut n = 2_u32;
    while candidate.exists() {
        candidate = path.with_file_name(format!("{file}.broken-{stamp}-{n}"));
        n += 1;
    }
    candidate
}
