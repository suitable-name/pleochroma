//! Destination approval and publication for desktop writes.

use super::{
    FileVersion, PublishError, Published, StagedFile, move_new, real_file, stage_beside,
    stage_in_folder_of, stage_private_beside, write_failed_sentence,
};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
#[cfg(test)]
use std::io::Write;

/// Creates the folder `path` lies in, when it names one.
///
/// # Errors
///
/// A toast-ready sentence with the folder's name.
pub fn create_parent_folder(path: &Path) -> Result<(), String> {
    let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return Ok(());
    };
    fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create {} ({error}).", parent.display()))
}

/// A final destination after extension resolution and the cutter's overwrite decision.
#[derive(Clone)]
pub struct FinalTarget {
    path: PathBuf,
    observed: Option<FileVersion>,
    backup: BackupWitness,
}

/// What was seen of the native backup sibling when the destination was approved.
#[derive(Clone)]
enum BackupWitness {
    /// No backup is written for this destination, so none is checked.
    Unchecked,
    /// The backup sibling did not exist.
    Absent,
    /// The backup sibling at `at` existed in this version.
    Present { at: PathBuf, seen: FileVersion },
    /// The backup sibling at `at` was a symbolic link to `to`. It is replaced, not followed.
    Link { at: PathBuf, to: PathBuf },
}

impl BackupWitness {
    fn observe(at: PathBuf) -> io::Result<Self> {
        if fs::symlink_metadata(&at).is_ok_and(|entry| entry.is_symlink()) {
            let to = fs::read_link(&at)?;
            return Ok(Self::Link { at, to });
        }
        Ok(FileVersion::read(&at)?.map_or(Self::Absent, |seen| Self::Present { at, seen }))
    }
}

impl FinalTarget {
    pub fn observe(path: PathBuf, native_backup: bool) -> io::Result<Self> {
        let file = real_file(&path)?;
        let observed = FileVersion::read(&file)?;
        let backup = if native_backup && observed.is_some() {
            BackupWitness::observe(backup_sibling(&file))?
        } else {
            BackupWitness::Unchecked
        };
        Ok(Self {
            path,
            observed,
            backup,
        })
    }

    /// Expects exactly `version` at `path` (`None`: no file) and checks no backup.
    #[must_use]
    pub const fn seen(path: PathBuf, version: Option<FileVersion>) -> Self {
        Self {
            path,
            observed: version,
            backup: BackupWitness::Unchecked,
        }
    }

    /// Whether the approval was given for exactly this version of the file.
    #[must_use]
    pub fn saw(&self, version: &FileVersion) -> bool {
        self.observed.as_ref() == Some(version)
    }

    pub const fn needs_overwrite_confirm(&self) -> bool {
        self.observed.is_some()
    }

    pub fn confirmed_backup(&self) -> Option<PathBuf> {
        match &self.backup {
            BackupWitness::Present { at, .. } | BackupWitness::Link { at, .. } => Some(at.clone()),
            BackupWitness::Unchecked | BackupWitness::Absent => None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write(&self, bytes: &[u8]) -> Result<(), String> {
        create_parent_folder(&self.path)?;
        let request = super::write_queue::WriteRequest::new("export", false);
        let stage = stage_bytes(&self.path, bytes)?;
        let destination = super::write_queue::destination(&self.path);
        let permit = destination.acquire(&request)?.ok_or_else(|| {
            format!(
                "A newer write owns {}. Nothing was saved.",
                self.path.display()
            )
        })?;
        permit
            .publish(|| self.publish(stage, false), |_| ())?
            .ok_or_else(|| {
                format!(
                    "A newer write owns {}. Nothing was saved.",
                    self.path.display()
                )
            })
    }

    pub fn publish(&self, stage: StagedFile, backup: bool) -> Result<Published, String> {
        let file = real_file(&self.path)
            .map_err(|error| write_failed_sentence(&self.path, &error))?;
        Self::check_version(&file, &self.path, self.observed.as_ref())?;
        match &self.backup {
            BackupWitness::Unchecked => {}
            BackupWitness::Absent => {
                let at = backup_sibling(&file);
                Self::check_version(&at, &at, None)?;
            }
            BackupWitness::Present { at, seen } => Self::check_version(at, at, Some(seen))?,
            BackupWitness::Link { at, to } => Self::check_link(at, to)?,
        }
        let result = if self.observed.is_some() {
            if backup {
                return replace_keeping_backup(&file, &self.path, stage, StagedFile::replace);
            }
            stage.replace(&file)
        } else {
            stage.publish_new(&file)
        };
        result.map_err(|error| write_failed_sentence(&self.path, &io::Error::from(error)))
    }

    /// Compares the file at `file` with `expected`; the sentences name it `named`.
    fn check_version(
        file: &Path,
        named: &Path,
        expected: Option<&FileVersion>,
    ) -> Result<(), String> {
        let current = FileVersion::read(file).map_err(|error| {
            format!(
                "Could not verify {} ({error}). Nothing was saved.",
                named.display()
            )
        })?;
        if current.as_ref() != expected {
            return Err(changed_sentence(named));
        }
        Ok(())
    }

    fn check_link(at: &Path, to: &Path) -> Result<(), String> {
        match fs::read_link(at) {
            Ok(now) if now == to => Ok(()),
            _ => Err(changed_sentence(at)),
        }
    }
}

fn changed_sentence(path: &Path) -> String {
    format!(
        "{} changed after it was selected. Choose the destination again.",
        path.display()
    )
}

/// The version of the file `path` stands for, following its symbolic links. Reads the disk.
///
/// # Errors
///
/// The links cannot be followed, or what they lead to is not a regular file.
pub fn version_behind(path: &Path) -> io::Result<Option<FileVersion>> {
    FileVersion::read(&real_file(path)?)
}

/// Why the file at `path` cannot be replaced. Reads the disk; for a worker.
#[must_use]
pub fn destination_problem(path: &Path, error: &io::Error) -> String {
    if fs::metadata(path).is_ok_and(|metadata| metadata.is_dir()) {
        format!("{} is a folder. Choose another name.", path.display())
    } else {
        format!("Cannot use {} ({error}).", path.display())
    }
}

/// The same for a design file with its backup: names the one of the two that is in the way.
#[must_use]
pub fn design_destination_problem(path: &Path, error: &io::Error) -> String {
    if fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
        && let Ok(file) = real_file(path)
    {
        let backup = backup_sibling(&file);
        if fs::metadata(&backup).is_ok_and(|metadata| metadata.is_dir()) {
            return format!(
                "The backup {} is a folder. Move it away, then save again.",
                backup.display()
            );
        }
    }
    destination_problem(path, error)
}

/// Writes and syncs a stage for the given destination.
pub fn stage_bytes(path: &Path, bytes: &[u8]) -> Result<StagedFile, String> {
    let result = (|| {
        let mut stage = stage_beside(path)?;
        #[cfg(test)]
        inject_short_write(path, stage.file()?, bytes)?;
        stage.write_all(bytes)?;
        stage.finish()?;
        Ok(stage)
    })();
    result.map_err(|error| write_failed_sentence(path, &error))
}

pub fn backup_sibling(path: &Path) -> PathBuf {
    let file_name = path.file_name().map_or_else(
        || std::ffi::OsString::from("save.bak"),
        |name| {
            let mut name = name.to_os_string();
            name.push(".bak");
            name
        },
    );
    path.with_file_name(file_name)
}

/// Replaces the file at `target` and keeps the replaced one as its backup; the sentences name the
/// design `named`, the path the cutter picked.
fn replace_keeping_backup(
    target: &Path,
    named: &Path,
    stage: StagedFile,
    put: impl FnOnce(StagedFile, &Path) -> Result<Published, PublishError>,
) -> Result<Published, String> {
    let backup = backup_sibling(target);
    let backup_error = |error| {
        format!(
            "Failed to back up {} to {} before overwriting it: {error}. Nothing was saved.",
            named.display(),
            backup.display(),
        )
    };
    let mut previous = None;
    let copy = backup_copy(target, &backup).map_err(backup_error)?;
    let saved_backup = if let Some(copy) = copy {
        previous = put_backup_aside(&backup).map_err(backup_error)?;
        match copy.publish_new(&backup) {
            Ok(published) => Some(published),
            Err(error) => {
                rollback_backup(&backup, previous, None);
                return Err(backup_error(io::Error::from(error)));
            }
        }
    } else {
        None
    };
    put(stage, target).map_err(|error| {
        rollback_backup(&backup, previous, saved_backup.as_ref());
        write_failed_sentence(named, &io::Error::from(error))
    })
}

fn backup_copy(target: &Path, backup: &Path) -> io::Result<Option<StagedFile>> {
    match fs::metadata(target) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(io::Error::other("the destination is not a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut source = File::open(target)?;
    let mut copy = stage_private_beside(backup)?;
    io::copy(&mut source, copy.file()?)?;
    copy.finish()?;
    Ok(Some(copy))
}

fn put_backup_aside(backup: &Path) -> io::Result<Option<StagedFile>> {
    match fs::symlink_metadata(backup) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut aside = stage_in_folder_of(backup)?.unsynced();
    aside.release();
    fs::rename(backup, aside.path())?;
    Ok(Some(aside))
}

fn rollback_backup(backup: &Path, aside: Option<StagedFile>, copy: Option<&Published>) {
    let Some(aside) = aside else {
        if let Some(copy) = copy
            && let Err(error) = copy.withdraw()
        {
            tracing::warn!(path = %backup.display(), %error, "Could not remove the new backup");
        }
        return;
    };
    let restored = match FileVersion::read(backup) {
        Ok(None) => move_new(aside.path(), backup),
        Ok(Some(current)) if copy.and_then(Published::version) == Some(&current) => {
            fs::rename(aside.path(), backup)
        }
        Ok(Some(_)) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) => Err(error),
    };
    if let Err(error) = restored {
        let preserved = keep_older_backup(aside);
        tracing::warn!(
            path = %backup.display(),
            retained = %preserved.display(),
            %error,
            "Could not restore the older backup"
        );
    } else {
        let _ = aside.keep();
    }
}

fn backup_recovery_name(stage_path: &Path) -> PathBuf {
    let name = stage_path.file_name().unwrap_or_default().to_string_lossy();
    stage_path.with_file_name(name.replacen(".pleochroma-stage-", ".pleochroma-backup-", 1))
}

fn keep_older_backup(aside: StagedFile) -> PathBuf {
    let base = backup_recovery_name(aside.path());
    let mut retained = base.clone();
    let mut suffix = 2_u64;
    loop {
        match move_new(aside.path(), &retained) {
            Ok(()) => {
                let _ = aside.keep();
                let _synced = super::folder_synced(super::parent_or_cwd(&retained));
                return retained;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                retained = base.with_extension(format!("{suffix}.part"));
                suffix = suffix.saturating_add(1);
            }
            Err(error) => {
                tracing::warn!(path = %retained.display(), %error, "Could not move the older backup");
                return aside.keep();
            }
        }
    }
}

/// Test only: a target whose name starts with this gets the first half of its bytes staged and
/// then an I/O error, inside the staging step every writer shares.
#[cfg(test)]
pub const SHORT_WRITE_PREFIX: &str = "injected-short-write-";

#[cfg(test)]
fn inject_short_write(target: &Path, file: &mut File, bytes: &[u8]) -> io::Result<()> {
    let marked = target
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with(SHORT_WRITE_PREFIX));
    if !marked {
        return Ok(());
    }
    file.write_all(&bytes[..bytes.len() / 2])?;
    Err(io::Error::new(
        io::ErrorKind::WriteZero,
        "injected short write",
    ))
}


#[cfg(test)]
mod tests;
