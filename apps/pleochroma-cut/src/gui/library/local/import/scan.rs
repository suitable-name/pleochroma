//! Finds the files an import reads.
//!
//! Walks a folder for `.asc`, `.gem`, `.gcs` and stand-alone `.psdd` candidates, with an
//! optional guarded recursive descent. Each folder is listed once
//! ([`FolderListing`](super::listing::FolderListing)), and no file is opened.
//!
//! Files belong together when the library would give them one name: the same stem whatever the
//! letter case or the form of its accents, and a design extension in any letter case.

use super::{
    listing::{FolderListing, ScannedFile, folder_of},
    report::unread_sentence,
};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use tracing::warn;

/// Depth cap for the optional subfolder recursion.
///
/// Symlink and junction loops are caught by the `visited` set of a [`Walk`]. This only guards an absurdly deep tree without a cycle.
pub(super) const MAX_RECURSE_DEPTH: usize = 32;

/// What a scan found: the files to import, and what it could not look at.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ImportScan {
    /// The files to import, in a stable order (directory by directory, by file name), each with
    /// the design file that goes with it.
    pub(super) files: Vec<ScannedFile>,
    /// One line for every folder or entry the walk could not read, and for a folder left
    /// unentered by the depth cap. A scan with problems is incomplete.
    pub(super) problems: Vec<String>,
    /// One line for every schedule left out because another schedule of the same stem stands
    /// for the design (`.asc` over `.gem` over `.gcs`).
    pub(super) notes: Vec<String>,
}

/// One walk over a folder for importable design files.
///
/// `visited` holds the canonicalized (symlink-resolved) path of every directory already
/// entered, the walk's own start included. Comparing canonical paths catches a symlink or
/// junction that loops back to an ancestor, which raw path text would miss. The depth is capped
/// at `max_depth` as a second, independent guard. Both guards skip the directory and log via
/// `warn!`, so one bad subfolder does not hide design files elsewhere in the tree; the depth
/// cap, an unreadable folder and an unreadable entry are added to `problems`, so the caller
/// can say the scan is incomplete. Entries are visited in file-name order.
pub(super) struct Walk<'a> {
    /// Whether the subfolders are walked too.
    pub(super) recurse: bool,
    /// How deep the walk goes.
    pub(super) max_depth: usize,
    /// The canonical paths of the folders already entered.
    pub(super) visited: &'a mut HashSet<PathBuf>,
    /// The files to import.
    pub(super) files: &'a mut Vec<ScannedFile>,
    /// The schedules left out.
    pub(super) notes: &'a mut Vec<String>,
    /// What the walk could not look at.
    pub(super) problems: &'a mut Vec<String>,
    /// A raised flag ends the walk before the next folder or entry.
    pub(super) stop: &'a AtomicBool,
}

impl Walk<'_> {
    /// Walks `dir`, which lies `depth` folders below the picked one. The answer is `true` when
    /// `dir` holds folders that are not entered because the walk does not recurse.
    pub(super) fn enter(&mut self, dir: &Path, depth: usize) -> bool {
        if self.stop.load(Ordering::Relaxed) {
            return false;
        }
        let max_depth = self.max_depth;
        if depth > max_depth {
            warn!(
                "Import: not descending into '{}' -- exceeded max recursion depth ({max_depth})",
                dir.display()
            );
            self.problems.push(format!(
                "'{}' is nested deeper than {max_depth} folders and was not entered",
                dir.display()
            ));
            return false;
        }
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if !self.visited.insert(canon) {
            warn!(
                "Import: skipping '{}' -- already visited (symlink loop?)",
                dir.display()
            );
            return false;
        }
        let listing = match FolderListing::read_until(dir, self.stop) {
            Ok(listing) => listing,
            Err(error) => {
                self.problems.push(format!(
                    "could not read folder '{}': {error}",
                    dir.display()
                ));
                return false;
            }
        };
        if self.stop.load(Ordering::Relaxed) {
            return false;
        }
        self.problems.extend_from_slice(listing.problems());
        let (importable, left_out) = listing.designs();
        self.files.extend(importable);
        self.notes.extend(left_out);
        if !self.recurse {
            return !listing.folders().is_empty();
        }
        for folder in listing.folders() {
            self.enter(folder, depth + 1);
        }
        false
    }
}

/// What a pick of the single file `path` imports, with the listing of its folder. When the
/// folder cannot be listed the file is imported alone.
fn single(path: &Path, listing: io::Result<FolderListing>) -> ScannedFile {
    listing.map_or_else(
        |error| {
            warn!("Import: the folder of '{}' cannot be listed: {error}", path.display());
            ScannedFile {
                path: path.to_path_buf(),
                design_file: None,
            }
        },
        |listing| listing.picked(path),
    )
}

/// The refusal of a pick in which nothing was found at `folder`: the places that could not be
/// looked at and, last, that the subfolders were left out.
fn not_found_sentence(folder: &Path, problems: &[String], unsearched_folders: bool) -> String {
    let mut text = format!(
        "No .psdd, .asc, .gem or .gcs files were found in '{}'.",
        folder.display()
    );
    if !problems.is_empty() {
        text.push_str(&unread_sentence(problems));
    }
    if unsearched_folders {
        text.push_str(" Its subfolders were not searched.");
    }
    text
}

/// Resolves what an import reads, and what the scan could not look at.
///
/// That is the single file `path` names, or every design file in a folder, plus its
/// subfolders when `recurse` (see [`Walk`]; the picked folder is walked from depth zero like
/// any other, so a link back to it adds nothing twice).
///
/// A picked design file with a `.asc`/`.gem`/`.gcs` beside it stands for that design, so
/// the design file is attached to it; without one it is imported as a design of its own.
///
/// `Err` carries the user-facing message the import shows verbatim: an unreadable
/// folder, a path that is neither file nor folder, or a folder with no design file.
///
/// With `stop` raised the answer is the scan so far, never "no files found"; the caller asks
/// the flag.
pub(super) fn scan_import(
    path: &Path,
    recurse: bool,
    stop: &AtomicBool,
) -> Result<ImportScan, String> {
    let mut scan = ImportScan::default();
    let mut unsearched_folders = false;
    if path.is_dir() {
        if let Err(e) = std::fs::read_dir(path) {
            return Err(format!("Could not read folder '{}': {e}", path.display()));
        }
        let mut visited: HashSet<PathBuf> = HashSet::new();
        unsearched_folders = Walk {
            recurse,
            max_depth: MAX_RECURSE_DEPTH,
            visited: &mut visited,
            files: &mut scan.files,
            notes: &mut scan.notes,
            problems: &mut scan.problems,
            stop,
        }
        .enter(path, 0);
    } else if path.is_file() {
        let listing = FolderListing::read(folder_of(path));
        scan.files.push(single(path, listing));
    } else {
        return Err(format!("'{}' is not a file or folder.", path.display()));
    }

    if scan.files.is_empty() && !stop.load(Ordering::Relaxed) {
        return Err(not_found_sentence(path, &scan.problems, unsearched_folders));
    }
    Ok(scan)
}

#[cfg(test)]
mod tests {
    use super::{ScannedFile, not_found_sentence, single};
    use std::{io, path::Path};

    #[test]
    fn a_pick_whose_folder_cannot_be_listed_is_imported_alone() {
        for picked in ["/x/a.asc", "/x/a.psdd"] {
            let path = Path::new(picked);
            assert_eq!(
                single(path, Err(io::Error::other("no"))),
                ScannedFile {
                    path: path.to_path_buf(),
                    design_file: None,
                },
                "{picked}"
            );
        }
    }

    #[test]
    fn a_refusal_says_what_was_looked_at() {
        let folder = Path::new("/x");
        let none = "No .psdd, .asc, .gem or .gcs files were found in '/x'.";
        let subfolders = " Its subfolders were not searched.";
        let places = " The folder could not be read completely: 2 places are missing (p1; p2).";
        let problems = ["p1".to_owned(), "p2".to_owned()];
        assert_eq!(not_found_sentence(folder, &[], false), none);
        assert_eq!(
            not_found_sentence(folder, &[], true),
            format!("{none}{subfolders}")
        );
        assert_eq!(
            not_found_sentence(folder, &problems, false),
            format!("{none}{places}")
        );
        assert_eq!(
            not_found_sentence(folder, &problems, true),
            format!("{none}{places}{subfolders}")
        );
    }
}
