//! Giving a video folder back: one that holds nothing but the job's own notes goes away.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use pleochroma_render_jobs::paths::FRAME_MARKER_FILE;

use super::{
    super::frames::LEGEND_FILE, GENERATION_FILE, REVISION_FILE, VideoFolder, generation_number,
};

/// The record files a run writes before its first frame.
const RECORDS: [&str; 2] = [GENERATION_FILE, REVISION_FILE];

/// The notes of a folder that holds nothing else, the marker aside.
#[derive(Default)]
struct Notes {
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

impl VideoFolder {
    /// Removes the folder when it holds nothing but this job's own notes.
    ///
    /// `false`: something else is in it.
    pub(in crate::gui) fn release_unused(self) -> io::Result<bool> {
        let Some(notes) = self.own_notes()? else {
            return Ok(false);
        };
        for file in &notes.files {
            fs::remove_file(file)?;
        }
        for folder in &notes.folders {
            if !remove_empty_folder(folder)? {
                return Ok(false);
            }
        }
        self.remove_marker_and_folder()
    }

    /// The same for the folder of a job that goes.
    ///
    /// `false` also when it is not this job's folder or is gone. Nothing is created.
    pub(in crate::gui) fn release_unused_at(root: &Path, token: &str) -> io::Result<bool> {
        if !is_entry(root, fs::Metadata::is_dir)?
            || !is_entry(&root.join(FRAME_MARKER_FILE), fs::Metadata::is_file)?
        {
            return Ok(false);
        }
        let folder = match Self::resume(root, token) {
            Ok(folder) => folder,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound
                ) =>
            {
                return Ok(false);
            }
            Err(error) => return Err(error),
        };
        folder.release_unused()
    }

    /// Ends the claim of a run that nobody can resume.
    ///
    /// Removes the manifests, the diagnostic legend unless `keep_legend`, and the marker, and
    /// then the folder when nothing else is in it.
    pub(in crate::gui) fn release(self, keep_legend: bool) -> io::Result<()> {
        let legend = (!keep_legend).then_some(LEGEND_FILE);
        for name in RECORDS.into_iter().chain(legend) {
            match fs::remove_file(self.root.join(name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        self.remove_marker_and_folder().map(drop)
    }

    /// Removes the marker while its lock is held, then the folder.
    ///
    /// `false`: a file came into the folder meanwhile; the folder stays.
    pub(super) fn remove_marker_and_folder(self) -> io::Result<bool> {
        let root = self.root.clone();
        fs::remove_file(root.join(FRAME_MARKER_FILE))?;
        drop(self);
        remove_empty_folder(&root)
    }

    /// Looks at everything in the folder and removes nothing. `None`: something in it is not
    /// a note of this job. A link is never one.
    fn own_notes(&self) -> io::Result<Option<Notes>> {
        let mut notes = Notes::default();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Ok(None);
            };
            let kind = entry.file_type()?;
            if kind.is_file() && name == FRAME_MARKER_FILE {
                continue;
            }
            if kind.is_file() && RECORDS.contains(&name) {
                notes.files.push(entry.path());
            } else if kind.is_dir()
                && let Some(number) = generation_number(name)
                && self.is_own_generation(&entry.path(), number)?
                && only_records(&entry.path(), &mut notes.files)?
            {
                notes.folders.push(entry.path());
            } else {
                return Ok(None);
            }
        }
        Ok(Some(notes))
    }

    /// [`Self::matches_generation`], where a damaged record is nobody's.
    fn is_own_generation(&self, dir: &Path, number: u64) -> io::Result<bool> {
        match self.matches_generation(dir, number) {
            Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(false),
            answer => answer,
        }
    }
}

/// Adds the files of `folder` to `files`. `false`: it holds something that is no record file.
fn only_records(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<bool> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let record = entry.file_type()?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| RECORDS.contains(&name));
        if !record {
            return Ok(false);
        }
        files.push(entry.path());
    }
    Ok(true)
}

/// Removes `folder` when nothing is in it. `false`: something is.
fn remove_empty_folder(folder: &Path) -> io::Result<bool> {
    match fs::remove_dir(folder) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether `path` itself, not what a link points to, is there and passes `test`.
fn is_entry(path: &Path, test: fn(&fs::Metadata) -> bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(found) => Ok(test(&found)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
