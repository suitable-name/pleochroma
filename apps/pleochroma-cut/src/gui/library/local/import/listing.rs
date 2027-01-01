//! The design files of one folder, from one look at the folder.
//!
//! Files belong together when the library would give them one name: the same stem whatever the
//! letter case or the form of its accents, and a design extension in any letter case. Within
//! such a group only the schedules of the best kind (`.asc`, then `.gem`, then `.gcs`) are
//! kept, and each `.psdd` goes to the kept schedule with exactly its stem, else to the first
//! kept one without a design file, else it stands on its own.

use super::foreign::ForeignFormat;
use pleochroma_formats::native::design::is_design_path;
use pleochroma_vault::local::file_name_key;
use std::{
    collections::BTreeMap,
    fs::FileType,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use tracing::warn;

#[cfg(test)]
thread_local! {
    /// How often each folder was listed, on this thread.
    pub(super) static READS: std::cell::RefCell<std::collections::HashMap<PathBuf, usize>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// A file to import and the design file that goes with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ScannedFile {
    /// The schedule, or a design file that stands on its own.
    pub(super) path: PathBuf,
    /// The `.psdd` that goes with a schedule. It is not judged here: no file is opened.
    pub(super) design_file: Option<PathBuf>,
}

/// The design files of one folder, by the key of their stem, from one look at the folder.
#[derive(Debug, Default)]
pub(super) struct FolderListing {
    /// The design files of each stem key, sorted by path.
    groups: BTreeMap<String, Vec<PathBuf>>,
    /// The folders inside, sorted.
    folders: Vec<PathBuf>,
    /// The entries that could not be read.
    problems: Vec<String>,
}

impl FolderListing {
    /// Lists `dir`.
    ///
    /// # Errors
    ///
    /// The folder cannot be listed.
    pub(super) fn read(dir: &Path) -> io::Result<Self> {
        Self::read_until(dir, &AtomicBool::new(false))
    }

    /// [`FolderListing::read`] that ends at the next entry once `stop` is raised.
    ///
    /// # Errors
    ///
    /// The folder cannot be listed.
    pub(super) fn read_until(dir: &Path, stop: &AtomicBool) -> io::Result<Self> {
        #[cfg(test)]
        READS.with_borrow_mut(|reads| *reads.entry(dir.to_path_buf()).or_default() += 1);
        let mut listing = Self::default();
        for entry in std::fs::read_dir(dir)? {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            match entry.and_then(|entry| entry.file_type().map(|kind| (entry.path(), kind))) {
                Ok((path, kind)) => listing.add(path, kind),
                Err(error) => listing.problems.push(format!(
                    "could not read an entry of '{}': {error}",
                    dir.display()
                )),
            }
        }
        listing.sort();
        Ok(listing)
    }

    /// The listing of the files `paths`, without a look at the disk.
    #[cfg(test)]
    pub(super) fn of(paths: Vec<PathBuf>) -> Self {
        let mut listing = Self::default();
        for path in paths {
            listing.add_file(path);
        }
        listing.sort();
        listing
    }

    /// Takes one entry of the folder. Only a link costs a look at what it points at.
    fn add(&mut self, path: PathBuf, kind: FileType) {
        let link = kind.is_symlink();
        if kind.is_file() || (link && path.is_file()) {
            self.add_file(path);
        } else if kind.is_dir() || (link && path.is_dir()) {
            self.folders.push(path);
        }
    }

    /// Keeps `path` when it has a design extension.
    fn add_file(&mut self, path: PathBuf) {
        if schedule_rank(&path).is_none() && !is_design_path(&path) {
            return;
        }
        let Some(key) = group_key(&path) else {
            return;
        };
        self.groups.entry(key).or_default().push(path);
    }

    fn sort(&mut self) {
        self.folders.sort();
        for group in self.groups.values_mut() {
            group.sort();
        }
    }

    /// The folders inside, sorted.
    #[must_use]
    pub(super) fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    /// One line for every entry that could not be read.
    #[must_use]
    pub(super) fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The files to import, each with the design file that goes with it, and a note per
    /// schedule left out.
    #[must_use]
    pub(super) fn designs(&self) -> (Vec<ScannedFile>, Vec<String>) {
        let mut files = Vec::new();
        let mut notes = Vec::new();
        for group in self.groups.values() {
            let (kept, left_out) = best_schedules(group);
            if let Some(first) = kept.first()
                && !left_out.is_empty()
            {
                notes.push(format!(
                    "{} stands for the design; {} was not imported (one design, several files)",
                    display_name(first),
                    left_out.join(", ")
                ));
            }
            files.extend(
                paired(group, &kept)
                    .into_iter()
                    .map(|(path, design_file)| ScannedFile {
                        path: path.to_path_buf(),
                        design_file: design_file.map(Path::to_path_buf),
                    }),
            );
        }
        (files, notes)
    }

    /// The design file that goes with the schedule at `path`.
    #[must_use]
    pub(super) fn design_file_of(&self, path: &Path) -> Option<&Path> {
        schedule_rank(path)?;
        let group = self.groups.get(&group_key(path)?)?;
        let (kept, _) = best_schedules(group);
        let listed = kept
            .iter()
            .copied()
            .find(|file| file.file_name() == path.file_name());
        if let Some(listed) = listed {
            return paired(group, &kept)
                .into_iter()
                .find(|(schedule, _)| *schedule == listed)
                .and_then(|(_, design)| design);
        }
        // A picked schedule that another one of a better kind stands for.
        let designs = || {
            group
                .iter()
                .map(PathBuf::as_path)
                .filter(|file| is_design_path(file))
        };
        designs()
            .find(|design| design.file_stem() == path.file_stem())
            .or_else(|| designs().next())
    }

    /// What a pick of the single file `path` of this folder imports: a picked schedule keeps
    /// its design file, and a picked design file with a schedule becomes that schedule.
    #[must_use]
    pub(super) fn picked(&self, path: &Path) -> ScannedFile {
        if is_design_path(path)
            && let Some(group) = group_key(path).and_then(|key| self.groups.get(&key))
        {
            let (kept, _) = best_schedules(group);
            let holder = paired(group, &kept).into_iter().find(|(_, design)| {
                design.is_some_and(|design| design.file_name() == path.file_name())
            });
            if let Some((schedule, design)) = holder {
                return ScannedFile {
                    path: schedule.to_path_buf(),
                    design_file: design.map(Path::to_path_buf),
                };
            }
        }
        ScannedFile {
            path: path.to_path_buf(),
            design_file: self.design_file_of(path).map(Path::to_path_buf),
        }
    }
}

/// The folder that holds `path`; `.` for a bare file name.
#[must_use]
pub(super) fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// The last folder listing of an import run: files come folder by folder, so one is enough.
#[derive(Default)]
pub(super) struct Listings {
    /// The folder last asked for, and its listing; `None` when it cannot be listed.
    last: Option<(PathBuf, Option<FolderListing>)>,
}

impl Listings {
    /// The listing of the folder of `path`; `None` when it cannot be listed.
    pub(super) fn of(&mut self, path: &Path) -> Option<&FolderListing> {
        let dir = folder_of(path);
        if self.last.as_ref().is_none_or(|(known, _)| known != dir) {
            let listing = FolderListing::read(dir)
                .inspect_err(|error| {
                    warn!("Import: '{}' cannot be listed: {error}", dir.display());
                })
                .ok();
            self.last = Some((dir.to_path_buf(), listing));
        }
        self.last.as_ref().and_then(|(_, listing)| listing.as_ref())
    }
}

/// Where a schedule's kind ranks when a design has several: `.asc` first, then `.gem`, then
/// `.gcs` (the order the library reads them). `None` for any other file.
fn schedule_rank(path: &Path) -> Option<u8> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("asc"))
    {
        return Some(0);
    }
    match ForeignFormat::from_path(path)? {
        ForeignFormat::Gem => Some(1),
        ForeignFormat::Gcs => Some(2),
    }
}

/// The key files are grouped by: the stem as the library compares names. A stem that is not
/// text is taken in its readable form.
fn group_key(path: &Path) -> Option<String> {
    path.file_stem()
        .map(|stem| file_name_key(&stem.to_string_lossy()))
}

/// The schedules of the best kind in `group`, and the names of the other schedules.
fn best_schedules(group: &[PathBuf]) -> (Vec<&Path>, Vec<String>) {
    let best = group.iter().filter_map(|file| schedule_rank(file)).min();
    let mut kept = Vec::new();
    let mut left_out = Vec::new();
    for file in group {
        match schedule_rank(file) {
            Some(rank) if Some(rank) == best => kept.push(file.as_path()),
            Some(_) => left_out.push(display_name(file)),
            None => {}
        }
    }
    (kept, left_out)
}

/// `schedules`, each with its design file from `group`, then the design files that have no
/// schedule. A design file goes to the schedule with exactly its stem first.
fn paired<'a>(group: &'a [PathBuf], schedules: &[&'a Path]) -> Vec<(&'a Path, Option<&'a Path>)> {
    let mut files: Vec<(&Path, Option<&Path>)> =
        schedules.iter().map(|&path| (path, None)).collect();
    let mut rest = Vec::new();
    for design in group.iter().filter(|file| is_design_path(file)) {
        match files
            .iter_mut()
            .find(|(path, taken)| taken.is_none() && path.file_stem() == design.file_stem())
        {
            Some((_, taken)) => *taken = Some(design.as_path()),
            None => rest.push(design.as_path()),
        }
    }
    let mut alone = Vec::new();
    for design in rest {
        match files.iter_mut().find(|(_, taken)| taken.is_none()) {
            Some((_, taken)) => *taken = Some(design),
            None => alone.push((design, None)),
        }
    }
    files.extend(alone);
    files
}

/// The bare file name of `path` for a message.
fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::{FolderListing, ScannedFile};
    use crate::gui::library::local::helpers::test_support::temp_dir_for_test;
    use std::path::Path;

    /// The names of the files and of their design files.
    fn named(files: &[ScannedFile]) -> Vec<(String, Option<String>)> {
        let name = |path: &Path| {
            path.file_name()
                .map_or_default(|n| n.to_string_lossy().into_owned())
        };
        files
            .iter()
            .map(|file| (name(&file.path), file.design_file.as_deref().map(name)))
            .collect()
    }

    fn pairs(list: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        list.iter()
            .map(|&(file, design)| (file.to_owned(), design.map(str::to_owned)))
            .collect()
    }

    #[test]
    fn a_listing_pairs_sorts_and_says_what_it_could_not_read() {
        let dir = temp_dir_for_test("listing");
        for name in [
            "b.asc", "a.gem", "a.gcs", "a.psdd", "solo.psdd", "notes.txt", "x.asc.bak",
        ] {
            std::fs::write(dir.join(name), "x").expect("write");
        }
        std::fs::create_dir(dir.join("sub")).expect("folder");
        std::fs::create_dir(dir.join("dir.asc")).expect("folder");
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(dir.join("b.asc"), dir.join("l.asc"))
            .and_then(|()| {
                std::os::windows::fs::symlink_file(dir.join("nowhere"), dir.join("dead.asc"))
            });
        #[cfg(not(windows))]
        let linked = std::os::unix::fs::symlink(dir.join("b.asc"), dir.join("l.asc"))
            .and_then(|()| std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("dead.asc")));
        let linked = linked
            .inspect_err(|error| {
                pleochroma_cut_test_support::skip::report(
                    "a_listing_pairs_sorts_and_says_what_it_could_not_read",
                    &format!("the links are left out, no symlink ({error})"),
                );
            })
            .is_ok();

        let listing = FolderListing::read(&dir).expect("listed");
        let (files, notes) = listing.designs();
        let mut wanted = vec![("a.gem", Some("a.psdd")), ("b.asc", None)];
        if linked {
            wanted.push(("l.asc", None));
        }
        wanted.push(("solo.psdd", None));
        assert_eq!(named(&files), pairs(&wanted));
        assert_eq!(
            notes,
            ["a.gem stands for the design; a.gcs was not imported (one design, several files)"]
        );
        assert_eq!(listing.folders(), [dir.join("dir.asc"), dir.join("sub")]);
        assert_eq!(listing.problems(), [] as [String; 0]);
        assert_eq!(
            listing.design_file_of(&dir.join("a.gem")),
            Some(dir.join("a.psdd").as_path())
        );
        assert_eq!(listing.design_file_of(&dir.join("b.asc")), None);

        assert!(FolderListing::read(&dir.join("missing")).is_err());
    }

    #[test]
    fn a_group_keeps_the_best_kind_and_gives_each_design_file_one_home() {
        type Files<'a> = &'a [(&'a str, Option<&'a str>)];
        /// The file names of a group, its designs, and the design file with its home.
        type Row<'a> = (&'a [&'a str], Files<'a>, Option<(&'a str, &'a str)>);
        let rows: [Row<'_>; 6] = [
            (
                &["Ring.asc", "ring.asc", "ring.psdd", "RING.gem"],
                &[("Ring.asc", None), ("ring.asc", Some("ring.psdd"))],
                Some(("Ring.asc", "RING.gem")),
            ),
            (
                &["Ring.asc", "RING.asc", "ring.psdd"],
                &[("RING.asc", Some("ring.psdd")), ("Ring.asc", None)],
                None,
            ),
            (
                &["ring.asc", "ring.psdd", "RING.psdd"],
                &[("ring.asc", Some("ring.psdd")), ("RING.psdd", None)],
                None,
            ),
            (
                &["ring.asc", "RING.asc", "Ring.psdd", "rING.psdd"],
                &[("RING.asc", Some("Ring.psdd")), ("ring.asc", Some("rING.psdd"))],
                None,
            ),
            (
                &["a.gem", "A.gem", "a.gcs"],
                &[("A.gem", None), ("a.gem", None)],
                Some(("A.gem", "a.gcs")),
            ),
            (
                &["a.psdd", "A.psdd"],
                &[("A.psdd", None), ("a.psdd", None)],
                None,
            ),
        ];
        for (names, wanted, left_out) in rows {
            let paths = names.iter().map(|name| Path::new("x").join(name)).collect();
            let (files, notes) = FolderListing::of(paths).designs();
            assert_eq!(named(&files), pairs(wanted), "{names:?}");
            let said: Vec<String> = left_out
                .iter()
                .map(|(kept, other)| {
                    format!(
                        "{kept} stands for the design; {other} was not imported \
                         (one design, several files)"
                    )
                })
                .collect();
            assert_eq!(notes, said, "{names:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_no_text_is_grouped_by_its_readable_form() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _, path::PathBuf};
        let schedule = PathBuf::from(OsStr::from_bytes(b"r\xFFng.asc"));
        let design = PathBuf::from(OsStr::from_bytes(b"r\xFFng.psdd"));
        let (files, _) = FolderListing::of(vec![schedule.clone(), design.clone()]).designs();
        assert_eq!(
            files,
            [ScannedFile {
                path: schedule,
                design_file: Some(design),
            }]
        );
    }
}
