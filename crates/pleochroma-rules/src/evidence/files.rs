//! The data files of a ledger.

use std::{fs, path::Path};

/// The text of the file `name` of the ledger folder `dir`.
///
/// # Panics
///
/// When the file cannot be read.
#[must_use]
pub fn read(dir: &Path, name: &str) -> String {
    let path = dir.join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The files of one folder with the extension `ext`, sorted by name, as `(path, text)`.
///
/// Version control keeps no empty folder: a folder that does not exist reads as no files.
///
/// # Panics
///
/// When the folder or one of its files cannot be read.
#[must_use]
pub fn folder(dir: &Path, ext: &str) -> Vec<(String, String)> {
    if !dir.exists() {
        return Vec::new();
    }
    let entries = fs::read_dir(dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
    let mut files: Vec<_> = entries
        .map(|entry| entry.expect("a folder entry").path())
        .filter(|path| path.extension().is_some_and(|found| found == ext))
        .map(|path| {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            (path.display().to_string(), text)
        })
        .collect();
    files.sort();
    files
}

/// The texts of a folder's `.tsv` files as one table, each file ended by a line break.
///
/// # Panics
///
/// As [`folder`]; also for an empty file.
#[must_use]
pub fn rows(dir: &Path) -> String {
    let mut rows = String::new();
    for (path, text) in folder(dir, "tsv") {
        assert!(!text.is_empty(), "{path} is empty");
        rows.push_str(&text);
        if !text.ends_with('\n') {
            rows.push('\n');
        }
    }
    rows
}
